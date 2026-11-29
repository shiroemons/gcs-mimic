use super::{
    ApiError, ObjectRequest, Projection,
    integer::take_source_generation,
    objects::{ConditionKeys, take_conditions, take_predefined_acl},
    query::{
        BUCKET_PATH, MAX_BUCKET_SEGMENT_BYTES, MAX_OBJECT_SEGMENT_BYTES, projection,
        standard_parameters,
    },
};
use crate::{
    acl::PredefinedObjectAcl,
    bucket::name::BucketKey,
    object::{ObjectConditions, generation::Generation, precondition::PreconditionPolicy},
    percent::{Decoding, RequestUri, decode},
    profile::CompatProfile,
};
use hyper::Method;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ObjectCopyParams {
    pub(crate) source_bucket: BucketKey,
    pub(crate) source_name: String,
    pub(crate) bucket: BucketKey,
    pub(crate) name: String,
    pub(crate) source_generation: Option<Generation>,
    pub(crate) source_conditions: ObjectConditions,
    pub(crate) conditions: ObjectConditions,
    pub(crate) projection: Projection,
    /// Replaces the destination bucket's default object ACL on the copy.
    pub(crate) predefined_acl: Option<PredefinedObjectAcl>,
}

pub(super) fn route(
    method: &Method,
    uri: &RequestUri,
    profile: CompatProfile,
) -> Option<Result<ObjectRequest, ApiError>> {
    let path = uri.as_uri().path().strip_prefix(BUCKET_PATH)?;
    let (source, destination) = path.split_once("/copyTo/b/")?;
    Some(parse(method, source, destination, uri, profile))
}

/// `source` and `destination` are the raw `{bucket}/o/{name}` paths the route matched.
fn parse(
    method: &Method,
    source: &str,
    destination: &str,
    uri: &RequestUri,
    profile: CompatProfile,
) -> Result<ObjectRequest, ApiError> {
    if method != Method::POST {
        return Err(ApiError::method_not_allowed(
            "Object copy requires POST",
            Some("POST"),
        ));
    }
    let (source_bucket, source_name) = names(source, profile)?;
    let (bucket, name) = names(destination, profile)?;
    let mut query = uri.parameters()?.clone();
    super::Fields::take(&mut query, super::Schema::Object)?;
    let predefined_acl = take_predefined_acl(&mut query, "destinationPredefinedAcl")?;
    standard_parameters(
        &mut query,
        &["destinationKmsKeyName", "dropContextGroups"],
        ApiError::unsupported_object,
    )?;
    // The routing layer applies the value; prettyPrint=false selects compact bodies.
    super::query::boolean(&mut query, "prettyPrint")?;
    if let Some(alt) = query.remove("alt")
        && alt != "json"
    {
        return Err(ApiError::invalid_parameter("copy requires alt=json"));
    }
    let projection = projection(&mut query)?;
    let source_generation =
        take_source_generation(&mut query, "sourceGeneration must be positive")?;
    let source_conditions = take_conditions(
        &mut query,
        ConditionKeys::Source,
        PreconditionPolicy::NonNegative,
    )?;
    let conditions = take_conditions(
        &mut query,
        ConditionKeys::Plain,
        PreconditionPolicy::NonNegative,
    )?;
    // Cloud Storage copied an object whose request carried an undeclared `gcsmimicUnknown=1`
    // (case obj-undeclared-query-writes), and fake-gcs-server reads only the parameters it
    // knows, so what remains in `query` is ignored.
    Ok(ObjectRequest::Copy(ObjectCopyParams {
        source_bucket,
        source_name,
        bucket,
        name,
        source_generation,
        source_conditions,
        conditions,
        projection,
        predefined_acl,
    }))
}

fn names(path: &str, profile: CompatProfile) -> Result<(BucketKey, String), ApiError> {
    let (bucket, name) = path
        .split_once("/o/")
        .ok_or_else(|| ApiError::invalid_parameter("Invalid copy path"))?;
    if bucket.len() > MAX_BUCKET_SEGMENT_BYTES
        || name.len() > MAX_OBJECT_SEGMENT_BYTES
        || bucket.contains('/')
        || name.contains('/')
    {
        return Err(ApiError::invalid_parameter("Invalid copy path"));
    }
    let bucket = decode(bucket, Decoding::Path)?;
    let bucket = BucketKey::for_profile(bucket, profile)?;
    let name = decode(name, Decoding::Path)?;
    super::validate_object_name(&name)?;
    Ok((bucket, name))
}
