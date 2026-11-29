use super::{
    BucketAccess, Catalog, CatalogError, Identity, OBJECTS_DELETE, Policy, bucket_view::BucketView,
    objects::DeletePermission, unavailable,
};
use crate::storage::catalog::sql;
use rusqlite::{Connection, OptionalExtension, params};
use std::borrow::Borrow;

pub(super) const SCHEMA: &str = "CREATE TABLE bucket_policies (
    bucket TEXT PRIMARY KEY COLLATE BINARY,
    bindings TEXT NOT NULL CHECK(length(CAST(bindings AS BLOB)) <= 65536),
    revision INTEGER NOT NULL CHECK(revision > 0)
) WITHOUT ROWID;
CREATE TABLE policy_revision (
    singleton INTEGER PRIMARY KEY CHECK(singleton = 1),
    last_revision INTEGER NOT NULL CHECK(last_revision >= 0)
) WITHOUT ROWID;
PRAGMA user_version = 6;";

/// A policy's documented 1,500 principals can take more than the 64 KiB this column first allowed.
/// The new check backs up [`encoded_bindings`], which refuses a larger policy as a client error
/// before this could fail as a retryable server error. No table references this one, so dropping
/// it cascades nothing.
pub(super) const RAISED_BINDINGS_SCHEMA: &str = "CREATE TABLE bucket_policies_rebuilt (
    bucket TEXT PRIMARY KEY COLLATE BINARY,
    bindings TEXT NOT NULL CHECK(length(CAST(bindings AS BLOB)) <= 1048576),
    revision INTEGER NOT NULL CHECK(revision > 0)
) WITHOUT ROWID;
INSERT INTO bucket_policies_rebuilt SELECT bucket, bindings, revision FROM bucket_policies;
DROP TABLE bucket_policies;
ALTER TABLE bucket_policies_rebuilt RENAME TO bucket_policies;
PRAGMA user_version = 51;";

/// The API refuses more than the documented 1,500 principals, but an ACL edit adds members of its
/// own, up to one full ACL.
const MAX_STORED_MEMBERS: usize = 1500 + crate::acl::MAX_ENTRIES;
/// Matches the column's check. Every stored member fits in about 270 bytes, so real policies stay
/// under half of this; only unbounded text such as a custom role name can reach it.
const MAX_BINDINGS_BYTES: usize = 1024 * 1024;

const SELECT_BUCKET_PROJECT: &str = "SELECT project FROM buckets WHERE name = ?1";

/// Encodes a policy for its row. Every writer passes here, whichever API it serves, so nothing can
/// grow the column past its bounds or fail its check as a retryable server error.
fn encoded_bindings(policy: &Policy) -> Result<String, CatalogError> {
    let members: usize = policy
        .bindings
        .iter()
        .map(|binding| binding.members.len())
        .sum();
    if members > MAX_STORED_MEMBERS {
        return Err(CatalogError::InvalidMetadata(format!(
            "Policy exceeds {MAX_STORED_MEMBERS} principal occurrences, counting the ACL's grants; remove some before adding more."
        )));
    }
    let encoded = policy.bindings_json().to_string();
    if encoded.len() > MAX_BINDINGS_BYTES {
        return Err(CatalogError::InvalidMetadata(
            "Policy exceeds 1 MiB once encoded; shorten its role names.".into(),
        ));
    }
    Ok(encoded)
}

#[expect(
    clippy::disallowed_methods,
    reason = "validates catalog state once at open"
)]
pub(super) fn validate(connection: &Connection) -> Result<(), CatalogError> {
    let valid: bool = connection.query_row("SELECT count(*) = 1 AND min(singleton) = 1 AND min(last_revision) >= (SELECT coalesce(max(revision), 0) FROM bucket_policies) FROM policy_revision", [], |row| row.get(0))?;
    let complete: bool = connection.query_row("SELECT NOT EXISTS(SELECT 1 FROM buckets LEFT JOIN bucket_policies ON name = bucket WHERE bucket IS NULL) AND NOT EXISTS(SELECT 1 FROM bucket_policies LEFT JOIN buckets ON bucket = name WHERE name IS NULL)", [], |row| row.get(0))?;
    if !valid || !complete {
        return Err(unavailable("invalid bucket policy catalog state"));
    }
    Ok(())
}

#[expect(
    clippy::disallowed_methods,
    reason = "a one-time schema migration step"
)]
pub(super) fn migrate(connection: &mut Connection) -> Result<(), CatalogError> {
    let transaction = sql::deferred_write(connection)?;
    transaction.execute_batch(SCHEMA)?;
    transaction.execute("INSERT INTO policy_revision VALUES (1, 0)", [])?;
    // Keyset iteration keeps migration memory independent of the number of buckets.
    let mut after = super::After::Start;
    loop {
        let bucket: Option<(String, String)> = transaction
            .query_row(
                "SELECT name, project FROM buckets WHERE name > ?1 ORDER BY name LIMIT 1",
                [&after],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        let Some((name, project)) = bucket else { break };
        insert_policy(&transaction, &name, &Policy::default_for(&project))?;
        after = super::After::Key(name);
    }
    transaction.commit().map_err(unavailable)
}

pub(super) fn next_revision(connection: &Connection) -> Result<i64, CatalogError> {
    sql::scalar(connection, "UPDATE policy_revision SET last_revision = last_revision + 1 WHERE singleton = 1 AND last_revision < 9223372036854775807 RETURNING last_revision", [])
        .map_err(unavailable)
}

pub(super) fn insert_policy(
    connection: &sql::WriteTx<'_>,
    bucket: &str,
    policy: &Policy,
) -> Result<(), CatalogError> {
    let encoded = encoded_bindings(policy)?;
    let revision = next_revision(connection)?;
    sql::exec(
        connection,
        "INSERT INTO bucket_policies VALUES (?1, ?2, ?3)",
        params![bucket, encoded, revision],
    )?;
    Ok(())
}

pub(super) fn read_policy(connection: &Connection, bucket: &str) -> Result<Policy, CatalogError> {
    let (bindings, revision): (String, i64) = sql::row(
        connection,
        "SELECT bindings, revision FROM bucket_policies WHERE bucket = ?1",
        [bucket],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    Policy::from_stored(&bindings, crate::etag::policy_etag(revision))
        .map_err(|reason| CatalogError::Corrupt(reason.into()))
}

pub(super) fn store_policy(
    connection: &sql::WriteTx<'_>,
    bucket: &str,
    policy: &mut Policy,
) -> Result<(), CatalogError> {
    let encoded = encoded_bindings(policy)?;
    let revision = next_revision(connection)?;
    sql::exec(
        connection,
        "UPDATE bucket_policies SET bindings = ?2, revision = ?3 WHERE bucket = ?1",
        params![bucket, encoded, revision],
    )?;
    policy.etag = Some(crate::etag::policy_etag(revision));
    Ok(())
}

pub(super) fn advance_acl_revision(
    connection: &sql::WriteTx<'_>,
    bucket: &str,
    updated: i64,
) -> Result<(), CatalogError> {
    let changed = sql::exec(
        connection,
        "UPDATE buckets SET metageneration=metageneration+1,updated=?2,updated_nanos=0 WHERE name=?1 AND metageneration<9223372036854775807",
        params![bucket, updated],
    )?;
    if changed != 1 {
        return Err(unavailable("bucket metageneration exhausted"));
    }
    Ok(())
}

/// The refusal of `permission` in `bucket`. A missing bucket gets the same refusal as an
/// existing one, so it reveals nothing about existence.
pub(super) fn denied(
    identity: Option<&Identity>,
    permission: crate::auth::Permission,
    bucket: &str,
) -> CatalogError {
    CatalogError::Denied(crate::auth::Denied::new(
        identity,
        permission,
        crate::auth::denied::Resource::in_bucket(permission, bucket),
    ))
}

impl BucketAccess {
    /// A caller with no grant anywhere cannot learn that a bucket is missing.
    pub(super) fn missing_bucket_denial(&self, bucket: &str) -> Option<CatalogError> {
        if let Self::Policy {
            identity,
            permission,
            ..
        } = self
            && !identity
                .as_ref()
                .is_some_and(|identity| identity.allows_anywhere(*permission))
        {
            return Some(denied(identity.as_ref(), *permission, bucket));
        }
        None
    }
}

pub(super) fn check_access(
    connection: &Connection,
    bucket: &str,
    project: &str,
    access: &BucketAccess,
) -> Result<(), CatalogError> {
    check_access_with(connection, bucket, project, access, || {
        Ok((
            read_policy(connection, bucket)?,
            policy_public_access(connection, bucket)?,
        ))
    })
}

impl<'a> BucketView<'a> {
    /// [`check_access`] against the settings this view already read.
    pub(super) fn check_access(
        &self,
        connection: &Connection,
        access: &BucketAccess,
    ) -> Result<(), CatalogError> {
        check_access_with(connection, self.name, &self.project, access, || {
            Ok((self.policy(connection)?, self.public_access))
        })
    }

    /// [`check_replacement_with`] against the settings this view already read.
    pub(super) fn check_replacement(
        &self,
        connection: &Connection,
        access: &'a BucketAccess,
    ) -> Result<DeletePermission<'a>, CatalogError> {
        check_replacement_with(connection, self.name, &self.project, access, || {
            Ok((self.policy(connection)?, self.public_access))
        })
    }
}

/// Checks `access` with the bucket's IAM policy and public access prevention from `settings`,
/// which runs only for a policy caller whose observed project still owns the bucket.
pub(super) fn check_access_with<P: Borrow<Policy>>(
    connection: &Connection,
    bucket: &str,
    project: &str,
    access: &BucketAccess,
    settings: impl FnOnce() -> Result<(P, crate::auth::PublicAccess), CatalogError>,
) -> Result<(), CatalogError> {
    granted(connection, bucket, project, access, settings)?;
    Ok(())
}

/// [`check_access_with`] for a write that may replace a live object, which also learns whether
/// the caller may delete it. Only such a write asks, because the answer can read the bucket ACL.
pub(super) fn check_replacement_with<'a, P: Borrow<Policy>>(
    connection: &Connection,
    bucket: &'a str,
    project: &str,
    access: &'a BucketAccess,
    settings: impl FnOnce() -> Result<(P, crate::auth::PublicAccess), CatalogError>,
) -> Result<DeletePermission<'a>, CatalogError> {
    let Some(mut grants) = granted(connection, bucket, project, access, settings)? else {
        return Ok(DeletePermission::Granted);
    };
    let delete = grants.requested == OBJECTS_DELETE || grants.allows(OBJECTS_DELETE)?;
    Ok(if delete {
        DeletePermission::Granted
    } else {
        DeletePermission::Denied {
            identity: grants.identity,
            bucket,
        }
    })
}

/// The grants of a policy caller that holds the permission it asked for, or `None` for a caller
/// that no policy constrains.
fn granted<'c, 'a, P: Borrow<Policy>>(
    connection: &'c Connection,
    bucket: &'c str,
    project: &'c str,
    access: &'a BucketAccess,
    settings: impl FnOnce() -> Result<(P, crate::auth::PublicAccess), CatalogError>,
) -> Result<Option<Grants<'c, 'a, P>>, CatalogError> {
    let BucketAccess::Policy {
        identity,
        permission,
        project: observed,
    } = access
    else {
        return Ok(None);
    };
    let identity = identity.as_ref();
    // The bucket was recreated in another project after authorization.
    if observed.as_deref().is_some_and(|owner| owner != project) {
        return Err(denied(identity, *permission, bucket));
    }
    let (policy, public_access) = settings()?;
    let mut grants = Grants {
        connection,
        bucket,
        project,
        identity,
        requested: *permission,
        policy,
        public_access,
        entries: None,
    };
    if !grants.allows(*permission)? {
        return Err(denied(identity, *permission, bucket));
    }
    Ok(Some(grants))
}

/// What a policy caller holds in one bucket. The bucket ACL is read at most once, and only for a
/// permission that neither the caller's project roles nor the IAM policy grant.
struct Grants<'c, 'a, P> {
    connection: &'c Connection,
    bucket: &'c str,
    project: &'c str,
    identity: Option<&'a Identity>,
    requested: crate::auth::Permission,
    policy: P,
    public_access: crate::auth::PublicAccess,
    entries: Option<Vec<crate::acl::AclEntry>>,
}

impl<P: Borrow<Policy>> Grants<'_, '_, P> {
    fn allows(&mut self, permission: crate::auth::Permission) -> Result<bool, CatalogError> {
        let (identity, pap) = (self.identity, self.public_access);
        if identity.is_some_and(|identity| identity.allows(permission, self.project))
            || self.policy.borrow().allows(identity, permission, pap)
        {
            return Ok(true);
        }
        let entries = match &self.entries {
            Some(entries) => entries,
            None => self.entries.insert(super::acl::bucket_entries(
                self.connection,
                self.bucket,
                self.project,
            )?),
        };
        Ok(entries.iter().any(|entry| {
            entry.role.bucket_iam_role().grants(permission) && entry.entity.matches(identity, pap)
        }))
    }
}

pub(super) fn install_parent_policy(
    connection: &mut Connection,
    parent_policy: &super::read_pool::ParentPolicy,
    projects: &[String],
) -> Result<(), CatalogError> {
    let transaction = sql::deferred_write(connection)?;
    sql::exec(
        &transaction,
        "DELETE FROM parent_public_access_prevention",
        [],
    )?;
    for project in projects {
        crate::auth::validate_project_id(project)
            .map_err(|_| CatalogError::InvalidMetadata("Invalid parent policy project".into()))?;
        sql::exec(
            &transaction,
            "INSERT OR IGNORE INTO parent_public_access_prevention VALUES (?1)",
            [project],
        )?;
    }
    transaction.commit().map_err(unavailable)?;
    parent_policy.publish(projects);
    Ok(())
}

impl Catalog {
    #[cfg(test)]
    pub(crate) async fn configure_public_access_prevention(
        &self,
        projects: &[String],
    ) -> Result<(), CatalogError> {
        let projects = projects.to_vec();
        let parent_policy = self.0.reads.parent_policy.clone();
        self.run(move |connection| install_parent_policy(connection, &parent_policy, &projects))
            .await
    }

    pub(crate) async fn bucket_access<'a>(
        &self,
        bucket: &str,
        identity: impl Into<Option<&'a Identity>>,
        permission: crate::auth::Permission,
    ) -> Result<BucketAccess, CatalogError> {
        let bucket = bucket.to_owned();
        let identity = identity.into().cloned();
        self.run_read(move |connection| {
            let snapshot = sql::read_snapshot(connection)?;
            let project: Option<String> =
                sql::optional_scalar(&snapshot, SELECT_BUCKET_PROJECT, [&bucket])?;
            let access = BucketAccess::Policy {
                identity: identity.clone(),
                permission,
                project: project.clone(),
            };
            // Object ACLs can only be evaluated after selecting the exact object generation.
            match project {
                Some(project) if !crate::acl::object_permission(permission) => {
                    check_access(&snapshot, &bucket, &project, &access)?;
                }
                None if let Some(error) = access.missing_bucket_denial(&bucket) => {
                    return Err(error);
                }
                None | Some(_) => {}
            }
            Ok(access)
        })
        .await
    }

    pub(crate) async fn has_bucket_permission(
        &self,
        bucket: &str,
        access: &BucketAccess,
    ) -> Result<bool, CatalogError> {
        let bucket = bucket.to_owned();
        let access = access.clone();
        self.run_read(move |connection| {
            let snapshot = sql::read_snapshot(connection)?;
            let project: String =
                sql::optional_scalar(&snapshot, SELECT_BUCKET_PROJECT, [&bucket])?
                    .ok_or(CatalogError::NotFound)?;
            match check_access(&snapshot, &bucket, &project, &access) {
                Ok(_) => Ok(true),
                Err(error) if error.is_refusal() => Ok(false),
                Err(error) => Err(error),
            }
        })
        .await
    }

    pub(crate) async fn get_policy(
        &self,
        bucket: &str,
        access: &BucketAccess,
    ) -> Result<Policy, CatalogError> {
        let bucket = bucket.to_owned();
        let access = access.clone();
        self.run_read(move |connection| {
            let snapshot = sql::read_snapshot(connection)?;
            authorize_policy(&snapshot, &bucket, &access)?;
            read_policy(&snapshot, &bucket)
        })
        .await
    }

    pub(crate) async fn set_policy(
        &self,
        bucket: &str,
        policy: Policy,
        access: &BucketAccess,
    ) -> Result<Policy, CatalogError> {
        self.set_policy_checked(bucket, policy, access, |_| Ok(()))
            .await
    }

    /// Replaces the policy once `check` accepts the current policy inside the write
    /// transaction, so an entity-tag precondition cannot pass a concurrently replaced policy.
    pub(crate) async fn set_policy_checked(
        &self,
        bucket: &str,
        mut policy: Policy,
        access: &BucketAccess,
        check: impl FnOnce(&Policy) -> Result<(), CatalogError> + Send + 'static,
    ) -> Result<Policy, CatalogError> {
        let bucket = bucket.to_owned();
        let access = access.clone();
        let clock = self.0.policy.clock.clone();
        let principals = self.0.policy.principals.clone();
        self.run(move |connection| {
            let transaction = sql::immediate(connection)?;
            authorize_policy(&transaction, &bucket, &access)?;
            let current = read_policy(&transaction, &bucket)?;
            check(&current)?;
            if policy.etag.is_some() && policy.etag != current.etag {
                return Err(CatalogError::PreconditionFailed);
            }
            let step = MetagenerationMode::Advance {
                updated: super::unix_micros(clock.now())?,
            };
            replace_policy(
                &transaction,
                PolicyWrite {
                    bucket: &bucket,
                    metageneration: step,
                },
                &mut policy,
                principals.as_ref(),
            )?;
            transaction.commit()?;
            Ok(policy)
        })
        .await
    }
}

/// How a policy write moves the bucket metageneration.
#[derive(Clone, Copy)]
pub(super) enum MetagenerationMode {
    /// Advances it and sets `updated`, in Unix microseconds.
    Advance { updated: i64 },
    /// A bucket update earlier in the same transaction advanced it, and one change to a bucket
    /// advances it once.
    Advanced,
}

/// Where a policy goes and how it moves the bucket metageneration.
#[derive(Clone, Copy)]
pub(super) struct PolicyWrite<'a> {
    pub(super) bucket: &'a str,
    pub(super) metageneration: MetagenerationMode,
}

/// Replaces the stored policy as setIamPolicy does once its preconditions hold: refuses public
/// members under public access prevention, derives the bucket ACL and stores the policy with a
/// new etag. The caller authorizes and commits.
pub(super) fn replace_policy(
    connection: &sql::WriteTx<'_>,
    write: PolicyWrite<'_>,
    policy: &mut Policy,
    principals: Option<&super::principals::Profile>,
) -> Result<(), CatalogError> {
    let PolicyWrite {
        bucket,
        metageneration,
    } = write;
    if policy_public_access(connection, bucket)? == crate::auth::PublicAccess::Prevented
        && policy.names_public_principal()
    {
        return Err(CatalogError::PublicAccessPrevention);
    }
    super::acl::replace_from_policy(connection, bucket, policy, principals)?;
    // Every accepted policy write advanced the bucket metageneration on Cloud Storage,
    // including a replay of the current policy (recorded 2026-10-31).
    match metageneration {
        MetagenerationMode::Advance { updated } => {
            advance_acl_revision(connection, bucket, updated)?;
        }
        MetagenerationMode::Advanced => {}
    }
    store_policy(connection, bucket, policy)
}

/// Whether public members of the bucket's IAM policy may grant access: neither the bucket nor
/// its parent project prevents it.
pub(super) fn policy_public_access(
    connection: &Connection,
    bucket: &str,
) -> Result<crate::auth::PublicAccess, CatalogError> {
    sql::scalar(connection, "SELECT public_access_prevention_enforced OR EXISTS(SELECT 1 FROM parent_public_access_prevention WHERE project = buckets.project) FROM buckets WHERE name = ?1", [bucket])
        .map_err(unavailable)
}

fn authorize_policy(
    connection: &Connection,
    bucket: &str,
    access: &BucketAccess,
) -> Result<(), CatalogError> {
    let project: String = sql::optional_scalar(connection, SELECT_BUCKET_PROJECT, [bucket])?
        .ok_or(CatalogError::NotFound)?;
    check_access(connection, bucket, &project, access)?;
    Ok(())
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod cancellation_tests {
    use super::*;
    use std::{
        future::Future,
        sync::mpsc,
        task::Poll,
        time::{Duration, SystemTime, UNIX_EPOCH},
    };

    #[test]
    fn cancelled_policy_request_still_executes_its_owned_job() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async {
            let path = std::env::temp_dir().join(format!(
                "gcs-mimic-policy-job-{}-{}",
                std::process::id(),
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ));
            let catalog = Catalog::open(&path).await.unwrap();
            catalog
                .configure_public_access_prevention(&["old-project".into()])
                .await
                .unwrap();
            // Catalog jobs run on the catalog's own thread, so hold that thread with a job queued
            // past the execution permit. The request below then takes the permit and queues its
            // job behind the held one, and its first poll cannot see the job finish however fast
            // the job is: dropping it afterwards cancels a request whose job is already queued.
            let (entered, blocked) = tokio::sync::oneshot::channel();
            let (release, released) = mpsc::channel::<()>();
            let held = catalog.clone();
            let blocker = tokio::spawn(async move {
                held.0
                    .writer
                    .executor
                    .run(move || {
                        entered.send(()).unwrap();
                        released.recv_timeout(Duration::from_secs(10)).unwrap();
                    })
                    .await
            });
            blocked.await.unwrap();
            {
                let projects = ["new-project".into()];
                let work = catalog.configure_public_access_prevention(&projects);
                tokio::pin!(work);
                std::future::poll_fn(|cx| {
                    assert!(work.as_mut().poll(cx).is_pending());
                    Poll::Ready(())
                })
                .await;
            }
            release.send(()).unwrap();
            blocker.await.unwrap().unwrap();
            let projects: Vec<String> = catalog
                .run(|connection| {
                    let mut statement = connection
                        .prepare(
                            "SELECT project FROM parent_public_access_prevention ORDER BY project",
                        )
                        .map_err(unavailable)?;
                    statement
                        .query_map([], |row| row.get(0))?
                        .collect::<Result<_, _>>()
                        .map_err(unavailable)
                })
                .await
                .unwrap();
            assert_eq!(
                projects,
                ["new-project"],
                "cancelled request must not abort its queued SQLite mutation"
            );
            catalog.close().await.unwrap();
            std::fs::remove_dir_all(path).unwrap();
        });
    }
}
