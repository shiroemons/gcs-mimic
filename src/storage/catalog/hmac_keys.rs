//! Durable project HMAC key metadata for `projects.hmacKeys`.
//!
//! Keys are project-scoped catalog rows, independent of buckets. Retained deleted keys stay listed in
//! the `DELETED` state, as the JSON API reports them through `showDeletedKeys`, but their
//! secret is erased in the same transaction so that a later signature verifier cannot accept
//! it. Each key carries its own revision; the etag encodes it, and conditional updates compare
//! it inside the mutating transaction.
//! Successful deletion bounds retained tombstones to the newest 128 per project.
use super::{Catalog, CatalogError, UnixMillis, unavailable};
use crate::auth::{ProjectId, signature::HmacKeys};
use crate::storage::catalog::sql;
use rusqlite::{Connection, OptionalExtension, Row, params};
use std::time::SystemTime;

pub(in crate::storage) const SCHEMA: &str = "CREATE TABLE hmac_keys (
    access_id TEXT PRIMARY KEY COLLATE BINARY,
    project TEXT NOT NULL,
    service_account_email TEXT NOT NULL,
    secret TEXT CHECK((state = 'DELETED') = (secret IS NULL)),
    state TEXT NOT NULL CHECK(state IN ('ACTIVE', 'INACTIVE', 'DELETED')),
    time_created INTEGER NOT NULL,
    updated INTEGER NOT NULL,
    revision INTEGER NOT NULL CHECK(revision > 0)
) WITHOUT ROWID;
CREATE INDEX hmac_keys_project ON hmac_keys(project, access_id);
CREATE INDEX hmac_keys_service_account ON hmac_keys(project, service_account_email, state);
PRAGMA user_version = 32;";

/// Cloud Storage allows at most this many non-deleted keys per service account. The local
/// catalog counts them per project as well: the emulator does not know which project owns
/// a service account, so a global count would let one project exhaust another's quota.
pub(crate) const MAX_KEYS_PER_SERVICE_ACCOUNT: i64 = 10;
const MAX_DELETED_KEYS_PER_PROJECT: i64 = 128;

/// Service-account access IDs are 61 characters: the `GOOG1E` prefix and 55 characters.
const ACCESS_ID_PREFIX: &str = "GOOG1E";
const ACCESS_ID_RANDOM_CHARS: usize = 55;
/// 30 random bytes encode to the documented 40-character base64 secret without padding.
const SECRET_BYTES: usize = 30;
// HMAC secrets must remain 40 base64 characters without padding.
const _: () = assert!(SECRET_BYTES.is_multiple_of(3));

crate::choice::string_enum! {
    table
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(crate) enum HmacKeyState as pub(crate) as_str {
        Active => "ACTIVE",
        Inactive => "INACTIVE",
        Deleted => "DELETED",
    };
    sql(pub(crate) parse, "invalid HMAC key state")
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct HmacKeyRecord {
    pub(crate) access_id: String,
    pub(crate) project: String,
    pub(crate) service_account_email: String,
    pub(crate) state: HmacKeyState,
    pub(crate) time_created: SystemTime,
    pub(crate) updated: SystemTime,
    pub(crate) revision: i64,
}

impl HmacKeyRecord {
    pub(crate) fn etag(&self) -> String {
        crate::etag::policy_etag(self.revision)
    }
}

/// A newly created key; the secret is returned only from creation.
pub(crate) struct CreatedHmacKey {
    pub(crate) record: HmacKeyRecord,
    pub(crate) secret: String,
}

impl std::fmt::Debug for CreatedHmacKey {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("CreatedHmacKey")
            .field("record", &self.record)
            .field("secret", &"[REDACTED]")
            .finish()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct HmacKeyListQuery {
    pub(crate) project: ProjectId,
    pub(crate) service_account_email: Option<String>,
    pub(crate) show_deleted: bool,
    pub(crate) after: Option<String>,
    pub(crate) limit: usize,
}

#[derive(Debug, thiserror::Error)]
pub(crate) enum HmacKeyError {
    #[error("HMAC key not found")]
    NotFound,
    #[error("HMAC key precondition failed")]
    PreconditionFailed,
    /// The key is ACTIVE; it must be deactivated before deletion.
    #[error("active HMAC key must be deactivated before deletion")]
    DeleteActive,
    /// A DELETED key cannot be deleted again or change state.
    #[error("HMAC key is deleted")]
    Deleted,
    #[error("HMAC key limit reached")]
    LimitReached,
    #[error(transparent)]
    Catalog(CatalogError),
}

impl From<CatalogError> for HmacKeyError {
    fn from(error: CatalogError) -> Self {
        Self::Catalog(error)
    }
}

impl From<rusqlite::Error> for HmacKeyError {
    fn from(error: rusqlite::Error) -> Self {
        Self::Catalog(error.into())
    }
}

// A literal macro keeps the statements below static for the prepared statement cache.
macro_rules! hmac_columns {
    () => {
        "access_id, project, service_account_email, state, time_created, updated, revision"
    };
}
const SELECT_KEY: &str = concat!(
    "SELECT ",
    hmac_columns!(),
    " FROM hmac_keys WHERE access_id = ?1 AND project = ?2"
);
const ACTIVE_KEY: &str =
    "SELECT service_account_email, secret FROM hmac_keys WHERE access_id = ?1 AND state = 'ACTIVE'";
const LIVE_KEYS: &str = "SELECT count(*) FROM hmac_keys WHERE project = ?1 AND service_account_email = ?2 AND state != 'DELETED'";
const ACCESS_ID_TAKEN: &str = "SELECT EXISTS(SELECT 1 FROM hmac_keys WHERE access_id = ?1)";
const INSERT_KEY: &str = concat!(
    "INSERT INTO hmac_keys (access_id, project, service_account_email, secret, state, time_created, updated, revision)
                     VALUES (?1, ?2, ?3, ?4, 'ACTIVE', ?5, ?5, 1) RETURNING ",
    hmac_columns!()
);
const SET_STATE: &str = concat!(
    "UPDATE hmac_keys SET state = ?1, updated = max(?2, time_created), revision = revision + 1 WHERE access_id = ?3 RETURNING ",
    hmac_columns!()
);
const LIST_KEYS: &str = concat!(
    "SELECT ",
    hmac_columns!(),
    " FROM hmac_keys
     WHERE project = ?1
       AND (?2 IS NULL OR service_account_email = ?2)
       AND (?3 OR state != 'DELETED')
       AND (?4 IS NULL OR access_id > ?4)
     ORDER BY access_id LIMIT ?5"
);

fn record(row: &Row<'_>) -> rusqlite::Result<HmacKeyRecord> {
    Ok(HmacKeyRecord {
        access_id: row.get(0)?,
        project: row.get(1)?,
        service_account_email: row.get(2)?,
        state: row.get(3)?,
        time_created: row.get::<_, UnixMillis>(4)?.system_time()?,
        updated: row.get::<_, UnixMillis>(5)?.system_time()?,
        revision: row.get(6)?,
    })
}

fn select(
    connection: &Connection,
    project: &ProjectId,
    access_id: &str,
) -> Result<Option<HmacKeyRecord>, CatalogError> {
    sql::row(connection, SELECT_KEY, params![access_id, project], record)
        .optional()
        .map_err(unavailable)
}

fn random_bytes<const N: usize>() -> Result<[u8; N], CatalogError> {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).map_err(unavailable)?;
    Ok(bytes)
}

#[expect(
    clippy::indexing_slicing,
    reason = "masking with 31 bounds the index within the 32-byte base32 alphabet"
)]
fn generate_access_id() -> Result<String, CatalogError> {
    // 256 is a multiple of 32, so masking each byte draws base32 characters without bias.
    const ALPHABET: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
    let bytes = random_bytes::<ACCESS_ID_RANDOM_CHARS>()?;
    let mut access_id = String::with_capacity(ACCESS_ID_PREFIX.len() + ACCESS_ID_RANDOM_CHARS);
    access_id.push_str(ACCESS_ID_PREFIX);
    access_id.extend(
        bytes
            .iter()
            .map(|byte| char::from(ALPHABET[usize::from(byte & 31)])),
    );
    Ok(access_id)
}

fn generate_secret() -> Result<String, CatalogError> {
    Ok(crate::base64::encode(&random_bytes::<SECRET_BYTES>()?))
}

impl HmacKeys for Catalog {
    /// Read fresh signing material; revocation must take effect without a secret cache.
    async fn active_hmac_key(
        &self,
        access_id: &str,
    ) -> Result<Option<(String, String)>, CatalogError> {
        let access_id = access_id.to_owned();
        self.run_read::<_, CatalogError>(move |connection| {
            sql::row(connection, ACTIVE_KEY, [&access_id], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })
            .optional()
            .map_err(unavailable)
        })
        .await
    }
}

impl Catalog {
    pub(crate) async fn create_hmac_key(
        &self,
        project: &ProjectId,
        service_account_email: &str,
    ) -> Result<CreatedHmacKey, HmacKeyError> {
        let project = project.clone();
        let email = service_account_email.to_owned();
        let now = UnixMillis::try_from(self.0.policy.clock.now())?;
        self.run::<_, HmacKeyError>(move |connection| {
            let transaction = sql::immediate(connection)?;
            let live: i64 = sql::scalar(&transaction, LIVE_KEYS, params![project, email])?;
            if live >= MAX_KEYS_PER_SERVICE_ACCOUNT {
                return Err(HmacKeyError::LimitReached);
            }
            // A collision among 275 random bits is not expected; retrying keeps IDs unique anyway.
            let mut access_id = generate_access_id()?;
            while sql::scalar::<bool>(&transaction, ACCESS_ID_TAKEN, [&access_id])? {
                access_id = generate_access_id()?;
            }
            let secret = generate_secret()?;
            let record = sql::row(
                &transaction,
                INSERT_KEY,
                params![access_id, project, email, secret, now],
                record,
            )?;
            transaction.commit()?;
            Ok(CreatedHmacKey { record, secret })
        })
        .await
    }

    pub(crate) async fn get_hmac_key(
        &self,
        project: &ProjectId,
        access_id: &str,
    ) -> Result<HmacKeyRecord, HmacKeyError> {
        let project = project.clone();
        let access_id = access_id.to_owned();
        self.run_read::<_, CatalogError>(move |connection| select(connection, &project, &access_id))
            .await?
            .ok_or(HmacKeyError::NotFound)
    }

    pub(crate) async fn list_hmac_keys(
        &self,
        query: HmacKeyListQuery,
    ) -> Result<super::Page<HmacKeyRecord>, HmacKeyError> {
        let limit = super::PageLimit::<{ super::MAX_LIST_LIMIT - 1 }>::try_from(query.limit)
            .map_err(|_| CatalogError::InvalidMetadata("invalid HMAC key page size".into()))?
            .get();
        Ok(self
            .run_read::<_, CatalogError>(move |connection| {
                let mut statement = connection.prepare_cached(LIST_KEYS)?;
                let mut items = statement
                    .query_map(
                        params![
                            query.project,
                            query.service_account_email,
                            query.show_deleted,
                            query.after,
                            limit + 1
                        ],
                        record,
                    )?
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                let has_more = items.len() > limit;
                items.truncate(limit);
                Ok(super::Page { items, has_more })
            })
            .await?)
    }

    /// Change the state of a non-deleted key to ACTIVE or INACTIVE, optionally conditioned on
    /// the etag the caller last observed.
    pub(crate) async fn update_hmac_key_state(
        &self,
        project: &ProjectId,
        access_id: &str,
        state: HmacKeyState,
        etag: Option<String>,
    ) -> Result<HmacKeyRecord, HmacKeyError> {
        if state == HmacKeyState::Deleted {
            return Err(CatalogError::InvalidMetadata(
                "state can be set only to ACTIVE or INACTIVE; delete the key to make it DELETED"
                    .into(),
            )
            .into());
        }
        let project = project.clone();
        let access_id = access_id.to_owned();
        let now = UnixMillis::try_from(self.0.policy.clock.now())?;
        self.run::<_, HmacKeyError>(move |connection| {
            let transaction = sql::immediate(connection)?;
            let Some(current) = select(&transaction, &project, &access_id)? else {
                return Err(HmacKeyError::NotFound);
            };
            if etag.is_some_and(|etag| etag != current.etag()) {
                return Err(HmacKeyError::PreconditionFailed);
            }
            if current.state == HmacKeyState::Deleted {
                return Err(HmacKeyError::Deleted);
            }
            let record = sql::row(
                &transaction,
                SET_STATE,
                params![state, now, access_id],
                record,
            )?;
            transaction.commit()?;
            Ok(record)
        })
        .await
    }

    /// Mark an INACTIVE key DELETED and erase its secret.
    pub(crate) async fn delete_hmac_key(
        &self,
        project: &ProjectId,
        access_id: &str,
    ) -> Result<(), HmacKeyError> {
        let project = project.clone();
        let access_id = access_id.to_owned();
        let now = UnixMillis::try_from(self.0.policy.clock.now())?;
        self.run::<_, HmacKeyError>(move |connection| {
            let transaction = sql::immediate(connection)?;
            let Some(current) = select(&transaction, &project, &access_id)? else {
                return Err(HmacKeyError::NotFound);
            };
            match current.state {
                HmacKeyState::Active => return Err(HmacKeyError::DeleteActive),
                HmacKeyState::Deleted => return Err(HmacKeyError::Deleted),
                HmacKeyState::Inactive => {}
            }
            sql::exec(&transaction,
                    "UPDATE hmac_keys SET state = 'DELETED', secret = NULL, updated = max(?1, time_created), revision = revision + 1 WHERE access_id = ?2", params![now, access_id])?;
            sql::exec(&transaction,
                "DELETE FROM hmac_keys WHERE access_id IN (SELECT access_id FROM hmac_keys WHERE project=?1 AND state='DELETED' ORDER BY updated DESC, access_id DESC LIMIT -1 OFFSET ?2)", params![project, MAX_DELETED_KEYS_PER_PROJECT])?;
            transaction.commit()?;
            Ok(())
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::catalog::read_pool::tests::assert_point_read;
    use crate::test_support::TestDir;

    #[tokio::test]
    async fn hmac_reads_see_the_committed_key() {
        let dir = TestDir::new();
        let catalog = Catalog::open(&dir.0).await.unwrap();
        let project = "project".parse().unwrap();
        let written = catalog
            .create_hmac_key(&project, "signer@example.invalid")
            .await
            .unwrap();
        let id = &written.record.access_id;
        assert_point_read(&catalog, async || {
            let (email, secret) = catalog.active_hmac_key(id).await.unwrap().unwrap();
            assert_eq!(email, written.record.service_account_email);
            assert!(secret == written.secret);
        })
        .await;
        assert_point_read(&catalog, async || {
            assert_eq!(
                catalog.get_hmac_key(&project, id).await.unwrap(),
                written.record
            );
        })
        .await;
        assert_point_read(&catalog, async || {
            let page = catalog
                .list_hmac_keys(HmacKeyListQuery {
                    project: project.clone(),
                    service_account_email: None,
                    show_deleted: false,
                    after: None,
                    limit: 1,
                })
                .await
                .unwrap();
            assert_eq!(page.items.as_slice(), std::slice::from_ref(&written.record));
            assert!(!page.has_more);
        })
        .await;
        catalog.close().await.unwrap();
    }

    #[tokio::test]
    async fn deleted_key_retention_is_bounded_per_project_without_changing_live_quota() {
        use std::{
            sync::Arc,
            time::{Duration, UNIX_EPOCH},
        };
        let clock = Arc::new(crate::clock::ManualClock::new(UNIX_EPOCH));
        let catalog = Catalog::open_memory_for_server(
            1024 * 1024,
            1024 * 1024,
            clock.clone(),
            super::super::admin::LocalAdmin::Disabled,
        )
        .await
        .unwrap();
        let other = catalog
            .create_hmac_key(&"other".parse().unwrap(), "signer@example.invalid")
            .await
            .unwrap();
        catalog
            .update_hmac_key_state(
                &"other".parse().unwrap(),
                &other.record.access_id,
                HmacKeyState::Inactive,
                None,
            )
            .await
            .unwrap();
        catalog
            .delete_hmac_key(&"other".parse().unwrap(), &other.record.access_id)
            .await
            .unwrap();
        let mut oldest = None;
        for index in 0..=MAX_DELETED_KEYS_PER_PROJECT {
            clock.set(UNIX_EPOCH + Duration::from_secs(index as u64));
            let key = catalog
                .create_hmac_key(&"project".parse().unwrap(), "signer@example.invalid")
                .await
                .unwrap();
            oldest.get_or_insert_with(|| key.record.access_id.clone());
            catalog
                .update_hmac_key_state(
                    &"project".parse().unwrap(),
                    &key.record.access_id,
                    HmacKeyState::Inactive,
                    None,
                )
                .await
                .unwrap();
            catalog
                .delete_hmac_key(&"project".parse().unwrap(), &key.record.access_id)
                .await
                .unwrap();
        }
        for _ in 0..MAX_KEYS_PER_SERVICE_ACCOUNT {
            catalog
                .create_hmac_key(&"project".parse().unwrap(), "signer@example.invalid")
                .await
                .unwrap();
        }
        assert!(matches!(
            catalog
                .create_hmac_key(&"project".parse().unwrap(), "signer@example.invalid")
                .await,
            Err(HmacKeyError::LimitReached)
        ));
        let page = catalog
            .list_hmac_keys(HmacKeyListQuery {
                project: "project".parse().unwrap(),
                service_account_email: None,
                show_deleted: true,
                after: None,
                limit: 1000,
            })
            .await
            .unwrap();
        assert_eq!(
            page.items
                .iter()
                .filter(|key| key.state == HmacKeyState::Deleted)
                .count(),
            MAX_DELETED_KEYS_PER_PROJECT as usize
        );
        assert_eq!(
            page.items
                .iter()
                .filter(|key| key.state == HmacKeyState::Active)
                .count(),
            MAX_KEYS_PER_SERVICE_ACCOUNT as usize
        );
        assert!(matches!(
            catalog
                .get_hmac_key(&"project".parse().unwrap(), oldest.as_deref().unwrap())
                .await,
            Err(HmacKeyError::NotFound)
        ));
        assert_eq!(
            catalog
                .get_hmac_key(&"other".parse().unwrap(), &other.record.access_id)
                .await
                .unwrap()
                .state,
            HmacKeyState::Deleted
        );
        catalog.close().await.unwrap();
    }

    #[test]
    fn catalog_failure_preserves_its_error_chain() {
        let error = HmacKeyError::from(CatalogError::Io(
            std::io::Error::new(std::io::ErrorKind::PermissionDenied, "key catalog denied").into(),
        ));
        assert!(crate::error::causes(&error).any(<dyn std::error::Error>::is::<std::io::Error>));
        assert!(
            crate::error::causes(&error)
                .any(|cause| cause.to_string().contains("key catalog denied"))
        );
    }

    #[tokio::test]
    async fn signing_lookup_never_caches_state_or_exposes_secrets_in_debug() {
        let dir = TestDir::new();
        let catalog = Catalog::open(&dir.0).await.unwrap();
        let created = catalog
            .create_hmac_key(&"project".parse().unwrap(), "signer@example.invalid")
            .await
            .unwrap();
        assert!(!format!("{created:?}").contains(&created.secret));
        let (email, secret) = catalog
            .active_hmac_key(&created.record.access_id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(email, "signer@example.invalid");
        assert!(secret == created.secret);
        catalog
            .update_hmac_key_state(
                &"project".parse().unwrap(),
                &created.record.access_id,
                HmacKeyState::Inactive,
                None,
            )
            .await
            .unwrap();
        assert!(
            catalog
                .active_hmac_key(&created.record.access_id)
                .await
                .unwrap()
                .is_none()
        );
        catalog
            .delete_hmac_key(&"project".parse().unwrap(), &created.record.access_id)
            .await
            .unwrap();
        assert!(
            catalog
                .active_hmac_key(&created.record.access_id)
                .await
                .unwrap()
                .is_none()
        );
        assert!(catalog.active_hmac_key("unknown").await.unwrap().is_none());
        catalog.close().await.unwrap();
    }

    #[tokio::test]
    async fn previous_schema_migrates_and_keys_survive_reopen() {
        let dir = TestDir::new();
        let catalog = Catalog::open(&dir.0).await.unwrap();
        catalog.close().await.unwrap();
        let connection = Connection::open(dir.0.join("catalog.sqlite3")).unwrap();
        super::super::test_support::downgrade_hmac_key_schema(&connection);
        connection
            .execute_batch("PRAGMA user_version = 31;")
            .unwrap();
        drop(connection);
        let catalog = Catalog::open(&dir.0).await.unwrap();
        let created = catalog
            .create_hmac_key(&"project".parse().unwrap(), "sa@example.invalid")
            .await
            .unwrap();
        catalog.close().await.unwrap();
        let catalog = Catalog::open(&dir.0).await.unwrap();
        assert_eq!(
            catalog
                .get_hmac_key(&"project".parse().unwrap(), &created.record.access_id)
                .await
                .unwrap(),
            created.record
        );
        catalog.close().await.unwrap();
        let connection = Connection::open(dir.0.join("catalog.sqlite3")).unwrap();
        assert_eq!(
            connection
                .pragma_query_value(None, "user_version", |row| row.get::<_, i64>(0))
                .unwrap(),
            super::super::CATALOG_SCHEMA_VERSION
        );
    }

    #[tokio::test]
    async fn concurrent_creation_never_exceeds_the_per_account_limit() {
        let dir = TestDir::new();
        let catalog = Catalog::open(&dir.0).await.unwrap();
        let mut tasks = tokio::task::JoinSet::new();
        for _ in 0..16 {
            let catalog = catalog.clone();
            tasks.spawn(async move {
                catalog
                    .create_hmac_key(&"project".parse().unwrap(), "sa@example.invalid")
                    .await
            });
        }
        let (mut created, mut limited) = (0, 0);
        while let Some(result) = tasks.join_next().await {
            match result.unwrap() {
                Ok(_) => created += 1,
                Err(HmacKeyError::LimitReached) => limited += 1,
                Err(error) => panic!("{error:?}"),
            }
        }
        assert_eq!((created, limited), (10, 6));
        // Another project's keys for the same account do not consume this project's quota.
        catalog
            .create_hmac_key(&"other-project".parse().unwrap(), "sa@example.invalid")
            .await
            .unwrap();
        // Concurrent conditional updates with the same etag admit exactly one writer.
        let page = catalog
            .list_hmac_keys(HmacKeyListQuery {
                project: "project".parse().unwrap(),
                service_account_email: None,
                show_deleted: false,
                after: None,
                limit: 1,
            })
            .await
            .unwrap();
        let key = page.items[0].clone();
        assert!(page.has_more);
        let mut tasks = tokio::task::JoinSet::new();
        for _ in 0..4 {
            let (catalog, key) = (catalog.clone(), key.clone());
            tasks.spawn(async move {
                catalog
                    .update_hmac_key_state(
                        &key.project.parse().unwrap(),
                        &key.access_id,
                        HmacKeyState::Inactive,
                        Some(key.etag()),
                    )
                    .await
            });
        }
        let mut won = 0;
        while let Some(result) = tasks.join_next().await {
            match result.unwrap() {
                Ok(record) => {
                    won += 1;
                    assert_eq!(record.revision, key.revision + 1);
                }
                Err(HmacKeyError::PreconditionFailed) => {}
                Err(error) => panic!("{error:?}"),
            }
        }
        assert_eq!(won, 1);
        catalog.close().await.unwrap();
    }

    #[test]
    fn generated_access_ids_and_secrets_follow_the_documented_shapes() {
        let access_id = generate_access_id().unwrap();
        assert_eq!(access_id.len(), 61);
        assert!(access_id.starts_with("GOOG1E"));
        assert!(
            access_id
                .bytes()
                .all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit())
        );
        let secret = generate_secret().unwrap();
        assert_eq!(secret.len(), 40);
        assert!(
            secret
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'+' || byte == b'/')
        );
        assert_ne!(generate_access_id().unwrap(), access_id);
        assert_ne!(generate_secret().unwrap(), secret);
    }
}

#[cfg(test)]
#[test]
fn error_text_and_sources() {
    for (error, expected) in [
        (HmacKeyError::NotFound, "HMAC key not found"),
        (
            HmacKeyError::PreconditionFailed,
            "HMAC key precondition failed",
        ),
        (
            HmacKeyError::DeleteActive,
            "active HMAC key must be deactivated before deletion",
        ),
        (HmacKeyError::Deleted, "HMAC key is deleted"),
        (HmacKeyError::LimitReached, "HMAC key limit reached"),
        (
            HmacKeyError::Catalog(CatalogError::NotFound),
            "bucket not found",
        ),
    ] {
        assert_eq!(error.to_string(), expected);
        assert!(std::error::Error::source(&error).is_none());
        crate::error::assert_distinct_causes(&error);
    }
    let error = HmacKeyError::Catalog(CatalogError::Unavailable(
        crate::cause::BackendFailure::CatalogClosed.into(),
    ));
    assert_eq!(error.to_string(), "catalog unavailable: catalog is closed");
    assert!(
        std::error::Error::source(&error)
            .unwrap()
            .is::<crate::cause::BackendFailure>()
    );
    crate::error::assert_distinct_causes(&error);
}
