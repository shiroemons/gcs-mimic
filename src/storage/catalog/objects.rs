use super::{
    Activity, Catalog, UploadGuard, Work, micros_column,
    read_cache::{self, CachedDownload, CachedObject},
    system_time_micros, unavailable, unix_micros,
};
use crate::storage::{BlobId, catalog::sql};
use crate::{
    bucket::{BucketAccess, CatalogError, StorageClass},
    clock::Clock,
    hashing::{Hasher, Hashes},
    notification::NotificationMode,
    object::{
        ChecksumConflict, ExpectedHashes, Hold, ObjectConditions, ObjectError, ObjectKey,
        ObjectMetadataUpdate, ObjectRecord, ObjectTarget, UploadChunk,
    },
};
use bytes::Bytes;
use rusqlite::{Connection, OptionalExtension, Row, named_params, params};
use std::{
    fs::{self, File},
    io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard},
};
use tokio::sync::{OwnedSemaphorePermit, mpsc, oneshot};

#[cfg(test)]
use super::fault::{self, Step};

mod list_query;
pub(super) mod retention;
pub(crate) use list_query::{FoldersAsPrefixes, ListQueryError};

use super::bucket_view::BucketView;
use super::object_hold::HoldColumns;

/// The most bytes one buffered read of an object returns.
const CHUNK_SIZE: usize = 64 * 1024;
// When the bucket retention period of an object row starts, as
// `ObjectRecord::retention_period_start` computes it apart from the held case, which callers
// decide. `$table` qualifies the columns where a join makes them ambiguous.
macro_rules! retention_start {
    ($table:literal) => {
        concat!(
            "MAX(",
            $table,
            "time_created, COALESCE(",
            $table,
            "event_based_hold_release_time, ",
            $table,
            "time_created))"
        )
    };
}
pub(super) use retention_start;
// A literal macro lets per-request queries build static SQL with concat!, which
// the connection's prepared statement cache reuses without formatting.
macro_rules! object_columns {
    () => {
        object_columns!("(SELECT json_extract(retention_policy, '$.retention_period') * 1000000 FROM buckets WHERE buckets.name = objects.bucket)")
    };
    ($retention_micros:literal) => {
        concat!(
            "bucket, name, generation, metageneration, content_type, size,
    md5, crc32c, storage_class, time_created, updated, blob_id,
    content_encoding, content_disposition, content_language, cache_control, metadata,
    time_deleted, event_based_hold, component_count, temporary_hold, custom_time,
    CASE WHEN event_based_hold = 0 THEN ",
            retention_start!(""),
            " + ", $retention_micros, " END AS retention_expiration_time, soft_delete_time, hard_delete_time,
    retention_mode, retain_until_time, customer_key_sha256, md5_available, owner,
    retain_until_sub_micro_nanos, temporary_hold_released, event_based_hold_released,
    time_storage_class_updated, event_based_hold_release_time"
        )
    };
}
// The object point read and every listing seek decode this row, so it is read by position;
// `object_columns_match_their_positions` keeps the declaration in step with the list above.
sql::column_positions!(enum ObjectColumn {
    Bucket => "bucket",
    Name => "name",
    Generation => "generation",
    Metageneration => "metageneration",
    ContentType => "content_type",
    Size => "size",
    Md5 => "md5",
    Crc32c => "crc32c",
    StorageClass => "storage_class",
    TimeCreated => "time_created",
    Updated => "updated",
    BlobId => "blob_id",
    ContentEncoding => "content_encoding",
    ContentDisposition => "content_disposition",
    ContentLanguage => "content_language",
    CacheControl => "cache_control",
    Metadata => "metadata",
    TimeDeleted => "time_deleted",
    EventBasedHold => "event_based_hold",
    ComponentCount => "component_count",
    TemporaryHold => "temporary_hold",
    CustomTime => "custom_time",
    RetentionExpiration => "retention_expiration_time",
    SoftDeleteTime => "soft_delete_time",
    HardDeleteTime => "hard_delete_time",
    RetentionMode => "retention_mode",
    RetainUntilTime => "retain_until_time",
    CustomerKeySha256 => "customer_key_sha256",
    Md5Available => "md5_available",
    Owner => "owner",
    RetainUntilSubMicroNanos => "retain_until_sub_micro_nanos",
    TemporaryHoldReleased => "temporary_hold_released",
    EventBasedHoldReleased => "event_based_hold_released",
    TimeStorageClassUpdated => "time_storage_class_updated",
    EventBasedHoldReleaseTime => "event_based_hold_release_time",
});
const SELECT_LIVE_OBJECT: &str = concat!(
    "SELECT ",
    object_columns!(),
    " FROM objects WHERE bucket = ?1 AND name = ?2 AND time_deleted IS NULL"
);
const SELECT_OBJECT_GENERATION: &str = concat!(
    "SELECT ",
    object_columns!(),
    " FROM objects WHERE bucket = ?1 AND name = ?2 AND generation = ?3 AND soft_delete_time IS NULL"
);
pub(super) const SELECT_SOFT_DELETED_GENERATION: &str = concat!(
    "SELECT ",
    object_columns!(),
    " FROM objects WHERE bucket = ?1 AND name = ?2 AND generation = ?3 AND soft_delete_time IS NOT NULL AND hard_delete_time > ?4"
);

mod durability;
mod list;
mod publication;
mod reader;
mod reclaim;
mod recovery;
mod schema;
#[cfg(test)]
mod tests;
mod upload;

#[cfg(test)]
pub(super) use durability::WRITE_BATCH_BYTES;
#[cfg(unix)]
pub(super) use durability::sync_dir;
pub(super) use durability::{
    BatchWriter, Rollback, StageLease, StagedFile, blob_shard, commit_publication,
    create_upload_stage, publish_blob, unlink,
};
pub(crate) use list::ObjectListCursor;
pub(crate) use list::{ObjectListPage, ObjectListQuery};
pub(super) use list::{SeekStart, list_page, prefix_end};
pub(crate) use publication::Versioning;
pub(super) use publication::{
    BucketAuthority, BucketPublication, DeletePermission, GenerationAssignment, NewVersion,
    PublicationDefaults, PublicationTime, PublishedVersion, RequestKind, Retired, Retirement,
    acl_update_error, last_generation, next_generation, publish_in_transaction, publish_version,
    retention_expiration,
};
use publication::{RetirementContext, retire_previous, validate_timestamps};
pub(crate) use reader::{FrameLimit, ObjectFrames, ObjectReader};
pub(super) use reader::{ReaderData, with_copy_buffer};
use reclaim::{JOURNAL_CONFLICT, live_journal_error};
pub(super) use reclaim::{
    Journaled, StagedBlob, blob_referenced, journal_deletion, journal_new_deletion, reclaim,
    referenced_batch,
};
pub(super) use recovery::recover;
pub(super) use schema::{GENERATION_SCHEMA, METADATA_SCHEMA, SCHEMA, VERSIONING_SCHEMA, migrate};
pub(crate) use upload::UPLOAD_CHUNK_BYTES;
pub(super) use upload::{
    CommitQueue, OwnerAssignment, PublishIdentity, UploadSink, UploadedBody, write_stream,
};

/// A streamed upload's destination and everything its publication checks and records,
/// apart from the body and the admission permit.
pub(crate) struct ObjectUpload<'a> {
    pub(crate) key: ObjectKey<'a>,
    pub(crate) content_type: String,
    pub(crate) expected: ExpectedHashes,
    pub(crate) conditions: ObjectConditions,
    pub(crate) max_bytes: u64,
    pub(crate) metadata: ObjectMetadataUpdate,
    /// Rechecked at publication: the bucket may have been recreated under another project
    /// while the body streamed, and overwriting needs storage.objects.delete there.
    pub(crate) access: BucketAccess,
}

pub(super) struct StoredObject {
    pub(super) record: ObjectRecord,
    pub(super) blob: BlobId,
}

impl Catalog {
    /// [`Self::shared_object`] as an owned record, for tests that compare or change it.
    #[cfg(test)]
    pub(crate) async fn get_object(
        &self,
        target: ObjectTarget,
        conditions: ObjectConditions,
        access: &BucketAccess,
    ) -> Result<ObjectRecord, ObjectError> {
        self.shared_object(target, conditions, access)
            .await
            .map(Arc::unwrap_or_clone)
    }

    /// The selected object's record. A read-cache hit hands out the cached record itself instead
    /// of a copy.
    pub(crate) async fn shared_object(
        &self,
        target: ObjectTarget,
        conditions: ObjectConditions,
        access: &BucketAccess,
    ) -> Result<Arc<ObjectRecord>, ObjectError> {
        let shareable = read_cache::is_shareable(&target, access);
        if shareable && let Some(hit) = self.cached_object(&target).await {
            check_conditions(Some(&hit.record), conditions, RequestKind::Read)?;
            return Ok(Arc::clone(&hit.record));
        }
        let revision = self.0.reads.cache.revision();
        let inner = self.0.clone();
        let access = access.clone();
        self.run_read_on(move |connection, path| {
            let snapshot = sql::read_snapshot(connection)?;
            let StoredObject { record, .. } = selected(
                &snapshot,
                target.key(),
                target.generation,
                conditions,
                RequestKind::Read,
                &access,
            )?;
            let record = Arc::new(record);
            if shareable && path.stores_answers() {
                inner.reads.cache.store_object(
                    revision,
                    CachedObject {
                        record: Arc::clone(&record),
                        download: None,
                    },
                );
            }
            Ok(record)
        })
        .await
    }

    /// The bucket's project is verified in the same call that resolves the generation and
    /// opens its blob, so the returned reader never belongs to an unauthorized bucket.
    /// Callers without a customer-supplied key cannot open objects encrypted with one.
    #[cfg(test)]
    pub(crate) async fn open_object(
        &self,
        target: ObjectTarget,
        conditions: ObjectConditions,
        access: &BucketAccess,
    ) -> Result<(ObjectRecord, ObjectReader), ObjectError> {
        self.open_object_keyed(
            target,
            conditions,
            access,
            None,
            crate::object::ReadAhead::None,
        )
        .await
        .map(|(record, reader)| (Arc::unwrap_or_clone(record), reader))
    }

    /// Applies the public update contract after rechecking the caller's authorization.
    pub(crate) async fn update_object_metadata(
        &self,
        target: ObjectTarget,
        conditions: ObjectConditions,
        update: ObjectMetadataUpdate,
        validate: impl FnOnce(&ObjectRecord) -> Result<(), ObjectError> + Send + 'static,
        access: &BucketAccess,
    ) -> Result<ObjectRecord, ObjectError> {
        let clock = self.0.policy.clock.clone();
        let access = access.clone();
        let principals = self.0.policy.principals.clone();
        self.run(move |connection| {
            let transaction = sql::immediate(connection)?;
            let key = target.key();
            let (bucket, name) = key.parts();
            let StoredObject { mut record, .. } = selected(
                &transaction,
                key,
                target.generation,
                conditions,
                RequestKind::Mutation,
                &access,
            )?;
            validate(&record)?;
            let requested = match &update.acl {
                crate::acl::AclRequest::Omitted => None,
                crate::acl::AclRequest::Entries(entries) => {
                    Some(std::borrow::Cow::Borrowed(entries.as_slice()))
                }
                crate::acl::AclRequest::Predefined(acl) => Some(std::borrow::Cow::Owned(
                    super::acl::predefined_object_entries(&transaction, bucket, *acl)?,
                )),
            };
            if let Some(entries) = requested {
                super::acl::replace_resource_acl(
                    &transaction,
                    super::acl::ResolvedAclTarget::Object {
                        bucket,
                        name,
                        generation: record.generation.get(),
                    },
                    &entries,
                    &access,
                    principals.as_ref(),
                )
                .map_err(acl_update_error)?;
            }
            store_metadata_update(&transaction, &mut record, update, clock.as_ref())?;
            super::notification_outbox::metadata_updated(
                &transaction,
                NotificationMode::for_access(&access),
                &record,
            )?;
            transaction.commit()?;
            Ok(record)
        })
        .await
    }

    pub(crate) async fn delete_object(
        &self,
        target: ObjectTarget,
        conditions: ObjectConditions,
        access: &BucketAccess,
    ) -> Result<(), ObjectError> {
        let access = access.clone();
        let clock = self.0.policy.clock.clone();
        let (purged, result) = self
            .run(move |connection| {
                delete_selected(connection, clock.as_ref(), &target, conditions, &access)
            })
            .await?;
        self.finish_delete(purged, result).await
    }

    pub(super) async fn finish_delete(
        &self,
        purged: Journaled,
        result: Result<Retired, ObjectError>,
    ) -> Result<(), ObjectError> {
        let retired = result.as_ref().copied().unwrap_or(Retired::Nothing);
        self.schedule_expiry(retired);
        self.reclaim_if(purged | retired.into()).await;
        result.map(drop)
    }
}

/// Applies `update` to the selected generation at the clock's time and stores the result in the
/// caller's transaction.
fn store_metadata_update(
    transaction: &sql::WriteTx<'_>,
    record: &mut ObjectRecord,
    update: ObjectMetadataUpdate,
    clock: &dyn Clock,
) -> Result<(), ObjectError> {
    let previous_retention = record.retention;
    let previous_event_hold = record.event_based_hold;
    let override_unlocked = update.override_unlocked_retention;
    update.reject_past_retention(clock.now())?;
    let micros = unix_micros(clock.now())?;
    let now = system_time_micros(micros)?;
    update.apply_to_existing(record, now)?;
    if record.event_based_hold.is_held()
        && !previous_event_hold.is_held()
        && record.retention.is_some()
    {
        return Err(ObjectError::InvalidFixedMetadata(
            "Retention and event based holds cannot be configured together.".into(),
        ));
    }
    if record.retention != previous_retention {
        retention::validate_publication(transaction, record, clock.now())?;
        crate::object::retention::check_transition(
            previous_retention.as_ref(),
            record.retention.as_ref(),
            override_unlocked,
        )?;
    }
    // The deadline read with the row is stale once the event-based hold is set, which suspends
    // the bucket retention period, or released, which restarts it.
    record.retention_expiration_time = retention_expiration(transaction, record)?;
    validate_timestamps(record)?;
    let retention = retention::columns(record.retention.as_ref())?;
    let event = HoldColumns::from(record.event_based_hold);
    let temporary = HoldColumns::from(record.temporary_hold);
    let event_released = record
        .event_based_hold_release_time
        .map(unix_micros)
        .transpose()?;
    record.metageneration = record
        .metageneration
        .checked_next()
        .ok_or_else(|| object_unavailable("metageneration exhausted"))?;
    record.updated = now;
    sql::exec(
        transaction,
        UPDATE_METADATA,
        named_params! {
            ":bucket": record.bucket,
            ":name": record.name,
            ":generation": record.generation,
            ":metageneration": record.metageneration,
            ":updated": micros,
            ":content_type": record.content_type,
            ":content_encoding": record.content_encoding,
            ":content_disposition": record.content_disposition,
            ":content_language": record.content_language,
            ":cache_control": record.cache_control,
            ":metadata": sql::Json(&record.metadata),
            ":event_based_hold": event.held,
            ":temporary_hold": temporary.held,
            ":custom_time": record.custom_time,
            ":retention_mode": retention.mode,
            ":retain_until_time": retention.until,
            ":retain_until_sub_micro_nanos": retention.sub_micro,
            ":temporary_hold_released": temporary.released,
            ":event_based_hold_released": event.released,
            ":event_based_hold_release_time": event_released,
        },
    )?;
    Ok(())
}

// Each column takes the parameter of its own name, which
// `metadata_update_binds_each_column_by_its_name` checks.
const UPDATE_METADATA: &str = "UPDATE objects SET metageneration = :metageneration,
    updated = :updated, content_type = :content_type, content_encoding = :content_encoding,
    content_disposition = :content_disposition, content_language = :content_language,
    cache_control = :cache_control, metadata = :metadata, event_based_hold = :event_based_hold,
    temporary_hold = :temporary_hold, custom_time = :custom_time,
    retention_mode = :retention_mode, retain_until_time = :retain_until_time,
    retain_until_sub_micro_nanos = :retain_until_sub_micro_nanos,
    temporary_hold_released = :temporary_hold_released,
    event_based_hold_released = :event_based_hold_released,
    event_based_hold_release_time = :event_based_hold_release_time
    WHERE bucket = :bucket AND name = :name AND generation = :generation";

/// Shared selection preserves protocol conditions and access.
pub(super) fn open_selected(
    connection: &Connection,
    catalog: &Catalog,
    target: &ObjectTarget,
    conditions: ObjectConditions,
    access: &BucketAccess,
) -> Result<(ObjectRecord, ObjectReader), ObjectError> {
    let snapshot = sql::read_snapshot(connection)?;
    open_selected_in(&snapshot, catalog, target, conditions, access)
}

pub(super) fn open_selected_in(
    connection: &Connection,
    catalog: &Catalog,
    target: &ObjectTarget,
    conditions: ObjectConditions,
    access: &BucketAccess,
) -> Result<(ObjectRecord, ObjectReader), ObjectError> {
    let Selected {
        record,
        publicly_readable,
        blob,
    } = select_in(connection, target, conditions, access)?;
    // On the serialized path this cannot race a delete or overwrite. On a pooled reader the blob
    // may already be gone, and the failed open sends the read to the serialized path.
    let file = catalog.0.storage.backend.open(&blob)?;
    let remaining = record.size;
    Ok((
        record,
        ObjectReader {
            file,
            remaining,
            position: 0,
            head: None,
            publicly_readable,
        },
    ))
}

/// The generation a read selected, with whether an anonymous caller could read it.
pub(super) struct Selected {
    pub(super) record: ObjectRecord,
    pub(super) publicly_readable: bool,
    blob: BlobId,
}

/// The one selection of every read, so that a response with data and one without pick the
/// same generation and caching scope.
fn select_in(
    connection: &Connection,
    target: &ObjectTarget,
    conditions: ObjectConditions,
    access: &BucketAccess,
) -> Result<Selected, ObjectError> {
    let key = target.key();
    let view = bucket_view(connection, key.bucket().into_inner())?;
    let StoredObject { record, blob } = view.selected(
        connection,
        key,
        target.generation,
        conditions,
        RequestKind::Read,
        access,
    )?;
    let publicly_readable = view.publicly_readable(connection, key, record.generation.get())?;
    Ok(Selected {
        record,
        publicly_readable,
        blob,
    })
}

/// Selects a generation as [`open_selected`] does, without opening its data. A response made of
/// metadata alone, such as an XML HEAD, does not depend on the blob, so it answers even when the
/// blob is unreadable.
pub(super) fn select_metadata(
    connection: &Connection,
    target: &ObjectTarget,
    conditions: ObjectConditions,
    access: &BucketAccess,
) -> Result<Selected, ObjectError> {
    let snapshot = sql::read_snapshot(connection)?;
    select_in(&snapshot, target, conditions, access)
}

impl BucketView<'_> {
    /// Whether an anonymous caller could read this generation, which decides the response's
    /// caching headers. The read cache keeps the answer, so a repeated download does not decode
    /// the policy and the ACL again.
    fn publicly_readable(
        &self,
        connection: &Connection,
        key: ObjectKey<'_>,
        generation: i64,
    ) -> Result<bool, ObjectError> {
        Ok(self
            .policy(connection)?
            .allows(None, crate::auth::OBJECTS_GET, self.public_access)
            || self.object_granted(
                connection,
                key,
                generation,
                &BucketAccess::Policy {
                    identity: None,
                    permission: crate::auth::Permission::ObjectsGet,
                    project: None,
                },
            )?)
    }
}

/// Shared selection preserves protocol conditions and access.
pub(super) fn delete_selected(
    connection: &mut Connection,
    clock: &dyn crate::clock::Clock,
    target: &ObjectTarget,
    conditions: ObjectConditions,
    access: &BucketAccess,
) -> Result<(Journaled, Result<Retired, ObjectError>), ObjectError> {
    let transaction = sql::immediate(connection)?;
    let authority = BucketAuthority::load(&transaction, target.bucket.as_str(), access)?;
    let removed = super::soft_delete::purge_in_transaction(
        &transaction,
        target.bucket.as_str(),
        clock.now().try_into()?,
    )?;
    // A refused or partially executed delete must still leave the preceding purge committed.
    sql::exec(&transaction, "SAVEPOINT object_delete", [])?;
    let context = DeleteContext {
        now: clock.now(),
        conditions,
        access,
    };
    let result = match delete_authorized(&transaction, target, context, authority) {
        Ok(deleted) => Ok(deleted.retired),
        // SQLITE_FULL and some I/O errors can roll back the whole transaction.
        Err(error) if transaction.is_autocommit() => return Err(error),
        Err(error) => {
            if let Err(rollback) = sql::exec(&transaction, "ROLLBACK TO object_delete", []) {
                crate::diagnostics::emit_lazy(
                    crate::diagnostics::LogLevel::Warn,
                    crate::diagnostics::Event::ObjectDeleteRollbackFailed,
                    || serde_json::json!({"message": format!("rolling back failed delete ({error}): {rollback}")}),
                );
                return Err(error);
            }
            Err(error)
        }
    };
    super::soft_delete::commit_expiry(transaction)?;
    Ok((Journaled::for_rows(removed), result))
}

pub(super) struct Deleted {
    pub(super) retired: Retired,
    pub(super) retirement: Retirement,
}

#[derive(Clone, Copy)]
pub(super) struct DeleteContext<'a> {
    pub(super) now: std::time::SystemTime,
    pub(super) conditions: ObjectConditions,
    pub(super) access: &'a BucketAccess,
}

/// The caller owns the transaction, including any extra lifecycle protection checks.
pub(super) fn delete_in_transaction(
    transaction: &sql::WriteTx<'_>,
    target: &ObjectTarget,
    context: DeleteContext<'_>,
) -> Result<Deleted, ObjectError> {
    let authority = BucketAuthority::load(transaction, target.bucket.as_str(), context.access)?;
    delete_authorized(transaction, target, context, authority)
}

fn delete_authorized(
    transaction: &sql::WriteTx<'_>,
    target: &ObjectTarget,
    context: DeleteContext<'_>,
    authority: BucketAuthority<'_>,
) -> Result<Deleted, ObjectError> {
    let DeleteContext {
        now,
        conditions,
        access,
    } = context;
    let stored = match &authority.publication {
        Ok(publication) => {
            publication.lookup_generation(transaction, target.key(), target.generation)?
        }
        Err(_) => lookup_generation(transaction, target.key(), target.generation)?,
    }
    .ok_or(ObjectError::ObjectNotFound)?;
    check_conditions(Some(&stored.record), conditions, RequestKind::Mutation)?;
    let publication = authority.publication?;
    let record = &stored.record;
    // Deleting a live version in a versioned bucket only makes it noncurrent.
    let retirement = if publication.versioning == Versioning::Enabled && target.generation.is_none()
    {
        Retirement::Noncurrent
    } else {
        Retirement::Removed
    };
    if retirement == Retirement::Noncurrent {
        record.check_policy_and_holds(now)?;
    } else {
        record.check_retention(now)?;
    }
    let retired = retire_previous(
        transaction,
        Some(&stored),
        retirement,
        &publication,
        RetirementContext {
            micros: unix_micros(now)?,
            replacement: None,
            notification_mode: NotificationMode::for_access(access),
        },
    )?;
    Ok(Deleted {
        retired,
        retirement,
    })
}

pub(super) use crate::storage::failure::object_unavailable;

/// Resolves the bucket and re-validates `access` against the owning project observed on the
/// same connection, before any object state is read or changed.
///
/// Returns the bucket's storage class. A missing bucket is reported before authorization,
/// matching the adapter's missing-bucket rule.
pub(super) fn authorized_bucket(
    connection: &Connection,
    bucket: &str,
    access: &BucketAccess,
) -> Result<StorageClass, ObjectError> {
    let view = bucket_view(connection, bucket)?;
    view.check_access(connection, access)?;
    Ok(view.storage_class)
}

/// [`authorized_bucket`] for a write that may replace a live object, which returns whether the
/// caller may delete objects, as that replacement also requires.
pub(super) fn authorized_replacement<'a>(
    connection: &Connection,
    bucket: &'a str,
    access: &'a BucketAccess,
) -> Result<DeletePermission<'a>, ObjectError> {
    Ok(bucket_view(connection, bucket)?.check_replacement(connection, access)?)
}

/// The bucket a request names, as this connection's snapshot reads it. A missing bucket is
/// reported before authorization, matching the adapter's missing-bucket rule.
pub(super) fn bucket_view<'a>(
    connection: &Connection,
    bucket: &'a str,
) -> Result<BucketView<'a>, ObjectError> {
    BucketView::load(connection, bucket)?.ok_or(ObjectError::BucketNotFound)
}

pub(super) fn lookup(
    connection: &Connection,
    key: ObjectKey<'_>,
) -> Result<Option<StoredObject>, ObjectError> {
    sql::row(
        connection,
        SELECT_LIVE_OBJECT,
        params![key.bucket(), key.name()],
        read_object,
    )
    .optional()
    .map_err(object_unavailable)
}

pub(super) fn selected(
    connection: &Connection,
    key: ObjectKey<'_>,
    generation: Option<i64>,
    conditions: ObjectConditions,
    request: RequestKind,
    access: &BucketAccess,
) -> Result<StoredObject, ObjectError> {
    bucket_view(connection, key.bucket().into_inner())?
        .selected(connection, key, generation, conditions, request, access)
}

impl BucketView<'_> {
    /// [`selected`] in this bucket.
    pub(super) fn selected(
        &self,
        connection: &Connection,
        key: ObjectKey<'_>,
        generation: Option<i64>,
        conditions: ObjectConditions,
        request: RequestKind,
        access: &BucketAccess,
    ) -> Result<StoredObject, ObjectError> {
        let object_acl = self.object_acl_authority(connection, access)?;
        let record = lookup_at_period(connection, key, generation, self.retention_period)?;
        if let Some(check) = object_acl {
            let granted = record
                .as_ref()
                .map(|stored| {
                    self.object_granted(
                        connection,
                        key,
                        stored.record.generation.get(),
                        check.access,
                    )
                })
                .transpose()?
                .unwrap_or(false);
            if !granted {
                return Err(check.refusal());
            }
        }
        let stored = record.ok_or(ObjectError::ObjectNotFound)?;
        check_conditions(Some(&stored.record), conditions, request)?;
        Ok(stored)
    }

    pub(super) fn object_acl_authority<'a>(
        &self,
        connection: &Connection,
        access: &'a BucketAccess,
    ) -> Result<Option<ObjectAclCheck<'a>>, ObjectError> {
        match self.check_access(connection, access) {
            Ok(_) => Ok(None),
            Err(CatalogError::Denied(denied)) if object_acls_can_grant(access) => {
                Ok(Some(ObjectAclCheck { access, denied }))
            }
            Err(error) => Err(error.into()),
        }
    }
}

// The bucket's retention period is bound as the last parameter, for a caller that read the
// bucket row in the same snapshot; the forms above look it up for each row.
const SELECT_LIVE_OBJECT_AT_PERIOD: &str = concat!(
    "SELECT ",
    object_columns!("?3 * 1000000"),
    " FROM objects WHERE bucket = ?1 AND name = ?2 AND time_deleted IS NULL"
);
const SELECT_OBJECT_GENERATION_AT_PERIOD: &str = concat!(
    "SELECT ",
    object_columns!("?4 * 1000000"),
    " FROM objects WHERE bucket = ?1 AND name = ?2 AND generation = ?3 AND soft_delete_time IS NULL"
);

/// The live version, or the given generation, projected with the bucket's `retention_period`.
pub(super) fn lookup_at_period(
    connection: &Connection,
    key: ObjectKey<'_>,
    generation: Option<i64>,
    retention_period: Option<u64>,
) -> Result<Option<StoredObject>, ObjectError> {
    let (bucket, name) = key.parts();
    let stored = match generation {
        Some(generation) => sql::row(
            connection,
            SELECT_OBJECT_GENERATION_AT_PERIOD,
            params![bucket, name, generation, retention_period],
            read_object,
        ),
        None => sql::row(
            connection,
            SELECT_LIVE_OBJECT_AT_PERIOD,
            params![bucket, name, retention_period],
            read_object,
        ),
    };
    Ok(stored.optional()?)
}

fn lookup_generation(
    connection: &Connection,
    key: ObjectKey<'_>,
    generation: Option<i64>,
) -> Result<Option<StoredObject>, ObjectError> {
    let (bucket, name) = key.parts();
    match generation {
        Some(generation) => Ok(sql::row(
            connection,
            SELECT_OBJECT_GENERATION,
            params![bucket, name, generation],
            read_object,
        )
        .optional()?),
        None => lookup(connection, key),
    }
}

/// A caller the bucket refused an object permission, whose object ACL may still grant it.
pub(super) struct ObjectAclCheck<'a> {
    pub(super) access: &'a BucketAccess,
    /// The bucket's refusal, which stands when the object ACL grants nothing either.
    denied: Box<crate::auth::Denied>,
}

impl ObjectAclCheck<'_> {
    pub(super) fn refusal(self) -> ObjectError {
        ObjectError::Denied(self.denied)
    }
}

pub(super) fn object_acl_authority<'a>(
    connection: &Connection,
    bucket: &str,
    access: &'a BucketAccess,
) -> Result<Option<ObjectAclCheck<'a>>, ObjectError> {
    bucket_view(connection, bucket)?.object_acl_authority(connection, access)
}

/// Whether object ACLs can grant the permission a policy caller needs.
fn object_acls_can_grant(access: &BucketAccess) -> bool {
    let BucketAccess::Policy { permission, .. } = access else {
        return false;
    };
    crate::acl::object_permission(*permission)
}

/// Rechecks a pinned source without selecting a newer generation.
pub(super) fn authorize_generation(
    connection: &Connection,
    key: ObjectKey<'_>,
    generation: i64,
    access: &BucketAccess,
) -> Result<(), ObjectError> {
    let view = bucket_view(connection, key.bucket().into_inner())?;
    if let Some(check) = view.object_acl_authority(connection, access)?
        && !view.object_granted(connection, key, generation, check.access)?
    {
        return Err(check.refusal());
    }
    Ok(())
}

pub(super) fn check_upload_destination(
    connection: &Connection,
    key: ObjectKey<'_>,
    conditions: ObjectConditions,
    access: &BucketAccess,
    now: std::time::SystemTime,
) -> Result<Option<StoredObject>, ObjectError> {
    let bucket = key.bucket().into_inner();
    let view = bucket_view(connection, bucket)?;
    let permission = view.check_replacement(connection, access)?;
    let previous = lookup_at_period(connection, key, None, view.retention_period)?;
    check_publication(previous.as_ref(), conditions, permission, now)?;
    Ok(previous)
}

/// Preconditions are evaluated first: a failing precondition means nothing would be replaced.
pub(super) fn check_publication(
    previous: Option<&StoredObject>,
    conditions: ObjectConditions,
    delete_permission: DeletePermission<'_>,
    now: std::time::SystemTime,
) -> Result<(), ObjectError> {
    check_conditions(
        previous.map(|stored| &stored.record),
        conditions,
        RequestKind::Mutation,
    )?;
    if previous.is_some()
        && let Some(refusal) = delete_permission.overwrite_refusal()
    {
        return Err(refusal);
    }
    // Object retention depends on versioning; publish_in_transaction checks it with
    // check_replaceable.
    if let Some(stored) = previous {
        stored.record.check_policy_and_holds(now)?;
    }
    Ok(())
}

/// Whether a new live generation may replace `previous` at `now`: no hold or bucket retention
/// policy protects it, and where no versioning keeps the replaced generation as noncurrent, its
/// own retention period has passed. Publication refuses a replacement with this, and a seed
/// replay decides with it before publishing, so that what the replay predicts is the refusal
/// publication meets.
pub(super) fn check_replaceable(
    previous: &ObjectRecord,
    versioning: Versioning,
    now: std::time::SystemTime,
) -> Result<(), ObjectError> {
    previous.check_policy_and_holds(now)?;
    match versioning {
        Versioning::Disabled => previous.check_object_retention(now),
        Versioning::Enabled => Ok(()),
    }
}

pub(super) fn skip_same(
    mode: super::admin::PublishMode,
    previous: Option<&StoredObject>,
    size: u64,
    md5: [u8; 16],
    crc32c: u32,
) -> bool {
    matches!(
        mode,
        super::admin::PublishMode::SkipIfSameHash
            | super::admin::PublishMode::InheritAndSkipIfSameHash
    ) && previous.is_some_and(|StoredObject { record, .. }| {
        record.size == size && record.md5 == md5 && record.crc32c == crc32c
    })
}

pub(super) fn inherit_metadata(
    mode: super::admin::PublishMode,
    previous: Option<&StoredObject>,
    record: &mut ObjectRecord,
) {
    if matches!(
        mode,
        super::admin::PublishMode::InheritFromReplaced
            | super::admin::PublishMode::InheritAndSkipIfSameHash
    ) && let Some(StoredObject {
        record: previous, ..
    }) = previous
    {
        record.content_type.clone_from(&previous.content_type);
        record
            .content_encoding
            .clone_from(&previous.content_encoding);
        record
            .content_disposition
            .clone_from(&previous.content_disposition);
        record
            .content_language
            .clone_from(&previous.content_language);
        record.cache_control.clone_from(&previous.cache_control);
        record.metadata.clone_from(&previous.metadata);
    }
}

pub(super) fn check_conditions(
    record: Option<&ObjectRecord>,
    conditions: ObjectConditions,
    request: RequestKind,
) -> Result<(), ObjectError> {
    let generation = record.map_or(0, |record| record.generation.get());
    let metageneration = record.map(|record| record.metageneration.get());
    if conditions
        .if_generation_match
        .is_some_and(|value| value != generation)
        || conditions
            .if_metageneration_match
            .is_some_and(|value| Some(value) != metageneration)
    {
        return Err(ObjectError::PreconditionFailed);
    }
    if conditions
        .if_generation_not_match
        .is_some_and(|value| record.is_none() || value == generation)
        || conditions
            .if_metageneration_not_match
            .is_some_and(|value| metageneration.is_none() || Some(value) == metageneration)
    {
        return Err(match (request, record) {
            (RequestKind::Read, _) => ObjectError::NotModified,
            // A not-match on an absent object holds no current value to name.
            (RequestKind::Mutation, Some(_)) => ObjectError::WriteNotModified,
            (RequestKind::CopySource, Some(_)) => ObjectError::SourceNotModified,
            (RequestKind::Mutation | RequestKind::CopySource, None) | (RequestKind::Write, _) => {
                ObjectError::PreconditionFailed
            }
        });
    }
    Ok(())
}

/// Decodes a row selected with `object_columns!`.
pub(super) fn read_object(row: &Row<'_>) -> rusqlite::Result<StoredObject> {
    use ObjectColumn as C;
    let md5 = sql::fixed_blob(row, C::Md5.index(), "invalid MD5 length")?;
    Ok(StoredObject {
        record: ObjectRecord {
            bucket: row.get(C::Bucket.index())?,
            name: row.get(C::Name.index())?,
            generation: row.get(C::Generation.index())?,
            metageneration: row.get(C::Metageneration.index())?,
            owner: super::object_owner::read(row, C::Owner.index())?,
            content_type: row.get(C::ContentType.index())?,
            content_encoding: row.get(C::ContentEncoding.index())?,
            content_disposition: row.get(C::ContentDisposition.index())?,
            content_language: row.get(C::ContentLanguage.index())?,
            cache_control: row.get(C::CacheControl.index())?,
            metadata: row.get::<_, sql::Json<_>>(C::Metadata.index())?.0,
            size: row.get(C::Size.index())?,
            md5,
            md5_availability: super::md5_availability::read(row, C::Md5Available.index())?,
            crc32c: row.get(C::Crc32c.index())?,
            component_count: row.get(C::ComponentCount.index())?,
            storage_class: row.get(C::StorageClass.index())?,
            time_created: system_time_micros(row.get(C::TimeCreated.index())?)?,
            time_storage_class_updated: micros_column(row, C::TimeStorageClassUpdated.index())?,
            updated: system_time_micros(row.get(C::Updated.index())?)?,
            time_deleted: micros_column(row, C::TimeDeleted.index())?,
            event_based_hold: super::object_hold::read(
                row,
                C::EventBasedHold.index(),
                C::EventBasedHoldReleased.index(),
            )?,
            temporary_hold: super::object_hold::read(
                row,
                C::TemporaryHold.index(),
                C::TemporaryHoldReleased.index(),
            )?,
            event_based_hold_release_time: micros_column(
                row,
                C::EventBasedHoldReleaseTime.index(),
            )?,
            custom_time: row.get(C::CustomTime.index())?,
            retention_expiration_time: micros_column(row, C::RetentionExpiration.index())?,
            soft_delete_time: micros_column(row, C::SoftDeleteTime.index())?,
            hard_delete_time: micros_column(row, C::HardDeleteTime.index())?,
            retention: retention::read(
                row,
                retention::Columns {
                    mode: C::RetentionMode.index(),
                    until: C::RetainUntilTime.index(),
                    sub_micro: C::RetainUntilSubMicroNanos.index(),
                },
            )?,
            customer_key_sha256: super::customer_keys::read(row, C::CustomerKeySha256.index())?,
        },
        blob: row.get(C::BlobId.index())?,
    })
}
