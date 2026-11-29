use super::ApiError;
use crate::input::InputError;
use crate::percent::{MAX_QUERY_BYTES, RequestUri};
use serde_json::{Map, Value};
use std::{collections::BTreeMap, sync::LazyLock};

/// A query string holds no more than this, so it also bounds the selections: each takes two bytes.
const MAX_LENGTH: usize = MAX_QUERY_BYTES;
const MAX_DEPTH: usize = 32;

crate::choice::string_enum! {
    no_default listed
    /// A Discovery schema a field selection is checked against. Every variant names a schema in
    /// `compatibility/upstream/json-schemas.json`; loading `SCHEMAS` checks that.
    pub(crate) enum Schema {
        Bucket => "Bucket",
        BucketAccessControl => "BucketAccessControl",
        BucketAccessControls => "BucketAccessControls",
        BucketStorageLayout => "BucketStorageLayout",
        Buckets => "Buckets",
        HmacKey => "HmacKey",
        HmacKeyMetadata => "HmacKeyMetadata",
        HmacKeysMetadata => "HmacKeysMetadata",
        Notification => "Notification",
        Notifications => "Notifications",
        Object => "Object",
        ObjectAccessControl => "ObjectAccessControl",
        ObjectAccessControls => "ObjectAccessControls",
        Objects => "Objects",
        Policy => "Policy",
        RewriteResponse => "RewriteResponse",
        ServiceAccount => "ServiceAccount",
        TestIamPermissionsResponse => "TestIamPermissionsResponse",
    }
    "unknown Discovery schema"
}

/// The `schemas` object of the checked-in Discovery document, if every [`Schema`] is in it.
fn load_schemas() -> Option<Map<String, Value>> {
    let mut document: Value = serde_json::from_str(include_str!(
        "../../compatibility/upstream/json-schemas.json"
    ))
    .ok()?;
    let Value::Object(schemas) = document.get_mut("schemas")?.take() else {
        return None;
    };
    Schema::ALL
        .iter()
        .all(|schema| schemas.contains_key(schema.as_str()))
        .then_some(schemas)
}

// Validate against the same pinned Discovery schema as the compatibility inventory,
// including optional fields absent from a particular rendered resource.
#[expect(
    clippy::expect_used,
    reason = "the schemas are compiled in with include_str!, load_schemas checks every Schema, and the field tests load them"
)]
static SCHEMAS: LazyLock<Map<String, Value>> =
    LazyLock::new(|| load_schemas().expect("checked-in Discovery schemas name every Schema"));

/// A definition by name. A `$ref` the document does not define validates nothing, so every
/// selection below it is rejected; a [`Schema`] always resolves.
fn definition(name: &str) -> &'static Value {
    SCHEMAS.get(name).unwrap_or(&Value::Null)
}

/// Where a method's response takes its `fields` selection from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FieldSelection<'a> {
    /// The method answers without a resource body and does not read `fields`.
    Ignored,
    /// The `fields` query parameter selects from this Discovery schema.
    Query(Schema),
    /// `testIamPermissions` reads `fields` together with its repeated `permissions`.
    Parsed(&'a Fields),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Fields {
    whole: bool,
    children: BTreeMap<String, Fields>,
}

impl Fields {
    /// The whole resource, as when no `fields` parameter was sent.
    pub(crate) fn whole() -> Self {
        Self {
            whole: true,
            children: BTreeMap::new(),
        }
    }

    pub(crate) fn from_query(uri: &RequestUri, schema: Schema) -> Result<Self, ApiError> {
        uri.parameters()?
            .get("fields")
            .map_or_else(|| Ok(Self::whole()), |value| Self::parse(value, schema))
    }

    pub(crate) fn take(
        query: &mut BTreeMap<String, String>,
        schema: Schema,
    ) -> Result<Self, ApiError> {
        match query.remove("fields") {
            Some(value) => Self::parse(&value, schema),
            None => Ok(Self::whole()),
        }
    }

    pub(crate) fn parse(value: &str, schema: Schema) -> Result<Self, ApiError> {
        let fields = Self::parse_syntax(value)?;
        // Cloud Storage named only the rejected field, at the `fields` parameter (observed
        // 2026-10-31 for retentionExpireTime); every `validate` error carries that location.
        fields.validate(definition(schema.as_str()), value)?;
        Ok(fields)
    }

    /// Parses a selection without a schema. A resumable upload stores the selection it was
    /// started with and parses it again here on completion, so this accepts exactly what
    /// `parse` accepted at initiation, even if the schema has changed since.
    pub(crate) fn parse_syntax(value: &str) -> Result<Self, InputError> {
        // An empty selection selects nothing, unlike an absent `fields` parameter. Cloud
        // Storage answered a whitespace selection with `{}` on objects, buckets, the bucket
        // list and the IAM policy (cases obj-fields-selectors and bkt-edges-fields); the empty
        // string itself was recorded only for objects.
        if value.is_empty() {
            return Ok(Self::default());
        }
        if value.len() > MAX_LENGTH {
            return Err(invalid(format!("fields exceeds 16 KiB: {value}")));
        }
        let mut parser = Parser {
            source: value,
            rest: value,
        };
        let fields = parser.list(0)?;
        if !parser.rest.is_empty() {
            return Err(parser.rejected("Unbalanced fields parentheses"));
        }
        Ok(fields)
    }

    fn merge(&mut self, other: Self) {
        self.whole |= other.whole;
        for (key, value) in other.children {
            self.children.entry(key).or_default().merge(value);
        }
    }

    /// Checks the selection against `schema`. `source` is the whole expression, which Cloud
    /// Storage quotes after a wildcard that has a child.
    fn validate(&self, schema: &Value, source: &str) -> Result<(), InputError> {
        let schema = match schema["$ref"].as_str() {
            Some(name) => definition(name),
            None => schema,
        };
        if schema["type"] == "array" {
            return self.validate(&schema["items"], source);
        }
        for (name, child) in &self.children {
            if name == "*" {
                if !child.whole || !child.children.is_empty() {
                    return Err(invalid(format!("{NESTED_WILDCARD} {source}")));
                }
                if schema["type"] != "object" {
                    return Err(invalid("Invalid field selection *"));
                }
                continue;
            }
            let field = schema["properties"]
                .get(name)
                .or_else(|| schema.get("additionalProperties"))
                .ok_or_else(|| invalid(format!("Invalid field selection {name}")))?;
            child.validate(field, source)?;
        }
        Ok(())
    }

    pub(crate) fn apply(&self, value: &mut Value) {
        if self.whole {
            return;
        }
        match value {
            Value::Array(items) => {
                for item in items {
                    self.apply(item);
                }
            }
            Value::Object(object) => {
                object.retain(|name, value| {
                    match (self.children.get(name), self.children.get("*")) {
                        (_, Some(wildcard)) if wildcard.whole => true,
                        (Some(child), _) => {
                            child.apply(value);
                            // A selection that matches nothing inside an object drops the
                            // object itself rather than leaving `{}`.
                            child.whole || value.as_object().is_none_or(|object| !object.is_empty())
                        }
                        _ => false,
                    }
                });
            }
            // A scalar has no fields to select from.
            Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => {}
        }
    }
}

const INVALID_SELECTION: &str = "Invalid field selection";
/// Cloud Storage's rejection of a wildcard with a child, such as `*/name`, which it follows
/// with the whole expression (case bkt-edges-fields).
const NESTED_WILDCARD: &str = "Leading and nested wildcards are unsupported in field selection:";

fn invalid(message: impl Into<String>) -> InputError {
    InputError {
        field: Some("fields"),
        ..InputError::parameter(message)
    }
}

/// A selector parser. Cloud Storage ignored an empty segment such as the middle of
/// `name,,size` or the inside of `metadata()`, and whitespace around a name, so `fields=%20`
/// selected nothing and `name , size` selected both fields, on objects (case
/// obj-fields-selectors) and on buckets, the bucket list and the IAM policy (case
/// bkt-edges-fields).
struct Parser<'a> {
    /// The whole expression, which Cloud Storage quotes when a parenthesis is unmatched.
    source: &'a str,
    rest: &'a str,
}

impl Parser<'_> {
    /// Cloud Storage follows the selection wording with the expression, without a colon
    /// ("Invalid field selection metadata/", case obj-fields-selectors).
    fn invalid_selection(&self) -> InputError {
        invalid(format!("{INVALID_SELECTION} {}", self.source))
    }

    /// Any other syntax problem, followed by `: ` and the expression. The FieldMask wording
    /// quotes the expression itself and does not use this.
    fn rejected(&self, problem: &str) -> InputError {
        invalid(format!("{problem}: {}", self.source))
    }

    fn skip_whitespace(&mut self) {
        self.rest = self.rest.trim_start();
    }

    fn list(&mut self, depth: usize) -> Result<Fields, InputError> {
        let mut fields = Fields::default();
        loop {
            self.skip_whitespace();
            let empty = self.rest.starts_with(',')
                || (depth == 0 && self.rest.is_empty())
                || (depth > 0 && self.rest.starts_with(')'));
            if !empty {
                fields.merge(self.path(depth)?);
                self.skip_whitespace();
            }
            let Some(rest) = self.rest.strip_prefix(',') else {
                break;
            };
            self.rest = rest;
        }
        Ok(fields)
    }

    fn path(&mut self, depth: usize) -> Result<Fields, InputError> {
        if depth >= MAX_DEPTH {
            return Err(self.rejected("fields exceeds depth 32"));
        }
        let end = self
            .rest
            .find([',', '/', '(', ')'])
            .unwrap_or(self.rest.len());
        let (name, rest) = self
            .rest
            .split_at_checked(end)
            .ok_or_else(|| self.invalid_selection())?;
        // Whitespace is ignored only around a name: Cloud Storage rejected `na me` as an
        // invalid selection (case bkt-edges-fields).
        let name = name.trim();
        if name.is_empty()
            || name.contains(char::is_whitespace)
            || (name.contains('*') && name != "*")
        {
            return Err(self.invalid_selection());
        }
        self.rest = rest;
        let child = if let Some(rest) = self.rest.strip_prefix('/') {
            self.rest = rest;
            self.path(depth + 1)?
        } else if let Some(rest) = self.rest.strip_prefix('(') {
            self.rest = rest;
            let child = self.list(depth + 1)?;
            let Some(rest) = self.rest.strip_prefix(')') else {
                return Err(InputError::field_mask_syntax(format!(
                    "Invalid FieldMask '{}'. Cannot find matching ')' for all '('.",
                    self.source
                )));
            };
            self.rest = rest;
            child
        } else {
            Fields {
                whole: true,
                children: BTreeMap::new(),
            }
        };
        Ok(Fields {
            whole: false,
            children: BTreeMap::from([(name.to_owned(), child)]),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn fields_select_paths_subselectors_wildcards_and_omitted_values() {
        let original = json!({"kind":"storage#objects","items":[
            {"name":"empty","size":"0","metadata":{"key":"value","other":"hidden"}},
            {"name":"plain","size":"2"}
        ],"prefixes":["dir/"],"nextPageToken":"cursor"});
        for selector in [
            "items(name,metadata(key)),nextPageToken",
            "items/name,items/metadata/key,nextPageToken",
        ] {
            let mut value = original.clone();
            Fields::parse(selector, Schema::Objects)
                .unwrap()
                .apply(&mut value);
            assert_eq!(
                value,
                json!({"items":[{"name":"empty","metadata":{"key":"value"}},{"name":"plain"}],"nextPageToken":"cursor"})
            );
        }
        for selector in ["*", "*,items(name)", "items(*),kind,prefixes,nextPageToken"] {
            let mut value = original.clone();
            Fields::parse(selector, Schema::Objects)
                .unwrap()
                .apply(&mut value);
            assert_eq!(value, original);
        }
        let mut value = original;
        Fields::parse("items(metadata/*),prefixes", Schema::Objects)
            .unwrap()
            .apply(&mut value);
        assert_eq!(
            value,
            json!({"items":[{"metadata":{"key":"value","other":"hidden"}},{}],"prefixes":["dir/"]})
        );
        let mut value = json!({"name":"zero","size":"0"});
        Fields::parse("size,metadata/key,contentEncoding", Schema::Object)
            .unwrap()
            .apply(&mut value);
        assert_eq!(value, json!({"size":"0"}));
    }

    #[test]
    fn fields_reject_malformed_unknown_and_scalar_children() {
        for selector in [
            "metadata/",
            "/name",
            "metadata//key",
            "metadata(key",
            "name)",
            "(name)",
            "name(size)",
            "name/*",
            "n*",
            "unknown",
            "metadata/key/unknown",
            "*,unknown",
        ] {
            let error = Fields::parse(selector, Schema::Object).unwrap_err();
            assert_eq!(
                (error.status().as_u16(), error.reason()),
                (400, "invalidParameter"),
                "{selector}"
            );
            // Syntax errors quote the selector; a rejected name is reported alone, at `fields`.
            assert!(
                error.message().contains(selector)
                    || error.location() == crate::json::error::ErrorLocation::parameter("fields"),
                "{}",
                error.message()
            );
        }
        // A wildcard with a child is rejected with the whole expression (case bkt-edges-fields).
        for (selector, schema) in [
            ("*/name", Schema::Bucket),
            ("items/*/name", Schema::Objects),
            ("items/*/name,items/*", Schema::Objects),
            ("items/*,items/*/unknown", Schema::Objects),
        ] {
            let error = Fields::parse(selector, schema).unwrap_err();
            assert_eq!(
                (error.status().as_u16(), error.reason()),
                (400, "invalidParameter"),
                "{selector}"
            );
            assert_eq!(
                error.message(),
                format!(
                    "Leading and nested wildcards are unsupported in field selection: {selector}"
                )
            );
            assert_eq!(
                error.location(),
                crate::json::error::ErrorLocation::parameter("fields")
            );
        }
        // Whitespace inside a name is an invalid selection where whitespace around one is
        // ignored (case bkt-edges-fields).
        for schema in [Schema::Object, Schema::Bucket] {
            let error = Fields::parse("na me", schema).unwrap_err();
            assert_eq!(
                (error.status().as_u16(), error.reason(), error.message()),
                (400, "invalidParameter", "Invalid field selection na me")
            );
            assert_eq!(
                error.location(),
                crate::json::error::ErrorLocation::parameter("fields")
            );
        }
        assert_eq!(
            Fields::parse("metadata/", Schema::Object)
                .unwrap_err()
                .message(),
            "Invalid field selection metadata/"
        );
    }

    #[test]
    fn empty_selections_and_empty_segments_follow_cloud_storage() {
        let original = json!({"name":"o","size":"5","metadata":{"a":"1"}});
        let mut value = original.clone();
        Fields::parse("", Schema::Object).unwrap().apply(&mut value);
        assert_eq!(value, json!({}));
        let mut value = original.clone();
        Fields::parse("name,,size", Schema::Object)
            .unwrap()
            .apply(&mut value);
        assert_eq!(value, json!({"name":"o","size":"5"}));
        for (selector, expected) in [
            (" ", json!({})),
            ("name , size", json!({"name":"o","size":"5"})),
            (" metadata( a ) ", json!({"metadata":{"a":"1"}})),
            ("metadata()", json!({})),
        ] {
            let mut value = original.clone();
            Fields::parse(selector, Schema::Object)
                .unwrap()
                .apply(&mut value);
            assert_eq!(value, expected, "{selector:?}");
        }
        // Buckets, the bucket list and the IAM policy answered the same selectors alike
        // (case bkt-edges-fields).
        let bucket = json!({"name":"b","location":"US-CENTRAL1","labels":{"a":"1"}});
        for (selector, schema, expected) in [
            (" ", Schema::Bucket, json!({})),
            (
                "name , location",
                Schema::Bucket,
                json!({"name":"b","location":"US-CENTRAL1"}),
            ),
            (
                "name,,location",
                Schema::Bucket,
                json!({"name":"b","location":"US-CENTRAL1"}),
            ),
            ("labels()", Schema::Bucket, json!({})),
            (" ", Schema::Buckets, json!({})),
            (" ", Schema::Policy, json!({})),
        ] {
            let mut value = bucket.clone();
            Fields::parse(selector, schema).unwrap().apply(&mut value);
            assert_eq!(value, expected, "{schema:?} {selector:?}");
        }
        // A selection that matches nothing inside metadata drops the key instead of `{}`.
        let mut value = original;
        Fields::parse("name,metadata/zzz", Schema::Object)
            .unwrap()
            .apply(&mut value);
        assert_eq!(value, json!({"name":"o"}));
        let error = Fields::parse("metadata(a", Schema::Object).unwrap_err();
        assert_eq!(error.reason(), "invalidParameter");
        assert_eq!(
            error.message(),
            "Invalid FieldMask 'metadata(a'. Cannot find matching ')' for all '('."
        );
    }

    #[test]
    fn fields_persisted_selection_does_not_depend_on_current_schema() {
        let selector = "retiredProperty";
        assert!(Fields::parse(selector, Schema::Object).is_err());
        let mut value = json!({"retiredProperty":"completed","name":"hidden"});
        Fields::parse_syntax(selector).unwrap().apply(&mut value);
        assert_eq!(value, json!({"retiredProperty":"completed"}));
        assert!(Fields::parse_syntax("name(").is_err());
        // A resumable completion parses the stored selection again, so every selection the
        // initiation accepted must parse here too, empty and whitespace ones included.
        for (selector, expected) in [
            ("", json!({})),
            (" ", json!({})),
            ("name , size", json!({"name":"o","size":"5"})),
            ("name,,size", json!({"name":"o","size":"5"})),
        ] {
            assert!(
                Fields::parse(selector, Schema::Object).is_ok(),
                "{selector:?}"
            );
            let mut value = json!({"name":"o","size":"5","bucket":"b"});
            Fields::parse_syntax(selector).unwrap().apply(&mut value);
            assert_eq!(value, expected, "{selector:?}");
        }
    }

    #[test]
    fn fields_rendered_resource_paths_match_pinned_schemas() {
        use crate::{
            json,
            profile::CompatProfile,
            storage::{ObjectListCursor, ObjectListPage},
        };

        fn check(value: &Value, path: &str, schema: Schema) {
            match value {
                Value::Object(object) => {
                    for (name, value) in object {
                        let path = if path.is_empty() {
                            name.clone()
                        } else {
                            format!("{path}/{name}")
                        };
                        Fields::parse(&path, schema)
                            .unwrap_or_else(|error| panic!("{schema:?} {path}: {error}"));
                        check(value, &path, schema);
                    }
                }
                Value::Array(items) => {
                    for item in items {
                        check(item, path, schema);
                    }
                }
                _ => {}
            }
        }

        let base = "http://localhost";
        let mut bucket = json::tests::record();
        bucket.labels.insert("team".into(), "example".into());
        bucket.versioning = crate::bucket::Versioning::Enabled;
        bucket.default_event_based_hold = true;
        bucket.metageneration = 2;
        let mut object = json::tests::object::record();
        object.content_encoding = Some("gzip".into());
        object.content_disposition = Some("attachment".into());
        object.content_language = Some("en".into());
        object.cache_control = Some("no-cache".into());
        object.metadata.insert("team".into(), "example".into());
        object.event_based_hold = crate::object::Hold::Held;
        object.time_deleted = Some(object.updated);
        let params =
            json::object_list::parse_list(bucket.name.clone(), &"/?delimiter=/".parse().unwrap())
                .unwrap();
        let page = ObjectListPage {
            next: Some(ObjectListCursor {
                name: object.name.clone(),
                is_prefix: false,
                generation: Some(object.generation.get()),
            }),
            items: vec![object.clone()],
            prefixes: vec!["dir/".into()],
            bucket_metageneration: None,
        };
        let policy = json::parse_policy(br#"{"etag":"AQ==","bindings":[{"role":"roles/storage.objectViewer","members":["allUsers"]}]}"#).unwrap();
        for profile in [CompatProfile::Native, CompatProfile::FakeGcsServer] {
            check(
                &json::bucket_resource_with_profile(
                    &bucket,
                    base,
                    crate::acl::Projection::Full,
                    profile,
                )
                .unwrap(),
                "",
                Schema::Bucket,
            );
            check(
                &json::bucket_list_with_profile(
                    std::slice::from_ref(&bucket),
                    Some("cursor"),
                    base,
                    crate::acl::Projection::Full,
                    profile,
                )
                .unwrap(),
                "",
                Schema::Buckets,
            );
        }
        check(
            &json::object_resource(&object, base, crate::acl::Projection::Full).unwrap(),
            "",
            Schema::Object,
        );
        check(
            &json::object_list(&page, &params, base).unwrap(),
            "",
            Schema::Objects,
        );
        check(
            &json::policy_resource(&policy, &bucket.name),
            "",
            Schema::Policy,
        );
    }

    /// A schema missing from the Discovery document would reject every selection.
    #[test]
    fn every_schema_resolves() {
        assert!(load_schemas().is_some());
        for schema in Schema::ALL {
            assert!(
                definition(schema.as_str())["properties"].is_object(),
                "{schema:?}"
            );
        }
    }

    #[test]
    fn fields_bound_length_depth_and_selection_count() {
        let exact = format!("metadata/{}", "k".repeat(MAX_LENGTH - 9));
        assert_eq!(exact.len(), crate::percent::MAX_QUERY_BYTES);
        assert!(Fields::parse(&exact, Schema::Object).is_ok());
        assert_eq!(
            Fields::parse(&(exact + "k"), Schema::Object)
                .unwrap_err()
                .status()
                .as_u16(),
            400
        );
        // The length alone bounds the selections, far above the former limit of 256.
        let selections = "name,".repeat(MAX_LENGTH / 5 - 1) + "name";
        assert!(selections.len() <= MAX_LENGTH);
        assert!(Fields::parse(&selections, Schema::Object).is_ok());
        for separator in ["/", "("] {
            let value = if separator == "/" {
                vec!["a"; MAX_DEPTH].join("/")
            } else {
                format!(
                    "{}a{}",
                    "a(".repeat(MAX_DEPTH - 1),
                    ")".repeat(MAX_DEPTH - 1)
                )
            };
            assert!(
                Parser {
                    source: &value,
                    rest: &value,
                }
                .list(0)
                .is_ok()
            );
            let deeper = format!("a/{value}");
            assert!(
                Parser {
                    source: &deeper,
                    rest: &deeper,
                }
                .list(0)
                .is_err()
            );
        }
    }
}
