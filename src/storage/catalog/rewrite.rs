use super::{
    Catalog, CatalogError, UnixMillis,
    derived::{DerivedDestination, DerivedSegment},
    resumable,
    resumable::writers::{ClaimError, KeyOrigin, WriterKey},
    resumable_maintenance::SweepOutcome,
    rewrite_token::RewriteToken,
    session_limits::{MAX_TRIMMED_AT_ONCE, finished_excess},
};
use crate::bucket::name::BucketKey;
use crate::cause::BackendFailure;
use crate::storage::blob_id::BlobId;
use crate::storage::catalog::{Incarnation, bucket_incarnation, sql};
use crate::{
    bucket::BucketAccess,
    object::derived::{DestinationLocation, derived_component_count},
    object::{ObjectConditions, ObjectError, ObjectRecord, ObjectTarget},
};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{num::NonZeroU64, time::SystemTime};

pub(crate) use super::rewrite_token::{RewriteBinding, RewriteNames};

/// Names the expired-session sweep in the maintenance log.
const REWRITE_SWEEP: &str = "rewrite session";

const SAME_LOCATION: &str = "SELECT source.location=destination.location FROM buckets source JOIN buckets destination ON destination.name=?2 WHERE source.name=?1";
const COMPLETE_SESSION: &str = "UPDATE rewrite_sessions SET previous_token = token, offset = total, response = ?2, transfer_id = NULL WHERE id = ?1 AND token = ?3 AND transfer_id = id";
const ADVANCE_SESSION: &str = "UPDATE rewrite_sessions SET previous_token=token, token=?2, offset=?3, response=?4 WHERE id=?1 AND deadline>?5 AND token=?6 AND transfer_id=id";
const EXPIRED_PAGE: &str =
    "SELECT id FROM rewrite_sessions WHERE deadline<=?1 AND id>?2 ORDER BY id LIMIT 16";

pub(super) const SCHEMA: &str = "CREATE TABLE rewrite_sessions (
    id TEXT PRIMARY KEY CHECK(length(id) = 32),
    token TEXT NOT NULL UNIQUE CHECK(length(token) = 64),
    previous_token TEXT UNIQUE CHECK(previous_token IS NULL OR length(previous_token) = 64),
    request TEXT NOT NULL CHECK(length(CAST(request AS BLOB)) <= 262144),
    offset INTEGER NOT NULL CHECK(offset >= 0),
    total INTEGER NOT NULL CHECK(total >= offset),
    deadline INTEGER NOT NULL,
    response TEXT CHECK(length(CAST(response AS BLOB)) <= 65536),
    transfer_id TEXT UNIQUE REFERENCES derived_transfers(id) ON DELETE CASCADE
        CHECK(transfer_id IS NULL OR transfer_id = id)
) WITHOUT ROWID;
CREATE INDEX rewrite_sessions_deadline ON rewrite_sessions(deadline, id);
PRAGMA user_version = 11;";

macro_rules! session_columns {
    () => {
        "id, token, previous_token, request, offset, total, deadline, response, transfer_id"
    };
}

fn read_session(
    connection: &Connection,
    token: &RewriteToken,
    now: UnixMillis,
) -> Result<Option<RewriteSession>, ObjectError> {
    let session = sql::row(
        connection,
        concat!(
            "SELECT ",
            session_columns!(),
            " FROM rewrite_sessions WHERE token=?1 OR previous_token=?1"
        ),
        [token],
        read,
    )
    .optional()
    .map_err(object_unavailable)?;
    Ok(session.filter(|session| session.deadline > now))
}

fn check_continuation(
    connection: &Connection,
    session: &RewriteSession,
    token: &RewriteToken,
    access: (&BucketAccess, &BucketAccess),
    now: UnixMillis,
) -> Result<Option<super::derived::DerivedTransfer>, ObjectError> {
    if session.previous_token.as_ref() == Some(token) {
        check_incarnations(connection, session)?;
        super::objects::authorize_generation(
            connection,
            session.binding.source.key(),
            session.binding.source.generation,
            access.0,
        )?;
        super::objects::authorized_bucket(
            connection,
            session.binding.destination.bucket.as_str(),
            access.1,
        )?;
        Ok(None)
    } else {
        check_source(connection, session, access.0)?;
        super::derived::transfer(connection, &session.id, now).map(|(transfer, _)| Some(transfer))
    }
}

#[derive(Debug)]
pub(crate) enum RewriteError {
    Invalid,
    Gone,
    Object(ObjectError),
}
impl From<ObjectError> for RewriteError {
    #[expect(
        clippy::wildcard_enum_match_arm,
        reason = "every other object error is carried unchanged"
    )]
    fn from(error: ObjectError) -> Self {
        match error {
            ObjectError::DerivedTransferNotFound | ObjectError::DerivedTransferExpired => {
                Self::Gone
            }
            other => Self::Object(other),
        }
    }
}
impl From<CatalogError> for RewriteError {
    fn from(error: CatalogError) -> Self {
        Self::Object(error.into())
    }
}
use crate::storage::failure::object_unavailable;

/// Copies the rest of the object in one rewrite call: the step target saturates to its size.
pub(crate) const UNLIMITED_REWRITE_BUDGET: NonZeroU64 = NonZeroU64::MAX;
/// Bytes one call of a rewrite that needs several calls copies when the request sets no limit.
pub(crate) const DEFAULT_REWRITE_BUDGET: NonZeroU64 = NonZeroU64::new(8 * 1024 * 1024).unwrap();

/// The bucket identities and placement observed together when choosing a rewrite budget.
pub(crate) struct RewriteBuckets {
    access: BucketAccess,
    conditions: ObjectConditions,
    source: Incarnation,
    destination: Incarnation,
    same_location: bool,
    destination_class: crate::bucket::StorageClass,
}

impl RewriteBuckets {
    fn keeps_placement(
        &self,
        source: crate::bucket::StorageClass,
        requested: Option<crate::bucket::StorageClass>,
    ) -> bool {
        self.same_location && requested.unwrap_or(self.destination_class) == source
    }

    pub(crate) fn budget(
        &self,
        source: crate::bucket::StorageClass,
        requested: Option<crate::bucket::StorageClass>,
        limit: Option<NonZeroU64>,
    ) -> NonZeroU64 {
        if self.keeps_placement(source, requested) {
            UNLIMITED_REWRITE_BUDGET
        } else {
            limit.unwrap_or(DEFAULT_REWRITE_BUDGET)
        }
    }
}

/// The lookup supplies the lease key. The guarded read authorizes the step.
pub(crate) struct RewriteStep {
    id: BlobId,
    token: RewriteToken,
    pin: Option<super::derived::PublicationPin>,
}

pub(crate) struct RewriteStart {
    pub(crate) binding: RewriteBinding,
    pub(crate) destination: DerivedDestination,
    pub(crate) source_conditions: ObjectConditions,
    pub(crate) source_metageneration: i64,
    pub(crate) source_access: BucketAccess,
    /// Verified when the session starts; every continuation must repeat the same source key
    /// (`RewriteSession::check_customer_keys`).
    pub(crate) source_key_sha256: Option<[u8; 32]>,
    /// Bytes one rewrite call copies at most.
    pub(crate) budget: NonZeroU64,
}

#[derive(Clone)]
pub(crate) struct RewriteSession {
    pub(crate) id: BlobId,
    pub(crate) token: RewriteToken,
    pub(crate) previous_token: Option<RewriteToken>,
    pub(crate) binding: RewriteBinding,
    pub(crate) destination: DerivedDestination,
    source_conditions: ObjectConditions,
    source_metageneration: i64,
    source_incarnation: Incarnation,
    destination_incarnation: Incarnation,
    pub(crate) source_key_sha256: Option<[u8; 32]>,
    budget: NonZeroU64,
    pub(crate) offset: u64,
    pub(crate) total: u64,
    deadline: UnixMillis,
    response: Option<StoredResponse>,
}

impl RewriteSession {
    /// A continuation must repeat the keys the session started with: the stored fingerprints
    /// never change, so checking them outside the copying transaction cannot race.
    pub(crate) fn check_customer_keys(
        &self,
        keys: crate::csek::CopyKeys,
    ) -> Result<(), crate::csek::CsekError> {
        crate::csek::check_data(self.source_key_sha256, keys.source)?;
        crate::csek::check_data(
            self.destination.metadata.customer_key_sha256,
            keys.destination,
        )
    }
}

/// What a rewrite step stored for replay under its previous token. Every release has written
/// exactly these two shapes: `{"offset":N,"token":T}` and `{"offset":N,"resource":{..}}`.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(untagged)]
enum StoredResponse {
    /// Copying continues with `token`.
    Progress { offset: u64, token: RewriteToken },
    /// The destination was published. `resource` is the response the adapter rendered: a JSON
    /// object resource, or gRPC's `{"proto":[..]}`.
    Complete { offset: u64, resource: Value },
}

impl StoredResponse {
    fn offset(&self) -> u64 {
        match self {
            Self::Progress { offset, .. } | Self::Complete { offset, .. } => *offset,
        }
    }
}

/// A stored rewrite session whose columns disagree, reported at the request column as corrupt.
#[derive(Debug, thiserror::Error)]
#[error("invalid rewrite session")]
struct InvalidRewriteSession;

/// The rules sessions have always been checked by: a `resource` object makes a completed
/// response, otherwise a string `token` makes one in progress.
impl TryFrom<Value> for StoredResponse {
    type Error = InvalidRewriteSession;

    fn try_from(value: Value) -> Result<Self, InvalidRewriteSession> {
        let Value::Object(mut fields) = value else {
            return Err(InvalidRewriteSession);
        };
        let offset = fields
            .get("offset")
            .and_then(Value::as_u64)
            .ok_or(InvalidRewriteSession)?;
        match (fields.shift_remove("resource"), fields.get("token")) {
            (Some(resource @ Value::Object(_)), None) => Ok(Self::Complete { offset, resource }),
            (Some(Value::Object(_)), Some(_)) => Err(InvalidRewriteSession),
            // A token that is not canonical hex cannot be the session's token, which is all
            // the check asks; the parse error adds nothing to "invalid rewrite session".
            (_, Some(Value::String(token))) => token
                .parse()
                .map(|token| Self::Progress { offset, token })
                .map_err(|_| InvalidRewriteSession),
            _ => Err(InvalidRewriteSession),
        }
    }
}

#[derive(Debug)]
pub(crate) struct RewriteProgress {
    pub(crate) total: u64,
    pub(crate) offset: u64,
    pub(crate) token: Option<String>,
    pub(crate) resource: Option<Value>,
    pub(crate) fields: Option<String>,
}

fn incarnation(connection: &Connection, bucket: &str) -> Result<Incarnation, ObjectError> {
    bucket_incarnation(connection, bucket)
        .optional()?
        .ok_or(ObjectError::BucketNotFound)
}

#[derive(Serialize, Deserialize)]
struct StoredRequest {
    path: [String; 4],
    generation: i64,
    metageneration: i64,
    parameters: serde_json::Map<String, Value>,
    body: Option<Value>,
    source_incarnation: Incarnation,
    destination_incarnation: Incarnation,
    options: Value,
    class: Option<crate::bucket::StorageClass>,
    components: Option<i64>,
    source_conditions: [Option<i64>; 4],
    budget: u64,
    source_key_sha256: Option<[u8; 32]>,
}

fn encode(
    start: &RewriteStart,
    source: Incarnation,
    destination: Incarnation,
) -> Result<String, ObjectError> {
    let binding = &start.binding;
    // A rewrite checks the digests a client declares before its session starts and binds them
    // to the token, so the session keeps only those its copied bytes must reproduce.
    let options = resumable::ResumableOptions {
        content_type: start.destination.content_type.clone(),
        metadata: start.destination.metadata.clone(),
        expected: start.destination.recorded,
        conditions: start.destination.conditions,
        ..crate::storage::ResumableOptions::new(crate::bucket::BucketAccess::Permissive)
    };
    let conditions = start.source_conditions;
    serde_json::to_string(&StoredRequest {
        path: [
            binding.source.bucket.as_str().to_owned(),
            binding.source.name.clone(),
            binding.destination.bucket.as_str().to_owned(),
            binding.destination.name.clone(),
        ],
        generation: binding.source.generation,
        metageneration: start.source_metageneration,
        parameters: binding.parameters.clone(),
        body: binding.metadata.clone(),
        source_incarnation: source,
        destination_incarnation: destination,
        options: resumable::encode_options(&options)?,
        class: start.destination.storage_class,
        components: start.destination.component_count,
        source_conditions: [
            conditions.if_generation_match,
            conditions.if_generation_not_match,
            conditions.if_metageneration_match,
            conditions.if_metageneration_not_match,
        ],
        budget: start.budget.get(),
        source_key_sha256: start.source_key_sha256,
    })
    .map_err(object_unavailable)
}

fn read(row: &rusqlite::Row<'_>) -> rusqlite::Result<RewriteSession> {
    let request: StoredRequest = row.get::<_, sql::Json<_>>(3)?.0;
    let options = resumable::decode_options(&request.options)
        .map_err(|error| sql::conversion_error(3, rusqlite::types::Type::Text, error))?;
    let Some(budget) = NonZeroU64::new(request.budget) else {
        return Err(sql::conversion_error(
            3,
            rusqlite::types::Type::Text,
            "invalid rewrite budget",
        ));
    };
    let [
        source_bucket,
        source_object,
        destination_bucket,
        destination_object,
    ] = request.path;
    let [
        if_generation_match,
        if_generation_not_match,
        if_metageneration_match,
        if_metageneration_not_match,
    ] = request.source_conditions;
    let id = row.get(0)?;
    let token = row.get(1)?;
    let previous_token = row.get(2)?;
    let offset = row.get(4)?;
    let total = row.get(5)?;
    let deadline = row.get(6)?;
    let response = row.get::<_, Option<sql::Json<Value>>>(7)?;
    let transfer_id: Option<BlobId> = row.get(8)?;
    let invalid = |error| sql::conversion_error(3, rusqlite::types::Type::Text, error);
    let response = response
        .map(|response| StoredResponse::try_from(response.0))
        .transpose()
        .map_err(invalid)?;
    let session = RewriteSession {
        id,
        token,
        previous_token,
        binding: RewriteBinding {
            source: ObjectTarget::new(source_bucket, source_object, request.generation),
            destination: ObjectTarget::new(
                destination_bucket.clone(),
                destination_object.clone(),
                (),
            ),
            parameters: request.parameters,
            metadata: request.body,
        },
        destination: DerivedDestination {
            component_count: request.components,
            bucket: destination_bucket,
            name: destination_object,
            content_type: options.content_type,
            metadata: options.metadata,
            storage_class: request.class,
            declared: Default::default(),
            recorded: options.expected,
            conditions: options.conditions,
            access: BucketAccess::Permissive,
        },
        source_conditions: ObjectConditions {
            if_generation_match,
            if_generation_not_match,
            if_metageneration_match,
            if_metageneration_not_match,
        },
        source_metageneration: request.metageneration,
        source_incarnation: request.source_incarnation,
        destination_incarnation: request.destination_incarnation,
        source_key_sha256: request.source_key_sha256,
        budget,
        offset,
        total,
        deadline,
        response,
    };
    if !session_consistent(&session, transfer_id) {
        return Err(invalid(InvalidRewriteSession));
    }
    Ok(session)
}

/// Whether a decoded session's identifiers, progress and stored response agree; an
/// incomplete session owns the derived transfer with its own ID, a completed one none.
fn session_consistent(session: &RewriteSession, transfer_id: Option<BlobId>) -> bool {
    let progress_valid = match &session.response {
        None => {
            session.offset == 0
                && session.previous_token.is_none()
                && transfer_id == Some(session.id)
        }
        Some(StoredResponse::Progress { offset, token }) => {
            *offset == session.offset
                && session.offset < session.total
                && *token == session.token
                && transfer_id == Some(session.id)
        }
        Some(StoredResponse::Complete { offset, .. }) => {
            *offset == session.offset && session.offset == session.total && transfer_id.is_none()
        }
    };
    progress_valid
        && session.binding.source.generation > 0
        && session.source_metageneration > 0
        && session.offset <= session.total
}

pub(super) fn validate(connection: &Connection) -> Result<(), CatalogError> {
    // Row by row: nothing bounds how many sessions a catalog holds, so neither may this check.
    let mut statement = connection.prepare_cached(concat!(
        "SELECT ",
        session_columns!(),
        " FROM rewrite_sessions ORDER BY id"
    ))?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        read(row).map_err(super::unavailable)?;
    }
    Ok(())
}

#[expect(
    clippy::disallowed_methods,
    reason = "open-time recovery probes and drops expired sessions once"
)]
pub(super) fn recover_due(
    connection: &mut Connection,
    now: UnixMillis,
) -> Result<(), CatalogError> {
    let due: bool = connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM rewrite_sessions WHERE deadline<=?1)",
        [now],
        |row| row.get(0),
    )?;
    if !due {
        return Ok(());
    }
    const JOURNAL_EXPIRED: &str = "INSERT OR IGNORE INTO pending_blob_deletions SELECT transfer_id FROM rewrite_sessions WHERE deadline<=?1 AND transfer_id IS NOT NULL";
    const FORGET_EXPIRED_INPUTS: &str = "DELETE FROM derived_inputs WHERE transfer_id IN (SELECT id FROM rewrite_sessions WHERE deadline<=?1)";
    const FORGET_EXPIRED_TRANSFERS: &str = "DELETE FROM derived_transfers WHERE id IN (SELECT id FROM rewrite_sessions WHERE deadline<=?1)";
    let transaction = connection.transaction()?;
    transaction.execute(JOURNAL_EXPIRED, [now])?;
    transaction.execute(FORGET_EXPIRED_INPUTS, [now])?;
    transaction.execute(FORGET_EXPIRED_TRANSFERS, [now])?;
    transaction.execute("DELETE FROM rewrite_sessions WHERE deadline<=?1", [now])?;
    transaction.commit().map_err(super::unavailable)
}

/// The rewrite sessions that read from or write to `bucket`, in any incarnation of the name. Only
/// the stored request names the buckets, so this reads every session; a bucket purge is rare.
pub(super) fn bucket_sessions(
    connection: &Connection,
    bucket: &str,
) -> Result<Vec<BlobId>, CatalogError> {
    const SESSIONS: &str = "SELECT id FROM rewrite_sessions WHERE json_extract(request, '$.path[0]') = ?1 OR json_extract(request, '$.path[2]') = ?1";
    connection
        .prepare_cached(SESSIONS)?
        .query_map([bucket], |row| row.get::<_, BlobId>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(CatalogError::from)
}

/// Drops the oldest finished rewrites past the shared window, keeping the one this request just
/// finished. A rewrite never fails over this bookkeeping, and an excess past one transaction's
/// batch carries over to the next completion.
///
/// shortcut: eviction follows creation deadlines; add completion ordering for recent-finish
/// retention.
fn trim_finished(
    connection: &sql::WriteTx<'_>,
    finished_now: &BlobId,
    budget: Option<i64>,
) -> Result<(), ObjectError> {
    // Only a budget needs the stored sizes, and adding them up reads every finished row. A
    // completion is rare next to a resumable creation, so this reads them instead of keeping
    // running totals the way resumable admission does.
    let (finished, finished_bytes) = match budget {
        None => (
            sql::scalar(
                connection,
                "SELECT count(*) FROM rewrite_sessions WHERE transfer_id IS NULL",
                [],
            )?,
            0,
        ),
        Some(_) => sql::row(
            connection,
            "SELECT count(*), coalesce(sum(2048 + length(CAST(request AS BLOB)) + length(CAST(response AS BLOB))), 0) FROM rewrite_sessions WHERE transfer_id IS NULL",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?,
    };
    let excess = finished_excess(finished, finished_bytes, budget).min(MAX_TRIMMED_AT_ONCE);
    if excess > 0 {
        sql::exec(
            connection,
            "DELETE FROM rewrite_sessions WHERE id IN (SELECT id FROM rewrite_sessions WHERE transfer_id IS NULL AND id!=?1 ORDER BY deadline,id LIMIT ?2)",
            params![finished_now, excess],
        )?;
    }
    Ok(())
}

fn check_source(
    connection: &Connection,
    session: &RewriteSession,
    access: &BucketAccess,
) -> Result<ObjectRecord, ObjectError> {
    check_incarnations(connection, session)?;
    check_source_generation(connection, session, access)
}

fn check_source_generation(
    connection: &Connection,
    session: &RewriteSession,
    access: &BucketAccess,
) -> Result<ObjectRecord, ObjectError> {
    #[expect(
        clippy::wildcard_enum_match_arm,
        reason = "every other object error passes through unchanged"
    )]
    let source = Catalog::check_derived_source_in_transaction(
        connection,
        session.binding.source.key(),
        Some(session.binding.source.generation),
        session.source_conditions,
        access,
    )
    .map_err(|error| match error {
        ObjectError::ObjectNotFound | ObjectError::BucketNotFound => {
            ObjectError::PreconditionFailed
        }
        other => other,
    })?;
    let live_changed = !session.binding.parameters.contains_key("sourceGeneration")
        && super::objects::lookup(connection, session.binding.source.key())?.is_none_or(|stored| {
            stored.record.generation.get() != session.binding.source.generation
        });
    if live_changed
        || source.generation.get() != session.binding.source.generation
        || source.metageneration.get() != session.source_metageneration
    {
        return Err(ObjectError::PreconditionFailed);
    }
    Ok(source)
}

fn check_incarnations(
    connection: &Connection,
    session: &RewriteSession,
) -> Result<(), ObjectError> {
    if incarnation(connection, session.binding.source.bucket.as_str())?
        != session.source_incarnation
        || incarnation(connection, session.binding.destination.bucket.as_str())?
            != session.destination_incarnation
    {
        return Err(ObjectError::PreconditionFailed);
    }
    Ok(())
}

fn progress(session: &RewriteSession, response: &StoredResponse) -> RewriteProgress {
    let (token, resource) = match response {
        StoredResponse::Progress { token, .. } => (Some(token.to_string()), None),
        StoredResponse::Complete { resource, .. } => (None, Some(resource.clone())),
    };
    RewriteProgress {
        total: session.total,
        offset: response.offset(),
        token,
        resource,
        fields: session
            .binding
            .parameters
            .get("fields")
            .and_then(Value::as_str)
            .map(str::to_owned),
    }
}

impl Catalog {
    /// A missing source has a protocol-specific diagnostic. Destination authorization precedes it.
    pub(crate) async fn rewrite_buckets(
        &self,
        source: &str,
        destination: &ObjectTarget<()>,
        conditions: ObjectConditions,
        access: &BucketAccess,
    ) -> Result<Option<RewriteBuckets>, ObjectError> {
        let source = source.to_owned();
        let destination = destination.clone();
        let access = access.clone();
        let clock = self.0.policy.clock.clone();
        self.run_read(move |connection| {
            let snapshot = sql::read_snapshot(connection)?;
            super::objects::check_upload_destination(
                &snapshot,
                destination.key(),
                conditions,
                &access,
                clock.now(),
            )?;
            let source_key = BucketKey::from_unchecked(source.as_str());
            let Some(from) = super::buckets::select_bucket(&snapshot, source_key)? else {
                return Ok(None);
            };
            let to = super::buckets::select_bucket(&snapshot, destination.bucket.as_key())?
                .ok_or(ObjectError::BucketNotFound)?;
            Ok(Some(RewriteBuckets {
                access: access.clone(),
                conditions,
                source: incarnation(&snapshot, &source)?,
                destination: incarnation(&snapshot, destination.bucket.as_str())?,
                same_location: from.location == to.location,
                destination_class: to.storage_class,
            }))
        })
        .await
    }

    #[cfg(test)]
    pub(crate) async fn begin_rewrite_session(
        &self,
        segments: Vec<DerivedSegment>,
        max_bytes: u64,
        start: RewriteStart,
    ) -> Result<(RewriteToken, super::derived::DerivedRequestGuard), RewriteError> {
        let buckets = self
            .rewrite_buckets(
                start.binding.source.bucket.as_str(),
                &start.binding.destination,
                start.destination.conditions,
                &start.destination.access,
            )
            .await?
            .ok_or(ObjectError::BucketNotFound)?;
        self.begin_checked_rewrite(segments, max_bytes, start, buckets)
            .await
            .map(|(step, guard)| (step.token, guard))
    }

    pub(crate) async fn begin_checked_rewrite(
        &self,
        segments: Vec<DerivedSegment>,
        max_bytes: u64,
        start: RewriteStart,
        buckets: RewriteBuckets,
    ) -> Result<(RewriteStep, super::derived::DerivedRequestGuard), RewriteError> {
        let token = RewriteToken::generate().map_err(object_unavailable)?;
        let pin = match segments.as_slice() {
            [segment]
                if segment.offset == 0
                    && segment.length == segment.source.object.size
                    && start.budget == UNLIMITED_REWRITE_BUDGET
                    && buckets.keeps_placement(
                        segment.source.object.storage_class,
                        start.destination.storage_class,
                    ) =>
            {
                segment.source.publication_pin().await?
            }
            _ => None,
        };
        // shortcut: crash before delivery leaves durable state until expiry; add a delivered marker for eager recovery.
        let catalog = self.clone();
        let (transfer, owner) = self
            .begin_derived_with_binding(
                segments,
                max_bytes,
                super::derived::TransferKind::Continuable,
                move |connection, transfer| {
                    if let Some(limit) = catalog.session_limits().active_rewrite {
                        let count: i64 = sql::scalar(
                            connection,
                            "SELECT count(*) FROM rewrite_sessions WHERE transfer_id IS NOT NULL",
                            [],
                        )?;
                        if count >= i64::from(limit.get()) {
                            return Err(object_unavailable(BackendFailure::RewriteSessionLimit));
                        }
                    }
                    // Cloud Storage refused a class the destination cannot hold on the first
                    // call, before any byte was copied (recorded 2026-11-17).
                    super::objects::BucketPublication::load(connection, &start.destination.bucket)?
                        .check_class(start.destination.storage_class)?;
                    super::objects::check_upload_destination(
                        connection,
                        start.destination.key(),
                        buckets.conditions,
                        &buckets.access,
                        catalog.0.policy.clock.now(),
                    )?;
                    let request = encode(&start, buckets.source, buckets.destination)?;
                    let deadline = UnixMillis::try_from(transfer.deadline)?;
                    sql::exec(
                        connection,
                        "INSERT INTO rewrite_sessions VALUES (?1,?2,NULL,?3,0,?4,?5,NULL,?1)",
                        params![transfer.id, token, request, transfer.total, deadline],
                    )?;
                    let session = sql::row(
                        connection,
                        concat!(
                            "SELECT ",
                            session_columns!(),
                            " FROM rewrite_sessions WHERE id=?1"
                        ),
                        [&transfer.id],
                        read,
                    )?;
                    check_source(connection, &session, &start.source_access)?;
                    Ok(catalog.guard_derived_request(&transfer.id))
                },
            )
            .await?;
        self.0.maintenance.wake.notify_one();
        Ok((
            RewriteStep {
                id: transfer.id,
                token,
                pin,
            },
            owner,
        ))
    }

    /// The session a client names by its `rewriteToken`; text that is not a token is invalid.
    #[cfg(test)]
    pub(crate) async fn rewrite_session(
        &self,
        token: &str,
    ) -> Result<RewriteSession, RewriteError> {
        self.rewrite_step(token).await.map(|(_, session)| session)
    }

    pub(crate) async fn rewrite_step(
        &self,
        token: &str,
    ) -> Result<(RewriteStep, RewriteSession), RewriteError> {
        let token = token.parse().map_err(|_| RewriteError::Invalid)?;
        let session = self.session_by_token(token).await?;
        Ok((
            RewriteStep {
                id: session.id,
                token,
                pin: None,
            },
            session,
        ))
    }

    async fn session_by_token(&self, token: RewriteToken) -> Result<RewriteSession, RewriteError> {
        let now = UnixMillis::try_from(self.0.policy.clock.now())?;
        self.run_read(move |connection| read_session(connection, &token, now))
            .await?
            .ok_or(RewriteError::Gone)
    }

    #[cfg(test)]
    pub(crate) async fn continue_rewrite(
        &self,
        token: &str,
        source_access: BucketAccess,
        destination_access: BucketAccess,
        render: impl FnOnce(&ObjectRecord) -> Result<Value, ObjectError> + Send + 'static,
    ) -> Result<RewriteProgress, RewriteError> {
        let (step, _) = self.rewrite_step(token).await?;
        self.advance_rewrite(step, source_access, destination_access, render)
            .await
    }

    pub(crate) async fn advance_rewrite(
        &self,
        step: RewriteStep,
        source_access: BucketAccess,
        destination_access: BucketAccess,
        render: impl FnOnce(&ObjectRecord) -> Result<Value, ObjectError> + Send + 'static,
    ) -> Result<RewriteProgress, RewriteError> {
        let RewriteStep { id, token, pin } = step;
        let _guard = self
            .wait_for_writer(WriterKey::Rewrite(id), KeyOrigin::Holder)
            .await
            .map_err(CatalogError::from)?;
        // A request cancelled mid-step leaves that step running detached, holding the transfer. It
        // may yet finish the rewrite, so wait it out before reading the state this call acts on.
        // This writer keeps any later step out, so the claim need not outlive the wait.
        drop(
            self.wait_for_writer_under_way(WriterKey::Derived(id), KeyOrigin::Holder)
                .await
                .map_err(CatalogError::from)?,
        );
        let now = UnixMillis::try_from(self.0.policy.clock.now())?;
        let source_check = source_access.clone();
        let destination_check = destination_access.clone();
        let (mut session, source_result) = self
            .run(move |connection| {
                let transaction = sql::read_snapshot(connection).map_err(object_unavailable)?;
                let checked = read_session(&transaction, &token, now)?
                    .filter(|session| session.id == id)
                    .ok_or(RewriteError::Gone)?;
                let result = check_continuation(
                    &transaction,
                    &checked,
                    &token,
                    (&source_check, &destination_check),
                    now,
                );
                Ok::<_, RewriteError>((checked, result))
            })
            .await?;
        let replay = session.previous_token == Some(token);
        if let Err(error) = source_result {
            if !matches!(session.response, Some(StoredResponse::Complete { .. })) {
                self.cancel_terminal_rewrite(&id, &error).await;
            }
            return Err(error.into());
        }
        if replay {
            return Ok(progress(
                &session,
                session
                    .response
                    .as_ref()
                    .ok_or_else(|| object_unavailable("missing rewrite replay"))?,
            ));
        }
        let current =
            source_result?.ok_or_else(|| object_unavailable("missing rewrite transfer"))?;
        let target = session
            .offset
            .saturating_add(session.budget.get())
            .min(session.total);
        let current = if pin.is_some() {
            current
        } else {
            self.advance_derived(&session.id, target.saturating_sub(current.offset))
                .await?
        };
        if pin.is_some() || current.offset == current.total {
            session.destination.access = destination_access;
            let body = current.publication_body(pin);
            return self
                .complete_rewrite(session, body, source_access, token, render)
                .await;
        }
        self.checkpoint_rewrite(session, current.offset, token, source_access)
            .await
    }

    /// Publishes the destination once every byte is copied and stores the final response in the
    /// same transaction, so a retried token replays it.
    async fn complete_rewrite(
        &self,
        session: RewriteSession,
        body: super::derived::DerivedBody,
        source_access: BucketAccess,
        token: RewriteToken,
        render: impl FnOnce(&ObjectRecord) -> Result<Value, ObjectError> + Send + 'static,
    ) -> Result<RewriteProgress, RewriteError> {
        let destination = session.destination.clone();
        let clock = self.0.policy.clock.clone();
        let validate_session = session.clone();
        let completed_session = session.clone();
        let finished_budget = self.session_limits().finished_session_bytes;
        // shortcut: publish-time permission failures discard progress; specialize cleanup when
        // retry must survive revocation.
        let (_, response) = self
            .publish_derived_prepared(
                body,
                destination,
                move |connection, record| {
                    if validate_session.deadline <= UnixMillis::try_from(clock.now())? {
                        return Err(ObjectError::DerivedTransferExpired);
                    }
                    let source = check_source(connection, &validate_session, &source_access)?;
                    let same_location: bool = sql::scalar(
                        connection,
                        SAME_LOCATION,
                        params![source.bucket, record.bucket],
                    )?;
                    let location = if same_location {
                        DestinationLocation::Same
                    } else {
                        DestinationLocation::Different
                    };
                    record.component_count =
                        derived_component_count(&source, record.storage_class, location);
                    Ok(())
                },
                move |connection, record| {
                    let response = StoredResponse::Complete {
                        offset: record.size,
                        resource: render(record)?,
                    };
                    let saved = serde_json::to_string(&response).map_err(object_unavailable)?;
                    let changed = sql::exec(
                        connection,
                        COMPLETE_SESSION,
                        params![session.id, saved, token],
                    )?;
                    if changed != 1 {
                        return Err(ObjectError::DerivedTransferNotFound);
                    }
                    trim_finished(connection, &session.id, finished_budget)?;
                    // The stored response stays authoritative if the caller has gone by now.
                    Ok(response)
                },
                None,
            )
            .await?;
        Ok(progress(&completed_session, &response))
    }

    /// Records the copied offset under a fresh token. A source that changed mid-copy cancels the
    /// session instead.
    async fn checkpoint_rewrite(
        &self,
        session: RewriteSession,
        offset: u64,
        token: RewriteToken,
        source_access: BucketAccess,
    ) -> Result<RewriteProgress, RewriteError> {
        let id = session.id;
        let next = RewriteToken::generate().map_err(object_unavailable)?;
        let response = StoredResponse::Progress {
            offset,
            token: next,
        };
        let saved = serde_json::to_string(&response).map_err(object_unavailable)?;
        let progress = progress(&session, &response);
        let clock = self.0.policy.clock.clone();
        let checkpoint = self
            .run(move |connection| {
                let transaction = sql::immediate(connection)?;
                let now = UnixMillis::try_from(clock.now())?;
                let changed = sql::exec(
                    &transaction,
                    ADVANCE_SESSION,
                    params![id, next, offset, saved, now, token],
                )?;
                if changed != 1 {
                    return Err(ObjectError::DerivedTransferNotFound);
                }
                // Mid-copy source changes invalidate the same session as the guarded pre-check.
                let source_bucket = session.binding.source.bucket.as_str();
                if incarnation(&transaction, source_bucket)? != session.source_incarnation {
                    return Err(ObjectError::PreconditionFailed);
                }
                check_source_generation(&transaction, &session, &source_access)?;
                transaction.commit()?;
                Ok(())
            })
            .await;
        if let Err(error) = checkpoint {
            self.cancel_terminal_rewrite(&id, &error).await;
            return Err(error.into());
        }
        Ok(progress)
    }

    async fn cancel_terminal_rewrite(&self, id: &BlobId, error: &ObjectError) {
        if matches!(
            error,
            ObjectError::PreconditionFailed
                | ObjectError::BucketNotFound
                | ObjectError::ObjectNotFound
        ) && let Err(cleanup) = self.cancel_derived(id).await
        {
            crate::diagnostics::emit(
                crate::diagnostics::LogLevel::Warn,
                crate::diagnostics::Event::RewriteCleanupDeferred,
                serde_json::json!({"message":format!("terminal rewrite cleanup failed: {cleanup}")}),
            );
        }
    }

    pub(super) async fn maintain_rewrite_sessions(
        &self,
        now: UnixMillis,
    ) -> Result<Option<SystemTime>, CatalogError> {
        let mut sweep = SweepOutcome::new(self);
        let mut after = super::After::Start;
        loop {
            let cursor = after.clone();
            let ids = self
                .run(move |connection| {
                    connection
                        .prepare_cached(EXPIRED_PAGE)?
                        .query_map(params![now, cursor], |row| row.get::<_, BlobId>(0))?
                        .collect::<rusqlite::Result<Vec<_>>>()
                        .map_err(super::unavailable)
                })
                .await?;
            if ids.is_empty() {
                break;
            }
            for id in ids {
                after = super::After::Key(id);
                let _guard = match self.claim_sweep_writer(WriterKey::Rewrite(id)).await {
                    Ok(guard) => guard,
                    Err(ClaimError::Busy) => continue,
                    Err(error) => {
                        sweep.fail(REWRITE_SWEEP, CatalogError::from(error));
                        continue;
                    }
                };
                match self.expire_derived(&id).await {
                    Ok(()) | Err(ObjectError::DerivedTransferNotFound) => {}
                    Err(ObjectError::DerivedTransferBusy) => continue,
                    Err(error) => {
                        sweep.fail(REWRITE_SWEEP, super::unavailable(error));
                        continue;
                    }
                }
                if let Err(error) = self
                    .run(move |connection| {
                        sql::exec_on_writer(
                            connection,
                            "DELETE FROM rewrite_sessions WHERE id=?1 AND deadline<=?2",
                            params![id, now],
                        )
                        .map(|_| ())
                        .map_err(super::unavailable)
                    })
                    .await
                {
                    sweep.fail(REWRITE_SWEEP, error);
                }
            }
        }
        let next = self.next_rewrite_deadline(now).await;
        sweep.record(REWRITE_SWEEP, next);
        sweep.finish()
    }

    async fn next_rewrite_deadline(
        &self,
        now: UnixMillis,
    ) -> Result<Option<SystemTime>, CatalogError> {
        self.run(move |connection| {
            let deadline: Option<UnixMillis> = sql::scalar(
                connection,
                "SELECT min(deadline) FROM rewrite_sessions WHERE deadline>?1",
                [now],
            )?;
            deadline
                .map(UnixMillis::system_time)
                .transpose()
                .map_err(super::unavailable)
        })
        .await
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
#[test]
fn error_text_and_sources() {
    let error = InvalidRewriteSession;
    assert_eq!(error.to_string(), "invalid rewrite session");
    assert!(std::error::Error::source(&error).is_none());
}
