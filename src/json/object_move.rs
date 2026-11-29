use super::{
    ApiError, ObjectRequest, Projection,
    objects::{ConditionKeys, match_and_not_match, take_conditions},
    query::{
        BUCKET_PATH, MAX_BUCKET_SEGMENT_BYTES, MAX_OBJECT_SEGMENT_BYTES, finish_for_profile,
        projection, standard_parameters,
    },
};
use crate::percent::{Decoding, RequestUri, decode};
use crate::{
    bucket::name::BucketKey,
    object::{ObjectConditions, precondition::PreconditionPolicy},
    profile::CompatProfile,
    storage::{MoveConditions, MoveNames},
};
use hyper::Method;
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ObjectMoveParams {
    pub(crate) names: MoveNames,
    pub(crate) conditions: MoveConditions,
    pub(crate) projection: Projection,
}

pub(super) fn route(
    method: &Method,
    uri: &RequestUri,
    profile: CompatProfile,
) -> Option<Result<ObjectRequest, ApiError>> {
    let path = uri.as_uri().path().strip_prefix(BUCKET_PATH)?;
    let (source, destination) = path.split_once("/moveTo/o/")?;
    Some(parse(method, source, destination, uri, profile))
}

/// `source` is the raw `{bucket}/o/{name}` the route matched, which this checks for a move
/// path's shape, and `destination` the raw destination name.
fn parse(
    method: &Method,
    source: &str,
    destination: &str,
    uri: &RequestUri,
    profile: CompatProfile,
) -> Result<ObjectRequest, ApiError> {
    if method != Method::POST {
        return Err(ApiError::method_not_allowed(
            "Object move requires POST",
            Some("POST"),
        ));
    }
    let (bucket, source) = source
        .split_once("/o/")
        .ok_or_else(|| ApiError::invalid_parameter("Invalid move path"))?;
    if bucket.len() > MAX_BUCKET_SEGMENT_BYTES
        || bucket.contains('/')
        || source.contains('/')
        || destination.contains('/')
        || source.len() > MAX_OBJECT_SEGMENT_BYTES
        || destination.len() > MAX_OBJECT_SEGMENT_BYTES
    {
        return Err(ApiError::invalid_parameter("Invalid move path"));
    }
    let bucket = decode(bucket, Decoding::Path)?;
    let bucket = BucketKey::for_profile(bucket, profile)?;
    let source = decode(source, Decoding::Path)?;
    let destination = decode(destination, Decoding::Path)?;
    super::validate_object_name(&source)?;
    super::validate_object_name(&destination)?;
    if source == destination {
        return Err(ApiError::invalid(
            "Source and destination object names must be different.",
        ));
    }
    let mut query = uri.parameters()?.clone();
    super::Fields::take(&mut query, super::Schema::Object)?;
    // Cloud Storage moved an object with projection=full (recorded 2026-11-13, case
    // obj-unsupported-derived); the response adds the ACL the destination keeps.
    let projection = projection(&mut query)?;
    standard_parameters(&mut query, &[], ApiError::unsupported_object)?;
    // The routing layer applies the value; prettyPrint=false selects compact bodies.
    super::query::boolean(&mut query, "prettyPrint")?;
    if query.remove("alt").is_some_and(|alt| alt != "json") {
        return Err(ApiError::invalid_parameter("move requires alt=json"));
    }
    let source_conditions = exclusive_conditions(&mut query, ConditionKeys::Source)?;
    let destination_conditions = exclusive_conditions(&mut query, ConditionKeys::Plain)?;
    // Cloud Storage moved an object whose request carried an undeclared `gcsmimicUnknown=1`
    // (case obj-probe-undeclared-query-move-restore). fake-gcs-server has no move route, so its
    // profile keeps rejecting one.
    finish_for_profile(&query, profile)?;
    Ok(ObjectRequest::Move(ObjectMoveParams {
        names: MoveNames {
            bucket,
            source,
            destination,
        },
        conditions: MoveConditions {
            source: source_conditions,
            destination: destination_conditions,
        },
        projection,
    }))
}

/// One side's preconditions. `storage.proto` makes each Match and NotMatch pair of
/// MoveObjectRequest mutually exclusive, and Cloud Storage refuses such a pair as a conflict.
fn exclusive_conditions(
    query: &mut BTreeMap<String, String>,
    keys: ConditionKeys,
) -> Result<ObjectConditions, ApiError> {
    let conditions = take_conditions(query, keys, PreconditionPolicy::NonNegative)?;
    if match_and_not_match(&conditions) {
        return Err(ApiError::conflicting_preconditions());
    }
    Ok(conditions)
}

#[cfg(test)]
mod tests {
    use super::*;
    use hyper::StatusCode;

    #[test]
    fn move_route_decodes_names_once_and_keeps_conditions_separate() {
        let uri = "/storage/v1/b/bucket/o/source%2F%252F/moveTo/o/target%2F%252F?ifSourceGenerationMatch=7&ifGenerationMatch=0&ifSourceMetagenerationNotMatch=3&ifMetagenerationMatch=4&prettyPrint=false&alt=json".parse().unwrap();
        let ObjectRequest::Move(params) = route(&Method::POST, &uri, CompatProfile::Native)
            .unwrap()
            .unwrap()
        else {
            panic!("expected move route")
        };
        assert_eq!(params.names.bucket.as_str(), "bucket");
        assert_eq!(params.names.source, "source/%2F");
        assert_eq!(params.names.destination, "target/%2F");
        assert_eq!(params.conditions.source.if_generation_match, Some(7));
        assert_eq!(params.conditions.destination.if_generation_match, Some(0));
        assert_eq!(
            params.conditions.source.if_metageneration_not_match,
            Some(3)
        );
        assert_eq!(
            params.conditions.destination.if_metageneration_match,
            Some(4)
        );
        let error = route(&Method::GET, &uri, CompatProfile::Native)
            .unwrap()
            .unwrap_err();
        assert_eq!(error.status(), StatusCode::METHOD_NOT_ALLOWED);
        assert_eq!(error.allow(), Some("POST"));
    }

    /// Each value is checked as it is read, so a negative value in a conflicting pair is refused
    /// before the pair is, on either side; a pair of admitted values is still a conflict.
    #[test]
    fn a_negative_precondition_is_refused_before_a_conflicting_pair() {
        let refusal = |query: &str| {
            let uri = format!("/storage/v1/b/bucket/o/source/moveTo/o/target?{query}");
            let error = route(&Method::POST, &uri.parse().unwrap(), CompatProfile::Native)
                .unwrap()
                .unwrap_err();
            (error.status(), error.reason(), error.message().to_owned())
        };
        for (query, key) in [
            (
                "ifGenerationMatch=-1&ifGenerationNotMatch=5",
                "ifGenerationMatch",
            ),
            (
                "ifSourceGenerationMatch=1&ifSourceGenerationNotMatch=-1",
                "ifSourceGenerationNotMatch",
            ),
        ] {
            assert_eq!(
                refusal(query),
                (
                    StatusCode::BAD_REQUEST,
                    "invalidParameter",
                    format!("Invalid {key}")
                ),
                "{query}"
            );
        }
        assert_eq!(
            refusal("ifGenerationMatch=0&ifGenerationNotMatch=5"),
            (
                StatusCode::CONFLICT,
                "conflict",
                ApiError::conflicting_preconditions().message().to_owned()
            )
        );
    }
}
