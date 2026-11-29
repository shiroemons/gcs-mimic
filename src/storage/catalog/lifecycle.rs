//! Bounded lifecycle execution on the catalog writer and injected business clock.

use super::{Catalog, CatalogError, Incarnation, Inner, objects, sql, unavailable};
use crate::cause::{Link, TypedSource};
use crate::{
    bucket::{
        BucketAccess, LocationKind, StorageClass,
        lifecycle::{
            LifecycleAction, LifecycleRule, LifecycleRules,
            evaluate::{Evaluation, PlannedAction, VersionFacts, evaluate, wakeup_at},
        },
    },
    object::{CustomTime, ObjectError, ObjectRecord, ObjectTarget, unix_nanos::UnixNanos},
};
use rusqlite::{Connection, OptionalExtension, params};
use std::{
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, SystemTime},
};

mod abort;
#[cfg(test)]
mod tests;

const BUCKET_PAGE: i64 = 16;
const VERSION_PAGE: usize = 128;
const ACTION_LIMIT: u64 = 1024;
const COALESCE: Duration = Duration::from_secs(1);
const HAS_RULES: &str = "SELECT EXISTS(SELECT 1 FROM buckets WHERE lifecycle != '[]')";

macro_rules! newer_versions {
    ($bucket:literal, $name:literal, $generation:literal) => {
        concat!(
            "SELECT count(*) FROM objects AS newer WHERE newer.bucket = ",
            $bucket,
            " AND newer.name = ",
            $name,
            " AND newer.generation > ",
            $generation,
            " AND newer.soft_delete_time IS NULL"
        )
    };
}

macro_rules! version_page {
    ($seek:literal, $limit:literal) => {
        concat!(
            "SELECT name, generation, (",
            newer_versions!("objects.bucket", "objects.name", "objects.generation"),
            ") FROM objects WHERE bucket = ?1 AND soft_delete_time IS NULL",
            $seek,
            " ORDER BY name DESC, generation DESC LIMIT ",
            $limit
        )
    };
}

const VERSION_SCAN: &str = version_page!(" AND (name, generation) < (?2, ?3)", "?4");
const VERSION_FIRST: &str = version_page!("", "?2");
/// Quarantine entries whose bucket incarnation or object generation is gone.
const FORGET_STALE_QUARANTINE: &str = "DELETE FROM lifecycle_quarantine WHERE NOT EXISTS (SELECT 1 FROM bucket_incarnations b WHERE b.bucket = lifecycle_quarantine.bucket AND b.incarnation = lifecycle_quarantine.incarnation) OR (generation != 0 AND NOT EXISTS (SELECT 1 FROM objects o WHERE o.bucket = lifecycle_quarantine.bucket AND o.name = lifecycle_quarantine.name AND o.generation = lifecycle_quarantine.generation))";
const LIFECYCLE_BUCKETS: &str = "SELECT name, incarnation FROM buckets JOIN bucket_incarnations ON bucket = name WHERE lifecycle != '[]' AND name > ?1 ORDER BY name LIMIT ?2";

/// Where the catalog writer's thread stands on lifecycle rule writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RuleWrites {
    /// No catalog operation is running on this thread.
    OutsideScope,
    /// An operation is running and has not written lifecycle rules.
    Unwritten,
    /// The running operation wrote lifecycle rules.
    Written,
}

// Only the catalog writer touches this marker; even rolled-back writes may harmlessly rearm it.
thread_local! {
    static RULES_WRITTEN: std::cell::Cell<RuleWrites> =
        const { std::cell::Cell::new(RuleWrites::OutsideScope) };
}

pub(super) fn rules_written() {
    debug_assert!(
        RULES_WRITTEN.get() != RuleWrites::OutsideScope,
        "lifecycle rules must be written inside with_connection"
    );
    RULES_WRITTEN.set(RuleWrites::Written);
}

#[must_use = "dropping the guard ends lifecycle rule-write tracking"]
pub(super) struct RuleWriteScope;

impl RuleWriteScope {
    pub(super) fn enter() -> Self {
        debug_assert!(
            RULES_WRITTEN.get() == RuleWrites::OutsideScope,
            "catalog write scopes cannot nest"
        );
        RULES_WRITTEN.set(RuleWrites::Unwritten);
        Self
    }
    #[expect(
        clippy::unused_self,
        reason = "the guard witnesses an open write scope, which the thread-local flag it reads belongs to"
    )]
    pub(super) fn written(&self) -> bool {
        RULES_WRITTEN.get() == RuleWrites::Written
    }
}

impl Drop for RuleWriteScope {
    fn drop(&mut self) {
        RULES_WRITTEN.set(RuleWrites::OutsideScope);
    }
}

pub(super) struct LifecycleSchedule {
    armed: AtomicBool,
    dirty: AtomicBool,
    execution: crate::config::LifecycleExecution,
    state: Mutex<ScheduleState>,
    pass: tokio::sync::Semaphore,
}

#[derive(Default)]
struct ScheduleState {
    next: Option<SystemTime>,
    last_scan: Option<SystemTime>,
    #[cfg(test)]
    scans: u64,
}

impl LifecycleSchedule {
    pub(super) fn open(
        connection: &mut Connection,
        execution: crate::config::LifecycleExecution,
    ) -> Result<Self, CatalogError> {
        sql::exec_on_writer(
            connection,
            "CREATE TEMP TABLE lifecycle_quarantine (bucket TEXT NOT NULL, incarnation TEXT NOT NULL, name TEXT NOT NULL, generation INTEGER NOT NULL, revision TEXT NOT NULL, PRIMARY KEY (bucket, incarnation, name, generation)) WITHOUT ROWID",
            [],
        )?;
        let armed = sql::scalar(connection, HAS_RULES, [])?;
        Ok(Self {
            armed: AtomicBool::new(armed),
            dirty: AtomicBool::new(armed),
            execution,
            state: Mutex::new(ScheduleState::default()),
            pass: tokio::sync::Semaphore::new(1),
        })
    }

    pub(super) fn scheduled_at(&self, now: SystemTime) -> Option<SystemTime> {
        if self.execution == crate::config::LifecycleExecution::Disabled {
            return None;
        }
        let state = self.state();
        if !self.dirty.load(Ordering::Acquire) || state.next.is_some_and(|due| due <= now) {
            return state.next;
        }
        Some(
            state
                .last_scan
                .and_then(|last| last.checked_add(COALESCE))
                .unwrap_or(now),
        )
    }

    /// Every ordinary write pays just this load when no bucket has rules.
    pub(super) fn on_write(&self, wake: &tokio::sync::Notify) {
        if self.mark_dirty() {
            wake.notify_one();
        }
    }

    pub(super) fn mark_dirty(&self) -> bool {
        self.armed.load(Ordering::Acquire) && !self.dirty.swap(true, Ordering::AcqRel)
    }

    fn state(&self) -> std::sync::MutexGuard<'_, ScheduleState> {
        crate::sync::lock(&self.state)
    }
}

impl super::state::Maintenance {
    /// Called on the writer after a transaction stores rules, even if a prior scan disarmed us.
    pub(super) fn lifecycle_rules_changed(&self) {
        self.lifecycle.armed.store(true, Ordering::Release);
        self.lifecycle.on_write(&self.wake);
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum LifecycleOutcome {
    Disabled,
    Executed(LifecycleCounts),
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct LifecycleCounts {
    journaled: objects::Journaled,
    pub(crate) aborted: u64,
    pub(crate) scanned: u64,
    pub(crate) deleted: u64,
    pub(crate) archived: u64,
    pub(crate) transitioned: u64,
    pub(crate) blocked: u64,
    pub(crate) skipped: u64,
    pub(crate) next: Option<SystemTime>,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct LifecycleResponse {
    aborted: u64,
    enabled: bool,
    scanned: u64,
    deleted: u64,
    archived: u64,
    transitioned: u64,
    blocked: u64,
    skipped: u64,
}

impl LifecycleOutcome {
    pub(super) fn next(&self) -> Option<SystemTime> {
        match self {
            Self::Disabled => None,
            Self::Executed(counts) => counts.next,
        }
    }
}

impl serde::Serialize for LifecycleOutcome {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let counts = match self {
            Self::Disabled => LifecycleCounts::default(),
            Self::Executed(counts) => *counts,
        };
        LifecycleResponse {
            aborted: counts.aborted,
            enabled: matches!(self, Self::Executed(_)),
            scanned: counts.scanned,
            deleted: counts.deleted,
            archived: counts.archived,
            transitioned: counts.transitioned,
            blocked: counts.blocked,
            skipped: counts.skipped,
        }
        .serialize(serializer)
    }
}

impl LifecycleCounts {
    pub(super) fn journaled(&self) -> objects::Journaled {
        self.journaled
    }

    fn record(&mut self, other: Self) {
        self.journaled |= other.journaled;
        self.aborted += other.aborted;
        self.scanned += other.scanned;
        self.deleted += other.deleted;
        self.archived += other.archived;
        self.transitioned += other.transitioned;
        self.blocked += other.blocked;
        self.skipped += other.skipped;
        self.next = self.next.into_iter().chain(other.next).min();
    }
    fn applied(&self) -> u64 {
        self.deleted + self.archived + self.transitioned + self.aborted
    }
}

#[derive(Clone, Copy)]
pub(super) enum Pass {
    Scheduled,
    Forced,
}

impl Catalog {
    pub(crate) async fn run_lifecycle_now(&self) -> Result<LifecycleOutcome, CatalogError> {
        let outcome = self.run_lifecycle(Pass::Forced).await;
        if let Ok(LifecycleOutcome::Executed(counts)) = &outcome {
            self.reclaim_if(counts.journaled).await;
        }
        self.0.maintenance.wake.notify_one();
        outcome
    }

    pub(super) async fn run_lifecycle(&self, pass: Pass) -> Result<LifecycleOutcome, CatalogError> {
        let schedule = &self.0.maintenance.lifecycle;
        let _pass = schedule.pass.acquire().await.map_err(unavailable)?;
        if schedule.execution == crate::config::LifecycleExecution::Disabled {
            return Ok(LifecycleOutcome::Disabled);
        }
        let now = self.0.policy.clock.now();
        if matches!(pass, Pass::Scheduled) {
            let next = schedule.scheduled_at(now);
            if next.is_none_or(|due| now < due) {
                return Ok(LifecycleOutcome::Executed(LifecycleCounts {
                    next,
                    ..Default::default()
                }));
            }
        }
        schedule.dirty.store(false, Ordering::Release);
        {
            let mut state = schedule.state();
            state.last_scan = Some(now);
            #[cfg(test)]
            {
                state.scans += 1;
            }
        }
        let mut scan = ScanGuard {
            inner: &self.0,
            complete: false,
        };
        let result = self.sweep_lifecycle(now).await;
        let inner = self.0.clone();
        let capped = result
            .as_ref()
            .is_ok_and(|outcome| outcome.applied() == ACTION_LIMIT);
        let next = result.as_ref().ok().and_then(|outcome| outcome.next);
        let failed = result.is_err();
        let next = self
            .run::<_, CatalogError>(move |connection| {
                let armed = sql::scalar(connection, HAS_RULES, [])?;
                inner
                    .maintenance
                    .lifecycle
                    .armed
                    .store(armed, Ordering::Release);
                if !armed {
                    inner
                        .maintenance
                        .lifecycle
                        .dirty
                        .store(false, Ordering::Release);
                }
                if failed || capped {
                    inner
                        .maintenance
                        .lifecycle
                        .dirty
                        .store(true, Ordering::Release);
                }
                let next = if capped {
                    Some(now)
                } else if inner.maintenance.lifecycle.dirty.load(Ordering::Acquire) {
                    next.into_iter().chain(now.checked_add(COALESCE)).min()
                } else {
                    next
                };
                let mut state = inner.maintenance.lifecycle.state();
                state.next = next;
                if failed {
                    state.last_scan = None;
                }
                Ok(next)
            })
            .await?;
        scan.complete = true;
        result.map(|mut outcome| {
            outcome.next = next;
            LifecycleOutcome::Executed(outcome)
        })
    }

    async fn sweep_lifecycle(&self, now: SystemTime) -> Result<LifecycleCounts, CatalogError> {
        self.run::<_, CatalogError>(|connection| {
            sql::exec_on_writer(connection, FORGET_STALE_QUARANTINE, [])?;
            Ok(())
        })
        .await?;
        let mut outcome = LifecycleCounts::default();
        let mut after = super::After::Start;
        let mut failure = None;
        loop {
            let cursor = after.clone();
            let buckets = self
                .run::<_, CatalogError>(move |connection| {
                    Ok(connection
                        .prepare_cached(LIFECYCLE_BUCKETS)?
                        .query_map(params![cursor, BUCKET_PAGE], |row| {
                            Ok((row.get::<_, String>(0)?, row.get::<_, Incarnation>(1)?))
                        })?
                        .collect::<rusqlite::Result<Vec<_>>>()?)
                })
                .await?;
            if buckets.is_empty() {
                break;
            }
            for (bucket, incarnation) in buckets {
                let name = bucket.clone();
                let (page, error) = self
                    .sweep_lifecycle_bucket(
                        bucket,
                        incarnation,
                        now,
                        ACTION_LIMIT - outcome.applied(),
                    )
                    .await;
                outcome.record(page);
                if let Some(error) = error {
                    if self.shutdown_interrupted(&error) {
                        return Err(failure.unwrap_or(error));
                    }
                    crate::diagnostics::emit(
                        crate::diagnostics::LogLevel::Warn,
                        crate::diagnostics::Event::LifecycleBucketFailed,
                        serde_json::json!({"bucket":name,"message":error.to_string()}),
                    );
                    if failure.is_none() {
                        failure = Some(error);
                    }
                }
                if outcome.applied() == ACTION_LIMIT {
                    return failure.map_or(Ok(outcome), Err);
                }
                after = super::After::Key(name);
            }
        }
        failure.map_or(Ok(outcome), Err)
    }

    async fn sweep_lifecycle_bucket(
        &self,
        bucket: String,
        incarnation: Incarnation,
        now: SystemTime,
        limit: u64,
    ) -> (LifecycleCounts, Option<CatalogError>) {
        let (mut outcome, error) = self
            .sweep_lifecycle_abort(&bucket, incarnation, now, limit)
            .await;
        if error.is_some() || outcome.applied() == limit {
            return (outcome, error);
        }
        let mut cursor = None;
        let mut rules = BucketRules::Absent;
        loop {
            let bucket = bucket.clone();
            let remaining = limit - outcome.applied();
            let page = self
                .run::<_, CatalogError>(move |connection| {
                    sweep_page(
                        connection,
                        &bucket,
                        incarnation,
                        cursor,
                        now,
                        remaining,
                        rules,
                    )
                    .map_err(unavailable)
                })
                .await;
            let page = match page {
                Ok(page) => page,
                Err(error) => return (outcome, Some(error)),
            };
            outcome.record(page.outcome);
            cursor = page.after;
            rules = page.rules;
            if cursor.is_none() || outcome.applied() == limit {
                return (outcome, None);
            }
        }
    }
}

#[must_use = "dropping an incomplete scan guard schedules another maintenance pass"]
struct ScanGuard<'a> {
    inner: &'a Inner,
    complete: bool,
}

impl Drop for ScanGuard<'_> {
    fn drop(&mut self) {
        if !self.complete {
            self.inner
                .maintenance
                .lifecycle
                .dirty
                .store(true, Ordering::Release);
            self.inner.maintenance.wake.notify_one();
        }
    }
}

type Cursor = (String, i64);

struct Page {
    outcome: LifecycleCounts,
    after: Option<Cursor>,
    rules: BucketRules,
}

enum BucketRules {
    Absent,
    Quarantined,
    Ready {
        stored: String,
        location: LocationKind,
        rules: Vec<LifecycleRule>,
    },
}

fn sweep_page(
    connection: &mut Connection,
    bucket: &str,
    incarnation: Incarnation,
    cursor: Option<Cursor>,
    now: SystemTime,
    limit: u64,
    cached: BucketRules,
) -> Result<Page, ObjectError> {
    let transaction = sql::immediate(connection)?;
    let mut diagnostics = Vec::new();
    let rules = bucket_rules(&transaction, bucket, incarnation, cached, &mut diagnostics)?;
    let BucketRules::Ready { rules: parsed, .. } = &rules else {
        transaction.commit()?;
        emit_quarantines(diagnostics);
        return Ok(Page {
            outcome: LifecycleCounts::default(),
            after: None,
            rules,
        });
    };
    let read_version = |row: &rusqlite::Row<'_>| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, i64>(1)?,
            row.get::<_, u64>(2)?,
        ))
    };
    let versions = if let Some((name, generation)) = cursor {
        transaction
            .prepare_cached(VERSION_SCAN)?
            .query_map(
                params![bucket, name, generation, VERSION_PAGE],
                read_version,
            )?
            .collect::<rusqlite::Result<Vec<_>>>()?
    } else {
        transaction
            .prepare_cached(VERSION_FIRST)?
            .query_map(params![bucket, VERSION_PAGE], read_version)?
            .collect::<rusqlite::Result<Vec<_>>>()?
    };
    let after = (versions.len() == VERSION_PAGE)
        .then(|| {
            versions
                .last()
                .map(|(name, generation, _)| (name.clone(), *generation))
        })
        .flatten();
    let mut outcome = LifecycleCounts::default();
    let mut deleted_name = None;
    for (name, generation, newer) in &versions {
        let target = ObjectTarget::new(bucket, name.as_str(), *generation);
        let result = evaluate_version(
            &transaction,
            &VersionCandidate {
                target: &target,
                // An earlier deletion of the same name changes this version's count. Archiving
                // keeps the newer generation visible to the count.
                newer_versions: (deleted_name != Some(name)).then_some(*newer),
            },
            parsed,
            now,
            incarnation,
            &mut diagnostics,
            limit - outcome.applied(),
        )?;
        if result.deleted > 0 {
            deleted_name = Some(name);
        }
        outcome.record(result);
        if outcome.applied() == limit {
            break;
        }
    }
    #[cfg(test)]
    let data_dir = super::fault::database_dir(&transaction);
    #[cfg(test)]
    if outcome.applied() > 0 {
        super::fault::hit(&data_dir, super::fault::Step::LifecycleCommit)
            .map_err(objects::object_unavailable)?;
    }
    transaction.commit()?;
    emit_quarantines(diagnostics);
    #[cfg(test)]
    if outcome.applied() > 0 {
        super::fault::hit(&data_dir, super::fault::Step::LifecycleCommitted)
            .map_err(objects::object_unavailable)?;
    }
    Ok(Page {
        outcome,
        after,
        rules,
    })
}

fn bucket_rules(
    transaction: &sql::WriteTx<'_>,
    bucket: &str,
    incarnation: Incarnation,
    cached: BucketRules,
    diagnostics: &mut Vec<QuarantineEvent>,
) -> Result<BucketRules, ObjectError> {
    let stored: Option<(String, Incarnation, String)> = sql::row(transaction,
        "SELECT lifecycle, incarnation, location_type FROM buckets JOIN bucket_incarnations ON bucket = name WHERE name = ?1",
        [bucket], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?))).optional()?;
    let Some((stored, current, location)) = stored else {
        return Ok(BucketRules::Absent);
    };
    if current != incarnation {
        return Ok(BucketRules::Absent);
    }
    let location = LocationKind::from_stored(&location);
    if let BucketRules::Ready {
        stored: previous,
        location: previous_location,
        ..
    } = &cached
        && *previous == stored
        && Some(*previous_location) == location
    {
        return Ok(cached);
    }
    // A type no release wrote cannot tell which transitions the bucket allows, so its rules wait
    // in quarantine like rules that no longer decode.
    let rules = location
        .ok_or_else(|| {
            CatalogError::Corrupt(crate::cause::BackendCause::new(
                "invalid stored bucket location type",
            ))
        })
        .and_then(|location| {
            let values =
                serde_json::from_str::<Vec<serde_json::Value>>(&stored).map_err(unavailable)?;
            let mut rules = LifecycleRules::from_stored(&values)?.into_vec();
            rules.retain(|rule| rule.action.runs_in(location));
            Ok((location, rules))
        });
    match rules {
        Ok((location, rules)) => {
            clear_quarantine(
                transaction,
                QuarantineKey::Rules {
                    bucket,
                    incarnation,
                },
            )?;
            Ok(BucketRules::Ready {
                stored,
                location,
                rules,
            })
        }
        Err(error) => {
            if let Some(event) = quarantine(
                transaction,
                QuarantineKey::Rules {
                    bucket,
                    incarnation,
                },
                &stored,
                crate::diagnostics::Event::LifecycleRulesQuarantined,
                &error,
            )? {
                diagnostics.push(event);
            }
            Ok(BucketRules::Quarantined)
        }
    }
}

struct VersionCandidate<'a> {
    target: &'a ObjectTarget<i64>,
    newer_versions: Option<u64>,
}

fn evaluate_version(
    transaction: &sql::WriteTx<'_>,
    candidate: &VersionCandidate<'_>,
    rules: &[LifecycleRule],
    now: SystemTime,
    incarnation: Incarnation,
    diagnostics: &mut Vec<QuarantineEvent>,
    limit: u64,
) -> Result<LifecycleCounts, ObjectError> {
    let target = candidate.target;
    let key = QuarantineKey::Version {
        bucket: target.bucket.as_str(),
        incarnation,
        name: &target.name,
        generation: target.generation,
    };
    let plan = match plan_version(transaction, target, rules, now, candidate.newer_versions) {
        Ok(plan) => plan,
        Err(error) if deterministic_read_error(&error) => {
            let revision: String = sql::scalar(
                transaction,
                "SELECT CAST(metageneration AS TEXT) FROM objects WHERE bucket = ?1 AND name = ?2 AND generation = ?3",
                params![target.bucket, target.name, target.generation],
            )?;
            if let Some(event) = quarantine(
                transaction,
                key,
                &revision,
                crate::diagnostics::Event::LifecycleVersionQuarantined,
                &error,
            )? {
                diagnostics.push(event);
            }
            return Ok(LifecycleCounts {
                scanned: 1,
                skipped: 1,
                ..Default::default()
            });
        }
        Err(error) => return Err(error),
    };
    clear_quarantine(transaction, key)?;
    let (mut outcome, mut selected) = plan;
    while let Some((record, action)) = selected {
        match action {
            PlannedAction::Delete => {
                outcome.record(retire_version(transaction, &record, now)?);
                outcome.next = None;
                break;
            }
            PlannedAction::SetStorageClass(class) => {
                transition_version(transaction, record, class, now)?;
                outcome.transitioned += 1;
            }
        }
        if outcome.applied() == limit {
            outcome.next = Some(now);
            break;
        }
        // Re-evaluate the changed class in this transaction, up to the shared action budget.
        let (next, action) = plan_version(transaction, target, rules, now, None)?;
        outcome.blocked += next.blocked;
        outcome.next = next.next;
        selected = action;
    }
    Ok(outcome)
}

fn deterministic_read_error(error: &ObjectError) -> bool {
    match error {
        ObjectError::Corrupt(_)
        | ObjectError::InvalidFixedMetadata(_)
        | ObjectError::Metadata(_) => true,
        ObjectError::Unavailable(cause) => matches!(
            cause.typed_source(),
            Some(Link::Sqlite(
                rusqlite::Error::FromSqlConversionFailure(..)
                    | rusqlite::Error::IntegralValueOutOfRange(..)
                    | rusqlite::Error::InvalidColumnType(..)
            ))
        ),
        ObjectError::BucketNotFound
        | ObjectError::ObjectNotFound
        | ObjectError::PreconditionFailed
        | ObjectError::Component(_)
        | ObjectError::PublicAccessPrevention
        | ObjectError::OverwriteForbidden(_)
        | ObjectError::ActiveHold(_)
        | ObjectError::ObjectRetentionNotMet(_)
        | ObjectError::UnlockedRetentionOverrideRequired
        | ObjectError::LockedRetention
        | ObjectError::ObjectNotSoftDeleted
        | ObjectError::SoftDeletePolicyRequired(_)
        | ObjectError::Denied(_)
        | ObjectError::Forbidden
        | ObjectError::NotModified
        | ObjectError::WriteNotModified
        | ObjectError::SourceNotModified
        | ObjectError::ChecksumMismatch
        | ObjectError::HashMismatch(_)
        | ObjectError::TooLarge
        | ObjectError::UniformAccessPredefinedAcl
        | ObjectError::UniformAccessAclUpdate
        | ObjectError::InvalidDerivedArgument(_)
        | ObjectError::ComposeClassMismatch { .. }
        | ObjectError::DerivedTransferNotFound
        | ObjectError::DerivedTransferExpired
        | ObjectError::DerivedTransferBusy
        | ObjectError::DerivedTransferIncomplete
        | ObjectError::UnsupportedMetadata(_)
        | ObjectError::CustomerEncryption(_)
        | ObjectError::BodyAborted(_)
        | ObjectError::Io(_) => false,
    }
}

fn plan_version(
    transaction: &sql::WriteTx<'_>,
    target: &ObjectTarget<i64>,
    rules: &[LifecycleRule],
    now: SystemTime,
    newer_versions: Option<u64>,
) -> Result<(LifecycleCounts, Option<(ObjectRecord, PlannedAction)>), ObjectError> {
    let object = match objects::selected(
        transaction,
        target.key(),
        Some(target.generation),
        Default::default(),
        objects::RequestKind::Read,
        &BucketAccess::Permissive,
    ) {
        Ok(object) => object,
        Err(ObjectError::ObjectNotFound) => return Ok((LifecycleCounts::default(), None)),
        Err(error) => return Err(error),
    };
    let newer_versions = match newer_versions {
        Some(count) => count,
        None => sql::scalar(
            transaction,
            newer_versions!("?1", "?2", "?3"),
            params![target.bucket, target.name, target.generation],
        )?,
    };
    let facts = version_facts(&object.record, newer_versions)?;
    let evaluation = evaluate(rules, &facts, now);
    let transition = matches!(
        evaluation,
        Evaluation::Act(PlannedAction::SetStorageClass(_))
    );
    let transition_due = || match evaluate(
        rules
            .iter()
            .filter(|rule| matches!(rule.action, LifecycleAction::SetStorageClass(_))),
        &facts,
        now,
    ) {
        Evaluation::Act(_) => None,
        Evaluation::Wait(next) => next.filter(|due| {
            matches!(evaluation, Evaluation::Wait(_))
                || matches!(
                    evaluate(rules, &facts, *due),
                    Evaluation::Act(PlannedAction::SetStorageClass(_))
                )
        }),
    };
    if !transition && object.record.has_hold() {
        return Ok((
            LifecycleCounts {
                scanned: 1,
                blocked: u64::from(matches!(evaluation, Evaluation::Act(PlannedAction::Delete))),
                next: transition_due(),
                ..Default::default()
            },
            None,
        ));
    }
    if !transition
        && let Some(until) = object.record.earliest_deletion_time()
        && until > crate::object::unix_nanos::UnixNanos::from(now)
    {
        let next = wakeup_at(until, now.into()).and_then(|until| {
            match evaluate(
                rules
                    .iter()
                    .filter(|rule| matches!(rule.action, LifecycleAction::Delete)),
                &facts,
                until,
            ) {
                Evaluation::Act(_) => Some(until),
                Evaluation::Wait(next) => next,
            }
        });
        let next = next.into_iter().chain(transition_due()).min();
        return Ok((
            LifecycleCounts {
                scanned: 1,
                blocked: u64::from(matches!(evaluation, Evaluation::Act(PlannedAction::Delete))),
                next,
                ..Default::default()
            },
            None,
        ));
    }
    let (action, next) = match evaluation {
        Evaluation::Act(action) => (Some((object.record, action)), None),
        Evaluation::Wait(next) => (None, next),
    };
    let outcome = LifecycleCounts {
        scanned: 1,
        next,
        ..Default::default()
    };
    Ok((outcome, action))
}

fn transition_version(
    transaction: &sql::WriteTx<'_>,
    mut record: ObjectRecord,
    class: StorageClass,
    now: SystemTime,
) -> Result<(), ObjectError> {
    record.metageneration = record
        .metageneration
        .checked_next()
        .ok_or_else(|| objects::object_unavailable("metageneration exhausted"))?;
    let micros = super::unix_micros(now.max(record.updated).max(record.time_created))?;
    record.updated = super::system_time_micros(micros)?;
    record.time_storage_class_updated = Some(record.updated);
    record.storage_class = class;
    sql::exec(
        transaction,
        "UPDATE objects SET storage_class = ?4, metageneration = ?5, updated = ?6, time_storage_class_updated = ?6 WHERE bucket = ?1 AND name = ?2 AND generation = ?3",
        params![
            record.bucket,
            record.name,
            record.generation,
            class,
            record.metageneration,
            micros
        ],
    )?;
    super::notification_outbox::metadata_updated(
        transaction,
        crate::notification::NotificationMode::Emit,
        &record,
    )
    .map_err(ObjectError::from)
}

fn retire_version(
    transaction: &sql::WriteTx<'_>,
    record: &ObjectRecord,
    now: SystemTime,
) -> Result<LifecycleCounts, ObjectError> {
    record.check_retention(now)?;
    let target = ObjectTarget::new(
        &record.bucket,
        &record.name,
        record.time_deleted.map(|_| record.generation.get()),
    );
    // The maintenance pass records soft-delete deadlines in its following expiry sweep.
    let deleted = objects::delete_in_transaction(
        transaction,
        &target,
        objects::DeleteContext {
            now,
            conditions: Default::default(),
            access: &BucketAccess::Permissive,
        },
    )?;
    let archived = deleted.retirement == objects::Retirement::Noncurrent;
    Ok(LifecycleCounts {
        journaled: deleted.retired.into(),
        deleted: u64::from(!archived),
        archived: u64::from(archived),
        ..Default::default()
    })
}

fn version_facts(
    record: &ObjectRecord,
    newer_versions: u64,
) -> Result<VersionFacts<'_>, ObjectError> {
    let custom_time = record
        .custom_time
        .as_ref()
        .map(CustomTime::instant)
        .transpose()?;
    // Creation/noncurrent times are already SystemTime: catalog decoding rejects out-of-range values.
    // Custom-Time is accepted as RFC3339 text even before Windows' 1601 epoch; keep its integer time.
    Ok(VersionFacts {
        name: &record.name,
        size: record.size,
        storage_class: record.storage_class,
        time_created: record.time_created.into(),
        custom_time,
        noncurrent_time: record.time_deleted.map(UnixNanos::from),
        newer_versions,
    })
}

/// A row of the TEMP `lifecycle_quarantine` table.
#[derive(Clone, Copy)]
enum QuarantineKey<'a> {
    /// The bucket's stored rules could not be parsed.
    Rules {
        bucket: &'a str,
        incarnation: Incarnation,
    },
    /// One object version's stored metadata could not be restored.
    Version {
        bucket: &'a str,
        incarnation: Incarnation,
        name: &'a str,
        generation: i64,
    },
}

impl<'a> QuarantineKey<'a> {
    fn bucket(self) -> &'a str {
        match self {
            Self::Rules { bucket, .. } | Self::Version { bucket, .. } => bucket,
        }
    }

    fn incarnation(self) -> Incarnation {
        match self {
            Self::Rules { incarnation, .. } | Self::Version { incarnation, .. } => incarnation,
        }
    }

    /// `WITHOUT ROWID` key columns cannot be NULL, so rules use the empty name and generation 0,
    /// which no object version has; `sweep_lifecycle` relies on `generation != 0`.
    fn name(self) -> &'a str {
        match self {
            Self::Rules { .. } => "",
            Self::Version { name, .. } => name,
        }
    }

    fn generation(self) -> i64 {
        match self {
            Self::Rules { .. } => 0,
            Self::Version { generation, .. } => generation,
        }
    }
}

fn quarantine(
    transaction: &sql::WriteTx<'_>,
    key: QuarantineKey<'_>,
    revision: &str,
    event: crate::diagnostics::Event,
    error: &dyn std::error::Error,
) -> Result<Option<QuarantineEvent>, ObjectError> {
    // History uses SQLite's bounded cache (and the memory backend's existing TEMP quota).
    const QUARANTINE: &str = "INSERT INTO lifecycle_quarantine (bucket, incarnation, name, generation, revision) VALUES (?1, ?2, ?3, ?4, ?5) ON CONFLICT (bucket, incarnation, name, generation) DO UPDATE SET revision = excluded.revision WHERE revision != excluded.revision";
    let changed = transaction.prepare_cached(QUARANTINE)?.execute(params![
        key.bucket(),
        key.incarnation(),
        key.name(),
        key.generation(),
        revision
    ])?;
    Ok((changed > 0).then(|| {
        let message = format!(
            "Stored lifecycle input cannot be restored; it is skipped until repaired: {error}"
        );
        QuarantineEvent {
            event,
            fields: serde_json::json!({
                "bucket": key.bucket(),
                "name": key.name(),
                "generation": key.generation(),
                "message": message,
            }),
        }
    }))
}

struct QuarantineEvent {
    event: crate::diagnostics::Event,
    fields: serde_json::Value,
}

fn emit_quarantines(events: Vec<QuarantineEvent>) {
    // A rolled-back page must not report a quarantine whose deduplication record also rolled back.
    for event in events {
        crate::diagnostics::emit(
            crate::diagnostics::LogLevel::Warn,
            event.event,
            event.fields,
        );
    }
}

fn clear_quarantine(
    transaction: &sql::WriteTx<'_>,
    key: QuarantineKey<'_>,
) -> Result<(), ObjectError> {
    sql::exec(
        transaction,
        "DELETE FROM lifecycle_quarantine WHERE bucket = ?1 AND incarnation = ?2 AND name = ?3 AND generation = ?4",
        params![
            key.bucket(),
            key.incarnation(),
            key.name(),
            key.generation()
        ],
    )?;
    Ok(())
}
