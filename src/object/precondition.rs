//! Which values an object precondition may name before it is compared with an object.
//!
//! Every policy refuses a negative value. No object has one, the XML reference documents "Zero
//! or any positive number" for a generation and "Any positive number" for a metageneration, and
//! no pinned SDK sends a negative value of its own or relies on a server comparing one. So, as
//! the owner decided on 2026-11-29, the JSON API refuses them as the XML API does, and each
//! adapter words the refusal. gRPC compares every value that arrives with the object, as the
//! storage.proto conditions describe, and reads no policy. An XML copy source header names a
//! concrete revision and reads its own, narrower range.

/// The revision a precondition is compared with: the match and not-match conditions of one
/// revision admit the same values.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Revision {
    Generation,
    Metageneration,
}

/// Which precondition values a route admits. A refused value fails the request before any object
/// is read; an admitted value is compared with the object like any other.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PreconditionPolicy {
    /// Zero or any positive number for either revision, on the JSON object routes other than a
    /// resumable initiation. A generation match of 0 requires that no live version exists; a
    /// metageneration of 0 is compared like any other value that no object has.
    NonNegative,
    /// Zero or any positive generation and any positive metageneration: the XML API's documented
    /// ranges, and a JSON resumable initiation, which opens no session under a metageneration
    /// that no object has.
    PositiveMetageneration,
}

impl PreconditionPolicy {
    /// Whether a precondition on `revision` may name `value`.
    pub(crate) const fn admits(self, revision: Revision, value: i64) -> bool {
        let least = match (self, revision) {
            (Self::NonNegative, Revision::Generation | Revision::Metageneration)
            | (Self::PositiveMetageneration, Revision::Generation) => 0,
            (Self::PositiveMetageneration, Revision::Metageneration) => 1,
        };
        value >= least
    }
}

#[cfg(test)]
mod tests {
    use super::{PreconditionPolicy, Revision};

    #[test]
    fn every_policy_refuses_negative_values_and_admits_positive_ones() {
        for policy in [
            PreconditionPolicy::NonNegative,
            PreconditionPolicy::PositiveMetageneration,
        ] {
            for revision in [Revision::Generation, Revision::Metageneration] {
                for value in [i64::MIN, -1] {
                    assert!(
                        !policy.admits(revision, value),
                        "{policy:?} {revision:?} {value}"
                    );
                }
                for value in [1, i64::MAX] {
                    assert!(
                        policy.admits(revision, value),
                        "{policy:?} {revision:?} {value}"
                    );
                }
            }
        }
    }

    #[test]
    fn zero_is_refused_only_for_a_metageneration_that_must_be_positive() {
        assert!(PreconditionPolicy::NonNegative.admits(Revision::Generation, 0));
        assert!(PreconditionPolicy::NonNegative.admits(Revision::Metageneration, 0));
        assert!(PreconditionPolicy::PositiveMetageneration.admits(Revision::Generation, 0));
        assert!(!PreconditionPolicy::PositiveMetageneration.admits(Revision::Metageneration, 0));
    }
}
