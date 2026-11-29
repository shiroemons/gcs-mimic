//! Shape and value validation of a bucket initialization document: unknown and unsupported
//! fields, duplicate members, and the native bucket checks, all reported through [`Collected`].

use super::{
    Cors, Entry, IamConfiguration, SoftDeletePolicy, Versioning,
    collected::{Collected, Reason, inspected_entries},
    policy,
};
use crate::{
    auth::valid_project_id,
    bucket::{Location, resource::parse_insert},
    diagnostics::{DiagnosticSource, Diagnostics},
    profile::CompatProfile,
};
use serde::{
    Deserialize,
    de::{self, DeserializeOwned, Visitor},
};
use serde_json::{Value, json, value::RawValue};
use std::{collections::BTreeMap, num::NonZeroUsize, time::SystemTime};

// Serde's derived deserializer supplies the same field names for collection and conversion.
pub(super) fn schema_fields<T: DeserializeOwned>() -> &'static [&'static str] {
    struct Names<'a>(&'a mut &'static [&'static str]);
    impl<'de> de::Deserializer<'de> for Names<'_> {
        type Error = de::value::Error;
        fn deserialize_any<V: Visitor<'de>>(self, _: V) -> Result<V::Value, Self::Error> {
            Err(de::Error::custom("field names only"))
        }
        fn deserialize_struct<V: Visitor<'de>>(
            self,
            _: &'static str,
            fields: &'static [&'static str],
            _: V,
        ) -> Result<V::Value, Self::Error> {
            *self.0 = fields;
            Err(de::Error::custom("field names only"))
        }
        serde::forward_to_deserialize_any! {
            bool i8 i16 i32 i64 u8 u16 u32 u64 f32 f64 char str string bytes byte_buf option unit
            unit_struct newtype_struct seq tuple tuple_struct map enum identifier ignored_any
        }
    }
    let mut names = &[][..];
    let _ = T::deserialize(Names(&mut names));
    names
}

// Raw values retain repeated members and the exact entry span, including whitespace/escapes.
pub(super) struct Members<'a>(pub(super) Vec<(String, &'a RawValue)>);

impl<'de> Deserialize<'de> for Members<'de> {
    fn deserialize<D: de::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        crate::config_input::ordered_members(deserializer, "an object", |_, _| true).map(Members)
    }
}

pub(super) fn error(
    diagnostics: &mut Collected,
    reason: Reason,
    key: impl Into<String>,
    fix: impl Into<String>,
) {
    diagnostics.record(reason, key.into(), fix);
}

pub(super) fn path(parent: &str, key: &str) -> String {
    if !key.is_empty() && key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
        if parent.is_empty() {
            key.into()
        } else {
            format!("{parent}.{key}")
        }
    } else {
        // A key that is not an identifier is written as a quoted JSON string.
        format!("{parent}[{}]", Value::from(key))
    }
}

pub(super) fn members(raw: &RawValue) -> Option<Members<'_>> {
    serde_json::from_str(raw.get()).ok()
}

pub(super) fn array(raw: &RawValue) -> Option<Vec<&RawValue>> {
    serde_json::from_str(raw.get()).ok()
}

pub(super) fn value(raw: &RawValue) -> Result<Value, Diagnostics> {
    // Syntax and recursion depth were checked before inspecting any raw subtree.
    serde_json::from_str(raw.get()).map_err(|_| Diagnostics::error(
        DiagnosticSource::Initializer, "$", "Cannot decode JSON resource; use a bounded UTF-8 JSON document with native bucket settings."))
}

pub(super) fn duplicates(
    raw: &RawValue,
    key: &str,
    bucket_limit: Option<NonZeroUsize>,
    diagnostics: &mut Collected,
) {
    if raw.get().starts_with('{') {
        if let Some(Members(fields)) = members(raw) {
            let mut seen = BTreeMap::new();
            for (name, raw) in fields {
                let field = path(key, &name);
                let occurrence = seen.entry(name).or_insert(0usize);
                *occurrence += 1;
                if *occurrence > 1 {
                    error(
                        diagnostics,
                        Reason::Repeated,
                        &field,
                        format!(
                            "Repeated JSON member (occurrence {occurrence}); keep one member at this path."
                        ),
                    );
                }
                duplicates(raw, &field, bucket_limit, diagnostics);
            }
        }
    } else if raw.get().starts_with('[')
        && let Some(items) = array(raw)
    {
        let inspected = if key == "buckets" {
            inspected_entries(bucket_limit, items.len())
        } else {
            items.len()
        };
        for (index, raw) in items.iter().take(inspected).enumerate() {
            duplicates(raw, &format!("{key}[{index}]"), bucket_limit, diagnostics);
        }
    }
}

pub(super) fn distance(left: &str, right: &str) -> usize {
    let right: Vec<_> = right.chars().collect();
    let mut row: Vec<_> = (0..=right.len()).collect();
    for (i, a) in left.chars().enumerate() {
        let Some((first, rest)) = row.split_first_mut() else {
            return 0;
        };
        let mut diagonal = *first;
        *first = i + 1;
        let mut left = *first;
        for (cell, b) in rest.iter_mut().zip(&right) {
            let previous = *cell;
            *cell = (diagonal + usize::from(a != *b))
                .min(left + 1)
                .min(previous + 1);
            left = *cell;
            diagonal = previous;
        }
    }
    row.last().copied().unwrap_or(0)
}

pub(super) fn unsupported(name: &str) -> bool {
    matches!(
        name,
        "iam"
            | "bindings"
            | "acl"
            | "defaultObjectAcl"
            | "lifecycle"
            | "uniformBucketLevelAccess"
            | "bucketPolicyOnly"
            | "autoclass"
            | "billing"
            | "customPlacementConfig"
            | "encryption"
            | "hierarchicalNamespace"
            | "ipFilter"
            | "logging"
            | "objectRetention"
            | "retentionPolicy"
            | "rpo"
            | "satisfiesPZI"
            | "satisfiesPZS"
            | "website"
            | "kind"
            | "selfLink"
            | "id"
            | "projectNumber"
            | "generation"
            | "metageneration"
            | "etag"
            | "timeCreated"
            | "updated"
            | "owner"
            | "locationType"
            | "softDeleteTime"
            | "hardDeleteTime"
    )
}

/// Advice for a member that version 1 recognizes but does not accept.
pub(super) fn resource_unsupported(name: &str) -> Option<&'static str> {
    if matches!(name, "iam" | "bindings") {
        Some(
            "Unsupported in bucket initialization version 1; write bucket IAM bindings as \"iamPolicy\":{\"bindings\":[{\"role\":\"roles/storage.objectViewer\",\"members\":[\"allUsers\"]}]}.",
        )
    } else {
        unsupported(name).then_some(
            "Unsupported in bucket initialization version 1; remove this field, including empty or disabled settings.",
        )
    }
}

pub(super) fn closed<T: DeserializeOwned>(
    fields: &Members<'_>,
    parent: &str,
    diagnostics: &mut Collected,
) {
    closed_with::<T>(fields, parent, diagnostics, resource_unsupported);
}

/// Reports each member `T` does not declare; `unsupported` supplies the advice for members that
/// are recognized but refused, and every other member is unknown.
pub(super) fn closed_with<T: DeserializeOwned>(
    fields: &Members<'_>,
    parent: &str,
    diagnostics: &mut Collected,
    unsupported: fn(&str) -> Option<&'static str>,
) {
    let names = schema_fields::<T>();
    for (name, _) in &fields.0 {
        // Derived closed structs are the schema authority; the names only supply advice.
        if names.contains(&name.as_str()) {
            continue;
        }
        let (reason, fix) = if let Some(fix) = unsupported(name) {
            (Reason::Unsupported, fix.to_owned())
        } else if let Some(nearest) = names
            .iter()
            .min_by_key(|candidate| (distance(name, candidate), **candidate))
        {
            (
                Reason::Unknown,
                format!(
                    "Unknown field; use {nearest}, for example {}.",
                    example(nearest)
                ),
            )
        } else {
            (Reason::Unknown, "Unknown field; remove it.".into())
        };
        error(diagnostics, reason, path(parent, name), fix);
    }
}

pub(super) fn example(field: &str) -> &'static str {
    match field {
        "version" => "\"version\":1",
        "buckets" => "\"buckets\":[]",
        "project" => "\"project\":\"local-project\"",
        "name" => "\"name\":\"example-bucket\"",
        "location" => "\"location\":\"US\" or \"location\":\"ASIA-NORTHEAST1\"",
        "storageClass" => "\"storageClass\":\"STANDARD\"",
        "labels" => "\"labels\":{\"env\":\"dev\"}",
        "cors" => "\"cors\":[{\"origin\":[\"https://example.invalid\"],\"method\":[\"GET\"]}]",
        "origin" => "\"origin\":[\"https://example.invalid\"]",
        "method" => "\"method\":[\"GET\"]",
        "responseHeader" => "\"responseHeader\":[\"Content-Type\"]",
        "maxAgeSeconds" => "\"maxAgeSeconds\":3600",
        "versioning" => "\"versioning\":{\"enabled\":true}",
        "enabled" => "\"enabled\":true",
        "defaultEventBasedHold" => "\"defaultEventBasedHold\":false",
        "iamConfiguration" => "\"iamConfiguration\":{\"publicAccessPrevention\":\"inherited\"}",
        "softDeletePolicy" | "retentionDurationSeconds" => {
            "\"softDeletePolicy\":{\"retentionDurationSeconds\":\"0\"} (0 or 1 to 7776000)"
        }
        "iamPolicy" => policy::EXAMPLE,
        "bindings" => {
            "\"bindings\":[{\"role\":\"roles/storage.objectViewer\",\"members\":[\"allUsers\"]}]"
        }
        "role" => "\"role\":\"roles/storage.objectViewer\"",
        "members" => "\"members\":[\"allUsers\"]",
        _ => "\"publicAccessPrevention\":\"inherited\"",
    }
}

pub(super) fn project(
    raw: &RawValue,
    key: &str,
    diagnostics: &mut Collected,
) -> Result<Option<String>, Diagnostics> {
    Ok(match value(raw)?.as_str() {
        Some(project) if valid_project_id(project) => Some(project.into()),
        _ => {
            error(
                diagnostics,
                Reason::Project,
                key,
                "Project must be a nonempty identifier of at most 256 bytes without whitespace or controls; use \"project\":\"local-project\".",
            );
            None
        }
    })
}

pub(super) fn native(
    field: &str,
    value: &Value,
    key: &str,
    now: SystemTime,
    diagnostics: &mut Collected,
) {
    let mut resource = serde_json::Map::from_iter([("name".into(), json!("example-bucket"))]);
    resource.insert(field.into(), value.clone());
    if parse_insert(
        &resource,
        "local-project",
        now,
        CompatProfile::Native,
        Location::US,
    )
    .is_err()
    {
        diagnostics.record(
            Reason::Native,
            key.into(),
            format!("Invalid native bucket setting; use {}.", example(field)),
        );
    }
}

/// Checks a bucket entry's field names and project without decoding setting values.
pub(super) fn check_shape(
    fields: &Members<'_>,
    parent: &str,
    diagnostics: &mut Collected,
) -> Result<(), Diagnostics> {
    closed::<Entry>(fields, parent, diagnostics);
    if !fields.0.iter().any(|(name, _)| name == "name") {
        error(
            diagnostics,
            Reason::Shape,
            path(parent, "name"),
            "Missing bucket name; use \"name\":\"example-bucket\".",
        );
    }
    for (name, raw) in &fields.0 {
        let key = path(parent, name);
        match name.as_str() {
            "versioning" => {
                if let Some(nested) = members(raw) {
                    closed::<Versioning>(&nested, &key, diagnostics);
                }
            }
            "iamConfiguration" => {
                if let Some(nested) = members(raw) {
                    closed::<IamConfiguration>(&nested, &key, diagnostics);
                }
            }
            "cors" => {
                if let Some(rules) = array(raw) {
                    for (index, raw) in rules.iter().enumerate() {
                        if let Some(rule) = members(raw) {
                            closed::<Cors>(&rule, &format!("{key}[{index}]"), diagnostics);
                        }
                    }
                }
            }
            "softDeletePolicy" => {
                if let Some(nested) = members(raw) {
                    closed::<SoftDeletePolicy>(&nested, &key, diagnostics);
                }
            }
            "iamPolicy" => policy::check_shape(raw, &key, diagnostics),
            "project" => {
                project(raw, &key, diagnostics)?;
            }
            _ => {}
        }
    }
    Ok(())
}

/// Checks each setting value against native bucket semantics, reporting the narrowest key.
pub(super) fn check_values(
    fields: &Members<'_>,
    parent: &str,
    now: SystemTime,
    diagnostics: &mut Collected,
) -> Result<(), Diagnostics> {
    for (name, raw) in &fields.0 {
        let key = path(parent, name);
        let parsed = value(raw)?;
        match name.as_str() {
            "versioning" | "iamConfiguration" => {
                if let Some(nested) = members(raw) {
                    for (child, raw) in &nested.0 {
                        if (name == "versioning" && child == "enabled")
                            || (name == "iamConfiguration" && child == "publicAccessPrevention")
                        {
                            native(
                                name,
                                &json!({child: value(raw)?}),
                                &path(&key, child),
                                now,
                                diagnostics,
                            );
                        }
                    }
                } else {
                    native(name, &parsed, &key, now, diagnostics);
                }
            }
            "softDeletePolicy" => {
                if let Some(nested) = members(raw) {
                    for (child, raw) in &nested.0 {
                        if child == "retentionDurationSeconds" {
                            native(
                                name,
                                &json!({child: value(raw)?}),
                                &path(&key, child),
                                now,
                                diagnostics,
                            );
                        }
                    }
                } else {
                    native(name, &parsed, &key, now, diagnostics);
                }
            }
            "labels" => {
                if let Some(labels) = members(raw) {
                    if labels.0.len() > crate::bucket::MAX_LABELS {
                        error(
                            diagnostics,
                            Reason::Native,
                            &key,
                            "A bucket can have at most 64 labels; reduce the label map, for example \"labels\":{\"env\":\"dev\"}.",
                        );
                    }
                    for (label, raw) in labels.0 {
                        native(
                            name,
                            &json!({&label: value(raw)?}),
                            &path(&key, &label),
                            now,
                            diagnostics,
                        );
                    }
                } else {
                    native(name, &parsed, &key, now, diagnostics);
                }
            }
            "cors" => {
                let before = diagnostics.count();
                if let Some(rules) = array(raw) {
                    for (index, raw) in rules.iter().enumerate() {
                        check_cors_rule(raw, &format!("{key}[{index}]"), now, diagnostics)?;
                    }
                    if before == diagnostics.count() {
                        native(name, &parsed, &key, now, diagnostics);
                    }
                } else {
                    native(name, &parsed, &key, now, diagnostics);
                }
            }
            // The buckets file keeps an empty location as a request for the default one, which
            // the JSON API rejects; `records` drops it before the insert parser reads the entry.
            "location" if parsed == "" => {}
            "name" | "location" | "storageClass" | "defaultEventBasedHold" => {
                native(name, &parsed, &key, now, diagnostics)
            }
            "iamPolicy" => policy::check_values(raw, &key, diagnostics)?,
            // `project` and keys without a native value rule need no further check.
            _ => {}
        }
    }
    Ok(())
}

/// Checks one CORS rule field by field, and each array item separately.
pub(super) fn check_cors_rule(
    raw: &RawValue,
    key: &str,
    now: SystemTime,
    diagnostics: &mut Collected,
) -> Result<(), Diagnostics> {
    let name = "cors";
    let Some(rule) = members(raw) else {
        native(name, &json!([value(raw)?]), key, now, diagnostics);
        return Ok(());
    };
    for (child, raw) in rule.0 {
        if !schema_fields::<Cors>().contains(&child.as_str()) {
            continue;
        }
        let values = value(raw)?;
        if let Some(items) = values.as_array().filter(|_| child != "maxAgeSeconds") {
            for (index, item) in items.iter().enumerate() {
                native(
                    name,
                    &json!([{&child: [item]}]),
                    &format!("{}[{index}]", path(key, &child)),
                    now,
                    diagnostics,
                );
            }
            // Empty arrays and scalar-only fields still need type checks.
            if items.is_empty() {
                native(
                    name,
                    &json!([{&child: values}]),
                    &path(key, &child),
                    now,
                    diagnostics,
                );
            }
        } else {
            native(
                name,
                &json!([{&child: values}]),
                &path(key, &child),
                now,
                diagnostics,
            );
        }
    }
    Ok(())
}
