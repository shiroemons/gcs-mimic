use super::{pb, unsupported};
use crate::{
    bucket::{
        BucketMetadataUpdate, BucketRecord, RetentionPolicyUpdate, Versioning, VersioningUpdate,
    },
    csek::StoredHashes,
    object::{MapPatch, ObjectError, ObjectRecord},
    profile::CompatProfile,
    project::ProjectNumber,
};
use serde_json::{Map, Value, json};
use tonic::Status;

pub(super) fn bucket(record: &BucketRecord) -> pb::Bucket {
    pb::Bucket {
        name: record.name.clone(),
        id: record.name.clone(),
        // The number JSON `projectNumber` and Storage v2 `projects/N` render for the project. A
        // number int64 cannot hold stays unset, as every project's was before numbers existed.
        project_number: i64::try_from(ProjectNumber::of(&record.project)).unwrap_or_default(),
        metageneration: record.metageneration,
        location: record.location.as_str().into(),
        location_type: record.location.kind().as_str().into(),
        storage_class: record.storage_class.as_str().into(),
        labels: record.labels.clone(),
        default_event_based_hold: record.default_event_based_hold,
        versioning: Some(pb::bucket::Versioning {
            enabled: record.versioning.is_enabled(),
        }),
        time_created: Some(record.time_created.into()),
        updated: Some(record.updated.into()),
        ..Default::default()
    }
}

/// The InsertBucket settings as the JSON insert object every protocol's bucket creation
/// validates (`bucket::resource::parse_insert`); any other field set is rejected.
pub(super) fn insert_body(bucket: &mut pb::Bucket) -> Result<Map<String, Value>, Status> {
    let mut body = Map::from_iter([
        (
            "defaultEventBasedHold".into(),
            Value::from(bucket.default_event_based_hold),
        ),
        ("name".into(), Value::from(bucket.name.as_str())),
    ]);
    if !bucket.storage_class.is_empty() {
        body.insert(
            "storageClass".into(),
            Value::from(bucket.storage_class.as_str()),
        );
    }
    if !bucket.labels.is_empty() {
        body.insert(
            "labels".into(),
            Value::Object(
                bucket
                    .labels
                    .iter()
                    .map(|(key, value)| (key.clone(), Value::from(value.as_str())))
                    .collect(),
            ),
        );
    }
    if !bucket.location.is_empty() {
        body.insert(
            "location".into(),
            Value::from(std::mem::take(&mut bucket.location)),
        );
    }
    if let Some(versioning) = &bucket.versioning {
        body.insert("versioning".into(), json!({"enabled":versioning.enabled}));
    }
    clear_bucket_metadata(bucket)?;
    Ok(body)
}

fn bucket_outputs(bucket: &mut pb::Bucket, current: Option<&pb::Bucket>) -> Result<(), Status> {
    if let Some(current) = current {
        let defaults = pb::Bucket::default();
        macro_rules! unchanged {
            ($($field:ident),* $(,)?) => {
                $(
                    if bucket.$field != defaults.$field && bucket.$field != current.$field {
                        return Err(unsupported(concat!(
                            "changing legacy bucket read-only field ",
                            stringify!($field),
                            "; keep its fetched value"
                        )));
                    }
                    bucket.$field = Default::default();
                )*
            };
        }
        unchanged!(
            id,
            project_number,
            metageneration,
            time_created,
            updated,
            location,
            location_type
        );
    }
    Ok(())
}

fn clear_bucket_metadata(bucket: &mut pb::Bucket) -> Result<(), Status> {
    bucket.name.clear();
    bucket.storage_class.clear();
    bucket.labels.clear();
    bucket.versioning = None;
    bucket.default_event_based_hold = false;
    if *bucket != Default::default() {
        return Err(unsupported(
            "legacy bucket metadata outside name, location, class, labels, versioning and default hold",
        ));
    }
    Ok(())
}

/// What a legacy UpdateBucket, which replaces the whole resource, does with the settings its
/// message cannot carry: the native profile resets them as a JSON PUT does, and the
/// fake-gcs-server profile leaves them as they are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum OmittedSettings {
    Reset,
    Keep,
}

impl From<CompatProfile> for OmittedSettings {
    fn from(profile: CompatProfile) -> Self {
        match profile {
            CompatProfile::Native => Self::Reset,
            CompatProfile::FakeGcsServer => Self::Keep,
        }
    }
}

impl OmittedSettings {
    /// `reset()` when omitted settings are reset; `None` leaves them unchanged.
    fn reset<T>(self, reset: impl FnOnce() -> T) -> Option<T> {
        match self {
            Self::Reset => Some(reset()),
            Self::Keep => None,
        }
    }
}

pub(super) fn bucket_update(
    bucket: &mut pb::Bucket,
    current: &pb::Bucket,
    profile: CompatProfile,
) -> Result<BucketMetadataUpdate, Status> {
    bucket_outputs(bucket, Some(current))?;
    let omitted = OmittedSettings::from(profile);
    let class = bucket.storage_class.clone();
    let mut update = BucketMetadataUpdate {
        labels: MapPatch::Replace(bucket.labels.clone()),
        default_event_based_hold: Some(bucket.default_event_based_hold),
        versioning: bucket
            .versioning
            .as_ref()
            .map(|config| VersioningUpdate::Set(Versioning::from(Some(config.enabled))))
            .or_else(|| omitted.reset(|| VersioningUpdate::Set(Versioning::Unset))),
        cors: omitted.reset(Vec::new),
        lifecycle: omitted.reset(crate::bucket::lifecycle::LifecycleRules::default),
        retention_policy: match omitted {
            OmittedSettings::Reset => RetentionPolicyUpdate::RemoveUnlocked,
            OmittedSettings::Keep => RetentionPolicyUpdate::Keep,
        },
        touched: true,
        ..Default::default()
    };
    clear_bucket_metadata(bucket)?;
    update.storage_class = (!class.is_empty())
        .then(|| crate::bucket::validate_update_storage_class(&class))
        .transpose()?;
    Ok(update)
}

pub(super) fn object_outputs(
    value: &mut pb::Object,
    current: Option<&pb::Object>,
) -> Result<(), ObjectError> {
    let defaults = pb::Object::default();
    macro_rules! unchanged {
        ($($field:ident),* $(,)?) => {
            $(
                if let Some(current) = current
                    && value.$field != defaults.$field
                    && value.$field != current.$field
                {
                    return Err(ObjectError::UnsupportedMetadata(format!(
                        "read-only {} must retain its fetched value",
                        stringify!($field)
                    )));
                }
                value.$field = Default::default();
            )*
        };
    }
    unchanged!(
        metageneration,
        time_deleted,
        size,
        time_created,
        crc32c,
        component_count,
        md5_hash,
        etag,
        updated,
        storage_class,
        time_storage_class_updated,
        retention_expiration_time,
        name,
        id,
        bucket,
        generation,
        owner
    );
    Ok(())
}

pub(super) fn object(record: &ObjectRecord) -> Result<pb::Object, ObjectError> {
    // The legacy API refuses encryption parameters, so no caller supplies a key.
    let hashes_visible =
        StoredHashes::keyless(record.customer_key_sha256) == StoredHashes::Revealed;
    Ok(pb::Object {
        name: record.name.clone(),
        bucket: record.bucket.clone(),
        generation: record.generation.get(),
        metageneration: record.metageneration.get(),
        size: crate::grpc::convert::signed(record.size, "size")?,
        storage_class: record.storage_class.as_str().into(),
        content_type: record.content_type.clone(),
        content_encoding: record.content_encoding.clone().unwrap_or_default(),
        content_disposition: record.content_disposition.clone().unwrap_or_default(),
        content_language: record.content_language.clone().unwrap_or_default(),
        cache_control: record.cache_control.clone().unwrap_or_default(),
        metadata: record.metadata.clone(),
        crc32c: hashes_visible.then_some(record.crc32c),
        md5_hash: if record.has_md5() && hashes_visible {
            crate::base64::encode(&record.md5)
        } else {
            String::new()
        },
        component_count: crate::grpc::convert::component_count(record.component_count)?,
        time_created: Some(record.time_created.into()),
        updated: Some(record.updated.into()),
        time_deleted: record.time_deleted.map(Into::into),
        time_storage_class_updated: Some(record.storage_class_updated().into()),
        // gRPC reports the optional field as present even for a never-set hold (recorded, v2);
        // the three states exist only in the JSON resource.
        event_based_hold: Some(record.event_based_hold.is_held()),
        temporary_hold: record.temporary_hold.is_held(),
        retention_expiration_time: record.retention_expiration_time.map(Into::into),
        ..Default::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::assert_matches;

    #[tokio::test]
    async fn grpc_v1_outputs_the_stored_lifecycle_storage_class_timestamp() {
        let (original, changed) =
            crate::storage::test_fixtures::lifecycle_transitioned_object().await;
        assert_eq!(
            object(&original).unwrap().time_storage_class_updated,
            Some(original.time_created.into())
        );
        let result = object(&changed).unwrap();
        assert_eq!(
            result.time_storage_class_updated,
            Some(changed.storage_class_updated().into())
        );
        assert_ne!(result.time_storage_class_updated, result.updated);
        assert_ne!(result.time_storage_class_updated, result.time_created);
        assert_eq!(result.storage_class, "COLDLINE");
    }

    #[test]
    fn typed_bucket_replacements_keep_native_and_legacy_omission_rules() {
        for profile in [CompatProfile::Native, CompatProfile::FakeGcsServer] {
            let current = pb::Bucket {
                name: "example-bucket".into(),
                ..Default::default()
            };
            let mut request = pb::Bucket {
                labels: [("key".into(), "value".into())].into(),
                ..Default::default()
            };
            let update = bucket_update(&mut request, &current, profile).unwrap();
            let native = profile == CompatProfile::Native;
            assert_eq!(
                update.retention_policy,
                if native {
                    RetentionPolicyUpdate::RemoveUnlocked
                } else {
                    RetentionPolicyUpdate::Keep
                }
            );
            assert_eq!(
                update.versioning,
                native.then_some(VersioningUpdate::Set(Versioning::Unset))
            );
            assert_eq!(update.cors.is_some(), native);
            assert_eq!(update.lifecycle.is_some(), native);
            assert_eq!(
                update.labels,
                MapPatch::Replace([("key".into(), "value".into())].into())
            );
        }
    }
    use crate::grpc::test_support::assert_code;
    use crate::{acl::Projection, json};

    #[test]
    fn storage_class_and_holds_keep_legacy_wire_values() {
        let mut record = crate::grpc::test_support::object_record("bucket", std::time::UNIX_EPOCH);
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
            for (hold, expected) in [(None, false), (Some(false), false), (Some(true), true)] {
                record.event_based_hold = hold.into();
                record.temporary_hold = hold.into();
                let output = object(&record).unwrap();
                assert_eq!(output.storage_class, class, "{class} {hold:?}");
                assert_eq!(output.event_based_hold, Some(expected), "{class} {hold:?}");
                assert_eq!(output.temporary_hold, expected, "{class} {hold:?}");
            }
        }
    }

    #[test]
    fn md5_hash_matches_json_visibility() {
        let record = crate::grpc::test_support::object_record(
            "example-bucket",
            std::time::UNIX_EPOCH + std::time::Duration::new(1_700_000_000, 123_456_000),
        );
        for record in [
            record.clone(),
            ObjectRecord {
                component_count: Some(2),
                ..record.clone()
            },
            ObjectRecord {
                md5_availability: crate::object::Md5Availability::Unavailable,
                ..record.clone()
            },
            ObjectRecord {
                customer_key_sha256: Some([0; 32]),
                ..record
            },
        ] {
            let json = json::object_resource(&record, "", Projection::NoAcl).unwrap();
            let legacy = object(&record).unwrap();
            assert_eq!(
                legacy.md5_hash,
                json["md5Hash"].as_str().unwrap_or_default()
            );
        }
    }

    #[test]
    fn legacy_replacements_reset_omitted_settings_only_natively() {
        assert_eq!(
            OmittedSettings::from(CompatProfile::Native),
            OmittedSettings::Reset
        );
        assert_eq!(
            OmittedSettings::from(CompatProfile::FakeGcsServer),
            OmittedSettings::Keep
        );
        assert_eq!(OmittedSettings::Reset.reset(|| 1), Some(1));
        assert_eq!(OmittedSettings::Keep.reset(|| 1), None);
    }

    #[test]
    fn grpc_v1_output_fields_accept_unchanged_and_reject_changes() {
        let current = pb::Object {
            generation: 7,
            size: 3,
            storage_class: "STANDARD".into(),
            ..Default::default()
        };
        let mut same = current.clone();
        object_outputs(&mut same, Some(&current)).unwrap();
        assert_eq!(same, pb::Object::default());
        let mut changed = current.clone();
        changed.generation = 8;
        assert_matches!(
            object_outputs(&mut changed, Some(&current)),
            Err(ObjectError::UnsupportedMetadata(_))
        );
        let current = pb::Bucket {
            name: "example-bucket".into(),
            id: "example-bucket".into(),
            metageneration: 7,
            location: "US".into(),
            ..Default::default()
        };
        let mut same = current.clone();
        assert!(bucket_outputs(&mut same, Some(&current)).is_ok());
        let mut changed = current.clone();
        changed.id = "different-bucket".into();
        assert_code(
            bucket_outputs(&mut changed, Some(&current)),
            tonic::Code::Unimplemented,
        );
    }
}
