use super::{Catalog, UploadGuard, objects, unix_micros};
use crate::storage::catalog::{Incarnation, bucket_incarnation, connection::SerializedRead, sql};
use crate::{
    bucket::{BucketAccess, CatalogError},
    object::{ObjectConditions, ObjectError, ObjectKey, ObjectRecord},
};
use ring::digest::{SHA256, digest};
use rusqlite::{Connection, OptionalExtension, params};
use std::sync::{Arc, OnceLock};

mod fingerprint;
pub(super) use fingerprint::{UploadFingerprint, copy_fingerprint};

/// The ACL a replayable upload's first response recorded. The publication transaction that
/// stores or replays the completion records it; the request reads it once the upload returned.
#[derive(Clone, Default)]
pub(crate) struct UploadAclSnapshot(Arc<OnceLock<Option<super::acl::ObjectAclSnapshot>>>);

impl UploadAclSnapshot {
    /// The first recording wins: a store and a replay of one upload describe the same completion.
    fn record(&self, snapshot: Option<super::acl::ObjectAclSnapshot>) {
        let _ = self.0.set(snapshot);
    }

    /// The recorded ACL, `None` when the first response carried none. Fails before the upload
    /// has completed or replayed, which a finished handler never sees.
    pub(crate) fn recorded(&self) -> Result<Option<&super::acl::ObjectAclSnapshot>, ObjectError> {
        self.0
            .get()
            .map(Option::as_ref)
            .ok_or_else(|| ObjectError::Unavailable("Missing upload replay snapshot".into()))
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
struct Completion {
    record: ObjectRecord,
    acl: Option<Vec<crate::acl::AclEntry>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    source: Option<CopySource>,
}

fn decode_completion(stored: &str, index: usize) -> rusqlite::Result<Completion> {
    let conversion = |error| sql::conversion_error(index, rusqlite::types::Type::Text, error);
    let completion: Completion = serde_json::from_str(stored).map_err(conversion)?;
    for entry in completion.acl.iter().flatten() {
        crate::acl::check_role(crate::acl::AclKind::Object, entry.role)
            .map_err(|error| sql::conversion_error(index, rusqlite::types::Type::Text, error))?;
    }
    Ok(completion)
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(super) struct CopySource {
    bucket: String,
    name: String,
    generation: i64,
}

impl CopySource {
    fn key(&self) -> ObjectKey<'_> {
        ObjectKey::from_parts_unchecked(&self.bucket, &self.name)
    }
}

/// How many completions a retry can get back. This is a window over recent uploads, not a quota:
/// a full table makes room by dropping its oldest record, see [`make_room`].
const CAPACITY: i64 = 4096;
pub(super) const LIFETIME_MICROS: i64 = 600_000_000;
pub(super) const SCHEMA: &str = "CREATE TABLE upload_replays (
    token BLOB PRIMARY KEY CHECK(length(token) = 32),
    request BLOB NOT NULL CHECK(length(request) = 32),
    incarnation TEXT NOT NULL CHECK(length(incarnation) = 32),
    created INTEGER NOT NULL,
    deadline INTEGER NOT NULL CHECK(deadline = created + 600000000),
    fingerprint BLOB NOT NULL CHECK(length(fingerprint) = 32),
    completion TEXT NOT NULL CHECK(length(CAST(completion AS BLOB)) <= 65536)
) WITHOUT ROWID;
CREATE INDEX upload_replays_deadline ON upload_replays(deadline, token);
PRAGMA user_version = 35;";

/// The client's idempotency token and the exact request it binds; without a token the
/// request is not replayable.
#[derive(Clone, Copy)]
pub(crate) struct ReplayInvocation<'a> {
    pub(crate) token: Option<&'a str>,
    pub(crate) request: &'a str,
}

/// The bucket a replayable copy reads from and the authority that reads it.
#[derive(Clone, Copy)]
pub(crate) struct CopyReplaySource<'a> {
    pub(crate) bucket: &'a str,
    pub(crate) name: &'a str,
    pub(crate) generation: Option<i64>,
    pub(crate) access: &'a BucketAccess,
}

impl<'a> CopyReplaySource<'a> {
    fn key(self) -> ObjectKey<'a> {
        ObjectKey::from_parts_unchecked(self.bucket, self.name)
    }
}

pub(super) fn validate(connection: &Connection) -> Result<(), CatalogError> {
    let mut statement =
        connection.prepare_cached("SELECT completion FROM upload_replays ORDER BY token")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let completion: String = row.get(0)?;
        decode_completion(&completion, 0)?;
    }
    Ok(())
}

fn hash(bytes: &[u8]) -> Result<[u8; 32], ObjectError> {
    digest(&SHA256, bytes)
        .as_ref()
        .try_into()
        .map_err(objects::object_unavailable)
}

/// The caller identity a replay token binds; its label and principal are hashed into the
/// stored request.
#[derive(Clone, Copy)]
enum ReplayProfile<'a> {
    Permissive,
    StrictAnonymous,
    StrictPrincipal(&'a str),
}

impl<'a> ReplayProfile<'a> {
    /// `None` for administrative access, which cannot replay.
    fn of(access: &'a BucketAccess) -> Option<Self> {
        match access {
            BucketAccess::Permissive => Some(Self::Permissive),
            BucketAccess::Policy { identity: None, .. } => Some(Self::StrictAnonymous),
            BucketAccess::Policy {
                identity: Some(identity),
                ..
            } => Some(Self::StrictPrincipal(identity.id())),
            BucketAccess::Admin(_) => None,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Permissive => "permissive",
            Self::StrictAnonymous => "strict-anonymous",
            Self::StrictPrincipal(_) => "strict-principal",
        }
    }

    fn principal(self) -> Option<&'a str> {
        match self {
            Self::Permissive | Self::StrictAnonymous => None,
            Self::StrictPrincipal(principal) => Some(principal),
        }
    }
}

/// The stored digest of a replayable request and the caller identity it binds.
fn replay_request(request: &str, access: &BucketAccess) -> Result<[u8; 32], ObjectError> {
    let profile = ReplayProfile::of(access).ok_or(ObjectError::Forbidden)?;
    hash(
        serde_json::to_vec(&(request, profile.label(), profile.principal()))
            .map_err(objects::object_unavailable)?
            .as_slice(),
    )
}

fn invalid() -> ObjectError {
    ObjectError::InvalidFixedMetadata("Idempotency token was reused for a different upload".into())
}

#[derive(Clone)]
pub(super) struct UploadReplay {
    token: [u8; 32],
    request: [u8; 32],
    incarnation: Incarnation,
    snapshot: UploadAclSnapshot,
    principals: Option<super::principals::Profile>,
}

/// A copy's replay binding before its source version is resolved.
#[derive(Clone)]
pub(crate) struct CopyReplay {
    replay: UploadReplay,
    fingerprint: [u8; 32],
    source_bucket: String,
    source_name: String,
    source_incarnation: Incarnation,
    source_access: BucketAccess,
    destination_bucket: String,
    destination_access: BucketAccess,
}

/// The binding once the copy's source version is known, which is what a publication records.
pub(crate) struct BoundCopyReplay {
    replay: CopyReplay,
    source_generation: i64,
}

impl CopyReplay {
    pub(crate) fn bind_source(self, source: &ObjectRecord) -> BoundCopyReplay {
        BoundCopyReplay {
            replay: self,
            source_generation: source.generation.get(),
        }
    }

    pub(crate) fn acl_snapshot(&self) -> UploadAclSnapshot {
        self.replay.snapshot.clone()
    }

    pub(super) fn cached(
        &self,
        connection: &Connection,
        now: i64,
    ) -> Result<Option<ObjectRecord>, ObjectError> {
        objects::authorized_bucket(
            connection,
            &self.destination_bucket,
            &self.destination_access,
        )?;
        self.replay
            .check_incarnation(connection, &self.destination_bucket)?;
        let incarnation = bucket_incarnation(connection, &self.source_bucket)
            .optional()?
            .ok_or(ObjectError::PreconditionFailed)?;
        if incarnation != self.source_incarnation {
            return Err(ObjectError::PreconditionFailed);
        }
        let cached = self.replay.cached(connection, now)?;
        let Some((_, completion)) = cached else {
            return Ok(None);
        };
        match completion.source {
            Some(source)
                if source.bucket == self.source_bucket && source.name == self.source_name =>
            {
                objects::authorize_generation(
                    connection,
                    source.key(),
                    source.generation,
                    &self.source_access,
                )?;
            }
            _ => {
                objects::authorized_bucket(connection, &self.source_bucket, &self.source_access)?;
            }
        }
        self.replay.replay(connection, now, &self.fingerprint)
    }
}

impl BoundCopyReplay {
    pub(super) fn cached(
        &self,
        connection: &Connection,
        now: i64,
    ) -> Result<Option<ObjectRecord>, ObjectError> {
        self.replay.cached(connection, now)
    }

    pub(super) fn store(
        &self,
        connection: &sql::WriteTx<'_>,
        now: i64,
        record: &ObjectRecord,
    ) -> Result<(), ObjectError> {
        let copy = &self.replay;
        copy.replay.store(
            connection,
            now,
            &copy.fingerprint,
            record,
            &copy.destination_access,
            Some(CopySource {
                bucket: copy.source_bucket.clone(),
                name: copy.source_name.clone(),
                generation: self.source_generation,
            }),
        )
    }
}

impl UploadReplay {
    fn cached(
        &self,
        connection: &Connection,
        now: i64,
    ) -> Result<Option<([u8; 32], Completion)>, ObjectError> {
        const SELECT_REPLAY: &str = "SELECT request, incarnation, fingerprint, completion FROM upload_replays WHERE token = ?1 AND deadline > ?2";
        let row = sql::row(connection, SELECT_REPLAY, params![self.token, now], |r| {
            Ok((
                r.get::<_, [u8; 32]>(0)?,
                r.get::<_, Incarnation>(1)?,
                r.get::<_, [u8; 32]>(2)?,
                r.get::<_, String>(3)?,
            ))
        })
        .optional()?;
        row.map(|(request, incarnation, fingerprint, completion)| {
            if request != self.request || incarnation != self.incarnation {
                return Err(invalid());
            }
            Ok((fingerprint, decode_completion(&completion, 3)?))
        })
        .transpose()
    }

    pub(super) fn replay(
        &self,
        connection: &Connection,
        now: i64,
        fingerprint: &[u8; 32],
    ) -> Result<Option<ObjectRecord>, ObjectError> {
        self.cached(connection, now)?
            .map(|(original, mut completion)| {
                if original != *fingerprint {
                    return Err(invalid());
                }
                if let Some(owner) = &mut completion.record.owner {
                    super::object_owner::canonicalize(owner, self.principals.as_ref());
                }
                let snapshot = completion.acl.map(|entries| {
                    super::acl::ObjectAclSnapshot::new(
                        &completion.record,
                        entries,
                        self.incarnation,
                    )
                });
                self.snapshot.record(snapshot);
                Ok(completion.record)
            })
            .transpose()
    }

    pub(super) fn store(
        &self,
        connection: &sql::WriteTx<'_>,
        now: i64,
        fingerprint: &[u8; 32],
        record: &ObjectRecord,
        access: &BucketAccess,
        source: Option<CopySource>,
    ) -> Result<(), ObjectError> {
        let acl_access = access.with_permission(crate::auth::Permission::ObjectsGetIam);
        let visible = match objects::authorize_generation(
            connection,
            record.key(),
            record.generation.get(),
            &acl_access,
        ) {
            Ok(_) => true,
            Err(error) if error.is_refusal() => false,
            Err(error) => return Err(error),
        };
        let (uniform, project): (bool, String) = sql::row(
            connection,
            "SELECT uniform_bucket_level_access_locked_time IS NOT NULL, project FROM buckets WHERE name = ?1",
            [&record.bucket],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        let acl = if visible && !uniform {
            let entries: Option<String> = sql::optional_scalar(
                connection,
                "SELECT entries FROM acl_object_entries WHERE bucket = ?1 AND name = ?2 AND generation = ?3",
                params![record.bucket, record.name, record.generation],
            )?;
            Some(
                entries
                    .map(|v| {
                        super::acl::decode(&v, crate::acl::AclKind::Object)
                            .map_err(ObjectError::from)
                    })
                    .transpose()?
                    .unwrap_or_else(|| crate::acl::project_private(&project)),
            )
        } else {
            None
        };
        let completion = serde_json::to_string(&Completion {
            record: record.clone(),
            acl: acl.clone(),
            source,
        })
        .map_err(objects::object_unavailable)?;
        if completion.len() > super::MAX_STORED_DOCUMENT_BYTES {
            return Err(ObjectError::InvalidFixedMetadata(format!(
                "Object metadata and ACL exceed the {} KiB kept to replay this upload's response; shorten them.",
                super::MAX_STORED_DOCUMENT_BYTES / 1024
            )));
        }
        let deadline = now
            .checked_add(LIFETIME_MICROS)
            .ok_or_else(|| objects::object_unavailable("upload replay deadline overflow"))?;
        sql::exec(
            connection,
            "INSERT INTO upload_replays VALUES (?1,?2,?3,?4,?5,?6,?7)",
            params![
                self.token,
                self.request,
                self.incarnation,
                now,
                deadline,
                fingerprint,
                completion
            ],
        )?;
        let snapshot = acl
            .map(|entries| super::acl::ObjectAclSnapshot::new(record, entries, self.incarnation));
        self.snapshot.record(snapshot);
        Ok(())
    }

    pub(super) fn check_incarnation(
        &self,
        connection: &Connection,
        bucket: &str,
    ) -> Result<(), ObjectError> {
        let incarnation = bucket_incarnation(connection, bucket)?;
        if incarnation != self.incarnation {
            return Err(ObjectError::PreconditionFailed);
        }
        Ok(())
    }
}

/// Makes room for one more completion, in the publishing transaction, so a rejected upload drops
/// nothing. Only finished uploads have a record (the bound request lives in the upload's guard
/// until its record commits), so this never touches an upload in progress. A retry that finds
/// its record gone publishes again, exactly as it does after the record's lifetime.
pub(super) fn make_room(connection: &sql::WriteTx<'_>, now: i64) -> Result<(), ObjectError> {
    sql::exec(
        connection,
        "DELETE FROM upload_replays WHERE deadline <= ?1",
        [now],
    )?;
    sql::exec(
        connection,
        "DELETE FROM upload_replays WHERE token IN (SELECT token FROM upload_replays ORDER BY deadline, token LIMIT max((SELECT count(*) FROM upload_replays) + 1 - ?1, 0))",
        [CAPACITY],
    )?;
    Ok(())
}

fn copy_source_generation(
    connection: &Connection,
    source: CopyReplaySource<'_>,
    token: &[u8; 32],
    now: i64,
) -> Result<Option<i64>, ObjectError> {
    let Some(check) = objects::object_acl_authority(connection, source.bucket, source.access)?
    else {
        return Ok(source.generation);
    };
    let stored: Option<String> = sql::optional_scalar(
        connection,
        "SELECT completion FROM upload_replays WHERE token=?1 AND deadline>?2",
        params![token, now],
    )?;
    let generation = match stored {
        Some(stored) => {
            let completion = decode_completion(&stored, 0)?;
            match completion.source {
                Some(original)
                    if original.bucket == source.bucket && original.name == source.name =>
                {
                    original.generation
                }
                _ => return Err(check.refusal()),
            }
        }
        None => match source.generation {
            Some(generation) => generation,
            None => match objects::lookup(connection, source.key())? {
                Some(stored) => stored.record.generation.get(),
                None => return Err(check.refusal()),
            },
        },
    };
    objects::authorize_generation(connection, source.key(), generation, source.access)?;
    Ok(Some(generation))
}

impl Catalog {
    /// Copy replay binds both resource authorities and the exact invocation.
    pub(crate) async fn prepare_copy_replay(
        &self,
        bucket: &str,
        name: &str,
        conditions: ObjectConditions,
        access: &BucketAccess,
        source: CopyReplaySource<'_>,
        invocation: ReplayInvocation<'_>,
    ) -> Result<Option<CopyReplay>, ObjectError> {
        let Some(raw_token) = invocation.token else {
            return Ok(None);
        };
        let source_bucket = source.bucket.to_owned();
        let source_name = source.name.to_owned();
        let source_requested_generation = source.generation;
        let source_access = source.access.clone();
        let source_query = source_bucket.clone();
        let source_object = source_name.clone();
        let source_authority = source_access.clone();
        let token = hash(raw_token.as_bytes())?;
        let now = unix_micros(self.0.policy.clock.now())?;
        let source_incarnation: Incarnation = self
            .run(move |connection| {
                let transaction = sql::read_snapshot(connection)?;
                // The copy binds its source version once it resolves the source. Here the
                // caller must be able to read the version a stored completion names.
                copy_source_generation(
                    &transaction,
                    CopyReplaySource {
                        bucket: &source_query,
                        name: &source_object,
                        generation: source_requested_generation,
                        access: &source_authority,
                    },
                    &token,
                    now,
                )?;
                Ok::<_, ObjectError>(bucket_incarnation(&transaction, &source_query)?)
            })
            .await?;
        let request = serde_json::to_string(&(invocation.request, &source_incarnation))
            .map_err(objects::object_unavailable)?;
        // No lease is held here, so an exclusive job may have started since the job above;
        // admission waits for it to finish.
        let _admission = self.wait_object_upload().await?;
        let replay = self
            .bind_upload_replay(
                bucket,
                UploadCheck::Object { name, conditions },
                access,
                raw_token,
                &request,
                None,
            )
            .await?;
        Ok(Some(CopyReplay {
            replay,
            fingerprint: copy_fingerprint(&request)?,
            source_bucket,
            source_name,
            source_incarnation,
            source_access,
            destination_bucket: bucket.to_owned(),
            destination_access: access.clone(),
        }))
    }

    pub(crate) async fn copy_replay_record(
        &self,
        replay: &CopyReplay,
    ) -> Result<Option<ObjectRecord>, ObjectError> {
        let replay = replay.clone();
        let clock = self.0.policy.clock.clone();
        self.run(move |connection| {
            let transaction = sql::read_snapshot(connection)?;
            replay.cached(&transaction, unix_micros(clock.now())?)
        })
        .await
    }

    /// Upload advisory checks also bind the invocation and its admission permit.
    pub(crate) async fn check_upload_replay(
        &self,
        bucket: &str,
        check: UploadCheck<'_>,
        access: &BucketAccess,
        invocation: ReplayInvocation<'_>,
        permit: &mut UploadGuard,
    ) -> Result<(), ObjectError> {
        let ReplayInvocation { token, request } = invocation;
        let Some(token) = token else {
            return match check {
                UploadCheck::Bucket => self.check_upload_bucket(bucket, access).await,
                UploadCheck::Object { name, conditions } => {
                    self.check_upload(
                        ObjectKey::from_parts_unchecked(bucket, name),
                        conditions,
                        access,
                    )
                    .await
                }
            };
        };
        let expected_incarnation = permit.replay.as_ref().map(|replay| replay.incarnation);
        let replay = self
            .bind_upload_replay(bucket, check, access, token, request, expected_incarnation)
            .await?;
        permit.replay = Some(replay);
        Ok(())
    }

    /// The advisory check of an upload whose object name is not known yet.
    async fn check_upload_bucket(
        &self,
        bucket: &str,
        access: &BucketAccess,
    ) -> Result<(), ObjectError> {
        let bucket = bucket.to_owned();
        let access = access.clone();
        self.run_serialized_read(SerializedRead::AdvisoryUpload, move |connection| {
            let snapshot = sql::read_snapshot(connection)?;
            objects::authorized_bucket(&snapshot, &bucket, &access).map(|_| ())
        })
        .await
    }

    /// Checks the upload and binds `token` and `request` to it. A stored completion for the
    /// token stands in for the object check: the replay returns it instead of publishing.
    async fn bind_upload_replay(
        &self,
        bucket: &str,
        check: UploadCheck<'_>,
        access: &BucketAccess,
        token: &str,
        request: &str,
        expected_incarnation: Option<Incarnation>,
    ) -> Result<UploadReplay, ObjectError> {
        let bucket = bucket.to_owned();
        let object = match check {
            UploadCheck::Bucket => None,
            UploadCheck::Object { name, conditions } => Some((name.to_owned(), conditions)),
        };
        let access = access.clone();
        let token = hash(token.as_bytes())?;
        let request = replay_request(request, &access)?;
        let clock = self.0.policy.clock.clone();
        let principals = self.0.policy.principals.clone();
        self.run_serialized_read(SerializedRead::AdvisoryUpload, move |connection| {
            let snapshot = sql::read_snapshot(connection)?;
            let view = objects::bucket_view(&snapshot, &bucket)?;
            let delete_permission = view.check_replacement(&snapshot, &access)?;
            let incarnation = bucket_incarnation(&snapshot, &bucket)?;
            if expected_incarnation
                .as_ref()
                .is_some_and(|expected| expected != &incarnation)
            {
                return Err(ObjectError::PreconditionFailed);
            }
            let replay = UploadReplay {
                token,
                request,
                incarnation,
                snapshot: UploadAclSnapshot::default(),
                principals,
            };
            let now = unix_micros(clock.now())?;
            if replay.cached(&snapshot, now)?.is_none()
                && let Some((name, conditions)) = &object
            {
                let previous = objects::lookup_at_period(
                    &snapshot,
                    ObjectKey::from_parts_unchecked(&bucket, name),
                    None,
                    view.retention_period,
                )?;
                objects::check_publication(
                    previous.as_ref(),
                    *conditions,
                    delete_permission,
                    clock.now(),
                )?;
            }
            Ok::<_, ObjectError>(replay)
        })
        .await
    }
}

/// What an upload's advisory check covers before its body arrives.
#[derive(Clone, Copy)]
pub(crate) enum UploadCheck<'a> {
    /// The object's name is not known yet: authorize the bucket only.
    Bucket,
    /// Authorize the bucket and check the named object against `conditions`.
    Object {
        name: &'a str,
        conditions: ObjectConditions,
    },
}

impl UploadGuard {
    pub(crate) fn replay_acl_snapshot(&self) -> Option<UploadAclSnapshot> {
        self.replay.as_ref().map(|r| r.snapshot.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::super::unavailable;
    use super::*;
    use crate::object::{MapPatch, ObjectMetadataUpdate, Patch};
    use std::collections::BTreeMap;

    /// Stored replay requests are compared after restarts and upgrades, so the digest of a
    /// request and its caller identity is fixed for each profile.
    #[test]
    fn replay_request_digest_is_stable() {
        let identity = crate::auth::Identity::from_upload_snapshot(
            &serde_json::json!({"id":"alice@example.test","projects":{}}),
        )
        .unwrap();
        let policy = |identity| BucketAccess::Policy {
            identity,
            permission: crate::auth::Permission::ObjectsCreate,
            project: None,
        };
        let request = r#"{"method":"POST"}"#;
        for (access, digest) in [
            (
                BucketAccess::Permissive,
                "e6c5f4e4a9f80952421b5720680fe3f0d4913919248322e42dfce70fb02d5c18",
            ),
            (
                policy(None),
                "cd42ff2972f592f2dde9442ea648a677922e87566169638de79aaee261f58293",
            ),
            (
                policy(Some(identity)),
                "c1039556e95964c24826b9d1d01d63f1286d955d6091c263b446ac5fe2edbf2d",
            ),
        ] {
            assert_eq!(
                crate::hashing::encode_lower(&replay_request(request, &access).unwrap()),
                digest
            );
        }
    }

    /// `upload_replays.completion` stores a whole `ObjectRecord`; a retry after an upgrade must
    /// still decode what an earlier release wrote, so its exact text is fixed.
    #[test]
    fn completion_documents_keep_their_stored_bytes() {
        use crate::storage::test_fixtures::{bare_object_record, populated_object_record};
        let bare = Completion {
            record: bare_object_record(),
            acl: None,
            source: None,
        };
        let populated = Completion {
            record: populated_object_record(),
            acl: Some(vec![crate::acl::AclEntry {
                entity: "allUsers".parse().unwrap(),
                role: crate::acl::AclRole::Reader,
            }]),
            source: Some(CopySource {
                bucket: "source-bucket".into(),
                name: "source.txt".into(),
                generation: 5,
            }),
        };
        for (completion, expected) in [(bare, BARE_COMPLETION), (populated, POPULATED_COMPLETION)] {
            let stored = serde_json::to_string(&completion).unwrap();
            assert_eq!(stored, expected);
            let decoded = decode_completion(expected, 0).unwrap();
            assert_eq!(decoded.record, completion.record);
            assert_eq!(decoded.acl, completion.acl);
            assert_eq!(
                decoded
                    .source
                    .map(|source| (source.bucket, source.name, source.generation)),
                completion
                    .source
                    .map(|source| (source.bucket, source.name, source.generation))
            );
        }
    }

    const BARE_COMPLETION: &str = r#"{"record":{"bucket":"bucket","name":"bare.txt","generation":1700000000123456,"metageneration":1,"owner":null,"content_type":"application/octet-stream","content_encoding":null,"content_disposition":null,"content_language":null,"cache_control":null,"metadata":{},"size":3,"md5":[1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1],"md5_availability":"Available","crc32c":7,"component_count":null,"storage_class":"STANDARD","time_created":{"secs_since_epoch":1700000000,"nanos_since_epoch":123456000},"time_storage_class_updated":null,"updated":{"secs_since_epoch":1700000000,"nanos_since_epoch":123456000},"time_deleted":null,"soft_delete_time":null,"hard_delete_time":null,"event_based_hold":null,"temporary_hold":null,"event_based_hold_release_time":null,"custom_time":null,"retention_expiration_time":null,"retention":null,"customer_key_sha256":null},"acl":null}"#;
    const POPULATED_COMPLETION: &str = r#"{"record":{"bucket":"bucket","name":"folder/full object.txt","generation":1700000000123456,"metageneration":3,"owner":{"kind":"Principal","id":"uploader","entity":"user-uploader@example.test"},"content_type":"text/plain","content_encoding":"gzip","content_disposition":"inline","content_language":"en","cache_control":"private","metadata":{"alpha":"one","beta":"two"},"size":11,"md5":[3,3,3,3,3,3,3,3,3,3,3,3,3,3,3,3],"md5_availability":"Unavailable","crc32c":123,"component_count":2,"storage_class":"NEARLINE","time_created":{"secs_since_epoch":1700000000,"nanos_since_epoch":123456000},"time_storage_class_updated":{"secs_since_epoch":1700000100,"nanos_since_epoch":1000},"updated":{"secs_since_epoch":1700000200,"nanos_since_epoch":2000},"time_deleted":{"secs_since_epoch":1700000300,"nanos_since_epoch":3000},"soft_delete_time":{"secs_since_epoch":1700000300,"nanos_since_epoch":3000},"hard_delete_time":{"secs_since_epoch":1700900300,"nanos_since_epoch":3000},"event_based_hold":true,"temporary_hold":false,"event_based_hold_release_time":{"secs_since_epoch":1700000250,"nanos_since_epoch":4000},"custom_time":"2026-01-02T03:04:05.123456789Z","retention_expiration_time":{"secs_since_epoch":1800000000,"nanos_since_epoch":5000},"retention":{"mode":"Locked","retain_until":{"secs":1900000000,"nanos":123456789}},"customer_key_sha256":[2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2]},"acl":[{"entity":"allUsers","role":"READER"}],"source":{"bucket":"source-bucket","name":"source.txt","generation":5}}"#;

    /// A replayable upload records its ACL once, and a handler can read it only afterwards.
    #[test]
    fn acl_snapshot_keeps_its_first_recording() {
        let acl = |generation| super::super::acl::ObjectAclSnapshot {
            bucket: "bucket".into(),
            name: "object".into(),
            generation,
            entries: Vec::new(),
            owner: None,
            incarnation: "00000000000000000000000000000001".parse().unwrap(),
        };
        let unset = UploadAclSnapshot::default();
        assert_eq!(
            unset.recorded().err(),
            Some(ObjectError::Unavailable(
                "Missing upload replay snapshot".into()
            ))
        );
        let without_acl = UploadAclSnapshot::default();
        let shared = without_acl.clone();
        shared.record(None);
        assert!(without_acl.recorded().unwrap().is_none());
        without_acl.record(Some(acl(1)));
        assert!(
            shared.recorded().unwrap().is_none(),
            "the first recording wins"
        );
        let with_acl = UploadAclSnapshot::default();
        with_acl.record(Some(acl(2)));
        with_acl.record(Some(acl(3)));
        with_acl.record(None);
        assert_eq!(
            with_acl.recorded().unwrap().map(|acl| acl.generation),
            Some(2)
        );
    }

    #[tokio::test]
    async fn copy_replay_reports_a_removed_source_bucket_as_a_precondition() {
        let catalog = Catalog::open_memory_for_server(
            1024,
            1024 * 1024,
            Arc::new(crate::clock::SystemClock),
            super::super::admin::LocalAdmin::Disabled,
        )
        .await
        .unwrap();
        for name in ["source", "destination"] {
            catalog
                .insert_bucket(crate::storage::test_fixtures::bucket(name, "project"))
                .await
                .unwrap();
        }
        let replay = catalog
            .prepare_copy_replay(
                "destination",
                "target",
                Default::default(),
                &BucketAccess::Permissive,
                CopyReplaySource {
                    bucket: "source",
                    name: "object",
                    generation: Some(1),
                    access: &BucketAccess::Permissive,
                },
                ReplayInvocation {
                    token: Some("invocation"),
                    request: "copy",
                },
            )
            .await
            .unwrap()
            .unwrap();
        catalog
            .run::<_, CatalogError>(|connection| {
                sql::exec_on_writer(
                    connection,
                    "DELETE FROM bucket_incarnations WHERE bucket='source'",
                    [],
                )?;
                sql::exec_on_writer(connection, "DELETE FROM buckets WHERE name='source'", [])?;
                Ok(())
            })
            .await
            .unwrap();
        assert_eq!(
            catalog.copy_replay_record(&replay).await,
            Err(ObjectError::PreconditionFailed)
        );
        catalog.close().await.unwrap();
    }

    /// A table of `rows` records, each with a later deadline than the one before.
    fn replay_table(rows: i64) -> Connection {
        let mut connection = Connection::open_in_memory().unwrap();
        connection
            .execute_batch("CREATE TABLE upload_replays(token INTEGER PRIMARY KEY, deadline INTEGER); CREATE INDEX upload_replays_deadline ON upload_replays(deadline, token);")
            .unwrap();
        sql::exec_on_writer(
            &mut connection,
            "WITH RECURSIVE ids(n) AS (VALUES(1) UNION ALL SELECT n + 1 FROM ids WHERE n < ?1) INSERT INTO upload_replays SELECT n, 100 + n FROM ids",
            [rows],
        )
        .unwrap();
        connection
    }

    fn oldest_and_count(connection: &Connection) -> (i64, i64) {
        sql::row(
            connection,
            "SELECT min(token), count(*) FROM upload_replays",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap()
    }

    #[test]
    fn making_room_drops_only_what_the_window_needs_oldest_first() {
        // One slot left: nothing goes.
        let mut spare = replay_table(CAPACITY - 1);
        let transaction = sql::immediate(&mut spare).unwrap();
        make_room(&transaction, 0).unwrap();
        transaction.commit().unwrap();
        assert_eq!(oldest_and_count(&spare), (1, CAPACITY - 1));
        // Full: exactly the oldest goes.
        let mut full = replay_table(CAPACITY);
        let transaction = sql::immediate(&mut full).unwrap();
        make_room(&transaction, 0).unwrap();
        transaction.commit().unwrap();
        assert_eq!(oldest_and_count(&full), (2, CAPACITY - 1));
        // A catalog already over the window comes back within it rather than failing.
        let mut over = replay_table(CAPACITY + 5);
        let transaction = sql::immediate(&mut over).unwrap();
        make_room(&transaction, 0).unwrap();
        transaction.commit().unwrap();
        assert_eq!(oldest_and_count(&over), (7, CAPACITY - 1));
        // Expired records go first, and only they when that makes enough room.
        let mut expired = replay_table(CAPACITY);
        let transaction = sql::immediate(&mut expired).unwrap();
        make_room(&transaction, 103).unwrap();
        transaction.commit().unwrap();
        assert_eq!(oldest_and_count(&expired), (4, CAPACITY - 3));
    }

    #[test]
    fn completion_decoding_and_startup_reject_corrupt_enums_and_json() {
        let record = objects::PublicationDefaults {
            storage_class: crate::bucket::StorageClass::Standard,
            event_based_hold: false,
            time: std::time::UNIX_EPOCH,
            owner: None,
        }
        .record(
            crate::object::ObjectTarget::new(
                "bucket",
                "object",
                crate::object::Generation::for_test(1),
            ),
            "text/plain".into(),
            0,
            crate::hashing::Hashes {
                md5: [0; 16],
                crc32c: 0,
            },
        );
        let original =
            serde_json::json!({"record":record,"acl":[{"entity":"allUsers","role":"READER"}]});
        let connection = Connection::open_in_memory().unwrap();
        connection
            .execute_batch("CREATE TABLE upload_replays(token TEXT,completion TEXT);")
            .unwrap();
        for field in ["role", "storage_class", "json"] {
            let mut value = original.clone();
            let stored = match field {
                "role" => {
                    value["acl"][0]["role"] = serde_json::json!("UNKNOWN");
                    value.to_string()
                }
                "storage_class" => {
                    value["record"]["storage_class"] = serde_json::json!("UNKNOWN");
                    value.to_string()
                }
                _ => "not-json".into(),
            };
            let error = decode_completion(&stored, 3).err().unwrap();
            assert!(
                matches!(unavailable(error), CatalogError::Corrupt(_)),
                "{field}"
            );
            connection
                .execute("DELETE FROM upload_replays", [])
                .unwrap();
            connection
                .execute("INSERT INTO upload_replays VALUES ('token',?1)", [&stored])
                .unwrap();
            assert!(
                matches!(validate(&connection), Err(CatalogError::Corrupt(_))),
                "{field}"
            );
        }
    }

    /// Replay identities survive restarts and upgrades; their versioned encoding is fixed. A
    /// request names explicit entries or a canned ACL, so the pinned state names the entries
    /// alone; the encoding gave it this digest before the two shared one field as well. The
    /// state pinned earlier also named a canned ACL, which no request can.
    #[test]
    fn fingerprint_encoding_has_a_stable_golden_digest() {
        let metadata = ObjectMetadataUpdate {
            content_type: Patch::Set("text/plain".into()),
            metadata: MapPatch::Merge(BTreeMap::from([
                ("zeta".to_owned(), Some("1".to_owned())),
                ("alpha".to_owned(), None),
                ("mid".to_owned(), Some("3".to_owned())),
            ])),
            acl: crate::acl::AclRequest::Entries(vec![
                crate::acl::AclEntry {
                    entity: "user-b@example.test".parse().unwrap(),
                    role: crate::acl::AclRole::Owner,
                },
                crate::acl::AclEntry {
                    entity: "allUsers".parse().unwrap(),
                    role: crate::acl::AclRole::Reader,
                },
            ]),
            override_unlocked_retention: crate::object::retention::UnlockedOverride::Requested,
            ..super::super::resumable::tests::golden::populated_options().metadata
        };
        let request = UploadFingerprint {
            bucket: "bucket",
            name: "name",
            content_type: "text/plain",
            metadata: &metadata,
            conditions: ObjectConditions {
                if_generation_match: Some(7),
                if_generation_not_match: Some(8),
                if_metageneration_match: Some(9),
                if_metageneration_not_match: Some(10),
            },
            size: 5,
            sha256: [7; 32],
        };
        let digest = request.digest().unwrap();
        let hex: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
        assert_eq!(
            hex,
            "af270fbb830cad906ada2c0a5471095cbe55f56ba39cd84cfa6c8ab8a8dc7a54"
        );
        let replace = ObjectMetadataUpdate {
            metadata: MapPatch::Replace(BTreeMap::from([
                ("zeta".to_owned(), "1".to_owned()),
                ("mid".to_owned(), "3".to_owned()),
            ])),
            ..metadata.clone()
        };
        assert_ne!(
            digest,
            UploadFingerprint {
                metadata: &replace,
                ..request
            }
            .digest()
            .unwrap()
        );
    }
}
