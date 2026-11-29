//! Source identities enter only through trusted, checksum-verified publication.
#![deny(clippy::unwrap_used, clippy::expect_used)]

use super::{AdminError, Generation, Publication, PublishMode};
use std::time::SystemTime;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum IdentityOrigin {
    Import,
    Fixture,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct ImportedIdentity {
    origin: IdentityOrigin,
    generation: Option<Generation>,
    time_created: SystemTime,
    updated: SystemTime,
    time_deleted: Option<SystemTime>,
}

impl ImportedIdentity {
    pub(crate) fn new(
        generation: Generation,
        time_created: SystemTime,
        updated: SystemTime,
    ) -> Result<Self, AdminError> {
        Ok(Self {
            origin: IdentityOrigin::Import,
            ..Self::fixture(Some(generation), time_created, updated)?
        })
    }

    pub(crate) fn fixture(
        generation: Option<Generation>,
        time_created: SystemTime,
        updated: SystemTime,
    ) -> Result<Self, AdminError> {
        for time in [time_created, updated] {
            let micros = super::super::unix_micros(time)?;
            if !crate::clock::rfc3339_micros(i128::from(micros)) {
                return Err(AdminError::Invalid(
                    "imported timestamps must be within the supported RFC3339 UTC range".into(),
                ));
            }
            if super::super::system_time_micros(micros)
                // xtask-lint: allow(text::stringified_error) -- an out-of-range imported timestamp is rejected operator input, which AdminError::Invalid reports as text
                .map_err(|error| AdminError::Invalid(error.to_string()))?
                != time
            {
                return Err(AdminError::Invalid(
                    "imported timestamps must have exact microsecond precision".into(),
                ));
            }
        }
        Ok(Self {
            origin: IdentityOrigin::Fixture,
            generation,
            time_created,
            updated,
            time_deleted: None,
        })
    }

    pub(crate) fn generation(self) -> Option<Generation> {
        self.generation
    }
    pub(crate) fn time_created(self) -> SystemTime {
        self.time_created
    }
    pub(crate) fn updated(self) -> SystemTime {
        self.updated
    }
    pub(crate) fn archived(mut self, time_deleted: SystemTime) -> Result<Self, AdminError> {
        Self::fixture(self.generation, time_deleted, time_deleted)?;
        if self.generation.is_none() {
            return Err(AdminError::Invalid(
                "archived publication requires a source generation".into(),
            ));
        }
        self.time_deleted = Some(time_deleted);
        Ok(self)
    }
    pub(crate) fn time_deleted(self) -> Option<SystemTime> {
        self.time_deleted
    }

    pub(super) fn validate_publication(self, request: &Publication) -> Result<(), AdminError> {
        if self.origin == IdentityOrigin::Fixture {
            return Ok(());
        }
        if request.expected.md5.is_none() || request.expected.crc32c.is_none() {
            return Err(AdminError::Invalid(
                "imported publication requires MD5 and CRC32C".into(),
            ));
        }
        if request.mode != PublishMode::Replace {
            return Err(AdminError::Invalid(
                "imported publication requires Replace mode".into(),
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        clock::Clock,
        object::{ExpectedHashes, ObjectMetadataUpdate, UploadChunk},
        storage::{
            Catalog,
            admin::{Admin, BucketDefinition, BucketName, GenerationCondition, ObjectName, Origin},
        },
        test_support::TestDir,
    };
    use bytes::Bytes;
    use md5::{Digest, Md5};
    use std::{
        io,
        sync::Arc,
        time::{Duration, UNIX_EPOCH},
    };
    use tokio::sync::mpsc;

    struct FixedClock;
    impl Clock for FixedClock {
        fn now(&self) -> SystemTime {
            UNIX_EPOCH + Duration::from_secs(1)
        }
    }

    async fn setup(versioning: bool) -> (TestDir, Catalog, Admin, BucketName, ObjectName) {
        let dir = TestDir::new();
        let catalog = Catalog::open_with_clock(&dir.0, Arc::new(FixedClock))
            .await
            .unwrap();
        let admin = catalog.admin(Origin::Import);
        let bucket = BucketName::new("import-bucket").unwrap();
        let mut definition =
            BucketDefinition::default_for(&bucket, "project", &FixedClock).unwrap();
        definition.0.versioning = crate::bucket::Versioning::from_columns((versioning, false));
        admin.ensure_bucket(definition).await.unwrap();
        (
            dir,
            catalog,
            admin,
            bucket,
            ObjectName::new("source").unwrap(),
        )
    }

    fn identity(generation: i64) -> ImportedIdentity {
        ImportedIdentity::new(
            Generation::new(generation).unwrap(),
            UNIX_EPOCH - Duration::from_micros(1_234_567),
            UNIX_EPOCH + Duration::from_micros(9_876_543),
        )
        .unwrap()
    }

    fn request() -> Publication {
        Publication {
            content_type: "text/plain".into(),
            metadata: ObjectMetadataUpdate::default(),
            expected: ExpectedHashes {
                md5: Some(Md5::digest(b"data").into()),
                crc32c: Some(crc32c::crc32c(b"data")),
            },
            condition: None,
            max_bytes: 1024,
            mode: PublishMode::Replace,
        }
    }

    fn body() -> mpsc::Receiver<Result<UploadChunk, io::Error>> {
        let (sender, receiver) = mpsc::channel(2);
        sender
            .try_send(Ok(UploadChunk::Data(Bytes::from_static(b"data"))))
            .unwrap();
        sender.try_send(Ok(UploadChunk::End)).unwrap();
        receiver
    }

    #[test]
    fn imported_identity_rejects_lossy_precision() {
        let generation = Generation::new(1).unwrap();
        for time in [
            UNIX_EPOCH + Duration::from_nanos(100),
            UNIX_EPOCH - Duration::from_nanos(100),
        ] {
            assert!(matches!(
                ImportedIdentity::new(generation, time, UNIX_EPOCH),
                Err(AdminError::Invalid(_))
            ));
            assert!(matches!(
                ImportedIdentity::new(generation, UNIX_EPOCH, time),
                Err(AdminError::Invalid(_))
            ));
        }
        for micros in [i64::MIN, 0, i64::MAX] {
            // Windows SystemTime spans only 1601-30828, so the extremes cannot be built there.
            let time = crate::storage::catalog::system_time_micros(micros);
            assert!(time.is_ok() || cfg!(windows), "{micros}");
            let Ok(time) = time else {
                continue;
            };
            assert_eq!(
                ImportedIdentity::new(generation, time, time).is_ok(),
                crate::clock::rfc3339_micros(i128::from(micros))
            );
        }
        let beyond = UNIX_EPOCH.checked_add(Duration::from_micros(i64::MAX as u64 + 1));
        assert!(beyond.is_some() || cfg!(windows));
        if let Some(beyond) = beyond {
            assert!(ImportedIdentity::new(generation, beyond, UNIX_EPOCH).is_err());
        }
    }

    #[tokio::test]
    async fn imported_and_fixture_publications_reject_a_pre_epoch_host_clock() {
        let dir = TestDir::new();
        let clock = Arc::new(crate::clock::ManualClock::new(FixedClock.now()));
        let catalog = Catalog::open_with_clock(&dir.0, clock.clone())
            .await
            .unwrap();
        let admin = catalog.admin(Origin::Import);
        let bucket = BucketName::new("import-bucket").unwrap();
        admin
            .ensure_bucket(BucketDefinition::default_for(&bucket, "project", &FixedClock).unwrap())
            .await
            .unwrap();
        let name = ObjectName::new("source").unwrap();
        let source = identity(7);
        let fixture =
            ImportedIdentity::fixture(None, source.time_created(), source.updated()).unwrap();
        clock.set(UNIX_EPOCH - Duration::from_micros(1));
        for identity in [source, fixture] {
            let error = admin
                .publish_with_identity(&bucket, &name, request(), Some(identity), body())
                .await
                .unwrap_err();
            assert!(matches!(error, AdminError::Backend(_)), "{error:?}");
            assert_eq!(
                admin.get_object(&bucket, &name, None).await,
                Err(AdminError::NotFound)
            );
        }
        clock.set(FixedClock.now());
        let published = admin
            .publish_with_identity(&bucket, &name, request(), Some(source), body())
            .await
            .unwrap();
        assert_eq!(published.generation.get(), 7);
        assert_eq!(published.time_created, source.time_created());
        catalog.close().await.unwrap();
    }

    #[tokio::test]
    async fn imported_identity_preserves_times_hashes_history_and_allocator_after_restart() {
        let (dir, catalog, admin, bucket, name) = setup(true).await;
        let source = identity(9_000_000_000_000_000);
        let mut record = admin
            .publish_with_identity(&bucket, &name, request(), Some(source), body())
            .await
            .unwrap();
        assert_eq!(record.generation.get(), source.generation().unwrap().get());
        assert_eq!(
            (record.time_created, record.updated),
            (source.time_created(), source.updated())
        );
        assert_eq!(record.md5, request().expected.md5.unwrap());
        assert_eq!(record.crc32c, request().expected.crc32c.unwrap());
        admin
            .publish_with_identity(&bucket, &name, request(), Some(identity(7)), body())
            .await
            .unwrap();
        record.time_deleted = Some(FixedClock.now());
        assert_eq!(
            admin
                .publish_with_identity(&bucket, &name, request(), Some(source), body())
                .await,
            Err(AdminError::Precondition)
        );
        assert_eq!(
            admin
                .get_object(&bucket, &name, None)
                .await
                .unwrap()
                .generation
                .get(),
            7
        );
        assert_eq!(
            admin
                .get_object(&bucket, &name, source.generation())
                .await
                .unwrap(),
            record
        );
        let mut stale = request();
        stale.condition = Some(GenerationCondition::Is(source.generation().unwrap()));
        assert_eq!(
            admin
                .publish_with_identity(&bucket, &name, stale, Some(identity(8)), body())
                .await,
            Err(AdminError::Precondition)
        );
        catalog.close().await.unwrap();
        let catalog = Catalog::open_with_clock(&dir.0, Arc::new(FixedClock))
            .await
            .unwrap();
        let admin = catalog.admin(Origin::Import);
        assert_eq!(
            admin
                .get_object(&bucket, &name, source.generation())
                .await
                .unwrap(),
            record
        );
        let (_, mut reader) = admin
            .open_object(&bucket, &name, source.generation())
            .await
            .unwrap();
        assert_eq!(reader.next_chunk().await.unwrap().unwrap(), &b"data"[..]);
        assert!(reader.next_chunk().await.unwrap().is_none());
        let ordinary = admin
            .publish_object(&bucket, &name, request(), body())
            .await
            .unwrap();
        assert_eq!(
            ordinary.generation.get(),
            source.generation().unwrap().get() + 1
        );
        catalog.close().await.unwrap();
    }

    #[tokio::test]
    async fn imported_identity_rejects_bad_hashes_without_mutation_or_blob_leaks() {
        let (dir, catalog, admin, bucket, name) = setup(false).await;
        let original = admin
            .publish_object(&bucket, &name, request(), body())
            .await
            .unwrap();
        for field in ["md5", "crc32c", "missing", "missing_md5", "missing_crc32c"] {
            let mut invalid = request();
            match field {
                "md5" => invalid.expected.md5 = Some([0; 16]),
                "crc32c" => invalid.expected.crc32c = Some(0),
                "missing_md5" => invalid.expected.md5 = None,
                "missing_crc32c" => invalid.expected.crc32c = None,
                _ => invalid.expected = ExpectedHashes::default(),
            }
            let failure = admin
                .publish_with_identity(&bucket, &name, invalid, Some(identity(i64::MAX)), body())
                .await
                .unwrap_err();
            if field.starts_with("missing") {
                assert_eq!(
                    failure,
                    AdminError::Invalid("imported publication requires MD5 and CRC32C".into())
                );
            } else {
                assert_eq!(failure, AdminError::Checksum);
            }
            assert_eq!(
                admin.get_object(&bucket, &name, None).await.unwrap(),
                original
            );
        }
        let next = admin
            .publish_object(&bucket, &name, request(), body())
            .await
            .unwrap();
        assert_eq!(next.generation.get(), original.generation.get() + 1);
        assert_eq!(std::fs::read_dir(dir.0.join("staging")).unwrap().count(), 0);
        let blobs: usize = std::fs::read_dir(dir.0.join("blobs"))
            .unwrap()
            .map(|entry| std::fs::read_dir(entry.unwrap().path()).unwrap().count())
            .sum();
        assert_eq!(blobs, 1);
        catalog.close().await.unwrap();
    }

    #[tokio::test]
    async fn imported_identity_rejects_modes_that_could_discard_source_identity() {
        let (dir, catalog, admin, bucket, name) = setup(false).await;
        let original = admin
            .publish_object(&bucket, &name, request(), body())
            .await
            .unwrap();
        for mode in [
            PublishMode::InheritFromReplaced,
            PublishMode::SkipIfSameHash,
            PublishMode::InheritAndSkipIfSameHash,
        ] {
            let mut input = request();
            input.mode = mode;
            assert_eq!(
                admin
                    .publish_with_identity(&bucket, &name, input, Some(identity(i64::MAX)), body())
                    .await,
                Err(AdminError::Invalid(
                    "imported publication requires Replace mode".into()
                ))
            );
            assert_eq!(
                admin.get_object(&bucket, &name, None).await.unwrap(),
                original
            );
            assert_eq!(std::fs::read_dir(dir.0.join("staging")).unwrap().count(), 0);
        }
        let imported = admin
            .publish_with_identity(&bucket, &name, request(), Some(identity(7)), body())
            .await
            .unwrap();
        assert_eq!(imported.generation.get(), 7);
        let next = admin
            .publish_object(&bucket, &name, request(), body())
            .await
            .unwrap();
        assert_eq!(next.generation.get(), original.generation.get() + 1);
        catalog.close().await.unwrap();
    }

    #[tokio::test]
    async fn fixture_identity_keeps_hashes_optional() {
        let (_dir, catalog, admin, bucket, name) = setup(false).await;
        let source = identity(7);
        let fixture =
            ImportedIdentity::fixture(source.generation(), source.time_created(), source.updated())
                .unwrap();
        let mut input = request();
        input.expected = ExpectedHashes::default();
        let record = admin
            .publish_with_identity(&bucket, &name, input, Some(fixture), body())
            .await
            .unwrap();
        assert_eq!(record.generation.get(), 7);
        assert_eq!(record.md5, request().expected.md5.unwrap());
        assert_eq!(record.crc32c, request().expected.crc32c.unwrap());
        assert_eq!(
            (record.time_created, record.updated),
            (fixture.time_created(), fixture.updated())
        );
        catalog.close().await.unwrap();
    }

    #[tokio::test]
    async fn imported_identity_collision_is_atomic_and_exhaustion_is_safe() {
        let (_dir, catalog, admin, bucket, name) = setup(false).await;
        let (left, right) = tokio::join!(
            admin.publish_with_identity(
                &bucket,
                &name,
                request(),
                Some(identity(i64::MAX)),
                body()
            ),
            admin.publish_with_identity(
                &bucket,
                &name,
                request(),
                Some(identity(i64::MAX)),
                body()
            ),
        );
        assert_eq!(usize::from(left.is_ok()) + usize::from(right.is_ok()), 1);
        assert_eq!(left.err().or(right.err()), Some(AdminError::Precondition));
        assert!(
            admin
                .publish_object(&bucket, &name, request(), body())
                .await
                .is_err()
        );
        assert_eq!(
            admin
                .get_object(&bucket, &name, None)
                .await
                .unwrap()
                .generation
                .get(),
            i64::MAX
        );
        let other = ObjectName::new("other").unwrap();
        admin
            .publish_with_identity(&bucket, &other, request(), Some(identity(i64::MAX)), body())
            .await
            .unwrap();
        let third = ObjectName::new("third").unwrap();
        admin
            .publish_with_identity(&bucket, &third, request(), Some(identity(2)), body())
            .await
            .unwrap();
        catalog.close().await.unwrap();
    }
}
