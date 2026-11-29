use super::{iam, pb};
use crate::{
    acl::{AclEntry, AclOwner, Entity},
    auth,
    bucket::{
        BucketRecord, CatalogError, CorsRule,
        autoclass::AutoclassState,
        lifecycle::{
            BucketLifecycle, LifecycleAction, LifecycleDate, LifecycleRule, LifecycleRules,
        },
    },
    csek::StoredHashes,
    object::{
        CustomTime, Generation, ObjectError, ObjectRecord, retention::RetentionMode,
        unix_nanos::UnixNanos,
    },
    project::ProjectNumber,
    storage::Finality,
};
use prost_types::{Duration, Timestamp};
use serde_json::{Map, Value, json};

/// A requested CORS rule. proto3 cannot omit `max_age_seconds`, so 0 is stored as a set value,
/// unlike JSON, where the field may be absent.
impl TryFrom<&pb::bucket::Cors> for CorsRule {
    type Error = crate::bucket::InvalidMetadata;

    fn try_from(rule: &pb::bucket::Cors) -> Result<Self, Self::Error> {
        Self::new(
            rule.origin.clone(),
            rule.method.clone(),
            rule.response_header.clone(),
            Some(rule.max_age_seconds),
        )
    }
}

/// A stored CORS rule; one without `maxAgeSeconds` reports proto3's 0.
impl From<&CorsRule> for pb::bucket::Cors {
    fn from(rule: &CorsRule) -> Self {
        Self {
            origin: rule.origin().to_vec(),
            method: rule.method().to_vec(),
            response_header: rule.response_header().to_vec(),
            max_age_seconds: rule.max_age_seconds().unwrap_or_default(),
        }
    }
}

/// WriteObject carries the same fields as a BidiWriteObject message, so both share one receive
/// path.
pub(super) fn bidi_write_request(request: pb::WriteObjectRequest) -> pb::BidiWriteObjectRequest {
    use pb::{bidi_write_object_request as bidi, write_object_request as write};
    pb::BidiWriteObjectRequest {
        write_offset: request.write_offset,
        object_checksums: request.object_checksums,
        finish_write: request.finish_write,
        common_object_request_params: request.common_object_request_params,
        first_message: request.first_message.map(|first| match first {
            write::FirstMessage::UploadId(id) => bidi::FirstMessage::UploadId(id),
            write::FirstMessage::WriteObjectSpec(spec) => bidi::FirstMessage::WriteObjectSpec(spec),
        }),
        data: request
            .data
            .map(|write::Data::ChecksummedData(data)| bidi::Data::ChecksummedData(data)),
        ..Default::default()
    }
}

/// The WriteObject status that a BidiWriteObject status reports, from the shared receive path.
pub(super) fn write_status(
    status: pb::bidi_write_object_response::WriteStatus,
) -> pb::write_object_response::WriteStatus {
    use pb::{bidi_write_object_response as bidi, write_object_response as write};
    match status {
        bidi::WriteStatus::PersistedSize(size) => write::WriteStatus::PersistedSize(size),
        bidi::WriteStatus::Resource(resource) => write::WriteStatus::Resource(resource),
    }
}

/// A retention time as a protobuf timestamp, straight from its seconds and nanoseconds so no
/// platform clock resolution is involved.
fn unix_nanos_timestamp(time: UnixNanos) -> Timestamp {
    Timestamp {
        seconds: time.secs(),
        nanos: i32::try_from(time.subsec_nanos()).unwrap_or_default(),
    }
}

/// A bucket's rules as Storage v2 reports them; stored rules the contract refuses are corrupt.
pub(super) fn lifecycle(
    lifecycle: &BucketLifecycle,
) -> Result<Option<pb::bucket::Lifecycle>, tonic::Status> {
    let rules = lifecycle.rules()?;
    if rules.is_empty() {
        return Ok(None);
    }
    Ok(Some(pb::bucket::Lifecycle {
        rule: rules
            .into_iter()
            .map(proto_rule)
            .collect::<Result<_, _>>()?,
    }))
}

/// Requested rules, validated by the JSON contract so both APIs report the same errors.
pub(super) fn lifecycle_rules(
    value: Option<&pb::bucket::Lifecycle>,
) -> Result<LifecycleRules, tonic::Status> {
    let rules = value
        .into_iter()
        .flat_map(|value| &value.rule)
        .map(lifecycle_rule)
        .collect();
    LifecycleRules::from_json(&Value::Object(Map::from_iter([(
        "rule".into(),
        Value::Array(rules),
    )])))
    .map_err(super::bucket_metadata::input_error)
}

/// The JSON spelling of a proto date, which the lifecycle contract then validates like any
/// JSON date.
fn date_text(date: &crate::grpc::generated::google::r#type::Date) -> String {
    format!("{:04}-{:02}-{:02}", date.year, date.month, date.day)
}

fn proto_date(date: LifecycleDate) -> crate::grpc::generated::google::r#type::Date {
    crate::grpc::generated::google::r#type::Date {
        year: date.year(),
        month: date.month(),
        day: date.day(),
    }
}

fn lifecycle_rule(value: &pb::bucket::lifecycle::Rule) -> Value {
    let action = value.action.as_ref().map(|action| {
        json!({
            "type": action.r#type,
            "storageClass": (!action.storage_class.is_empty()).then_some(&action.storage_class),
        })
    });
    let condition = value.condition.as_ref().map(|condition| {
        json!({
            "age": condition.age_days,
            "createdBefore": condition.created_before.as_ref().map(date_text),
            "customTimeBefore": condition.custom_time_before.as_ref().map(date_text),
            "daysSinceCustomTime": condition.days_since_custom_time,
            "daysSinceNoncurrentTime": condition.days_since_noncurrent_time,
            "isLive": condition.is_live,
            "matchesPrefix": condition.matches_prefix,
            "matchesStorageClass": condition.matches_storage_class,
            "matchesSuffix": condition.matches_suffix,
            "noncurrentTimeBefore": condition.noncurrent_time_before.as_ref().map(date_text),
            "numNewerVersions": condition.num_newer_versions,
        })
    });
    json!({"action":action, "condition":condition})
}

/// A typed rule as Storage v2 reports it. A function rather than `TryFrom`: rustc's dead-code
/// analysis treats an impl for a generated type that only the impl builds as unused, and with
/// it the date accessors it calls.
fn proto_rule(value: &LifecycleRule) -> Result<pb::bucket::lifecycle::Rule, ObjectError> {
    let condition = &value.condition;
    if condition.size_above_bytes.is_some() || condition.size_below_bytes.is_some() {
        return Err(ObjectError::UnsupportedMetadata(
            "lifecycle sizeAboveBytes/sizeBelowBytes cannot be represented by Storage v2; use the JSON API".into(),
        ));
    }
    let (kind, storage_class) = match value.action {
        LifecycleAction::Delete => ("Delete", ""),
        LifecycleAction::SetStorageClass(class) => ("SetStorageClass", class.as_str()),
        LifecycleAction::AbortIncompleteMultipartUpload => ("AbortIncompleteMultipartUpload", ""),
    };
    Ok(pb::bucket::lifecycle::Rule {
        action: Some(pb::bucket::lifecycle::rule::Action {
            r#type: kind.into(),
            storage_class: storage_class.into(),
        }),
        condition: Some(pb::bucket::lifecycle::rule::Condition {
            age_days: condition.age.map(i32::from),
            created_before: condition.created_before.map(proto_date),
            custom_time_before: condition.custom_time_before.map(proto_date),
            days_since_custom_time: condition.days_since_custom_time.map(i32::from),
            days_since_noncurrent_time: condition.days_since_noncurrent_time.map(i32::from),
            is_live: condition.is_live,
            matches_prefix: condition.matches_prefix.clone(),
            matches_storage_class: condition
                .matches_storage_class
                .iter()
                .map(|class| class.as_str().into())
                .collect(),
            matches_suffix: condition.matches_suffix.clone(),
            noncurrent_time_before: condition.noncurrent_time_before.map(proto_date),
            num_newer_versions: condition.num_newer_versions.map(i32::from),
        }),
    })
}

/// A team of `project`, the bucket's project, spelled with the project ID instead of its number,
/// as Cloud Storage repeats it (object ACLs recorded 2026-11-01, bucket and default object ACLs
/// 2026-11-17). Which ID another project's number stands for is not known here, so a team of any
/// other project has no alternative spelling.
fn entity_alt(entity: &Entity, project: &str) -> String {
    entity
        .team()
        .filter(|&(_, named)| ProjectNumber::of(named) == ProjectNumber::of(project))
        .map_or_default(|(team, _)| format!("project-{}-{project}", team.as_str()))
}

macro_rules! access_control {
    ($name:ident, $type:path) => {
        /// Takes every field from the helpers the JSON renderer uses, so both transports derive
        /// the same ids, etags and entity fields. `project` owns the bucket the entry belongs to.
        pub(crate) fn $name(owner: AclOwner<'_>, project: &str, entry: &AclEntry) -> $type {
            let entity = &entry.entity;
            $type {
                role: entry.role.as_str().into(),
                id: owner.entry_id(entity).unwrap_or_default(),
                entity: entity.as_str().into(),
                entity_alt: entity_alt(entity, project),
                entity_id: entity.entity_id().unwrap_or_default().into(),
                etag: owner.etag(),
                email: entity.email().unwrap_or_default().into(),
                domain: entity.domain().unwrap_or_default().into(),
                project_team: entity.team().map(|(team, project)| pb::ProjectTeam {
                    project_number: project.into(),
                    team: team.as_str().into(),
                }),
            }
        }
    };
}

access_control!(bucket_access_control, pb::BucketAccessControl);
access_control!(object_access_control, pb::ObjectAccessControl);

/// Whether a bucket resource carries its lifecycle rules. A read whose mask leaves them out
/// must not fail on rules Storage v2 cannot represent (size conditions).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Lifecycle {
    Include,
    Omit,
}

pub(crate) fn bucket(
    record: &BucketRecord,
    lifecycle: Lifecycle,
) -> Result<pb::Bucket, tonic::Status> {
    let retention_policy = record
        .retention_policy
        .as_ref()
        .map(|policy| {
            Ok::<_, CatalogError>(pb::bucket::RetentionPolicy {
                effective_time: Some(millis(policy.effective_time)),
                is_locked: policy.is_locked,
                retention_duration: Some(Duration {
                    seconds: crate::grpc::convert::signed(
                        policy.retention_period,
                        "retention_period",
                    )
                    .map_err(crate::storage::failure::unavailable)?,
                    nanos: 0,
                }),
            })
        })
        .transpose()?;
    let soft_delete_policy = record
        .soft_delete_policy
        .as_ref()
        .map(|policy| {
            Ok::<_, CatalogError>(pb::bucket::SoftDeletePolicy {
                effective_time: policy.is_enabled().then(|| millis(policy.effective_time)),
                retention_duration: Some(Duration {
                    seconds: crate::grpc::convert::signed(
                        policy.retention_duration_seconds,
                        "retention_duration_seconds",
                    )
                    .map_err(crate::storage::failure::unavailable)?,
                    nanos: 0,
                }),
            })
        })
        .transpose()?;
    Ok(pb::Bucket {
        name: format!("projects/_/buckets/{}", record.name),
        bucket_id: record.name.clone(),
        etag: crate::etag::bucket_etag(record),
        lifecycle: match lifecycle {
            Lifecycle::Include => self::lifecycle(&record.lifecycle)?,
            Lifecycle::Omit => None,
        },
        // Cloud Storage returns the project number here, and the Java SDK parses it as a number.
        // It matches JSON `projectNumber`, and `projects::resolve` takes it back as input.
        project: format!("projects/{}", ProjectNumber::of(&record.project)),
        metageneration: record.metageneration,
        location: record.location.as_str().into(),
        location_type: record.location.kind().as_str().into(),
        storage_class: record.storage_class.as_str().into(),
        autoclass: record.autoclass.as_ref().map(|config| {
            let (terminal_storage_class, terminal_storage_class_update_time) = match config.state {
                AutoclassState::Enabled {
                    terminal_storage_class,
                    terminal_storage_class_update_time,
                } => (
                    Some(terminal_storage_class.as_str().into()),
                    Some(millis(terminal_storage_class_update_time)),
                ),
                AutoclassState::Disabled => (None, None),
            };
            pb::bucket::Autoclass {
                enabled: config.is_enabled(),
                toggle_time: Some(millis(config.toggle_time)),
                terminal_storage_class,
                terminal_storage_class_update_time,
            }
        }),
        labels: record.labels.clone(),
        // Cloud Storage keeps bucket times to the millisecond (create_time and update_time
        // recorded 2026-11-17), the precision JSON renders, so every bucket time is floored alike.
        create_time: Some(millis(record.time_created)),
        update_time: Some(millis(record.updated)),
        default_event_based_hold: record.default_event_based_hold,
        // Cloud Storage omits the message for a bucket whose versioning is currently off, as JSON does.
        versioning: record
            .versioning
            .is_enabled()
            .then_some(pb::bucket::Versioning { enabled: true }),
        cors: record.cors.iter().map(pb::bucket::Cors::from).collect(),
        retention_policy,
        soft_delete_policy,
        object_retention: record
            .object_retention_enabled
            .then_some(pb::bucket::ObjectRetention { enabled: true }),
        iam_config: Some(pb::bucket::IamConfig {
            public_access_prevention: record.public_access_prevention.as_str().into(),
            uniform_bucket_level_access: Some(pb::bucket::iam_config::UniformBucketLevelAccess {
                enabled: record.uniform_bucket_level_access_locked_time.is_some(),
                lock_time: record.uniform_bucket_level_access_locked_time.map(millis),
            }),
        }),
        ..Default::default()
    })
}

fn millis(time: std::time::SystemTime) -> Timestamp {
    unix_nanos_timestamp(UnixNanos::from(time).floor_to_millis())
}

const INVALID_CUSTOM_TIME: &str =
    "Stored customTime is invalid; repair the catalog or restore a valid backup";

#[derive(Debug, thiserror::Error)]
pub(crate) enum ObjectConversionError {
    #[error("{INVALID_CUSTOM_TIME}")]
    InvalidCustomTime(#[source] ObjectError),
    #[error(transparent)]
    Storage(ObjectError),
}

impl From<ObjectError> for ObjectConversionError {
    fn from(error: ObjectError) -> Self {
        Self::Storage(error)
    }
}

impl From<ObjectConversionError> for tonic::Status {
    fn from(error: ObjectConversionError) -> Self {
        match error {
            error @ ObjectConversionError::InvalidCustomTime(_) => {
                crate::grpc::status::with_source(Self::internal(INVALID_CUSTOM_TIME), error)
            }
            ObjectConversionError::Storage(error) => error.into(),
        }
    }
}

#[cfg(test)]
#[test]
fn conversion_errors_keep_the_custom_time_and_storage_causes() {
    use std::error::Error;
    let invalid = ObjectConversionError::InvalidCustomTime(ObjectError::ObjectNotFound);
    assert_eq!(invalid.to_string(), INVALID_CUSTOM_TIME);
    assert!(invalid.source().unwrap().is::<ObjectError>());
    crate::error::assert_distinct_causes(&invalid);
    let storage = ObjectConversionError::Storage(ObjectError::Unavailable(
        crate::cause::BackendCause::with_source(
            "cannot read object",
            crate::cause::BackendFailure::CatalogClosed,
        ),
    ));
    let ObjectConversionError::Storage(inner) = &storage else {
        unreachable!()
    };
    assert_eq!(storage.to_string(), inner.to_string());
    assert!(std::ptr::addr_eq(
        storage.source().unwrap(),
        inner.source().unwrap()
    ));
    crate::error::assert_distinct_causes(&storage);
}

impl From<ObjectConversionError> for ObjectError {
    fn from(error: ObjectConversionError) -> Self {
        match error {
            ObjectConversionError::InvalidCustomTime(error) => Self::Corrupt(
                crate::cause::BackendCause::with_source(INVALID_CUSTOM_TIME, error),
            ),
            ObjectConversionError::Storage(error) => error,
        }
    }
}

/// `hashes` says whether the caller may see the hashes of an encrypted object's bytes; an
/// unencrypted object always shows them.
pub(crate) fn object(
    record: &ObjectRecord,
    hashes: StoredHashes,
) -> Result<pb::Object, ObjectConversionError> {
    Ok(pb::Object {
        name: record.name.clone(),
        content_type: record.content_type.clone(),
        content_encoding: record.content_encoding.clone().unwrap_or_default(),
        content_disposition: record.content_disposition.clone().unwrap_or_default(),
        content_language: record.content_language.clone().unwrap_or_default(),
        cache_control: record.cache_control.clone().unwrap_or_default(),
        metadata: record.metadata.clone(),
        ..derived_fields(record, hashes)?
    })
}

/// [`object`] for a record the caller has no further use for, such as a listed one: its name,
/// content fields and custom metadata move into the resource instead of being copied.
pub(crate) fn into_object(
    record: ObjectRecord,
    hashes: StoredHashes,
) -> Result<pb::Object, ObjectConversionError> {
    let derived = derived_fields(&record, hashes)?;
    Ok(pb::Object {
        name: record.name,
        content_type: record.content_type,
        content_encoding: record.content_encoding.unwrap_or_default(),
        content_disposition: record.content_disposition.unwrap_or_default(),
        content_language: record.content_language.unwrap_or_default(),
        cache_control: record.cache_control.unwrap_or_default(),
        metadata: record.metadata,
        ..derived
    })
}

/// [`object`] for a generation a read selected, which may be an unfinalized appendable one: that
/// has no MD5 and no finalize time yet.
pub(crate) fn readable_object(
    record: &ObjectRecord,
    finality: Finality,
    hashes: StoredHashes,
) -> Result<pb::Object, ObjectConversionError> {
    let mut object = object(record, hashes)?;
    match finality {
        Finality::Finalized => {}
        Finality::Unfinalized => {
            object.finalize_time = None;
            if let Some(checksums) = object.checksums.as_mut() {
                checksums.md5_hash.clear();
            }
        }
    }
    Ok(object)
}

/// Every field of an object's resource except the ones its record holds as they are, which
/// [`object`] copies and [`into_object`] moves.
fn derived_fields(
    record: &ObjectRecord,
    hashes: StoredHashes,
) -> Result<pb::Object, ObjectConversionError> {
    let custom_time = record
        .custom_time
        .as_ref()
        .map(CustomTime::instant)
        .transpose()
        .map_err(ObjectConversionError::InvalidCustomTime)?
        .map(unix_nanos_timestamp);
    Ok(pb::Object {
        bucket: format!("projects/_/buckets/{}", record.bucket),
        // The same validator as the JSON resource, so either API's value names one version.
        etag: crate::etag::object_etag(record),
        generation: record.generation.get(),
        metageneration: record.metageneration.get(),
        size: crate::grpc::convert::signed(record.size, "size")?,
        storage_class: record.storage_class.as_str().into(),
        // Cloud Storage returned these three at millisecond precision over gRPC while
        // `finalize_time` kept its microseconds (observed 2026-11-01).
        create_time: Some(millis(record.time_created)),
        update_time: Some(millis(record.updated)),
        update_storage_class_time: Some(millis(record.storage_class_updated())),
        // Catalog records are finalized; the appendable adapter clears this for unfinalized
        // generations. The same stored time as JSON `timeFinalized`.
        finalize_time: Some(record.time_created.into()),
        delete_time: record.time_deleted.map(Into::into),
        soft_delete_time: record.soft_delete_time.map(Into::into),
        hard_delete_time: record.hard_delete_time.map(Into::into),
        // Hashes describe the plaintext, so an encrypted object shows them only with its key.
        checksums: hashes
            .is_visible_for(record.customer_key_sha256)
            .then(|| pb::ObjectChecksums {
                crc32c: Some(record.crc32c),
                md5_hash: if record.has_md5() {
                    record.md5.to_vec()
                } else {
                    Vec::new()
                },
            }),
        customer_encryption: record
            .customer_key_sha256
            .map(|sha256| pb::CustomerEncryption {
                encryption_algorithm: crate::csek::ALGORITHM.into(),
                key_sha256_bytes: sha256.to_vec(),
            }),
        component_count: crate::grpc::convert::component_count(record.component_count)?,
        temporary_hold: record.temporary_hold.is_held(),
        // gRPC reports the optional field as present even for a never-set hold (recorded, v2);
        // the three states exist only in the JSON resource.
        event_based_hold: Some(record.event_based_hold.is_held()),
        // Cloud Storage returned retention_expire_time at millisecond precision while
        // retention.retain_until_time kept its nanoseconds (observed 2026-10-31).
        retention_expire_time: record
            .earliest_deletion_time()
            .map(|time| unix_nanos_timestamp(time.floor_to_millis())),
        retention: record.retention.map(|retention| pb::object::Retention {
            mode: match retention.mode {
                RetentionMode::Unlocked => pb::object::retention::Mode::Unlocked,
                RetentionMode::Locked => pb::object::retention::Mode::Locked,
            }
            .into(),
            retain_until_time: Some(unix_nanos_timestamp(retention.retain_until)),
        }),
        custom_time,
        ..Default::default()
    })
}

/// Object ACL entries built from the helpers the JSON renderer uses, so IDs, etags and entity
/// details agree with `objectAccessControls`. `object` was rendered from a stored record, so
/// its generation is positive; one that is not is an internal error rather than a wrong ID.
pub(crate) fn object_acl(
    object: &pb::Object,
    bucket: &str,
    project: &str,
    entries: &[AclEntry],
) -> Result<Vec<pb::ObjectAccessControl>, tonic::Status> {
    let generation = Generation::try_from(object.generation).map_err(|cause| {
        crate::grpc::status::with_source(
            tonic::Status::internal("Rendered object has no valid generation"),
            cause,
        )
    })?;
    let owner = AclOwner::Object {
        bucket,
        name: &object.name,
        generation,
        metageneration: object.metageneration,
    };
    Ok(entries
        .iter()
        .map(|entry| object_access_control(owner, project, entry))
        .collect())
}

/// A stored binding as IAM reports it; conditions are not supported, so none is stored.
impl From<auth::Binding> for iam::Binding {
    fn from(binding: auth::Binding) -> Self {
        Self {
            role: binding.role.as_str().into(),
            members: binding
                .members
                .into_iter()
                .map(auth::Member::into_string)
                .collect(),
            condition: None,
        }
    }
}

/// A requested binding, before the shared policy rules validate it.
impl From<iam::Binding> for auth::policy_input::BindingInput {
    fn from(binding: iam::Binding) -> Self {
        Self {
            role: binding.role,
            members: binding.members,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::acl::AclKind;
    use std::assert_matches;

    /// The resource a caller without a key sees.
    fn keyless(record: &ObjectRecord) -> Result<pb::Object, ObjectConversionError> {
        object(record, StoredHashes::keyless(record.customer_key_sha256))
    }
    use crate::{acl::Projection, json};
    use std::{
        collections::BTreeMap,
        time::{Duration as StdDuration, UNIX_EPOCH},
    };

    /// A listed record moves into its resource; the result is the resource a borrowed record
    /// converts to.
    #[test]
    fn a_moved_record_converts_as_a_borrowed_one_does() {
        let record = ObjectRecord {
            content_disposition: Some("attachment".into()),
            ..crate::grpc::test_support::object_record("bucket", UNIX_EPOCH)
        };
        let hashes = StoredHashes::keyless(record.customer_key_sha256);
        let borrowed = object(&record, hashes).unwrap();
        assert_eq!(borrowed.content_disposition, "attachment");
        assert_eq!(into_object(record, hashes).unwrap(), borrowed);
    }

    #[test]
    fn grpc_lifecycle_roundtrips_every_condition_through_shared_rules() {
        let stored = vec![
            serde_json::json!({"action":{"type":"SetStorageClass","storageClass":"COLDLINE"},"condition":{"age":30,"createdBefore":"2026-01-01","customTimeBefore":"2026-02-01","daysSinceCustomTime":2,"daysSinceNoncurrentTime":3,"isLive":false,"matchesPrefix":["a/"],"matchesStorageClass":["STANDARD"],"matchesSuffix":[".txt"],"noncurrentTimeBefore":"2026-03-01","numNewerVersions":4}}),
        ];
        let read = BucketLifecycle::from_stored(stored.clone());
        let proto = lifecycle(&read).unwrap().unwrap();
        assert_eq!(lifecycle_rules(Some(&proto)).unwrap().to_values(), stored);
        let typed = LifecycleRules::from_stored(&stored).unwrap().into_vec();
        assert_eq!(proto_rule(&typed[0]).unwrap(), proto.rule[0]);
        for (mut rule, field) in [
            (proto.rule[0].clone(), "age_days"),
            (proto.rule[0].clone(), "created_before"),
            (proto.rule[0].clone(), "action.type"),
            (proto.rule[0].clone(), "action.storage_class"),
        ] {
            match field {
                "age_days" => rule.condition.as_mut().unwrap().age_days = Some(-1),
                "created_before" => {
                    rule.condition.as_mut().unwrap().created_before =
                        Some(crate::grpc::generated::google::r#type::Date {
                            year: 2025,
                            month: 2,
                            day: 29,
                        })
                }
                "action.type" => rule.action.as_mut().unwrap().r#type = "Unknown".into(),
                _ => rule.action.as_mut().unwrap().storage_class.clear(),
            }
            let error =
                lifecycle_rules(Some(&pb::bucket::Lifecycle { rule: vec![rule] })).unwrap_err();
            assert_eq!(error.code(), tonic::Code::InvalidArgument);
            // Cloud Storage's unknown-action text names the rejected value, not the field.
            let named = if field == "action.type" {
                "Unknown"
            } else {
                field
            };
            assert!(error.message().contains(named), "{error}");
        }
    }

    #[test]
    fn grpc_lifecycle_refuses_size_conditions_instead_of_dropping_them() {
        for field in ["sizeAboveBytes", "sizeBelowBytes"] {
            let stored =
                vec![serde_json::json!({"action":{"type":"Delete"},"condition":{field:"1"}})];
            let error = lifecycle(&BucketLifecycle::from_stored(stored))
                .expect_err("protobuf has no size condition fields");
            assert_eq!(error.code(), tonic::Code::Unimplemented);
            assert!(error.message().contains(field));
            assert!(error.message().contains("JSON API"));
        }
    }

    #[test]
    fn grpc_lifecycle_rejects_integer_overflow_without_truncation() {
        let rule = |age: i64| json!({"action":{"type":"Delete"},"condition":{"age":age}});
        let converted = lifecycle(&BucketLifecycle::from_stored(vec![rule(i64::from(
            i32::MAX,
        ))]))
        .unwrap()
        .unwrap();
        assert_eq!(
            converted.rule[0].condition.as_ref().unwrap().age_days,
            Some(i32::MAX)
        );
        // A stored count past int32 cannot become a typed rule, so it reads as corrupt rather
        // than wrapping.
        let error = lifecycle(&BucketLifecycle::from_stored(vec![rule(
            i64::from(i32::MAX) + 1,
        )]))
        .unwrap_err();
        assert_eq!(error.code(), tonic::Code::Unavailable);
    }

    #[test]
    fn enum_wire_values_keep_json_xml_and_grpc_output() {
        let mut record = crate::grpc::test_support::object_record("bucket", UNIX_EPOCH);
        for class in [
            "STANDARD",
            "NEARLINE",
            "COLDLINE",
            "ARCHIVE",
            "MULTI_REGIONAL",
            "REGIONAL",
            "DURABLE_REDUCED_AVAILABILITY",
        ] {
            record.storage_class = class.parse().unwrap();
            for (hold, json_hold, grpc_hold) in [
                (None, None, false),
                (Some(false), Some(serde_json::json!(false)), false),
                (Some(true), Some(serde_json::json!(true)), true),
            ] {
                record.event_based_hold = hold.into();
                record.temporary_hold = hold.into();
                let resource =
                    json::object_resource(&record, "http://localhost", Projection::NoAcl).unwrap();
                assert_eq!(resource["storageClass"], class, "{class} {hold:?}");
                assert_eq!(
                    resource.get("eventBasedHold"),
                    json_hold.as_ref(),
                    "{class} {hold:?}"
                );
                assert_eq!(
                    resource.get("temporaryHold"),
                    json_hold.as_ref(),
                    "{class} {hold:?}"
                );
                let headers =
                    crate::xml::media_headers(&record, crate::xml::CacheScope::Private).unwrap();
                assert_eq!(headers["x-goog-storage-class"], class, "{class} {hold:?}");
                assert!(
                    !headers.contains_key("x-goog-temporary-hold"),
                    "{class} {hold:?}"
                );
                assert!(
                    !headers.contains_key("x-goog-event-based-hold"),
                    "{class} {hold:?}"
                );
                let output = keyless(&record).unwrap();
                assert_eq!(output.storage_class, class, "{class} {hold:?}");
                assert_eq!(output.event_based_hold, Some(grpc_hold), "{class} {hold:?}");
                assert_eq!(output.temporary_hold, grpc_hold, "{class} {hold:?}");
            }
        }
        let bucket_owner = AclOwner::Bucket {
            bucket: "bucket",
            metageneration: 1,
        };
        let object_owner = AclOwner::Object {
            bucket: "bucket",
            name: "object",
            generation: Generation::for_test(7),
            metageneration: 1,
        };
        for (kind, owner, role) in [
            (AclKind::Bucket, bucket_owner, "WRITER"),
            (AclKind::Bucket, bucket_owner, "OWNER"),
            (AclKind::Object, object_owner, "READER"),
            (AclKind::Object, object_owner, "OWNER"),
        ] {
            let entry = AclEntry {
                entity: "allUsers".parse().unwrap(),
                role: role.parse().unwrap(),
            };
            let value = crate::json::acl::acl_entry_resource("http://localhost", owner, &entry);
            assert_eq!(value["role"], role, "{kind:?} {role}");
            assert_eq!(
                bucket_access_control(owner, "project", &entry).role,
                role,
                "{kind:?} {role}"
            );
            assert_eq!(
                object_access_control(owner, "project", &entry).role,
                role,
                "{kind:?} {role}"
            );
            assert_eq!(
                serde_json::to_string(&entry).unwrap(),
                format!(r#"{{"entity":"allUsers","role":"{role}"}}"#),
                "{kind:?} {role}"
            );
        }
    }

    /// Both transports describe an ACL entry with the same ID, etag and derived entity fields,
    /// for every kind of entity and of owner.
    #[test]
    fn access_controls_agree_with_the_json_resource() {
        let owners = [
            AclOwner::Bucket {
                bucket: "bucket",
                metageneration: 3,
            },
            AclOwner::DefaultObject { metageneration: 3 },
            AclOwner::Object {
                bucket: "bucket",
                name: "dir/object",
                generation: Generation::for_test(1_700_000_000_000_000),
                metageneration: 2,
            },
        ];
        let entities = [
            "allUsers",
            "allAuthenticatedUsers",
            "user-liz@example.com",
            "user-00b4903a97",
            "group-team@example.com",
            "group-00b4903a97",
            "domain-example.com",
            "project-owners-123",
            "project-viewers-0",
        ];
        let text =
            |value: &Value, field: &str| value[field].as_str().unwrap_or_default().to_owned();
        for owner in owners {
            for entity in entities {
                let entry = AclEntry {
                    entity: entity.parse().unwrap(),
                    role: "OWNER".parse().unwrap(),
                };
                let json = crate::json::acl::acl_entry_resource("http://host", owner, &entry);
                let team = json.get("projectTeam").map(|team| pb::ProjectTeam {
                    project_number: text(team, "projectNumber"),
                    team: text(team, "team"),
                });
                let bucket = bucket_access_control(owner, "project", &entry);
                let object = object_access_control(owner, "project", &entry);
                for (role, id, name, entity_id, etag, email, domain, project_team) in [
                    (
                        &bucket.role,
                        &bucket.id,
                        &bucket.entity,
                        &bucket.entity_id,
                        &bucket.etag,
                        &bucket.email,
                        &bucket.domain,
                        &bucket.project_team,
                    ),
                    (
                        &object.role,
                        &object.id,
                        &object.entity,
                        &object.entity_id,
                        &object.etag,
                        &object.email,
                        &object.domain,
                        &object.project_team,
                    ),
                ] {
                    let case = format!("{owner:?} {entity}");
                    assert_eq!(*role, text(&json, "role"), "{case}");
                    assert_eq!(*id, text(&json, "id"), "{case}");
                    assert_eq!(*name, text(&json, "entity"), "{case}");
                    assert_eq!(*entity_id, text(&json, "entityId"), "{case}");
                    assert_eq!(*etag, text(&json, "etag"), "{case}");
                    assert_eq!(*email, text(&json, "email"), "{case}");
                    assert_eq!(*domain, text(&json, "domain"), "{case}");
                    assert_eq!(*project_team, team, "{case}");
                }
            }
        }
    }

    /// Only a team of the bucket's own project is repeated under the project ID, whether the
    /// entry spells that project by number or by ID.
    #[test]
    fn entity_alt_names_only_teams_of_the_buckets_project() {
        let number = ProjectNumber::of("local");
        let owner = AclOwner::DefaultObject { metageneration: 1 };
        for (entity, expected) in [
            (format!("project-owners-{number}"), "project-owners-local"),
            (format!("project-viewers-{number}"), "project-viewers-local"),
            ("project-editors-local".to_owned(), "project-editors-local"),
            ("project-owners-123".to_owned(), ""),
            ("user-liz@example.com".to_owned(), ""),
            ("allUsers".to_owned(), ""),
        ] {
            let entry = AclEntry {
                entity: entity.parse().unwrap(),
                role: "OWNER".parse().unwrap(),
            };
            let bucket = bucket_access_control(owner, "local", &entry);
            let object = object_access_control(owner, "local", &entry);
            assert_eq!(bucket.entity_alt, expected, "{entity}");
            assert_eq!(object.entity_alt, expected, "{entity}");
        }
    }

    /// Every bucket time is floored to the millisecond, and a disabled soft delete policy has no
    /// effective time, as Cloud Storage answered UpdateBucket (recorded 2026-11-17).
    #[test]
    fn bucket_times_keep_milliseconds_and_a_disabled_policy_has_no_effective_time() {
        let time = UNIX_EPOCH + StdDuration::new(1_700_000_000, 123_456_789);
        let expected = Some(Timestamp {
            seconds: 1_700_000_000,
            nanos: 123_000_000,
        });
        let policy = |retention_duration_seconds| crate::bucket::SoftDeletePolicy {
            retention_duration_seconds,
            effective_time: time,
        };
        let disabled = BucketRecord {
            time_created: time,
            updated: time,
            retention_policy: Some(crate::bucket::RetentionPolicy {
                retention_period: 60,
                effective_time: time,
                is_locked: false,
            }),
            soft_delete_policy: Some(policy(0)),
            uniform_bucket_level_access_locked_time: Some(time),
            ..crate::storage::test_fixtures::bucket("bucket", "project")
        };
        let resource = bucket(&disabled, Lifecycle::Include).unwrap();
        assert_eq!(resource.create_time, expected);
        assert_eq!(resource.update_time, expected);
        assert_eq!(resource.retention_policy.unwrap().effective_time, expected);
        let lock_time = resource
            .iam_config
            .and_then(|config| config.uniform_bucket_level_access)
            .and_then(|access| access.lock_time);
        assert_eq!(lock_time, expected);
        let soft_delete = resource.soft_delete_policy.unwrap();
        assert_eq!(soft_delete.effective_time, None);
        assert_eq!(soft_delete.retention_duration.unwrap().seconds, 0);

        let enabled = BucketRecord {
            soft_delete_policy: Some(policy(604_800)),
            ..disabled
        };
        let resource = bucket(&enabled, Lifecycle::Include).unwrap();
        assert_eq!(
            resource.soft_delete_policy.unwrap().effective_time,
            expected
        );
    }

    #[test]
    fn out_of_range_bucket_durations_keep_catalog_corruption_guidance() {
        let record = crate::storage::test_fixtures::bucket("bucket", "project");
        for invalid in [
            BucketRecord {
                retention_policy: Some(crate::bucket::RetentionPolicy {
                    retention_period: u64::MAX,
                    effective_time: UNIX_EPOCH,
                    is_locked: false,
                }),
                ..record.clone()
            },
            BucketRecord {
                soft_delete_policy: Some(crate::bucket::SoftDeletePolicy {
                    retention_duration_seconds: u64::MAX,
                    effective_time: UNIX_EPOCH,
                }),
                ..record
            },
        ] {
            let status = bucket(&invalid, Lifecycle::Include).unwrap_err();
            assert_eq!(status.code(), tonic::Code::Unavailable);
            assert_eq!(status.message(), "Bucket catalog is unavailable");
        }
    }

    #[test]
    fn cors_rules_keep_proto3_max_age_asymmetry() {
        let proto = pb::bucket::Cors {
            origin: vec!["https://example.com".into()],
            method: vec!["GET".into()],
            response_header: vec!["Content-Type".into()],
            max_age_seconds: 0,
        };
        let rule = CorsRule::try_from(&proto).unwrap();
        assert_eq!(rule.origin(), proto.origin);
        assert_eq!(rule.method(), proto.method);
        assert_eq!(rule.response_header(), proto.response_header);
        assert_eq!(rule.max_age_seconds(), Some(0));
        assert_eq!(pb::bucket::Cors::from(&rule), proto);
        let unset = CorsRule::new(
            rule.origin().to_vec(),
            rule.method().to_vec(),
            rule.response_header().to_vec(),
            None,
        )
        .unwrap();
        assert_eq!(pb::bucket::Cors::from(&unset), proto);
    }

    #[test]
    fn completion_encoders_keep_integer_corruption_and_metadata_errors_distinct() {
        let record = crate::grpc::test_support::object_record("bucket", std::time::UNIX_EPOCH);
        for invalid in [
            ObjectRecord {
                size: u64::MAX,
                ..record.clone()
            },
            ObjectRecord {
                component_count: Some(i64::MAX),
                ..record.clone()
            },
        ] {
            let error = keyless(&invalid).unwrap_err();
            // The storage error is wrapped transparently: the chain continues with its cause,
            // the integer conversion, instead of repeating its message.
            let ObjectConversionError::Storage(storage) = &error else {
                panic!("{error:?}");
            };
            assert_eq!(error.to_string(), storage.to_string());
            assert!(
                std::error::Error::source(&error)
                    .unwrap()
                    .is::<std::num::TryFromIntError>()
            );
            assert_matches!(ObjectError::from(error), ObjectError::Corrupt(_));
            assert_eq!(
                keyless(&invalid)
                    .map_err(tonic::Status::from)
                    .unwrap_err()
                    .code(),
                tonic::Code::Unavailable
            );
        }
        let corrupt_time = ObjectRecord {
            custom_time: Some("corrupt".into()),
            ..record
        };
        // The client sees only the fixed message; the status keeps the conversion error for logs.
        let status = tonic::Status::from(keyless(&corrupt_time).unwrap_err());
        assert_eq!(status.code(), tonic::Code::Internal);
        assert_eq!(status.message(), INVALID_CUSTOM_TIME);
        let cause = std::error::Error::source(&status).unwrap();
        assert_matches!(
            cause.downcast_ref::<ObjectConversionError>(),
            Some(ObjectConversionError::InvalidCustomTime(_))
        );
        assert_matches!(
            keyless(&corrupt_time).map_err(ObjectError::from),
            Err(ObjectError::Corrupt(cause)) if cause.message() == INVALID_CUSTOM_TIME
        );
    }

    #[tokio::test]
    async fn grpc_v2_outputs_the_stored_lifecycle_storage_class_timestamp() {
        let (original, changed) =
            crate::storage::test_fixtures::lifecycle_transitioned_object().await;
        assert_eq!(
            keyless(&original).unwrap().update_storage_class_time,
            Some(millis(original.time_created))
        );
        let result = keyless(&changed).unwrap();
        assert_eq!(
            result.update_storage_class_time,
            Some(millis(changed.storage_class_updated()))
        );
        assert_ne!(result.update_storage_class_time, result.update_time);
        assert_ne!(result.update_storage_class_time, result.create_time);
        assert_eq!(result.storage_class, "COLDLINE");
    }

    #[test]
    fn grpc_record_conversion() {
        let now = UNIX_EPOCH + StdDuration::new(1_700_000_000, 123_456_000);
        let bucket_record = BucketRecord {
            name: "example-bucket".into(),
            project: "123".into(),
            location: "US".parse().unwrap(),
            storage_class: crate::bucket::StorageClass::Standard,
            autoclass: None,
            labels: BTreeMap::from([("team".into(), "dev".into())]),
            cors: vec![
                crate::bucket::CorsRule::new(
                    vec!["https://example.invalid".into()],
                    vec!["GET".into()],
                    vec!["Content-Type".into()],
                    Some(300),
                )
                .unwrap(),
            ],
            lifecycle: Default::default(),
            retention_policy: Some(crate::bucket::RetentionPolicy {
                retention_period: 60,
                effective_time: now,
                is_locked: true,
            }),
            soft_delete_policy: Some(crate::bucket::SoftDeletePolicy {
                retention_duration_seconds: 604800,
                effective_time: now,
            }),
            object_retention_enabled: false,
            versioning: crate::bucket::Versioning::Enabled,
            default_event_based_hold: true,
            public_access_prevention: crate::bucket::PublicAccessPrevention::Inherited,
            uniform_bucket_level_access_locked_time: Some(now),
            metageneration: 3,
            generation: None,
            time_created: now,
            updated: now,
        };
        let value =
            json::bucket_resource(&bucket_record, "http://localhost", Projection::NoAcl).unwrap();
        let proto = bucket(&bucket_record, Lifecycle::Include).unwrap();
        assert_eq!(proto.project, "projects/123");
        let named = BucketRecord {
            project: "local-project".into(),
            ..bucket_record.clone()
        };
        // SDKs parse the project as a number, so an ID renders its derived number.
        assert_eq!(
            bucket(&named, Lifecycle::Include).unwrap().project,
            "projects/471889570513"
        );
        assert_eq!(proto.bucket_id, value["name"]);
        assert_eq!(proto.storage_class, value["storageClass"]);
        assert_eq!(proto.location, value["location"]);
        assert_eq!(proto.metageneration.to_string(), value["metageneration"]);
        assert_eq!(proto.labels["team"], value["labels"]["team"]);
        assert!(proto.versioning.unwrap().enabled);
        assert_eq!(
            proto.cors[0].max_age_seconds,
            value["cors"][0]["maxAgeSeconds"]
        );
        assert_eq!(
            proto
                .retention_policy
                .unwrap()
                .retention_duration
                .unwrap()
                .seconds
                .to_string(),
            value["retentionPolicy"]["retentionPeriod"]
        );
        assert_eq!(
            proto
                .soft_delete_policy
                .unwrap()
                .retention_duration
                .unwrap()
                .seconds
                .to_string(),
            value["softDeletePolicy"]["retentionDurationSeconds"]
        );
        assert!(
            proto
                .iam_config
                .unwrap()
                .uniform_bucket_level_access
                .unwrap()
                .enabled
        );
        // The same millisecond JSON renders (`...123Z`), not the stored microseconds.
        assert_eq!(proto.create_time.unwrap().nanos, 123_000_000);
        assert!(proto.acl.is_empty() && proto.lifecycle.is_none() && proto.encryption.is_none());

        let record = crate::grpc::test_support::object_record(&bucket_record.name, now);
        let value = json::object_resource(&record, "http://localhost", Projection::NoAcl).unwrap();
        let proto = keyless(&record).unwrap();
        assert_eq!(proto.name, value["name"]);
        assert_eq!(proto.size.to_string(), value["size"]);
        assert_eq!(proto.generation.to_string(), value["generation"]);
        assert_eq!(proto.content_encoding, value["contentEncoding"]);
        assert_eq!(proto.content_language, value["contentLanguage"]);
        assert_eq!(proto.cache_control, value["cacheControl"]);
        assert_eq!(proto.metadata["key"], value["metadata"]["key"]);
        assert_eq!(proto.checksums.unwrap().md5_hash, record.md5);
        assert_eq!(proto.custom_time.unwrap().nanos, 123_456_789);
        // The bucket fixture time carries microseconds; the object keeps only the milliseconds,
        // except finalize_time.
        assert_eq!(proto.create_time.unwrap().nanos, 123_000_000);
        assert_eq!(proto.update_time.unwrap().nanos, 123_000_000);
        assert_eq!(proto.update_storage_class_time.unwrap().nanos, 123_000_000);
        assert_eq!(proto.finalize_time.unwrap().nanos, 123_456_000);
        assert!(proto.acl.is_empty() && proto.kms_key.is_empty());
        let composite = keyless(&ObjectRecord {
            component_count: Some(i64::from(i32::MAX)),
            ..record.clone()
        })
        .unwrap();
        assert_eq!(composite.component_count, i32::MAX);
        assert!(composite.checksums.unwrap().md5_hash.is_empty());
        let multipart = keyless(&ObjectRecord {
            md5_availability: crate::object::Md5Availability::Unavailable,
            ..record.clone()
        })
        .unwrap();
        assert_eq!(multipart.component_count, 0);
        let checksums = multipart.checksums.unwrap();
        assert_eq!(checksums.crc32c, Some(record.crc32c));
        assert!(checksums.md5_hash.is_empty());
        let encrypted_record = ObjectRecord {
            customer_key_sha256: Some([7; 32]),
            ..record.clone()
        };
        let encrypted = keyless(&encrypted_record).unwrap();
        assert!(encrypted.checksums.is_none());
        // With its verified key the same object shows both hashes.
        let revealed = object(&encrypted_record, StoredHashes::Revealed).unwrap();
        assert_eq!(
            revealed.checksums,
            Some(pb::ObjectChecksums {
                crc32c: Some(record.crc32c),
                md5_hash: record.md5.to_vec(),
            })
        );
        assert_eq!(revealed.customer_encryption, encrypted.customer_encryption);
        // An unencrypted object shows them whatever the caller supplied.
        assert!(
            object(&record, StoredHashes::Withheld)
                .unwrap()
                .checksums
                .is_some()
        );
        assert_eq!(
            encrypted.customer_encryption,
            Some(pb::CustomerEncryption {
                encryption_algorithm: "AES256".into(),
                key_sha256_bytes: vec![7; 32],
            })
        );
        assert_eq!(
            keyless(&ObjectRecord {
                custom_time: Some("corrupt".into()),
                ..record
            })
            .map_err(tonic::Status::from)
            .unwrap_err()
            .code(),
            tonic::Code::Internal
        );
    }
}
