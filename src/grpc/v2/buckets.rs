use super::{Storage, access_status, pb, status::unsupported_for};
use super::{
    convert,
    mask::{AclDefault, BucketMask},
    names,
};
use crate::auth::Caller;
use crate::bucket::{BucketConditions, CatalogError, name::MAX_BUCKET_NAME_BYTES};
use serde_json::{Map, Value, json};
use tonic::{Request, Response, Status};

fn require_caller(caller: Option<Caller<'_>>) -> Result<(), Status> {
    if matches!(caller, Some(Caller::Anonymous)) {
        return Err(crate::grpc::authentication::auth_error(
            crate::auth::AuthFailure::LoginRequired.into(),
        ));
    }
    Ok(())
}

fn project_name(resource: &str) -> Result<&str, Status> {
    let project = names::project_id(resource)?;
    crate::auth::validate_project_id(project)?;
    // Project numbers are positive and a derived one is never zero, so `projects/0` names no
    // project (recorded 2026-11-17). Earlier releases rendered every project ID as `projects/0`;
    // taking that value back would silently address a different project called "0".
    if crate::project::ProjectNumber::literal(project) == Some(crate::project::ProjectNumber::ZERO)
    {
        return Err(super::status::invalid_field(
            "Project id: 0 is invalid or not found",
        ));
    }
    Ok(project)
}

/// A message field a client sent empty carries no setting.
fn is_set<T: Default + PartialEq>(field: Option<&T>) -> bool {
    field.is_some_and(|value| value != &T::default())
}

/// A requested retention policy, or `None` when it sets no period.
fn retention_body(policy: &pb::bucket::RetentionPolicy) -> Result<Option<Value>, Status> {
    if policy.effective_time.is_some() || policy.is_locked {
        return Err(super::status::unsupported(
            "create bucket policy output fields",
        ));
    }
    let Some(duration) = &policy.retention_duration else {
        return Ok(None);
    };
    let seconds = super::bucket_metadata::retention_seconds(duration);
    crate::bucket::RetentionPeriod::try_from(seconds)?;
    Ok(Some(json!({"retentionPeriod": seconds.to_string()})))
}

/// A requested soft-delete policy, or `None` when it sets no duration.
fn soft_delete_body(policy: &pb::bucket::SoftDeletePolicy) -> Result<Option<Value>, Status> {
    if policy.effective_time.is_some() {
        return Err(super::status::unsupported(
            "create bucket policy output fields",
        ));
    }
    let Some(duration) = &policy.retention_duration else {
        return Ok(None);
    };
    let seconds = super::bucket_metadata::soft_delete_seconds(duration)?;
    crate::bucket::SoftDeleteRetention::try_from(seconds)?;
    Ok(Some(
        json!({"retentionDurationSeconds": seconds.to_string()}),
    ))
}

/// The requested IAM configuration, or `None` when it sets nothing.
fn iam_body(iam: pb::bucket::IamConfig) -> Result<Option<Value>, Status> {
    let mut config = Map::new();
    if !iam.public_access_prevention.is_empty() {
        iam.public_access_prevention
            .parse::<crate::bucket::PublicAccessPrevention>()?;
        config.insert(
            "publicAccessPrevention".into(),
            Value::from(iam.public_access_prevention),
        );
    }
    if let Some(uniform) = &iam.uniform_bucket_level_access {
        if uniform.lock_time.is_some() {
            return Err(super::status::unsupported("create bucket IAM lock_time"));
        }
        config.insert(
            "uniformBucketLevelAccess".into(),
            json!({"enabled": uniform.enabled}),
        );
    }
    Ok((!config.is_empty()).then_some(Value::Object(config)))
}

fn autoclass_body(autoclass: pb::bucket::Autoclass) -> Result<Value, Status> {
    let pb::bucket::Autoclass {
        enabled,
        terminal_storage_class,
        // Output only, so ignored as input (see `create_body`).
        toggle_time: _,
        terminal_storage_class_update_time: _,
    } = autoclass;
    let mut config = Map::from_iter([("enabled".into(), Value::from(enabled))]);
    if let Some(class) = terminal_storage_class {
        class.parse::<crate::bucket::autoclass::TerminalStorageClass>()?;
        config.insert("terminalStorageClass".into(), Value::from(class));
    }
    Ok(Value::Object(config))
}

/// The CreateBucket settings as the JSON insert object every protocol's bucket creation
/// validates ([`crate::service::parse_bucket`]). Destructuring the whole message makes a new proto
/// field a compile error, so each field is read here, ignored because the proto marks it
/// output only, or required to be empty; a setting is never silently dropped. Only settings the
/// request carries are added, never update-mask reset defaults.
pub(super) fn create_body(bucket: pb::Bucket, name: &str) -> Result<Map<String, Value>, Status> {
    let pb::Bucket {
        // `create_bucket` compared `name` with the bucket ID and cleared it, read `project`,
        // and took `object_retention` before this call.
        name: _,
        project: _,
        object_retention: _,
        // OUTPUT_ONLY: "including the field in a request does nothing (the server *must* ignore
        // it and *must not* throw an error as a result of the field's presence)"
        // (field_behavior.proto). The server sets each of them on the new bucket.
        bucket_id: _,
        metageneration: _,
        location_type: _,
        create_time: _,
        update_time: _,
        owner: _,
        location,
        storage_class,
        labels,
        cors,
        versioning,
        default_event_based_hold,
        retention_policy,
        soft_delete_policy,
        iam_config,
        autoclass,
        // Accepted only when empty.
        etag,
        rpo,
        acl,
        default_object_acl,
        lifecycle,
        website,
        logging,
        encryption,
        billing,
        satisfies_pzs,
        custom_placement_config,
        hierarchical_namespace,
        ip_filter,
    } = bucket;
    let mut body = Map::from_iter([
        ("name".into(), Value::from(name)),
        (
            "defaultEventBasedHold".into(),
            Value::from(default_event_based_hold),
        ),
    ]);
    for (field, value) in [("location", location), ("storageClass", storage_class)] {
        if !value.is_empty() {
            body.insert(field.into(), Value::from(value));
        }
    }
    body.insert(
        "labels".into(),
        Value::Object(
            labels
                .into_iter()
                .map(|(key, value)| (key, Value::from(value)))
                .collect(),
        ),
    );
    body.insert(
        "cors".into(),
        crate::bucket::cors_value(&super::bucket_metadata::cors_rules(&cors)?),
    );
    if let Some(versioning) = versioning {
        body.insert("versioning".into(), json!({"enabled": versioning.enabled}));
    }
    if let Some(policy) = retention_policy
        && let Some(value) = retention_body(&policy)?
    {
        body.insert("retentionPolicy".into(), value);
    }
    if let Some(policy) = soft_delete_policy
        && let Some(value) = soft_delete_body(&policy)?
    {
        body.insert("softDeletePolicy".into(), value);
    }
    if let Some(iam) = iam_config
        && let Some(value) = iam_body(iam)?
    {
        body.insert("iamConfiguration".into(), value);
    }
    if let Some(autoclass) = autoclass {
        body.insert("autoclass".into(), autoclass_body(autoclass)?);
    }
    if !etag.is_empty()
        || !(rpo.is_empty() || rpo == "DEFAULT")
        || !acl.is_empty()
        || !default_object_acl.is_empty()
        || website.is_some()
        || satisfies_pzs
        || is_set(lifecycle.as_ref())
        || is_set(logging.as_ref())
        || is_set(encryption.as_ref())
        || is_set(billing.as_ref())
        || is_set(custom_placement_config.as_ref())
        || is_set(hierarchical_namespace.as_ref())
        || is_set(ip_filter.as_ref())
    {
        return Err(super::status::unsupported(
            "CreateBucket fields outside the supported metadata subset",
        ));
    }
    Ok(body)
}

impl Storage {
    /// The ID of the project a `projects/{project}` resource names by ID or by number.
    async fn project_id(
        &self,
        resource: &str,
        caller: Option<Caller<'_>>,
    ) -> Result<String, Status> {
        self.state
            .project_id(project_name(resource)?)
            .await
            .map_err(|error| access_status(error, caller))
    }

    /// Adds `owner`, `acl` and `default_object_acl` as JSON `projection=full` does. All three
    /// are omitted under uniform bucket-level access and for callers that may not read the ACL;
    /// the read itself still succeeds.
    pub(super) async fn add_bucket_acl(
        &self,
        caller: Option<Caller<'_>>,
        bucket: &mut pb::Bucket,
    ) -> Result<(), Status> {
        use crate::acl::AclKind;
        let name = bucket.bucket_id.as_str();
        let readable =
            crate::service::access::acl::may_read(&self.state, caller, AclKind::Bucket, name)
                .await?;
        if !readable {
            return Ok(());
        }
        let Some(acl) = self.state.catalog.acl_projection(name, Vec::new()).await? else {
            return Ok(());
        };
        Self::apply_bucket_acl(bucket, &acl);
        Ok(())
    }

    fn apply_bucket_acl(bucket: &mut pb::Bucket, acl: &crate::storage::AclProjection) {
        use crate::acl::AclOwner;
        // Cloud Storage answers a uniform-access bucket without its owner as well as its ACLs
        // (recorded 2026-11-13), as JSON does.
        if acl.uniform_access {
            return;
        }
        let name = &bucket.bucket_id;
        bucket.owner = Some(pb::Owner {
            entity: crate::acl::Entity::project_team(crate::acl::ProjectTeam::Owners, &acl.project)
                .into_string(),
            entity_id: String::new(),
        });
        let bucket_owner = AclOwner::Bucket {
            bucket: name,
            metageneration: bucket.metageneration,
        };
        let default_owner = AclOwner::DefaultObject {
            metageneration: bucket.metageneration,
        };
        bucket.acl = acl
            .bucket
            .iter()
            .map(|entry| convert::bucket_access_control(bucket_owner, &acl.project, entry))
            .collect();
        bucket.default_object_acl = acl
            .default_object
            .iter()
            .map(|entry| convert::object_access_control(default_owner, &acl.project, entry))
            .collect();
    }

    pub(super) async fn delete_bucket(
        &self,
        request: Request<pb::DeleteBucketRequest>,
        caller: Option<Caller<'_>>,
    ) -> Result<Response<()>, Status> {
        let request = request.into_inner();
        let name = self.bucket_id(&request.name)?;
        let access = self
            .access(caller, name, crate::auth::BUCKETS_DELETE)
            .await?;
        let conditions = BucketConditions::from(&request);
        self.state
            .catalog
            .delete_bucket(name, conditions, &access)
            .await
            .map_err(|error| access_status(error, caller))?;
        Ok(Response::new(()))
    }
    pub(super) async fn get_bucket(
        &self,
        request: Request<pb::GetBucketRequest>,
        caller: Option<Caller<'_>>,
    ) -> Result<Response<pb::Bucket>, Status> {
        let request = request.into_inner();
        let name = self.bucket_id(&request.name)?;
        let mask = BucketMask::parse(request.read_mask.as_ref())?;
        let access = self.access(caller, name, crate::auth::BUCKETS_GET).await?;
        let record = self
            .state
            .catalog
            .get_bucket(name, &access)
            .await
            .map_err(|error| access_status(error, caller))?
            .ok_or_else(|| access_status(CatalogError::NotFound, caller))?;
        BucketConditions::from(&request)
            .check(record.metageneration)
            .map_err(|error| access_status(error, caller))?;
        let mut bucket = convert::bucket(&record, mask.lifecycle())?;
        if mask.includes_acl(AclDefault::Include) {
            self.add_bucket_acl(caller, &mut bucket).await?;
        }
        Ok(Response::new(mask.apply(bucket)))
    }
    pub(super) async fn create_bucket(
        &self,
        request: Request<pb::CreateBucketRequest>,
        caller: Option<Caller<'_>>,
    ) -> Result<Response<pb::Bucket>, Status> {
        require_caller(caller)?;
        let request = request.into_inner();
        if !request.parent.is_empty() && request.parent != "projects/_" {
            return Err(Status::invalid_argument(
                "CreateBucket.parent must be empty or projects/_; put projects/local-project in bucket.project",
            ));
        }
        if !request.predefined_acl.is_empty() || !request.predefined_default_object_acl.is_empty() {
            return Err(unsupported_for("CreateBucket predefined ACLs", caller));
        }
        let mut bucket = request.bucket.unwrap_or_default();
        // The Java SDK repeats the new resource name here, and Cloud Storage accepts it. A
        // different name would leave two candidates for the bucket's name, so it is rejected.
        if !bucket.name.is_empty() {
            if names::bucket_name(&bucket.name).ok() != Some(request.bucket_id.as_str()) {
                return Err(Status::invalid_argument(
                    "CreateBucket.bucket.name must be empty or equal projects/_/buckets/<bucket_id>; use bucket_id=example-bucket",
                ));
            }
            bucket.name.clear();
        }
        let project = self
            .project_id(&std::mem::take(&mut bucket.project), caller)
            .await?;
        let project = project.as_str();
        if let Some(caller) = caller {
            caller.authorize(crate::auth::BUCKETS_CREATE, Some(project))?;
            if request.enable_object_retention {
                caller.authorize(crate::auth::BUCKETS_ENABLE_OBJECT_RETENTION, Some(project))?;
            }
        }
        // As in JSON, only the request flag enables object retention; the bucket field is
        // output-only and may only repeat the flag.
        if bucket
            .object_retention
            .take()
            .is_some_and(|retention| retention.enabled)
            && !request.enable_object_retention
        {
            return Err(Status::invalid_argument(
                "bucket.object_retention is output-only; set enable_object_retention=true to enable object retention",
            ));
        }
        let body = create_body(bucket, &request.bucket_id)?;
        let mut record = crate::service::parse_bucket(
            &body,
            project,
            self.state.clock.now(),
            self.compat_profile,
            &self.state.default_location,
        )?;
        record.object_retention_enabled = request.enable_object_retention;
        let record = self
            .state
            .catalog
            .insert_bucket(record)
            .await
            .map_err(|error| access_status(error, caller))?;
        let mut bucket = convert::bucket(&record, convert::Lifecycle::Include)?;
        self.add_bucket_acl(caller, &mut bucket).await?;
        Ok(Response::new(bucket))
    }
    pub(super) async fn list_buckets(
        &self,
        request: Request<pb::ListBucketsRequest>,
        caller: Option<Caller<'_>>,
    ) -> Result<Response<pb::ListBucketsResponse>, Status> {
        require_caller(caller)?;
        let request = request.into_inner();
        let project = self.project_id(&request.parent, caller).await?;
        let project = project.as_str();
        if let Some(caller) = caller {
            caller.authorize(crate::auth::BUCKETS_LIST, Some(project))?;
        }
        // `return_partial_success` only changes how unreachable locations are reported. Every
        // local bucket is reachable, so the listing is complete with or without it, as Cloud
        // Storage's was (case grpc-unsupported-options).
        let invalid_list = || {
            Status::invalid_argument(
                "Use a nonnegative page_size and a prefix of at most 222 bytes, for example page_size=100",
            )
        };
        // Cloud Storage's answer to a negative page size (recorded 2026-11-18).
        let limit = crate::grpc::validate::page_size(request.page_size).ok_or_else(|| {
            super::status::invalid_with_reason(
                "The requested page_size must be positive.",
                "GRPC_PAGE_SIZE_MUST_BE_POSITIVE",
            )
        })?;
        if request.prefix.len() > MAX_BUCKET_NAME_BYTES {
            return Err(invalid_list());
        }
        let mask = BucketMask::parse(request.read_mask.as_ref())?;
        let start = if request.page_token.is_empty() {
            None
        } else {
            Some(crate::page_token::decode_page_token(
                &request.page_token,
                project,
                &request.prefix,
            )?)
        };
        let page = self
            .state
            .catalog
            .list_buckets_page(project, Some(&request.prefix), start.as_deref(), limit)
            .await
            .map_err(|error| access_status(error, caller))?;
        // A continuation page is never empty, so its last bucket always names the next start.
        let next_page_token = match page.items.last() {
            Some(last) if page.has_more => {
                crate::page_token::encode_page_token(project, &request.prefix, &last.name)?
            }
            _ => String::new(),
        };
        let acl = mask.includes_acl(AclDefault::Exclude);
        let mut projections = if acl {
            let access = crate::bucket::BucketAccess::for_caller(
                caller,
                crate::auth::Permission::BucketsGetIam,
                Some(project),
            );
            self.state
                .catalog
                .bucket_acl_projections(
                    page.items
                        .iter()
                        .map(|record| record.name.clone())
                        .collect(),
                    &access,
                    crate::storage::MissingBucket::Omit,
                )
                .await?
        } else {
            Vec::new()
        }
        .into_iter();
        let mut buckets = Vec::with_capacity(page.items.len());
        for record in &page.items {
            let mut bucket = convert::bucket(record, mask.lifecycle())?;
            if let Some(Some(projection)) = projections.next() {
                Self::apply_bucket_acl(&mut bucket, &projection);
            }
            buckets.push(mask.apply(bucket));
        }
        Ok(Response::new(pb::ListBucketsResponse {
            buckets,
            next_page_token,
            ..Default::default()
        }))
    }
}

#[cfg(test)]
mod tests;
