use super::*;
use crate::storage::test_fixtures::{PERMISSIVE, live};
use crate::storage::{ResumableChunk, ResumableError, ResumableOptions, SessionState};
use crate::test_support::{eventually_async, eventually_some_async};
use ChunkMode::{Checkpoint, Finalize};
use serde_json::json;

async fn session(catalog: &Catalog) -> crate::storage::ResumableSession {
    let mut options = ResumableOptions::new(BucketAccess::Permissive);
    options.content_type = "application/test".into();
    catalog
        .create_resumable_session(
            ObjectKey::from_parts_unchecked("test-bucket", "value"),
            options,
            None,
        )
        .await
        .unwrap()
}

enum ChunkMode {
    Checkpoint,
    Finalize,
}

async fn chunk(
    catalog: &Catalog,
    id: &str,
    bytes: &'static [u8],
    start: u64,
    total: Option<u64>,
    mode: ChunkMode,
) -> Result<Option<serde_json::Value>, ResumableError> {
    let lease = catalog.lock_resumable_session(id, "test-bucket").await?;
    let options = lease.session.options.clone();
    let body = test_fixtures::body(vec![Bytes::from_static(bytes)]);
    catalog
        .write_resumable_session(
            lease,
            ResumableChunk {
                start,
                length: bytes.len() as u64,
                end: crate::storage::ChunkEnd::Exact {
                    total,
                    finalize: matches!(mode, Finalize),
                },
                options,
                catalog_wait: tokio::sync::watch::channel(crate::storage::ChunkWait::Transfer).0,
                refusal: crate::storage::FinalRefusal::Abort,
            },
            body,
            catalog.admit_object_upload()?,
            |record| Ok(json!({"generation": record.generation, "size":record.size})),
        )
        .await
        .map(crate::storage::Written::into_completion)
}

fn expected() -> crate::hashing::Hashes {
    let mut hash = crate::hashing::Hasher::default();
    hash.update(b"parttail");
    hash.finish()
}

#[tokio::test]
async fn ram_resumable_overlap_preserves_prefix_hashes_and_atomic_completion() {
    let catalog = setup(200_000, On).await;
    let original = put(&catalog, Default::default(), Complete).await.unwrap();
    let session = session(&catalog).await;
    assert!(
        chunk(
            &catalog,
            &session.id.to_string(),
            b"part",
            0,
            None,
            Checkpoint
        )
        .await
        .unwrap()
        .is_none()
    );
    assert_eq!(
        catalog
            .resumable_session(&session.id.to_string(), "test-bucket")
            .await
            .unwrap()
            .offset,
        4
    );
    assert_eq!(
        catalog
            .get_object(live("test-bucket", "value"), Default::default(), PERMISSIVE)
            .await
            .unwrap(),
        original
    );
    let completed = chunk(
        &catalog,
        &session.id.to_string(),
        b"XXXXtail",
        0,
        Some(8),
        Finalize,
    )
    .await
    .unwrap()
    .unwrap();
    let stored = catalog
        .resumable_session(&session.id.to_string(), "test-bucket")
        .await
        .unwrap();
    assert_eq!(stored.state, SessionState::Complete(completed.into()));
    let object = catalog
        .get_object(live("test-bucket", "value"), Default::default(), PERMISSIVE)
        .await
        .unwrap();
    assert_eq!(
        (object.md5, object.crc32c),
        (expected().md5, expected().crc32c)
    );
    assert_eq!(object.content_type, "application/test");
    let (_, mut reader) = catalog
        .open_object(live("test-bucket", "value"), Default::default(), PERMISSIVE)
        .await
        .unwrap();
    let bytes = read_all(&mut reader).await;
    assert_eq!(bytes, b"parttail");
    assert_eq!(
        catalog
            .cancel_resumable_session(&session.id.to_string(), "test-bucket")
            .await,
        Err(ResumableError::Gone)
    );
    catalog.close().await.unwrap();
}

#[tokio::test]
async fn ram_resumable_capacity_and_checkpoint_failure_restore_bytes_offset_and_hash() {
    let catalog = setup(4096, Off).await;
    let original = put(&catalog, Default::default(), Complete).await.unwrap();
    let session = session(&catalog).await;
    chunk(
        &catalog,
        &session.id.to_string(),
        b"part",
        0,
        None,
        Checkpoint,
    )
    .await
    .unwrap();
    let reservations = exhaust_blob_budget(&catalog);
    let Err(ResumableError::Object(full)) = chunk(
        &catalog,
        &session.id.to_string(),
        b"tail",
        4,
        Some(8),
        Finalize,
    )
    .await
    else {
        panic!("a draft write past the RAM blob budget fails as an object error");
    };
    assert_blob_budget_exhausted(&full);
    assert_eq!(
        catalog
            .resumable_session(&session.id.to_string(), "test-bucket")
            .await
            .unwrap()
            .offset,
        4
    );
    assert_eq!(
        catalog
            .get_object(live("test-bucket", "value"), Default::default(), PERMISSIVE)
            .await
            .unwrap(),
        original
    );
    drop(reservations);
    catalog.run::<_, ObjectError>(|connection| {
        connection.execute_batch("CREATE TEMP TRIGGER reject_ram_resumable BEFORE UPDATE OF offset ON resumable_sessions BEGIN SELECT RAISE(ABORT, 'injected checkpoint failure'); END;").unwrap();
        Ok(())
    }).await.unwrap();
    assert!(
        chunk(
            &catalog,
            &session.id.to_string(),
            b"tail",
            4,
            Some(8),
            Finalize
        )
        .await
        .is_err()
    );
    assert_eq!(
        catalog
            .resumable_session(&session.id.to_string(), "test-bucket")
            .await
            .unwrap()
            .offset,
        4
    );
    catalog
        .run::<_, ObjectError>(|connection| {
            connection
                .execute_batch("DROP TRIGGER reject_ram_resumable")
                .unwrap();
            Ok(())
        })
        .await
        .unwrap();
    chunk(
        &catalog,
        &session.id.to_string(),
        b"tail",
        4,
        Some(8),
        Finalize,
    )
    .await
    .unwrap()
    .unwrap();
    let result = catalog
        .get_object(live("test-bucket", "value"), Default::default(), PERMISSIVE)
        .await
        .unwrap();
    assert_eq!(
        (result.md5, result.crc32c),
        (expected().md5, expected().crc32c)
    );
    catalog.close().await.unwrap();
}

#[tokio::test]
async fn ram_resumable_cancel_expiry_reset_and_close_release_session_leases() {
    let catalog = setup(4096, Off).await;
    let active = session(&catalog).await;
    let lease = catalog
        .lock_resumable_session(&active.id.to_string(), "test-bucket")
        .await
        .unwrap();
    assert!(
        catalog
            .lock_resumable_session(&active.id.to_string(), "test-bucket")
            .await
            .is_err()
    );
    assert!(matches!(
        catalog.admin(admin::Origin::Seed).reset().await,
        Err(AdminError::Busy { .. })
    ));
    drop(lease);
    chunk(
        &catalog,
        &active.id.to_string(),
        b"part",
        0,
        None,
        Checkpoint,
    )
    .await
    .unwrap();
    catalog
        .cancel_resumable_session(&active.id.to_string(), "test-bucket")
        .await
        .unwrap();
    assert_eq!(
        catalog
            .resumable_session(&active.id.to_string(), "test-bucket")
            .await,
        Err(ResumableError::Cancelled)
    );
    let expired = session(&catalog).await;
    let id = expired.id;
    catalog
        .run::<_, ObjectError>(move |connection| {
            connection
                .prepare_cached(
                    "UPDATE resumable_sessions SET created=0,deadline=604800000 WHERE id=?1",
                )
                .unwrap()
                .execute([id])
                .unwrap();
            Ok(())
        })
        .await
        .unwrap();
    catalog.maintain_resumable_sessions().await.unwrap();
    assert_eq!(
        catalog
            .resumable_session(&expired.id.to_string(), "test-bucket")
            .await,
        Err(ResumableError::NotFound)
    );
    let reset = session(&catalog).await;
    catalog.admin(admin::Origin::Seed).reset().await.unwrap();
    assert_eq!(
        catalog
            .resumable_session(&reset.id.to_string(), "test-bucket")
            .await,
        Err(ResumableError::NotFound)
    );
    catalog.close().await.unwrap();
    assert!(
        catalog
            .lock_resumable_session(&reset.id.to_string(), "test-bucket")
            .await
            .is_err()
    );
}

#[tokio::test]
async fn ram_resumable_cancelled_request_discards_tail_and_keeps_the_previous_hash_checkpoint() {
    let catalog = setup(200_000, Off).await;
    let active = session(&catalog).await;
    chunk(
        &catalog,
        &active.id.to_string(),
        b"part",
        0,
        None,
        Checkpoint,
    )
    .await
    .unwrap();
    let lease = catalog
        .lock_resumable_session(&active.id.to_string(), "test-bucket")
        .await
        .unwrap();
    let options = lease.session.options.clone();
    let permit = catalog.admit_object_upload().unwrap();
    let (sender, body) = mpsc::channel(2);
    sender
        .try_send(Ok(UploadChunk::Data(Bytes::from_static(b"hidden"))))
        .unwrap();
    let worker = catalog.clone();
    let request = tokio::spawn(async move {
        worker
            .write_resumable_session(
                lease,
                ResumableChunk {
                    start: 4,
                    length: 6,
                    end: crate::storage::ChunkEnd::Exact {
                        total: None,
                        finalize: false,
                    },
                    options,
                    catalog_wait: tokio::sync::watch::channel(crate::storage::ChunkWait::Transfer)
                        .0,
                    refusal: crate::storage::FinalRefusal::Abort,
                },
                body,
                permit,
                |_| Ok(json!({})),
            )
            .await
    });
    eventually_async("the request to consume its chunks", || async {
        sender.capacity() == 2
    })
    .await;
    request.abort();
    assert!(request.await.unwrap_err().is_cancelled());
    tokio::time::timeout(std::time::Duration::from_secs(2), sender.closed())
        .await
        .unwrap();
    let lease = catalog
        .lock_resumable_session(&active.id.to_string(), "test-bucket")
        .await
        .unwrap();
    assert_eq!(lease.session.offset, 4);
    drop(lease);
    chunk(
        &catalog,
        &active.id.to_string(),
        b"tail",
        4,
        Some(8),
        Finalize,
    )
    .await
    .unwrap();
    let result = catalog
        .get_object(live("test-bucket", "value"), Default::default(), PERMISSIVE)
        .await
        .unwrap();
    assert_eq!(
        (result.md5, result.crc32c),
        (expected().md5, expected().crc32c)
    );
    catalog.close().await.unwrap();
}

#[tokio::test]
async fn ram_resumable_session_limit_and_expiry_recycle_all_staging_capacity() {
    let config = crate::config::ConfigDraft {
        max_resumable_sessions: std::num::NonZeroU32::new(128),
        ..Default::default()
    }
    .build();
    let catalog = setup_with_limits(256 * 1024, Off, Arc::new(SystemClock), Some(&config)).await;
    for _ in 0..128 {
        session(&catalog).await;
    }
    let mut options = ResumableOptions::new(BucketAccess::Permissive);
    options.content_type = "application/test".into();
    assert!(
        catalog
            .create_resumable_session(
                ObjectKey::from_parts_unchecked("test-bucket", "value"),
                options,
                None
            )
            .await
            .is_err()
    );
    catalog
        .run::<_, ObjectError>(|connection| {
            connection
                .prepare_cached("UPDATE resumable_sessions SET created=0,deadline=604800000")
                .unwrap()
                .execute([])
                .unwrap();
            Ok(())
        })
        .await
        .unwrap();
    catalog.maintain_resumable_sessions().await.unwrap();
    let next = session(&catalog).await;
    chunk(
        &catalog,
        &next.id.to_string(),
        b"parttail",
        0,
        Some(8),
        Finalize,
    )
    .await
    .unwrap();
    catalog.close().await.unwrap();
}

#[tokio::test]
async fn ram_resumable_close_wakes_a_stalled_body_and_waits_for_owned_cleanup() {
    let catalog = setup(200_000, Off).await;
    let active = session(&catalog).await;
    let lease = catalog
        .lock_resumable_session(&active.id.to_string(), "test-bucket")
        .await
        .unwrap();
    let options = lease.session.options.clone();
    let permit = catalog.admit_object_upload().unwrap();
    let (sender, body) = mpsc::channel(2);
    sender
        .try_send(Ok(UploadChunk::Data(Bytes::from_static(b"pending"))))
        .unwrap();
    let worker = catalog.clone();
    let request = tokio::spawn(async move {
        worker
            .write_resumable_session(
                lease,
                ResumableChunk {
                    start: 0,
                    length: 7,
                    end: crate::storage::ChunkEnd::Exact {
                        total: None,
                        finalize: false,
                    },
                    options,
                    catalog_wait: tokio::sync::watch::channel(crate::storage::ChunkWait::Transfer)
                        .0,
                    refusal: crate::storage::FinalRefusal::Abort,
                },
                body,
                permit,
                |_| Ok(json!({})),
            )
            .await
    });
    eventually_async("the request to consume its chunks", || async {
        sender.capacity() == 2
    })
    .await;
    tokio::time::timeout(std::time::Duration::from_secs(2), catalog.close())
        .await
        .unwrap()
        .unwrap();
    assert!(request.await.unwrap().is_err());
    assert!(sender.is_closed());
}

#[tokio::test]
async fn ram_resumable_eof_cancellation_keeps_the_owned_checkpoint_offset_and_hash_together() {
    let catalog = setup(200_000, Off).await;
    let active = session(&catalog).await;
    chunk(
        &catalog,
        &active.id.to_string(),
        b"part",
        0,
        None,
        Checkpoint,
    )
    .await
    .unwrap();
    let lease = catalog
        .lock_resumable_session(&active.id.to_string(), "test-bucket")
        .await
        .unwrap();
    let options = lease.session.options.clone();
    let permit = catalog.admit_object_upload().unwrap();
    let (entered, started) = tokio::sync::oneshot::channel();
    let (release, blocked) = std::sync::mpsc::channel();
    let worker = catalog.clone();
    let gate = tokio::spawn(async move {
        worker
            .run::<_, ObjectError>(move |_| {
                entered.send(()).unwrap();
                blocked.recv().unwrap();
                Ok(())
            })
            .await
    });
    started.await.unwrap();
    let body = test_fixtures::body(vec![Bytes::from_static(b"tail")]);
    let (catalog_wait, mut progress) =
        tokio::sync::watch::channel(crate::storage::ChunkWait::Transfer);
    let worker = catalog.clone();
    let request = tokio::spawn(async move {
        worker
            .write_resumable_session(
                lease,
                ResumableChunk {
                    start: 4,
                    length: 4,
                    end: crate::storage::ChunkEnd::Exact {
                        total: None,
                        finalize: false,
                    },
                    options,
                    catalog_wait,
                    refusal: crate::storage::FinalRefusal::Abort,
                },
                body,
                permit,
                |_| Ok(json!({})),
            )
            .await
    });
    tokio::time::timeout(std::time::Duration::from_secs(2), async {
        while *progress.borrow_and_update() != crate::storage::ChunkWait::Catalog {
            progress.changed().await.unwrap();
        }
    })
    .await
    .unwrap();
    request.abort();
    assert!(request.await.unwrap_err().is_cancelled());
    release.send(()).unwrap();
    gate.await.unwrap().unwrap();
    let lease = eventually_some_async("the cancelled writer to release the session", || async {
        catalog
            .lock_resumable_session(&active.id.to_string(), "test-bucket")
            .await
            .ok()
    })
    .await;
    assert_eq!(lease.session.offset, 8);
    drop(lease);
    chunk(&catalog, &active.id.to_string(), b"", 8, Some(8), Finalize)
        .await
        .unwrap();
    let result = catalog
        .get_object(live("test-bucket", "value"), Default::default(), PERMISSIVE)
        .await
        .unwrap();
    assert_eq!(
        (result.md5, result.crc32c),
        (expected().md5, expected().crc32c)
    );
    catalog.close().await.unwrap();
}
