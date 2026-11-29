//! The advice a failed seed pass or seed import reports at startup.

use crate::{
    seed::SeedError,
    storage::{MemoryBudget, admin::AdminError},
};
use std::{borrow::Cow, io};

/// The reason a seed failure has when nothing more specific explains it.
pub(super) const UNREADABLE_FIXTURE: &str = "unreadable or invalid fixture input";

/// What the seed diagnostic says about a failure.
pub(super) enum SeedAdvice {
    /// A complete message that names its own remedy.
    Complete(Cow<'static, str>),
    /// A short reason, followed by the shared advice to correct the fixtures.
    Reason(&'static str),
}

impl SeedAdvice {
    fn into_fix(self) -> String {
        match self {
            Self::Complete(message) => message.into_owned(),
            Self::Reason(reason) => format!(
                "seed import: {reason}; correct seed_dir fixtures and their permissions, names, project, overlap and configured limits before restarting."
            ),
        }
    }
}

pub(super) fn seed_failure(error: &SeedError) -> String {
    seed_advice(error).into_fix()
}

pub(super) fn seed_advice(error: &SeedError) -> SeedAdvice {
    match error {
        SeedError::Import(source) | SeedError::Entry { source, .. } => seed_advice(source),
        SeedError::Admin(error) => admin_seed_advice(error),
        // These name the configured limit and the setting that changes it.
        SeedError::DepthLimit { .. }
        | SeedError::EntryLimit { .. }
        | SeedError::BucketLimit { .. } => {
            SeedAdvice::Complete(format!("seed import: {error}.").into())
        }
        // The walk opens absolute paths; without a depth limit nothing else stops at this length.
        SeedError::Io(error) if error.kind() == io::ErrorKind::InvalidFilename => {
            SeedAdvice::Reason("a fixture path exceeds this platform's path length limit")
        }
        SeedError::BucketName(_) => SeedAdvice::Reason("Invalid bucket name"),
        SeedError::ObjectName(_) => SeedAdvice::Reason("Invalid object name"),
        SeedError::FileLimit => SeedAdvice::Reason("max_object_bytes"),
        SeedError::Overlap => SeedAdvice::Reason("must not overlap"),
        SeedError::UnsupportedFile => SeedAdvice::Reason("only regular files"),
        SeedError::NotDirectory => SeedAdvice::Reason("not a symlink"),
        SeedError::NonUtf8Name => SeedAdvice::Reason("must be UTF-8"),
        SeedError::Io(_)
        | SeedError::Unopenable
        | SeedError::RelativePath(_)
        | SeedError::WalkStopped
        | SeedError::TreeChanged
        | SeedError::MissingRoot => SeedAdvice::Reason(UNREADABLE_FIXTURE),
    }
}

pub(super) fn admin_seed_advice(error: &AdminError) -> SeedAdvice {
    match error {
        AdminError::Hold => SeedAdvice::Complete(Cow::Borrowed(
            "seed import: a changed fixture is protected by a hold or retention; the entire seed was left unapplied. Restart without seed_dir to release the hold through the API, or wait for retention to expire, then retry.",
        )),
        // No entry limit stops a seed before this. Only the storage that ran out has a remedy:
        // a disk backend has no RAM budget to raise, and a memory backend no data directory.
        AdminError::DiskFull(cause) => {
            SeedAdvice::Complete(Cow::Borrowed(match cause.memory_budget() {
                None => {
                    "seed import: storage capacity exhausted; free space in the data directory before restarting."
                }
                Some(MemoryBudget::Blobs) => {
                    "seed import: storage capacity exhausted; restart with a larger memory_max_bytes or a smaller seed tree."
                }
                Some(MemoryBudget::Catalog) => {
                    "seed import: storage capacity exhausted; restart with a larger memory_catalog_max_bytes or a smaller seed tree."
                }
            }))
        }
        AdminError::SeedProjectMismatch => SeedAdvice::Reason("belongs to another project"),
        // The catalog enforces these limits while it publishes; each names the setting to raise.
        AdminError::SeedMetadataBudget { mib } => SeedAdvice::Complete(
            format!(
                "seed import: fixture metadata exceeds {mib} MiB; raise max_seed_entries or reduce the tree."
            )
            .into(),
        ),
        AdminError::TooLarge => SeedAdvice::Complete(Cow::Borrowed(
            "seed import: a fixture file exceeds max_object_bytes; raise max_object_bytes or use a smaller file.",
        )),
        AdminError::Busy { .. }
        | AdminError::Closed
        | AdminError::Precondition
        | AdminError::SourceChanged { .. }
        | AdminError::Corrupt(_)
        | AdminError::Io(_)
        | AdminError::NotFound
        | AdminError::Invalid(_)
        | AdminError::Checksum
        | AdminError::Forbidden
        | AdminError::BodyAborted(_)
        | AdminError::Backend(_) => SeedAdvice::Reason(UNREADABLE_FIXTURE),
    }
}
