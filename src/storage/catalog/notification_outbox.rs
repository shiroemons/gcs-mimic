//! Payload snapshots belong to the object mutation transaction that they report.

use super::{Catalog, unavailable, unix_micros};
use crate::storage::catalog::sql;
use crate::{
    bucket::CatalogError,
    notification::{GlobalConfig, Message, Runtime},
};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::json;
use std::sync::Mutex;

mod worker;

pub(super) const SCHEMA: &str = "CREATE TABLE notification_outbox_state (
    singleton INTEGER PRIMARY KEY CHECK(singleton = 1),
    last_id INTEGER NOT NULL CHECK(typeof(last_id) = 'integer' AND last_id >= 0),
    pending_count INTEGER NOT NULL CHECK(pending_count BETWEEN 0 AND 4096),
    pending_bytes INTEGER NOT NULL CHECK(pending_bytes BETWEEN 0 AND 16777216)
) WITHOUT ROWID;
INSERT INTO notification_outbox_state VALUES (1, 0, 0, 0);
CREATE TABLE notification_outbox (
    id INTEGER PRIMARY KEY CHECK(id > 0),
    topic TEXT NOT NULL CHECK(length(CAST(topic AS BLOB)) <= 1024),
    message TEXT NOT NULL CHECK(length(CAST(message AS BLOB)) <= 131072 AND json_valid(message)),
    due INTEGER NOT NULL,
    attempts INTEGER NOT NULL CHECK(attempts BETWEEN 0 AND 63)
);
CREATE INDEX notification_outbox_due ON notification_outbox(due, id);
CREATE TRIGGER notification_outbox_insert AFTER INSERT ON notification_outbox BEGIN
    UPDATE notification_outbox_state SET pending_count = pending_count + 1,
        pending_bytes = pending_bytes + length(CAST(NEW.message AS BLOB)) + length(CAST(NEW.topic AS BLOB)) WHERE singleton = 1;
END;
CREATE TRIGGER notification_outbox_delete AFTER DELETE ON notification_outbox BEGIN
    UPDATE notification_outbox_state SET pending_count = pending_count - 1,
        pending_bytes = pending_bytes - length(CAST(OLD.message AS BLOB)) - length(CAST(OLD.topic AS BLOB)) WHERE singleton = 1;
END;
PRAGMA user_version = 38;";

pub(super) fn open(connection: &Connection) -> Result<(), CatalogError> {
    connection.execute_batch("CREATE TEMP TABLE notification_runtime (
        singleton INTEGER PRIMARY KEY CHECK(singleton = 1), bucket TEXT NOT NULL, config TEXT NOT NULL
    ) WITHOUT ROWID;").map_err(unavailable)
}

#[expect(
    clippy::disallowed_methods,
    reason = "catalog integrity is validated once at open"
)]
pub(super) fn validate(connection: &Connection) -> Result<(), CatalogError> {
    let valid: bool = connection.query_row(
        "SELECT count(*) = 1 AND min(last_id) >= (SELECT coalesce(max(id), 0) FROM notification_outbox) AND min(pending_count) = (SELECT count(*) FROM notification_outbox) AND min(pending_bytes) = (SELECT coalesce(sum(length(CAST(message AS BLOB)) + length(CAST(topic AS BLOB))), 0) FROM notification_outbox) FROM notification_outbox_state", [], |row| row.get(0)
    )?;
    if !valid {
        return Err(CatalogError::Corrupt(
            "invalid notification outbox accounting".into(),
        ));
    }
    Ok(())
}

pub(super) fn enqueue(
    connection: &sql::WriteTx<'_>,
    message: Message<'_>,
) -> Result<(), CatalogError> {
    let global: Option<(String, String)> = sql::row(
        connection,
        "SELECT bucket, config FROM notification_runtime WHERE singleton = 1",
        [],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )
    .optional()?;
    if let Some((bucket, stored)) = global
        && (bucket.is_empty() || bucket == message.object.bucket)
    {
        let config = crate::notification::NotificationConfig::from_stored(&stored)
            .map_err(|reason| CatalogError::Corrupt(reason.into()))?;
        if message.matches(&config) {
            insert(
                connection,
                config.topic.as_str(),
                &message.encode(&config, None)?,
                &message,
            )?;
        }
    }
    for record in super::notifications::read_all(connection, &message.object.bucket)? {
        if message.matches(&record.config) {
            insert(
                connection,
                record.config.topic.as_str(),
                &message.encode(&record.config, Some(record.id))?,
                &message,
            )?;
        }
    }
    Ok(())
}

pub(super) fn published(
    connection: &sql::WriteTx<'_>,
    record: &crate::object::ObjectRecord,
    previous: Option<&super::objects::StoredObject>,
    time: std::time::SystemTime,
) -> Result<(), CatalogError> {
    enqueue(
        connection,
        Message {
            event: crate::notification::Event::Finalize,
            object: record,
            time,
            replacement: previous.map(|stored| stored.record.generation.get()),
        },
    )
}

/// Reports a metadata change of `record` at its update time, unless `mode` suppresses it.
pub(super) fn metadata_updated(
    connection: &sql::WriteTx<'_>,
    mode: crate::notification::NotificationMode,
    record: &crate::object::ObjectRecord,
) -> Result<(), CatalogError> {
    if mode == crate::notification::NotificationMode::Suppress {
        return Ok(());
    }
    enqueue(
        connection,
        Message {
            event: crate::notification::Event::MetadataUpdate,
            object: record,
            time: record.updated,
            replacement: None,
        },
    )
}

/// Drops the oldest undelivered messages until one of `bytes` fits, in the transaction of the
/// object write it reports, so a rejected write drops nothing. Cloud Storage does not fail an
/// object write over its notifications, so an unreachable Pub/Sub costs the oldest events and not
/// the write. The publisher tolerates a row vanishing under it: what it already sent stays sent,
/// and acknowledging or rescheduling a missing row changes nothing.
fn make_room(connection: &sql::WriteTx<'_>, bytes: i64) -> Result<u64, CatalogError> {
    let mut evicted = 0;
    while sql::scalar::<bool>(
        connection,
        "SELECT pending_count >= 4096 OR pending_bytes + ?1 > 16777216 FROM notification_outbox_state WHERE singleton = 1",
        [bytes],
    )? {
        let deleted = sql::exec(
            connection,
            "DELETE FROM notification_outbox WHERE id = (SELECT min(id) FROM notification_outbox)",
            [],
        )?;
        if deleted == 0 {
            return Err(CatalogError::Corrupt(
                "invalid notification outbox accounting".into(),
            ));
        }
        evicted += 1;
    }
    Ok(evicted)
}

/// Evictions not yet reported. An outage evicts on every write, and a line per write would bury
/// every other event, so warnings are spaced out and carry the count since the last one.
struct EvictionLog {
    warned_at: Option<i64>,
    unreported: u64,
}

impl EvictionLog {
    const INTERVAL_MICROS: u64 = 60_000_000;

    /// Records `evicted` messages at `now` and returns how many to report, if a warning is due.
    fn record(&mut self, evicted: u64, now: i64) -> Option<u64> {
        self.unreported += evicted;
        if self
            .warned_at
            .is_some_and(|warned_at| now.abs_diff(warned_at) < Self::INTERVAL_MICROS)
        {
            return None;
        }
        self.warned_at = Some(now);
        Some(std::mem::take(&mut self.unreported))
    }
}

/// Process-wide because a server runs one catalog, and `insert` sees only its connection.
static EVICTIONS: Mutex<EvictionLog> = Mutex::new(EvictionLog {
    warned_at: None,
    unreported: 0,
});

fn warn_evicted(evicted: u64, now: i64) {
    let due = crate::sync::lock(&EVICTIONS).record(evicted, now);
    if let Some(evicted) = due {
        crate::diagnostics::emit(
            crate::diagnostics::LogLevel::Warn,
            crate::diagnostics::Event::NotificationOutboxEvicted,
            json!({
                "message": "The notification outbox is full, so the oldest undelivered messages were dropped; start or repair the configured local Pub/Sub emulator, or set pubsub_emulator_host to resume delivery",
                "evicted": evicted,
            }),
        );
    }
}

fn insert(
    connection: &sql::WriteTx<'_>,
    topic: &str,
    encoded: &str,
    message: &Message<'_>,
) -> Result<(), CatalogError> {
    let bytes = i64::try_from(topic.len() + encoded.len()).map_err(unavailable)?;
    let due = unix_micros(message.time)?;
    let evicted = make_room(connection, bytes)?;
    if evicted > 0 {
        warn_evicted(evicted, due);
    }
    let id: i64 = sql::optional_scalar(
        connection,
        "UPDATE notification_outbox_state SET last_id = last_id + 1 WHERE singleton = 1 AND last_id < 9223372036854775807 RETURNING last_id",
        [],
    )?
    .ok_or_else(|| unavailable("notification outbox ID exhausted"))?;
    sql::exec(
        connection,
        "INSERT INTO notification_outbox VALUES (?1, ?2, ?3, ?4, 0)",
        params![id, topic, encoded, due],
    )?;
    Ok(())
}

pub(crate) struct Pending {
    pub(crate) id: i64,
    pub(crate) topic: String,
    pub(crate) message: String,
    pub(crate) due: i64,
    pub(crate) attempts: u32,
}

impl Catalog {
    pub(crate) async fn configure_notifications(
        &self,
        runtime: &Runtime,
    ) -> Result<(), CatalogError> {
        let global: Option<GlobalConfig> = runtime.global.clone();
        self.run(move |connection| {
            let transaction = sql::deferred_write(connection)?;
            sql::exec(&transaction, "DELETE FROM notification_runtime", [])?;
            if let Some(global) = global {
                sql::exec(
                    &transaction,
                    "INSERT INTO notification_runtime VALUES (1, ?1, ?2)",
                    params![global.bucket, global.notification.to_stored()],
                )?;
            }
            transaction.commit().map_err(unavailable)
        })
        .await
    }

    pub(crate) async fn next_notification(&self) -> Result<Option<Pending>, CatalogError> {
        const NEXT: &str = "SELECT id, topic, message, due, attempts FROM notification_outbox ORDER BY due, id LIMIT 1";
        self.run_read(|connection| {
            sql::row(connection, NEXT, [], |row| {
                Ok(Pending {
                    id: row.get(0)?,
                    topic: row.get(1)?,
                    message: row.get(2)?,
                    due: row.get(3)?,
                    attempts: row.get(4)?,
                })
            })
            .optional()
            .map_err(unavailable)
        })
        .await
    }

    pub(crate) async fn acknowledge_notification(&self, id: i64) -> Result<(), CatalogError> {
        self.run(move |connection| {
            sql::exec_on_writer(
                connection,
                "DELETE FROM notification_outbox WHERE id = ?1",
                [id],
            )?;
            Ok(())
        })
        .await
    }

    pub(crate) async fn retry_notification(&self, id: i64, due: i64) -> Result<(), CatalogError> {
        const RETRY: &str = "UPDATE notification_outbox SET due = ?2, attempts = min(attempts + 1, 63) WHERE id = ?1";
        self.run(move |connection| {
            sql::exec_on_writer(connection, RETRY, params![id, due])?;
            Ok(())
        })
        .await
    }
}

#[cfg(test)]
mod tests;
