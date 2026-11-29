//! One bucket's authorization settings as a single snapshot reads them.

use super::{CatalogError, Policy, policies, sql};
use crate::{auth::PublicAccess, bucket::StorageClass};
use rusqlite::{Connection, OptionalExtension};
use std::cell::OnceCell;

const SELECT_VIEW: &str = "SELECT project, storage_class,
    uniform_bucket_level_access_locked_time IS NOT NULL,
    public_access_prevention_enforced OR EXISTS(SELECT 1 FROM parent_public_access_prevention WHERE project = buckets.project),
    json_extract(retention_policy, '$.retention_period')
    FROM buckets WHERE name = ?1";

/// The bucket settings that the bucket check, the object ACL check and the anonymous-read check
/// of one request share, read in one statement instead of once per check. The IAM policy is
/// decoded on first use and at most once: a permissive caller, or an object ACL check that a
/// uniform bucket refuses, never needs it.
pub(super) struct BucketView<'a> {
    pub(super) name: &'a str,
    pub(super) project: String,
    pub(super) storage_class: StorageClass,
    pub(super) uniform_access: bool,
    /// Prevented when the bucket or its parent project enforces public access prevention.
    pub(super) public_access: PublicAccess,
    /// In seconds; the object projection derives each retention expiration from it.
    pub(super) retention_period: Option<u64>,
    policy: OnceCell<Policy>,
}

impl<'a> BucketView<'a> {
    pub(super) fn load(
        connection: &Connection,
        name: &'a str,
    ) -> Result<Option<Self>, CatalogError> {
        Ok(sql::row(connection, SELECT_VIEW, [name], |row| {
            Ok(Self {
                name,
                project: row.get(0)?,
                storage_class: row.get(1)?,
                uniform_access: row.get(2)?,
                public_access: row.get(3)?,
                retention_period: row.get(4)?,
                policy: OnceCell::new(),
            })
        })
        .optional()?)
    }

    pub(super) fn policy(&self, connection: &Connection) -> Result<&Policy, CatalogError> {
        if let Some(policy) = self.policy.get() {
            return Ok(policy);
        }
        let policy = policies::read_policy(connection, self.name)?;
        Ok(self.policy.get_or_init(|| policy))
    }
}
