use super::{ApiError, BucketRequest, Fields, Schema, objects::base64, query};
use crate::auth::{
    Binding, Policy,
    policy_input::{self, PolicyInputError},
    testable::{UntestablePermission, testable_permission},
};
use crate::percent::{self, Decoding};
use crate::storage::failure::wording;
use hyper::{Method, StatusCode, Uri};
use serde_json::{Value, json};
use std::collections::BTreeMap;

pub(super) fn route_test_permissions(
    method: &Method,
    uri: &Uri,
    profile: crate::profile::CompatProfile,
) -> Option<Result<BucketRequest, ApiError>> {
    let segment = query::bucket_subresource(uri.path(), "/iam/testPermissions")?;
    Some(parse_test_permissions(method, segment, uri, profile))
}

/// The bucket's length, decoding and name are checked before the method, unlike most routes.
fn parse_test_permissions(
    method: &Method,
    segment: &str,
    uri: &Uri,
    profile: crate::profile::CompatProfile,
) -> Result<BucketRequest, ApiError> {
    let bucket = query::path_bucket(segment, profile, query::BucketCheck::ForProfile)?.into_inner();
    if *method != Method::GET {
        return Err(ApiError::method_not_allowed(
            "Use GET for bucket testIamPermissions",
            Some("GET"),
        ));
    }
    let parsed = test_permissions_query(uri.query())?;
    // Cloud Storage tested permissions with an undeclared `gcsmimicUnknown=1` (case
    // bkt-probe-undeclared-query-resources). fake-gcs-server has no IAM route, so its profile
    // keeps rejecting one.
    query::finish_for_profile(&parsed.undeclared, profile)?;
    Ok(BucketRequest::TestIam {
        bucket,
        permissions: parsed.permissions,
        fields: parsed.fields,
    })
}

/// A testIamPermissions query, whose `permissions` may repeat.
#[derive(Debug)]
pub(crate) struct TestPermissionsQuery {
    pub(crate) permissions: Vec<crate::auth::Permission>,
    pub(crate) fields: Fields,
    /// The parameters the method does not declare, which its route accepts or rejects for the
    /// profile.
    undeclared: BTreeMap<String, String>,
}

pub(crate) fn test_permissions_query(raw: Option<&str>) -> Result<TestPermissionsQuery, ApiError> {
    let raw = raw.unwrap_or_default();
    if raw.len() > 16 * 1024 {
        return Err(ApiError::invalid_parameter("Query exceeds 16 KiB"));
    }
    let mut permissions = Vec::new();
    let mut rest = Vec::new();
    for pair in raw.split('&').filter(|pair| !pair.is_empty()) {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        if percent::decode(key, Decoding::Form)? == "permissions" {
            let permission = percent::decode(value, Decoding::Form)?;
            let permission = testable_permission(&permission)?;
            if !permissions.contains(&permission) {
                permissions.push(permission);
            }
        } else {
            rest.push(pair);
        }
    }
    if permissions.is_empty() {
        return Err(
            ApiError::required("Required parameter: permissions").at_parameter("permissions")
        );
    }
    let mut undeclared = percent::parse_query(&rest.join("&"))?;
    let fields = Fields::take(&mut undeclared, Schema::TestIamPermissionsResponse)?;
    query::common(&mut undeclared)?;
    Ok(TestPermissionsQuery {
        permissions,
        fields,
        undeclared,
    })
}

fn invalid(message: impl Into<String>) -> ApiError {
    ApiError::new(StatusCode::BAD_REQUEST, "invalid", message)
}

/// A recognized permission no supported operation checks is an unsupported setting; any other
/// refusal is an invalid value.
impl From<UntestablePermission> for ApiError {
    fn from(error: UntestablePermission) -> Self {
        match error {
            UntestablePermission::Unsupported(_) => ApiError::unsupported(&error.to_string()),
            UntestablePermission::Unknown(_) | UntestablePermission::ProjectScoped => {
                invalid(error.to_string())
            }
        }
    }
}

impl From<PolicyInputError> for ApiError {
    fn from(error: PolicyInputError) -> Self {
        match error {
            PolicyInputError::InvalidInput(message) => invalid(message),
            PolicyInputError::UnsupportedInput(input) => {
                ApiError::unsupported_message(wording::unsupported_iam_policy(&input))
            }
        }
    }
}

pub(crate) fn parse_policy(bytes: &[u8]) -> Result<Policy, ApiError> {
    let value: Value =
        serde_json::from_slice(bytes).map_err(|error| crate::json::parse_error(bytes, &error))?;
    let body = value
        .as_object()
        .ok_or_else(|| invalid("Policy must be an object"))?;
    // The version is only checked: a stored policy keeps none.
    if body
        .get("version")
        .is_some_and(|value| !matches!(value.as_i64(), Some(0 | 1 | 3)))
    {
        return Err(invalid("Policy version must be 0, 1 or 3"));
    }
    if body.contains_key("auditConfigs") {
        return Err(ApiError::unsupported("auditConfigs"));
    }
    let etag = match body.get("etag") {
        None => None,
        Some(value) => parse_etag(
            value
                .as_str()
                .ok_or_else(|| invalid("etag must be a string"))?,
        )?,
    };
    let mut bindings = Vec::new();
    let mut principals = 0;
    {
        let values = body
            .get("bindings")
            .ok_or_else(|| invalid("bindings is required"))?;
        for value in values
            .as_array()
            .ok_or_else(|| invalid("bindings must be an array"))?
        {
            let binding = value
                .as_object()
                .ok_or_else(|| invalid("binding must be an object"))?;
            if binding.contains_key("condition") {
                return Err(ApiError::unsupported("binding condition"));
            }
            let role = binding
                .get("role")
                .and_then(Value::as_str)
                .ok_or_else(|| invalid("binding role must be a string"))?;
            let role = policy_input::parse_role(role)?;
            // A binding without members grants nothing, and Cloud Storage dropped it from the
            // stored policy without complaint (recorded 2026-10-31).
            let values = binding
                .get("members")
                .and_then(Value::as_array)
                .ok_or_else(|| invalid("binding members must be an array"))?;
            if values.is_empty() {
                continue;
            }
            principals += values.len();
            policy_input::validate_principal_count(principals)?;
            let members = values
                .iter()
                .map(|value| {
                    let member = value
                        .as_str()
                        .ok_or_else(|| invalid("member must be a string"))?;
                    Ok(policy_input::parse_member(member)?)
                })
                .collect::<Result<_, ApiError>>()?;
            bindings.push(Binding { role, members });
        }
    }
    // Roles and members are validated while the body is read, so mixed shape and semantic
    // errors keep their JSON precedence.
    Ok(Policy::normalized(bindings, etag))
}

fn parse_etag(raw: &str) -> Result<Option<String>, ApiError> {
    // Google.Apis replaces a fetched policy's body etag with the response's HTTP ETag, which
    // getIamPolicy sends quoted, and sends that value back; one pair of quotes names the same tag.
    let tag = raw
        .strip_prefix('"')
        .and_then(|tag| tag.strip_suffix('"'))
        .filter(|tag| !tag.is_empty())
        .unwrap_or(raw);
    if tag.is_empty() {
        return Ok(None);
    }
    // Cloud Storage decoded "CAF=", whose unused bits are not zero, and then refused the write
    // with 412 because the tag did not match (recorded 2026-11).
    let decoded = crate::base64::decode(
        tag,
        crate::base64::Alphabet::Either,
        crate::base64::Padding::OptionalUncheckedBits,
    )
    .ok_or_else(|| {
        invalid(format!("Invalid value for ByteString: {raw}"))
            .at(&crate::json::error::POLICY_ETAG_FIELD)
    })?;
    Ok(Some(base64(&decoded)))
}

pub(crate) fn policy_resource(policy: &Policy, bucket: &str) -> Value {
    json!({"kind": "storage#policy", "resourceId": format!("projects/_/buckets/{bucket}"),
        "version": 1, "etag": policy.etag, "bindings": policy.bindings_json()})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn policy_validation_preserves_json_error_precedence_and_opaque_etags() {
        for (body, status, message) in [
            (
                json!({"version":2,"auditConfigs":[]}),
                400,
                "Policy version must be 0, 1 or 3",
            ),
            (
                json!({"bindings":[{"role":"unknown","members":false}]}),
                400,
                "Role unknown is not supported for this resource.",
            ),
            (
                json!({"bindings":[{"role":"roles/storage.objectViewer","members":vec![Value::Null;1501]}]}),
                400,
                "Policy exceeds 1500 principal occurrences",
            ),
            (
                json!({"bindings":[{"role":"roles/storage.objectViewer","members":[false]},{"role":"unknown","members":[]}]}),
                400,
                "member must be a string",
            ),
        ] {
            let error = parse_policy(body.to_string().as_bytes()).unwrap_err();
            assert_eq!(error.status().as_u16(), status);
            assert_eq!(error.message(), message);
        }
        let policy = parse_policy(br#"{"version":3,"bindings":[],"etag":"AA=="}"#).unwrap();
        assert_eq!(policy.etag.as_deref(), Some("AA=="));
    }

    /// A policy the emulator recognizes but cannot apply is refused as an IAM policy input, in
    /// the words the gRPC API uses, not as a bucket setting.
    #[test]
    fn unsupported_policy_input_names_the_iam_policy() {
        for (binding, input) in [
            (
                json!({"role":"roles/owner","members":["user:a@example.invalid"]}),
                "basic or custom role",
            ),
            (
                json!({"role":"projects/p/roles/custom","members":["user:a@example.invalid"]}),
                "basic or custom role",
            ),
            (
                json!({"role":"roles/storage.objectViewer","members":["group:g@example.invalid"]}),
                "principal kind",
            ),
            (
                json!({"role":"roles/storage.objectViewer","members":["principal://iam.example.invalid/p"]}),
                "federated principal",
            ),
        ] {
            let body = json!({"bindings":[binding]}).to_string();
            let error = parse_policy(body.as_bytes()).unwrap_err();
            assert_eq!(error.status(), StatusCode::BAD_REQUEST, "{input}");
            assert_eq!(error.reason(), "badRequest", "{input}");
            assert_eq!(
                error.message(),
                format!(
                    "gcs-mimic does not support IAM policy {input}; omit it, for example use roles/storage.objectViewer with user: members"
                ),
            );
        }
    }

    #[test]
    fn etag_bytes_accept_protojson_encodings_and_normalize_for_comparison() {
        assert_eq!(parse_etag("").unwrap(), None);
        for raw in ["+/8=", "+/8", "-_8=", "-_8"] {
            assert_eq!(parse_etag(raw).unwrap().as_deref(), Some("+/8="));
        }
        for bytes in [vec![0], vec![0, 1], vec![0, 1, 2], vec![255; 16]] {
            let encoded = base64(&bytes);
            assert_eq!(parse_etag(&encoded).unwrap(), Some(encoded));
        }
        // Nonzero unused bits decode to the same bytes, which then simply fail to match.
        assert_eq!(parse_etag("CAF=").unwrap().as_deref(), Some("CAE="));
        assert_eq!(parse_etag("CAE").unwrap().as_deref(), Some("CAE="));
        let error = parse_etag("!!!").unwrap_err();
        assert_eq!(error.message(), "Invalid value for ByteString: !!!");
        assert_eq!(
            error.location(),
            Some(&crate::json::error::POLICY_ETAG_FIELD)
        );
    }

    #[test]
    fn etag_accepts_one_pair_of_http_quotes_as_the_same_tag() {
        assert_eq!(parse_etag("\"+/8=\"").unwrap().as_deref(), Some("+/8="));
        for raw in [
            "\"\"",
            "\"",
            "\"+/8=",
            "+/8=\"",
            "\"\"+/8=\"\"",
            "W/\"+/8=\"",
        ] {
            assert!(parse_etag(raw).is_err(), "{raw}");
        }
    }
}
