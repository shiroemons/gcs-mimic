use super::super::session_limits::MAX_FINISHED_SESSIONS;
use super::*;
use crate::clock::ManualClock;
use crate::storage::test_fixtures::{PERMISSIVE, body, bucket, live, permissive_upload};
use serde_json::json;
use std::{
    sync::Arc,
    time::{Duration, UNIX_EPOCH},
};

mod golden;

#[test]
fn persisted_request_keeps_its_json_bytes() {
    let start = RewriteStart {
        binding: RewriteBinding {
            source: crate::object::ObjectTarget::new("bucket", "source", 7),
            destination: crate::object::ObjectTarget::new("bucket", "destination", ()),
            parameters: Default::default(),
            metadata: None,
        },
        destination: DerivedDestination {
            bucket: "bucket".into(),
            name: "destination".into(),
            content_type: "text/plain".into(),
            ..DerivedDestination::new(BucketAccess::Permissive)
        },
        source_conditions: ObjectConditions::default(),
        source_metageneration: 1,
        source_access: BucketAccess::Permissive,
        source_key_sha256: None,
        budget: std::num::NonZeroU64::new(1_048_576).unwrap(),
    };
    let encoded = encode(
        &start,
        "00000000000000000000000000000001".parse().unwrap(),
        "00000000000000000000000000000002".parse().unwrap(),
    )
    .unwrap();
    let expected = concat!(
        r#"{"path":["bucket","source","bucket","destination"],"generation":7,"metageneration":1,"parameters":{},"body":null,"source_incarnation":"00000000000000000000000000000001","destination_incarnation":"00000000000000000000000000000002","options":"#,
        r#"{"version":2,"content_type":"text/plain","metadata":{"replace":false,"eventBasedHold":null,"temporaryHold":null,"customTime":null,"contentType":null,"contentEncoding":null,"contentDisposition":null,"contentLanguage":null,"cacheControl":null,"metadata":null,"retention":null,"customerKeySha256":null},"md5":null,"crc32c":null,"conditions":[null,null,null,null],"access":null,"origin":null,"full":false,"response_fields":null}"#,
        r#","class":null,"components":null,"source_conditions":[null,null,null,null],"budget":1048576,"source_key_sha256":null}"#
    );
    assert_eq!(encoded, expected);
    let connection = Connection::open_in_memory().unwrap();
    let session = connection
        .query_row(
            "SELECT ?1,?2,NULL,?3,0,8,604801000,NULL,?1",
            params!["00000000000000000000000000000003", "0".repeat(64), &encoded],
            read,
        )
        .unwrap();
    assert_eq!(session.binding, start.binding);
    assert_eq!(
        session.destination.content_type,
        start.destination.content_type
    );
    assert_eq!(session.budget, start.budget);
    for (offset, total, response, column) in
        [(-1, 8, None, 4), (0, -1, None, 5), (0, 8, Some("{"), 7)]
    {
        let error = connection
            .query_row(
                "SELECT ?1,?2,NULL,?3,?4,?5,604801000,?6,?1",
                params![
                    "00000000000000000000000000000003",
                    "0".repeat(64),
                    &encoded,
                    offset,
                    total,
                    response
                ],
                read,
            )
            .err()
            .unwrap();
        if column == 7 {
            assert!(matches!(
                error,
                rusqlite::Error::FromSqlConversionFailure(7, _, _)
            ));
            assert!(std::error::Error::source(&error).is_some());
        } else {
            assert!(
                matches!(error, rusqlite::Error::IntegralValueOutOfRange(index, -1) if index == column)
            );
        }
    }
}
async fn fixture() -> (Catalog, std::path::PathBuf, Arc<ManualClock>) {
    fixture_with_limits(None).await
}

async fn fixture_with_limits(
    limits: Option<&crate::config::Config>,
) -> (Catalog, std::path::PathBuf, Arc<ManualClock>) {
    let directory = std::env::temp_dir().join(format!(
        "gcs-mimic-rewrite-{}",
        RewriteToken::generate().unwrap()
    ));
    let clock = Arc::new(ManualClock::new(UNIX_EPOCH + Duration::from_millis(1000)));
    let catalog = Catalog::open_disk_with_limits(&directory, clock.clone(), limits)
        .await
        .unwrap();
    catalog
        .insert_bucket(bucket("bucket", "project"))
        .await
        .unwrap();
    catalog
        .put_object(permissive_upload("bucket", "source", 8), body(vec![]))
        .await
        .unwrap();
    (catalog, directory, clock)
}

async fn start_request(catalog: &Catalog) -> (DerivedSegment, RewriteStart) {
    let source = catalog
        .resolve_derived_source(live("bucket", "source"), Default::default(), PERMISSIVE)
        .await
        .unwrap();
    let start = RewriteStart {
        binding: RewriteBinding {
            source: crate::object::ObjectTarget::new(
                "bucket",
                "source",
                source.object.generation.get(),
            ),
            destination: crate::object::ObjectTarget::new("bucket", "destination", ()),
            parameters: Default::default(),
            metadata: None,
        },
        destination: DerivedDestination {
            bucket: "bucket".into(),
            name: "destination".into(),
            content_type: "text/plain".into(),
            ..crate::storage::DerivedDestination::new(crate::bucket::BucketAccess::Permissive)
        },
        source_conditions: ObjectConditions::default(),
        source_metageneration: source.object.metageneration.get(),
        source_access: BucketAccess::Permissive,
        source_key_sha256: None,
        budget: std::num::NonZeroU64::new(1_048_576).unwrap(),
    };
    (source.whole(), start)
}

async fn new_session(
    catalog: &Catalog,
) -> Result<(String, super::super::derived::DerivedRequestGuard), RewriteError> {
    let (segment, start) = start_request(catalog).await;
    catalog
        .begin_rewrite_session(vec![segment], 8, start)
        .await
        .map(|(token, guard)| (token.to_string(), guard))
}

#[tokio::test]
async fn only_same_placement_one_call_rewrites_publish_the_pinned_body() {
    let (catalog, directory, _) = fixture().await;
    let mut remote = bucket("remote", "project");
    remote.location = "EU".parse().unwrap();
    catalog.insert_bucket(remote).await.unwrap();
    catalog
        .put_object(
            permissive_upload("bucket", "source", 8),
            body(vec![bytes::Bytes::from_static(b"bytes")]),
        )
        .await
        .unwrap();
    for (bucket, class, limit) in [
        ("bucket", None, None),
        ("bucket", Some(crate::bucket::StorageClass::Nearline), None),
        ("remote", None, NonZeroU64::new(2)),
    ] {
        let (segment, mut start) = start_request(&catalog).await;
        start.binding.destination.bucket = BucketKey::from_unchecked(bucket.into());
        start.destination.bucket = bucket.into();
        let buckets = catalog
            .rewrite_buckets(
                "bucket",
                &start.binding.destination,
                Default::default(),
                PERMISSIVE,
            )
            .await
            .unwrap()
            .unwrap();
        start.budget = buckets.budget(segment.source.object.storage_class, class, limit);
        start.destination.storage_class = class;
        let (step, mut owner) = catalog
            .begin_checked_rewrite(vec![segment], 8, start, buckets)
            .await
            .unwrap();
        assert_eq!(step.pin.is_some(), class.is_none() && bucket == "bucket");
        let token = step.token.to_string();
        let result = catalog
            .advance_rewrite(
                step,
                BucketAccess::Permissive,
                BucketAccess::Permissive,
                |_| Ok(serde_json::json!({"size":"5"})),
            )
            .await
            .unwrap();
        owner.disarm();
        if bucket == "remote" {
            assert_eq!(result.offset, 2);
            let next = continue_to_end(&catalog, &result.token.unwrap())
                .await
                .unwrap();
            assert_eq!(next.offset, 4);
            let complete = continue_to_end(&catalog, &next.token.unwrap())
                .await
                .unwrap();
            assert_eq!(complete.offset, 5);
            assert!(complete.token.is_none());
            continue;
        }
        assert_eq!(result.offset, 5);
        assert_eq!(result.token, None);
        let replay = continue_to_end(&catalog, &token).await.unwrap();
        assert_eq!(replay.resource, result.resource);
    }
    catalog.close().await.unwrap();
    std::fs::remove_dir_all(directory).unwrap();
}

#[tokio::test]
async fn a_crash_discards_request_progress_but_replays_the_issued_rewrite_token() {
    use super::super::fault::{Crash, Step};
    use crate::test_support::UploadCleanup;
    for &crash in Crash::ALL {
        let (catalog, directory, clock) = fixture().await;
        let original = catalog
            .put_object(
                permissive_upload("bucket", "source", 8),
                body(vec![bytes::Bytes::from_static(b"abcdef")]),
            )
            .await
            .unwrap();
        let (segment, mut start) = start_request(&catalog).await;
        start.budget = NonZeroU64::new(3).unwrap();
        let (token, mut owner) = catalog
            .begin_rewrite_session(vec![segment], 8, start)
            .await
            .unwrap();
        let token = token.to_string();
        let first = continue_to_end(&catalog, &token).await.unwrap();
        owner.disarm();
        assert_eq!((first.offset, first.total), (3, 6));
        let next = first.token.unwrap();
        let (segment, mut start) = start_request(&catalog).await;
        start.destination.name = "copy".into();
        let request = catalog
            .begin_derived_ephemeral(vec![segment], 8)
            .await
            .unwrap();
        let request = request.advance(&catalog, 2).await.unwrap();
        let id = request.progress().id;
        assert_eq!(request.progress().offset, 2);
        assert_eq!(catalog.get_derived(&id).await.unwrap().offset, 2);
        // A one-request copy must finish from its own prefix even if the SQL copy is unreadable.
        catalog
            .run(move |connection| {
                sql::exec_on_writer(
                    connection,
                    "UPDATE derived_transfers SET md5_state=x'00' WHERE id=?1 AND ephemeral=1",
                    [id],
                )?;
                Ok::<_, ObjectError>(())
            })
            .await
            .unwrap();
        let snapshot = crate::test_support::TestDir::new();
        catalog.inject(Step::BodySync, 0, crash.fault(snapshot.0.clone()));
        let request = request.advance(&catalog, 4).await.unwrap();
        assert_eq!(catalog.pending_faults(), 0);
        let (copy, ()) = catalog
            .publish_derived_prepared(
                request.publication_body(None),
                start.destination,
                |_, _| Ok(()),
                |_, _| Ok(()),
                None,
            )
            .await
            .unwrap();
        assert_eq!(copy.hashes(), original.hashes());
        catalog.close().await.unwrap();

        let recovered = Catalog::open_with_clock(&snapshot.0, clock).await.unwrap();
        assert_eq!(
            recovered.get_derived(&id).await,
            Err(ObjectError::DerivedTransferNotFound)
        );
        let replay = continue_to_end(&recovered, &token).await.unwrap();
        assert_eq!((replay.offset, replay.total), (3, 6));
        assert!(replay.resource.is_none());
        assert_eq!(replay.token.as_ref(), Some(&next));
        let completed = continue_to_end(&recovered, &next).await.unwrap();
        assert_eq!((completed.offset, completed.total), (6, 6));
        assert!(completed.token.is_none());
        let (destination, mut reader) = recovered
            .open_object(
                live("bucket", "destination"),
                Default::default(),
                PERMISSIVE,
            )
            .await
            .unwrap();
        assert_eq!(
            completed.resource,
            Some(json!({"generation": destination.generation}))
        );
        assert_eq!(destination.hashes(), original.hashes());
        assert_eq!(
            crate::storage::test_fixtures::read_all(&mut reader).await,
            b"abcdef"
        );
        let files = UploadCleanup::wait(
            &format!("copy and rewrite recovery after {crash:?}"),
            || UploadCleanup::observe(&snapshot.0, recovered.active_uploads()),
        )
        .await;
        assert_eq!((files.blobs, files.objects), (2, 2));
        recovered.close().await.unwrap();
        std::fs::remove_dir_all(directory).unwrap();
    }
}

async fn grant_create(catalog: &Catalog, name: &str) -> BucketAccess {
    let mut policy = catalog.get_policy(name, PERMISSIVE).await.unwrap();
    policy.bindings.push(crate::auth::Binding {
        role: "roles/storage.objectCreator".parse().unwrap(),
        members: vec!["allUsers".parse().unwrap()],
    });
    catalog.set_policy(name, policy, PERMISSIVE).await.unwrap();
    BucketAccess::Policy {
        identity: None,
        permission: crate::auth::OBJECTS_CREATE,
        project: Some("project".into()),
    }
}

#[tokio::test]
async fn rewrite_bucket_snapshot_sees_placement_and_checks_destination_access_on_every_route() {
    let (catalog, directory, _) = fixture().await;
    let mut to = bucket("other", "project");
    to.storage_class = crate::bucket::StorageClass::Nearline;
    catalog.insert_bucket(to).await.unwrap();
    let destination = ObjectTarget::new("other", "destination", ());
    let access = grant_create(&catalog, "other").await;
    super::super::read_pool::tests::assert_point_read(&catalog, async || {
        let buckets = catalog
            .rewrite_buckets("bucket", &destination, Default::default(), &access)
            .await
            .unwrap()
            .unwrap();
        assert_ne!(buckets.source, buckets.destination);
        assert_eq!(
            buckets.budget(crate::bucket::StorageClass::Standard, None, None),
            DEFAULT_REWRITE_BUDGET
        );
    })
    .await;
    catalog.close().await.unwrap();
    std::fs::remove_dir_all(directory).unwrap();
}

#[tokio::test]
async fn registration_rechecks_a_revoked_grant_and_a_recreated_destination() {
    let (catalog, directory, _) = fixture().await;
    for recreate in [false, true] {
        let name = if recreate { "recreated" } else { "revoked" };
        catalog
            .insert_bucket(bucket(name, "project"))
            .await
            .unwrap();
        let (segment, mut start) = start_request(&catalog).await;
        start.binding.destination.bucket = BucketKey::from_unchecked(name.into());
        start.destination.bucket = name.into();
        if !recreate {
            start.destination.access = grant_create(&catalog, name).await;
        }
        let buckets = catalog
            .rewrite_buckets(
                "bucket",
                &start.binding.destination,
                Default::default(),
                &start.destination.access,
            )
            .await
            .unwrap()
            .unwrap();
        if recreate {
            catalog
                .delete_bucket(name, Default::default(), PERMISSIVE)
                .await
                .unwrap();
            catalog
                .insert_bucket(bucket(name, "project"))
                .await
                .unwrap();
        } else {
            let mut revoked = catalog.get_policy(name, PERMISSIVE).await.unwrap();
            revoked.bindings.clear();
            catalog.set_policy(name, revoked, PERMISSIVE).await.unwrap();
        }
        let result = catalog
            .begin_checked_rewrite(vec![segment], 8, start, buckets)
            .await;
        if recreate {
            assert!(matches!(
                result,
                Err(RewriteError::Object(ObjectError::PreconditionFailed))
            ));
        } else {
            assert!(matches!(
                result,
                Err(RewriteError::Object(ObjectError::Denied(_)))
            ));
        }
        let sessions = catalog
            .run::<_, CatalogError>(|db| {
                Ok(sql::scalar::<i64>(
                    db,
                    "SELECT count(*) FROM rewrite_sessions",
                    [],
                )?)
            })
            .await
            .unwrap();
        assert_eq!(sessions, 0);
    }
    catalog.close().await.unwrap();
    std::fs::remove_dir_all(directory).unwrap();
}

#[tokio::test]
async fn a_source_changed_during_copy_cannot_checkpoint_or_publish() {
    for budget in [NonZeroU64::MIN, UNLIMITED_REWRITE_BUDGET] {
        let (catalog, directory, _) = fixture().await;
        catalog
            .put_object(
                permissive_upload("bucket", "source", 8),
                body(vec![bytes::Bytes::from_static(b"abc")]),
            )
            .await
            .unwrap();
        let (segment, mut start) = start_request(&catalog).await;
        start.budget = budget;
        let (token, mut owner) = catalog
            .begin_rewrite_session(vec![segment], 8, start)
            .await
            .unwrap();
        owner.disarm();
        catalog.run::<_, CatalogError>(|db| {
            sql::exec_on_writer(db, "CREATE TEMP TRIGGER change_source AFTER UPDATE OF offset ON derived_transfers WHEN NEW.offset > OLD.offset BEGIN UPDATE objects SET metageneration=metageneration+1 WHERE name='source'; END", [])?;
            Ok(())
        }).await.unwrap();
        let token = token.to_string();
        assert!(matches!(
            continue_to_end(&catalog, &token).await,
            Err(RewriteError::Object(ObjectError::PreconditionFailed))
        ));
        if budget == NonZeroU64::MIN {
            assert!(matches!(
                continue_to_end(&catalog, &token).await,
                Err(RewriteError::Gone)
            ));
        }
        assert!(matches!(
            catalog
                .get_object(
                    live("bucket", "destination"),
                    Default::default(),
                    PERMISSIVE
                )
                .await,
            Err(ObjectError::ObjectNotFound)
        ));
        catalog.close().await.unwrap();
        std::fs::remove_dir_all(directory).unwrap();
    }
}

#[tokio::test]
async fn an_invalidated_lookup_cannot_advance_another_step() {
    let (catalog, directory, _) = fixture().await;
    catalog
        .put_object(
            permissive_upload("bucket", "source", 8),
            body(vec![bytes::Bytes::from_static(b"three")]),
        )
        .await
        .unwrap();
    let (segment, mut start) = start_request(&catalog).await;
    start.budget = NonZeroU64::MIN;
    let (token, mut owner) = catalog
        .begin_rewrite_session(vec![segment], 8, start)
        .await
        .unwrap();
    owner.disarm();
    let token = token.to_string();
    let (stale, _) = catalog.rewrite_step(&token).await.unwrap();
    let next = continue_to_end(&catalog, &token)
        .await
        .unwrap()
        .token
        .unwrap();
    let latest = continue_to_end(&catalog, &next).await.unwrap();
    assert!(matches!(
        catalog
            .advance_rewrite(
                stale,
                BucketAccess::Permissive,
                BucketAccess::Permissive,
                |_| panic!("stale token published")
            )
            .await,
        Err(RewriteError::Gone)
    ));
    assert_eq!(
        catalog
            .rewrite_session(&latest.token.unwrap())
            .await
            .unwrap()
            .offset,
        2
    );
    catalog.close().await.unwrap();
    std::fs::remove_dir_all(directory).unwrap();
}

/// The token a new session returns is the stored text, and only that spelling selects it.
#[tokio::test]
async fn issued_rewrite_tokens_are_the_stored_text_and_uppercase_is_invalid() {
    let dir = crate::test_support::TestDir::new();
    let catalog = Catalog::open(&dir.0).await.unwrap();
    catalog
        .insert_bucket(bucket("bucket", "project"))
        .await
        .unwrap();
    catalog
        .put_object(
            permissive_upload("bucket", "source", 8),
            body(vec![bytes::Bytes::from_static(b"contents")]),
        )
        .await
        .unwrap();
    let (token, mut owner) = new_session(&catalog).await.unwrap();
    owner.disarm();
    let stored = catalog
        .run::<_, CatalogError>(|connection| {
            Ok(sql::scalar::<String>(
                connection,
                "SELECT token FROM rewrite_sessions",
                [],
            )?)
        })
        .await
        .unwrap();
    assert_eq!(token, stored);
    super::super::read_pool::tests::assert_point_read(&catalog, async || {
        assert_eq!(
            catalog
                .rewrite_session(&token)
                .await
                .unwrap()
                .token
                .to_string(),
            stored
        );
    })
    .await;
    assert!(matches!(
        catalog.rewrite_session(&token.to_ascii_uppercase()).await,
        Err(RewriteError::Invalid)
    ));
    catalog.close().await.unwrap();
}

#[tokio::test]
async fn expiry_during_copy_returns_gone_when_checkpointing_the_next_token() {
    let dir = crate::test_support::TestDir::new();
    let clock = Arc::new(ManualClock::new(UNIX_EPOCH + Duration::from_millis(1000)));
    let catalog = Catalog::open_with_clock(&dir.0, clock.clone())
        .await
        .unwrap();
    catalog
        .insert_bucket(bucket("bucket", "project"))
        .await
        .unwrap();
    catalog
        .put_object(
            permissive_upload("bucket", "source", 8),
            body(vec![bytes::Bytes::from_static(b"contents")]),
        )
        .await
        .unwrap();
    let (token, mut owner) = new_session(&catalog).await.unwrap();
    owner.disarm();
    catalog
        .run::<_, CatalogError>(|connection| {
            sql::exec_on_writer(
                connection,
                "UPDATE rewrite_sessions SET request=json_set(request,'$.budget',1)",
                [],
            )?;
            sql::exec_on_writer(connection, "CREATE TRIGGER expire_after_progress AFTER UPDATE OF offset ON derived_transfers WHEN NEW.offset > OLD.offset BEGIN UPDATE rewrite_sessions SET deadline=0 WHERE id=NEW.id; END", [])?;
            Ok(())
        })
        .await
        .unwrap();
    assert!(matches!(
        catalog
            .continue_rewrite(
                &token,
                BucketAccess::Permissive,
                BucketAccess::Permissive,
                |_| Ok(json!({}))
            )
            .await,
        Err(RewriteError::Gone)
    ));
    let original = token.clone();
    catalog.run::<_, CatalogError>(move |connection| {
        let (token, deadline, offset): (String, i64, u64) = sql::row(connection, "SELECT r.token, r.deadline, d.offset FROM rewrite_sessions r JOIN derived_transfers d ON d.id=r.id", [], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?;
        assert_eq!(token, original);
        assert_eq!(deadline, 0);
        assert_eq!(offset, 1);
        Ok(())
    }).await.unwrap();
    catalog.close().await.unwrap();
}

#[tokio::test]
async fn unfinished_rewrites_past_the_former_cap_survive_reopening_and_continue() {
    let (catalog, directory, clock) = fixture().await;
    let mut tokens = Vec::new();
    for _ in 0..300 {
        let (token, mut owner) = new_session(&catalog).await.unwrap();
        owner.disarm();
        tokens.push(token);
    }
    catalog.close().await.unwrap();
    let catalog = Catalog::open_with_clock(&directory, clock).await.unwrap();
    for token in &tokens {
        catalog.rewrite_session(token).await.unwrap();
    }
    let progress = catalog
        .continue_rewrite(
            &tokens[299],
            BucketAccess::Permissive,
            BucketAccess::Permissive,
            |record| Ok(json!({"generation":record.generation})),
        )
        .await
        .unwrap();
    assert!(progress.resource.is_some());
    catalog.close().await.unwrap();
    std::fs::remove_dir_all(directory).unwrap();
}

#[tokio::test]
async fn a_configured_rewrite_cap_refuses_past_it_and_busy_expiry_does_not_block_others() {
    let config = crate::config::ConfigDraft {
        max_rewrite_sessions: std::num::NonZeroU32::new(128),
        ..Default::default()
    }
    .build();
    let (catalog, directory, clock) = fixture_with_limits(Some(&config)).await;
    let mut first = None;
    for index in 0..=128 {
        let result = new_session(&catalog).await;
        if index == 128 {
            assert!(matches!(
                result,
                Err(RewriteError::Object(ObjectError::Unavailable(cause)))
                    if cause.failure() == Some(BackendFailure::RewriteSessionLimit)
            ));
            break;
        }
        let (token, mut owner) = result.unwrap();
        owner.disarm();
        first.get_or_insert(token);
    }
    let token = first.unwrap();
    let session = catalog.rewrite_session(&token).await.unwrap();
    let guard = catalog
        .claim_writer(WriterKey::Rewrite(session.id), KeyOrigin::Holder)
        .unwrap();
    let derived_guard = catalog
        .claim_writer(WriterKey::Derived(session.id), KeyOrigin::Holder)
        .unwrap();
    clock.set(UNIX_EPOCH + Duration::from_millis(604801000));
    assert!(matches!(
        catalog.rewrite_session(&token).await,
        Err(RewriteError::Gone)
    ));
    assert!(
        catalog
            .maintain_rewrite_sessions(UnixMillis(604801000))
            .await
            .unwrap()
            .is_none()
    );
    assert_eq!(
        catalog
            .run(|connection| connection
                .query_row("SELECT count(*) FROM rewrite_sessions", [], |row| row
                    .get::<_, i64>(0))
                .map_err(super::super::unavailable))
            .await
            .unwrap(),
        1
    );
    catalog.0.maintenance.wake.notified().await;
    drop(guard);
    tokio::time::timeout(
        Duration::from_millis(100),
        catalog.0.maintenance.wake.notified(),
    )
    .await
    .unwrap();
    assert!(
        catalog
            .maintain_rewrite_sessions(UnixMillis(604801000))
            .await
            .unwrap()
            .is_none()
    );
    let remaining: i64 = catalog
        .run(|connection| {
            sql::scalar(connection, "SELECT count(*) FROM rewrite_sessions", [])
                .map_err(super::super::unavailable)
        })
        .await
        .unwrap();
    assert_eq!(remaining, 1);
    drop(derived_guard);
    assert!(
        catalog
            .maintain_rewrite_sessions(UnixMillis(604801000))
            .await
            .unwrap()
            .is_none()
    );
    let source = catalog
        .get_object(live("bucket", "source"), Default::default(), PERMISSIVE)
        .await
        .unwrap();
    assert_eq!(source.size, 0);
    assert_eq!(
        catalog
            .run(|connection| connection
                .query_row("SELECT count(*) FROM rewrite_sessions", [], |row| row
                    .get::<_, i64>(0))
                .map_err(super::super::unavailable))
            .await
            .unwrap(),
        0
    );
    catalog.close().await.unwrap();
    std::fs::remove_dir_all(directory).unwrap();
}

#[tokio::test]
async fn rewrite_prechecks_use_the_expected_catalog_jobs() {
    let (catalog, directory, _) = fixture().await;
    let (writes, reads) = catalog.job_counts();
    assert!(
        catalog
            .has_bucket_permission("bucket", PERMISSIVE)
            .await
            .unwrap()
    );
    let source = catalog
        .resolve_derived_source(live("bucket", "source"), Default::default(), PERMISSIVE)
        .await
        .unwrap();
    catalog
        .rewrite_buckets(
            "bucket",
            &ObjectTarget::new("bucket", "destination", ()),
            Default::default(),
            PERMISSIVE,
        )
        .await
        .unwrap()
        .unwrap();
    assert_eq!(catalog.job_counts(), (writes + 1, reads + 2));
    drop(source);

    let token = finish_rewrite(&catalog).await;
    let (writes, reads) = catalog.job_counts();
    let (step, session) = catalog.rewrite_step(&token).await.unwrap();
    assert_eq!(session.binding.destination.name, "destination");
    assert!(
        catalog
            .advance_rewrite(
                step,
                BucketAccess::Permissive,
                BucketAccess::Permissive,
                |_| panic!("a replay uses its stored response")
            )
            .await
            .unwrap()
            .resource
            .is_some()
    );
    assert_eq!(catalog.job_counts(), (writes + 1, reads + 1));
    catalog.close().await.unwrap();
    std::fs::remove_dir_all(directory).unwrap();
}

async fn finish_rewrite(catalog: &Catalog) -> String {
    let (token, mut owner) = new_session(catalog).await.unwrap();
    owner.disarm();
    let finished = continue_to_end(catalog, &token).await.unwrap();
    assert!(finished.resource.is_some());
    token
}

async fn continue_to_end(catalog: &Catalog, token: &str) -> Result<RewriteProgress, RewriteError> {
    catalog
        .continue_rewrite(
            token,
            BucketAccess::Permissive,
            BucketAccess::Permissive,
            |record| Ok(json!({"generation":record.generation})),
        )
        .await
}

async fn finished_count(catalog: &Catalog) -> i64 {
    catalog
        .run(|connection| {
            sql::scalar(
                connection,
                "SELECT count(*) FROM rewrite_sessions WHERE transfer_id IS NULL",
                [],
            )
            .map_err(super::super::unavailable)
        })
        .await
        .unwrap()
}

/// Copies a real finished row, so reopening still validates every record. The small IDs sort
/// before any generated one at the same deadline, making these the oldest in that order.
async fn fill_finished_rewrites(catalog: &Catalog, count: i64) {
    catalog
        .run::<_, CatalogError>(move |connection| {
            sql::exec_on_writer(
                connection,
                "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n WHERE i<?1) INSERT INTO rewrite_sessions SELECT printf('%032x',i), printf('%064x',i), printf('%064x',i), r.request, r.offset, r.total, r.deadline, r.response, NULL FROM n, (SELECT * FROM rewrite_sessions WHERE transfer_id IS NULL LIMIT 1) r",
                [count],
            )?;
            Ok(())
        })
        .await
        .unwrap();
}

fn filled_token(index: i64) -> String {
    format!("{index:064x}")
}

#[tokio::test]
async fn finished_rewrites_past_the_former_window_still_replay() {
    let (catalog, directory, clock) = fixture().await;
    let first = finish_rewrite(&catalog).await;
    for _ in 0..128 {
        finish_rewrite(&catalog).await;
    }
    assert_eq!(finished_count(&catalog).await, 129);
    assert!(
        continue_to_end(&catalog, &first)
            .await
            .unwrap()
            .resource
            .is_some()
    );
    // The longer window must also pass the checks of a later open.
    catalog.close().await.unwrap();
    let catalog = Catalog::open_with_clock(&directory, clock).await.unwrap();
    assert_eq!(finished_count(&catalog).await, 129);
    catalog.close().await.unwrap();
    std::fs::remove_dir_all(directory).unwrap();
}

#[tokio::test]
async fn the_oldest_finished_rewrite_past_the_window_goes_first() {
    let (catalog, directory, clock) = fixture().await;
    let real = finish_rewrite(&catalog).await;
    fill_finished_rewrites(&catalog, MAX_FINISHED_SESSIONS - 1).await;
    assert_eq!(finished_count(&catalog).await, MAX_FINISHED_SESSIONS);

    let newest = finish_rewrite(&catalog).await;

    assert_eq!(finished_count(&catalog).await, MAX_FINISHED_SESSIONS);
    assert!(matches!(
        catalog.rewrite_session(&filled_token(1)).await,
        Err(RewriteError::Gone)
    ));
    catalog.rewrite_session(&filled_token(2)).await.unwrap();
    catalog.rewrite_session(&real).await.unwrap();
    assert!(
        continue_to_end(&catalog, &newest)
            .await
            .unwrap()
            .resource
            .is_some()
    );
    catalog.close().await.unwrap();
    let catalog = Catalog::open_with_clock(&directory, clock).await.unwrap();
    assert_eq!(finished_count(&catalog).await, MAX_FINISHED_SESSIONS);
    catalog.close().await.unwrap();
    std::fs::remove_dir_all(directory).unwrap();
}

#[tokio::test]
async fn one_completion_trims_a_bounded_batch_and_later_ones_finish_the_rest() {
    let (catalog, directory, _clock) = fixture().await;
    finish_rewrite(&catalog).await;
    let batch = i64::try_from(MAX_TRIMMED_AT_ONCE).unwrap();
    fill_finished_rewrites(&catalog, MAX_FINISHED_SESSIONS + batch).await;
    finish_rewrite(&catalog).await;
    assert_eq!(finished_count(&catalog).await, MAX_FINISHED_SESSIONS + 2);
    finish_rewrite(&catalog).await;
    assert_eq!(finished_count(&catalog).await, MAX_FINISHED_SESSIONS);
    catalog.close().await.unwrap();
    std::fs::remove_dir_all(directory).unwrap();
}

/// Finished rewrites must not outgrow a RAM catalog: past its budget every catalog write fails
/// until the records expire days later. A response large enough that the former count-only
/// window filled the catalog long before it trimmed anything shows the bytes decide.
#[tokio::test]
async fn finished_rewrites_stay_inside_a_small_memory_catalog_budget() {
    const BUDGET: u64 = 1024 * 1024;
    let config = crate::config::ConfigDraft {
        backend: crate::config::Backend::Memory,
        memory_catalog_max_bytes: BUDGET,
        ..Default::default()
    }
    .build();
    let catalog = Catalog::open_server_with_limits(
        crate::storage::CatalogBacking::Memory {
            blob_bytes: 64 * 1024 * 1024,
            catalog_bytes: BUDGET,
        },
        Arc::new(crate::clock::SystemClock),
        crate::storage::admin::LocalAdmin::Disabled,
        Some(&config),
    )
    .await
    .unwrap();
    catalog
        .insert_bucket(bucket("bucket", "project"))
        .await
        .unwrap();
    catalog
        .put_object(permissive_upload("bucket", "source", 8), body(vec![]))
        .await
        .unwrap();
    let padding = "x".repeat(30_000);
    let mut newest = None;
    for _ in 0..300 {
        let (token, mut owner) = new_session(&catalog).await.unwrap();
        owner.disarm();
        let padding = padding.clone();
        catalog
            .continue_rewrite(
                &token,
                BucketAccess::Permissive,
                BucketAccess::Permissive,
                move |_| Ok(json!({ "padding": padding })),
            )
            .await
            .unwrap();
        newest = Some(token);
    }
    let kept = finished_count(&catalog).await;
    assert!((2..=10).contains(&kept), "{kept} records kept");
    catalog.rewrite_session(&newest.unwrap()).await.unwrap();
    catalog.close().await.unwrap();
}

#[tokio::test]
async fn rewrite_committed_completion_does_not_reread_an_expired_token() {
    let (catalog, directory, clock) = fixture().await;
    let (token, mut owner) = new_session(&catalog).await.unwrap();
    owner.disarm();
    let expiry_clock = clock.clone();
    let result = catalog
        .continue_rewrite(
            &token,
            BucketAccess::Permissive,
            BucketAccess::Permissive,
            move |record| {
                expiry_clock.set(UNIX_EPOCH + Duration::from_millis(604801000));
                Ok(json!({"generation":record.generation}))
            },
        )
        .await
        .unwrap();
    assert!(result.resource.is_some());
    assert!(matches!(
        catalog.rewrite_session(&token).await,
        Err(RewriteError::Gone)
    ));
    catalog.close().await.unwrap();
    drop(catalog);
    let catalog = Catalog::open_with_clock(&directory, clock).await.unwrap();
    assert_eq!(
        catalog
            .get_object(
                live("bucket", "destination"),
                Default::default(),
                PERMISSIVE
            )
            .await
            .unwrap()
            .size,
        0
    );
    catalog.close().await.unwrap();
    std::fs::remove_dir_all(directory).unwrap();
}

#[tokio::test]
async fn a_retried_continuation_waits_for_the_request_still_running() {
    let config = crate::config::ConfigDraft {
        catalog_wait_timeout: crate::time_limit::TimeLimit::from_millis(60_000),
        ..Default::default()
    }
    .build();
    let (catalog, directory, _clock) = fixture_with_limits(Some(&config)).await;
    let (token, mut owner) = new_session(&catalog).await.unwrap();
    owner.disarm();
    let session = catalog.rewrite_session(&token).await.unwrap();
    let running = catalog
        .claim_writer(WriterKey::Rewrite(session.id), KeyOrigin::Holder)
        .unwrap();
    let worker = catalog.clone();
    let retry = tokio::spawn(async move {
        worker
            .continue_rewrite(
                &token,
                BucketAccess::Permissive,
                BucketAccess::Permissive,
                |_| Ok(json!({})),
            )
            .await
    });
    for _ in 0..64 {
        tokio::task::yield_now().await;
    }
    assert!(!retry.is_finished());
    drop(running);
    retry.await.unwrap().unwrap();
    catalog.close().await.unwrap();
    std::fs::remove_dir_all(directory).unwrap();
}

/// A long catalog wait, so that only the behaviour under test can end a wait.
fn long_writer_wait() -> crate::config::Config {
    crate::config::ConfigDraft {
        catalog_wait_timeout: crate::time_limit::TimeLimit::from_millis(60_000),
        ..Default::default()
    }
    .build()
}

fn spawn_continuation(
    catalog: &Catalog,
    token: String,
) -> tokio::task::JoinHandle<Result<RewriteProgress, RewriteError>> {
    let worker = catalog.clone();
    tokio::spawn(async move {
        worker
            .continue_rewrite(
                &token,
                BucketAccess::Permissive,
                BucketAccess::Permissive,
                |record| Ok(json!({"generation":record.generation})),
            )
            .await
    })
}

/// Waits until a continuation holds its session, the step before it waits for a transfer.
async fn claimed_its_session(catalog: &Catalog, session: BlobId) {
    crate::test_support::eventually_async("the continuation to claim its session", || async {
        matches!(
            catalog.claim_writer(WriterKey::Rewrite(session), KeyOrigin::Holder),
            Err(ClaimError::Busy)
        )
    })
    .await;
}

#[tokio::test]
async fn a_retried_continuation_waits_for_the_step_its_cancelled_request_left_running() {
    let (catalog, directory, _clock) = fixture_with_limits(Some(&long_writer_wait())).await;
    let (token, mut owner) = new_session(&catalog).await.unwrap();
    owner.disarm();
    let session = catalog.rewrite_session(&token).await.unwrap();
    let detached = catalog
        .claim_writer(WriterKey::Derived(session.id), KeyOrigin::Holder)
        .unwrap();
    let mut retry = spawn_continuation(&catalog, token);
    claimed_its_session(&catalog, session.id).await;
    // Refusing takes one catalog job, far less than this bound on an idle machine, and a slow
    // machine can only make this check pass where it should not, never fail where it should.
    assert!(
        tokio::time::timeout(Duration::from_millis(200), &mut retry)
            .await
            .is_err()
    );
    drop(detached);
    assert!(retry.await.unwrap().unwrap().resource.is_some());
    catalog.close().await.unwrap();
    std::fs::remove_dir_all(directory).unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_retry_during_a_detached_publication_returns_the_stored_result() {
    use crate::storage::catalog::fault::{Fault, Step};
    use std::sync::Mutex;
    let (catalog, directory, _clock) = fixture_with_limits(Some(&long_writer_wait())).await;
    let (token, mut owner) = new_session(&catalog).await.unwrap();
    owner.disarm();
    let session = catalog.rewrite_session(&token).await.unwrap();
    let (entered, reached) = tokio::sync::oneshot::channel();
    let (release, released) = std::sync::mpsc::channel();
    catalog.inject(
        Step::BeforePublish,
        0,
        Fault::Block {
            entered: Arc::new(Mutex::new(Some(entered))),
            release: Arc::new(Mutex::new(released)),
        },
    );
    let cancelled = spawn_continuation(&catalog, token.clone());
    reached.await.unwrap();
    cancelled.abort();
    assert!(cancelled.await.unwrap_err().is_cancelled());
    let retry = spawn_continuation(&catalog, token);
    claimed_its_session(&catalog, session.id).await;
    release.send(()).unwrap();
    // Reading the session before the publication ended would find its transfer gone.
    let progress = retry.await.unwrap().unwrap();
    assert!(progress.resource.is_some());
    catalog.close().await.unwrap();
    std::fs::remove_dir_all(directory).unwrap();
}

#[tokio::test]
async fn a_retried_continuation_finishes_ahead_of_a_job_draining_its_lease() {
    let (catalog, directory, _clock) = fixture_with_limits(Some(&long_writer_wait())).await;
    let (token, mut owner) = new_session(&catalog).await.unwrap();
    owner.disarm();
    let session = catalog.rewrite_session(&token).await.unwrap();
    let detached = catalog
        .claim_writer(WriterKey::Derived(session.id), KeyOrigin::Holder)
        .unwrap();
    let retry = spawn_continuation(&catalog, token);
    claimed_its_session(&catalog, session.id).await;
    let admin = catalog.admin(crate::storage::admin::Origin::Seed);
    let reset = tokio::spawn(async move {
        admin
            .reset_until(crate::time_limit::TimeLimit::from_millis(60_000).deadline())
            .await
            .map(drop)
    });
    crate::test_support::eventually_async("the reset to line up", || async {
        catalog.0.admin.reads.available_permits() == 31
    })
    .await;
    drop(detached);
    // Lining up behind the reset would wait for the lease the retry itself holds.
    assert!(
        crate::test_support::joined(retry)
            .await
            .unwrap()
            .resource
            .is_some()
    );
    crate::test_support::joined(reset).await.unwrap();
    catalog.close().await.unwrap();
    std::fs::remove_dir_all(directory).unwrap();
}

#[tokio::test]
async fn rewrite_initial_request_owner_reclaims_undelivered_state() {
    let (catalog, directory, _clock) = fixture().await;
    let (_token, owner) = new_session(&catalog).await.unwrap();
    drop(owner);
    crate::test_support::eventually_async("the undelivered session to be reclaimed", || async {
        let count = catalog
            .run(|connection| {
                connection
                    .query_row("SELECT count(*) FROM rewrite_sessions", [], |row| {
                        row.get::<_, i64>(0)
                    })
                    .map_err(super::super::unavailable)
            })
            .await
            .unwrap();
        count == 0
            && std::fs::read_dir(directory.join("staging"))
                .unwrap()
                .count()
                == 0
    })
    .await;
    assert_eq!(
        std::fs::read_dir(directory.join("staging"))
            .unwrap()
            .count(),
        0
    );
    catalog.close().await.unwrap();
    std::fs::remove_dir_all(directory).unwrap();
}
