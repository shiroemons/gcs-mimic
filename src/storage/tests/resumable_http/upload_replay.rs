use super::*;
use crate::storage::test_fixtures::{PERMISSIVE, live};
use std::assert_matches;

#[tokio::test]
async fn copy_replay_binds_both_encryption_keys_and_keeps_retained_entries_at_capacity() {
    let h = Harness::start(1000, Permissive, None).await;
    let key = |role, bytes: &[u8; 32]| {
        crate::csek::key_headers(role, bytes)
            .iter()
            .map(|(name, value)| format!("{name}: {}\r\n", value.to_str().unwrap()))
            .collect::<String>()
    };
    let destination = key(crate::csek::KeyRole::Destination, &[1; 32]);
    let source = key(crate::csek::KeyRole::Source, &[1; 32]);
    assert_eq!(
        h.request(
            "POST",
            "/upload/storage/v1/b/bucket/o?uploadType=media&name=source",
            &destination,
            b"original"
        )
        .await
        .status,
        200
    );
    let path = "/storage/v1/b/bucket/o/source/copyTo/b/bucket/o/copy?ifGenerationMatch=0";
    let token = "X-Goog-Gcs-Idempotency-Token: keyed-copy\r\n";
    let headers = format!("{token}{destination}{source}");
    let original = h.request("POST", path, &headers, b"").await;
    assert_eq!(original.status, 200);
    for changed in [
        format!(
            "{token}{destination}{}",
            key(crate::csek::KeyRole::Source, &[2; 32])
        ),
        format!(
            "{token}{source}{}",
            key(crate::csek::KeyRole::Destination, &[2; 32])
        ),
    ] {
        h.request("POST", path, &changed, b"")
            .await
            .error(400, "invalid");
    }
    // Older than the real record, so the full window drops them first.
    let connection = rusqlite::Connection::open(h.dir.0.join("catalog.sqlite3")).unwrap();
    connection.execute_batch("WITH RECURSIVE entries(n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM entries WHERE n < 4095) INSERT INTO upload_replays SELECT CAST(printf('%032d', n) AS BLOB), request, incarnation, created - n, deadline - n, fingerprint, completion FROM entries CROSS JOIN (SELECT * FROM upload_replays LIMIT 1)").unwrap();
    assert_eq!(
        h.request("POST", path, &headers, b"").await.body,
        original.body
    );
    let retained = |connection: &rusqlite::Connection| -> i64 {
        connection
            .query_row("SELECT count(*) FROM upload_replays", [], |r| r.get(0))
            .unwrap()
    };
    assert_eq!(retained(&connection), 4096);
    // The window is full, and a new copy still succeeds instead of answering 503.
    assert_eq!(
        h.request(
            "POST",
            "/storage/v1/b/bucket/o/source/copyTo/b/bucket/o/second-copy",
            &format!("X-Goog-Gcs-Idempotency-Token: new-copy\r\n{destination}{source}"),
            b"",
        )
        .await
        .status,
        200
    );
    assert_eq!(retained(&connection), 4096);
    assert_eq!(
        h.request("POST", path, &headers, b"").await.body,
        original.body
    );
    drop(connection);
    h.stop().await;
}

#[tokio::test]
async fn copy_replay_oversized_completion_rolls_back_destination_and_generation() {
    let h = Harness::start(1000, Permissive, None).await;
    assert_eq!(
        h.request(
            "POST",
            "/upload/storage/v1/b/bucket/o?uploadType=media&name=source",
            "",
            b"source"
        )
        .await
        .status,
        200
    );
    let entries: Vec<_> = (0..100)
        .map(|i| json!({"entity":format!("user-{i}{}", "a".repeat(700)),"role":"READER"}))
        .collect();
    let connection = rusqlite::Connection::open(h.dir.0.join("catalog.sqlite3")).unwrap();
    connection.execute("INSERT INTO acl_bucket_entries VALUES ('bucket', 'defaultObject', ?1) ON CONFLICT(bucket, scope) DO UPDATE SET entries = excluded.entries", [json!(entries).to_string()]).unwrap();
    let generation: i64 = connection
        .query_row("SELECT last_generation FROM object_generation", [], |r| {
            r.get(0)
        })
        .unwrap();
    h.request(
        "POST",
        "/storage/v1/b/bucket/o/source/copyTo/b/bucket/o/oversized",
        "X-Goog-Gcs-Idempotency-Token: oversized-copy\r\n",
        b"",
    )
    .await
    .error(400, "invalid");
    assert_eq!(
        connection
            .query_row("SELECT last_generation FROM object_generation", [], |r| r
                .get::<_, i64>(
                0
            ))
            .unwrap(),
        generation
    );
    assert_eq!(
        connection
            .query_row("SELECT count(*) FROM upload_replays", [], |r| r
                .get::<_, i64>(0))
            .unwrap(),
        0
    );
    h.request("GET", "/storage/v1/b/bucket/o/oversized", "", b"")
        .await
        .error(404, "notFound");
    drop(connection);
    h.stop().await;
}

#[tokio::test]
async fn upload_replay_never_crosses_authentication_profiles_after_restart() {
    let h = Harness::start(1000, Permissive, Some("http://example.invalid")).await;
    let path = "/upload/storage/v1/b/bucket/o?uploadType=media&name=profile&ifGenerationMatch=0";
    let original = h
        .request(
            "POST",
            path,
            "X-Goog-Gcs-Idempotency-Token: profile\r\n",
            b"original",
        )
        .await;
    assert_eq!(original.status, 200);
    h.state.catalog.close().await.unwrap();
    let catalog = Catalog::open_with_clock(&h.dir.0, h.clock.clone())
        .await
        .unwrap();
    let auth = Auth::strict(Registry::parse(br#"{"identities":[{"id":"permissive","tokens":["strict"],"project_roles":{"project":["roles/storage.objectCreator"]}}]}"#).unwrap());
    let mut headers = hyper::HeaderMap::new();
    headers.insert("authorization", "Bearer strict".parse().unwrap());
    let identity = auth
        .authenticate(&headers, None)
        .await
        .unwrap()
        .unwrap()
        .principal()
        .unwrap()
        .clone();
    let access = crate::bucket::BucketAccess::Policy {
        identity: Some(identity),
        permission: crate::auth::Permission::ObjectsCreate,
        project: None,
    };
    let mut permit = catalog.admit_object_upload().unwrap();
    let result = catalog
        .check_upload_replay(
            "bucket",
            crate::storage::UploadCheck::Object {
                name: "profile",
                conditions: crate::object::ObjectConditions {
                    if_generation_match: Some(0),
                    ..Default::default()
                },
            },
            &access,
            crate::storage::ReplayInvocation {
                token: Some("profile"),
                request: &format!("{path}|{}|None", h.base),
            },
            &mut permit,
        )
        .await;
    assert_matches!(
        result,
        Err(crate::object::ObjectError::InvalidFixedMetadata(_))
    );
    let (record, mut reader) = catalog
        .open_object(live("bucket", "profile"), Default::default(), PERMISSIVE)
        .await
        .unwrap();
    assert_eq!(
        record.generation.to_string(),
        original.json()["generation"].as_str().unwrap()
    );
    assert_eq!(
        reader.next_chunk().await.unwrap().unwrap().as_ref(),
        b"original"
    );
    assert!(reader.next_chunk().await.unwrap().is_none());
    drop(reader);
    drop(permit);
    catalog.close().await.unwrap();
    h.stop().await;
}

#[tokio::test]
async fn upload_replay_capacity_expiry_and_current_permissions() {
    let h = Harness::start(1000, Strict, Some("http://example.invalid")).await;
    let path = "/upload/storage/v1/b/bucket/o?uploadType=media&name=replay";
    let headers = "Authorization: Bearer creator\r\nX-Goog-Gcs-Idempotency-Token: creator\r\n";
    let original = h.request("POST", path, headers, b"original").await;
    assert_eq!(original.status, 200);
    assert_eq!(
        h.request("POST", path, headers, b"original").await.body,
        original.body
    );
    h.request(
        "POST",
        path,
        "Authorization: Bearer viewer\r\nX-Goog-Gcs-Idempotency-Token: creator\r\n",
        b"original",
    )
    .await
    .error(403, "forbidden");
    h.request(
        "POST",
        path,
        "Authorization: Bearer admin\r\nX-Goog-Gcs-Idempotency-Token: creator\r\n",
        b"original",
    )
    .await
    .error(400, "invalid");
    let connection = rusqlite::Connection::open(h.dir.0.join("catalog.sqlite3")).unwrap();
    // These rows are older than the real records, so the full window below drops them first.
    connection.execute_batch("WITH RECURSIVE entries(n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM entries WHERE n < 1023) INSERT INTO upload_replays SELECT CAST(printf('%032d', n) AS BLOB), request, incarnation, created - n, deadline - n, fingerprint, completion FROM entries CROSS JOIN (SELECT * FROM upload_replays LIMIT 1)").unwrap();
    drop(connection);
    assert_eq!(
        h.request("POST", path, headers, b"original").await.body,
        original.body
    );
    let next = "Authorization: Bearer admin\r\nX-Goog-Gcs-Idempotency-Token: next\r\n";
    let admitted = h.request("POST", path, next, b"new").await;
    assert_eq!(admitted.status, 200);
    assert_eq!(
        h.request("POST", path, headers, b"original").await.body,
        original.body
    );
    let connection = rusqlite::Connection::open(h.dir.0.join("catalog.sqlite3")).unwrap();
    connection.execute_batch("WITH RECURSIVE entries(n) AS (SELECT 1024 UNION ALL SELECT n + 1 FROM entries WHERE n < 4094) INSERT INTO upload_replays SELECT CAST(printf('%032d', n) AS BLOB), request, incarnation, created - n, deadline - n, fingerprint, completion FROM entries CROSS JOIN (SELECT * FROM upload_replays LIMIT 1)").unwrap();
    let retained = |connection: &rusqlite::Connection| -> i64 {
        connection
            .query_row("SELECT count(*) FROM upload_replays", [], |r| r.get(0))
            .unwrap()
    };
    assert_eq!(retained(&connection), 4096);
    // The window is full: the oldest record gives way, and the upload succeeds.
    let full = "Authorization: Bearer admin\r\nX-Goog-Gcs-Idempotency-Token: full\r\n";
    let accepted = h.request("POST", path, full, b"accepted").await;
    assert_eq!(accepted.status, 200);
    assert_eq!(retained(&connection), 4096);
    drop(connection);
    assert_eq!(
        h.request("POST", path, full, b"accepted").await.body,
        accepted.body
    );
    assert_eq!(
        h.request("POST", path, next, b"new").await.body,
        admitted.body
    );
    assert_eq!(
        h.request("POST", path, headers, b"original").await.body,
        original.body
    );
    assert_eq!(
        h.request(
            "GET",
            "/storage/v1/b/bucket/o/replay?alt=media",
            "Authorization: Bearer admin\r\n",
            b""
        )
        .await
        .body,
        b"accepted"
    );
    h.clock.advance(Duration::from_secs(600));
    let replacement = h.request("POST", path, next, b"new").await;
    assert_eq!(replacement.status, 200);
    assert_ne!(
        replacement.json()["generation"],
        original.json()["generation"]
    );
    let connection = rusqlite::Connection::open(h.dir.0.join("catalog.sqlite3")).unwrap();
    assert_eq!(
        connection
            .query_row("SELECT count(*) FROM upload_replays", [], |r| r
                .get::<_, i64>(0))
            .unwrap(),
        1
    );
    drop(connection);
    h.clock.advance(Duration::from_secs(600));
    let expired_retry = h.request("POST", path, next, b"new").await;
    assert_eq!(expired_retry.status, 200);
    assert_ne!(
        expired_retry.json()["generation"],
        replacement.json()["generation"]
    );
    h.stop().await;
}

#[tokio::test]
async fn a_retry_past_the_full_window_publishes_again_and_recent_retries_still_replay() {
    let h = Harness::start(1000, Permissive, None).await;
    let path = "/upload/storage/v1/b/bucket/o?uploadType=media&name=windowed";
    let oldest = "X-Goog-Gcs-Idempotency-Token: oldest\r\n";
    let first = h.request("POST", path, oldest, b"first").await;
    assert_eq!(first.status, 200);
    // Newer than the first upload's record, and with it exactly fill the window.
    let connection = rusqlite::Connection::open(h.dir.0.join("catalog.sqlite3")).unwrap();
    connection.execute_batch("WITH RECURSIVE entries(n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM entries WHERE n < 4095) INSERT INTO upload_replays SELECT CAST(printf('%032d', n) AS BLOB), request, incarnation, created + n, deadline + n, fingerprint, completion FROM entries CROSS JOIN (SELECT * FROM upload_replays LIMIT 1)").unwrap();
    // A publication that fails after making room gives the room back with its transaction.
    connection.execute_batch("CREATE TRIGGER fail_publication BEFORE INSERT ON objects BEGIN SELECT RAISE(FAIL, 'injected publication failure'); END;").unwrap();
    let rejected = "X-Goog-Gcs-Idempotency-Token: rejected\r\n";
    assert_eq!(h.request("POST", path, rejected, b"x").await.status, 503);
    connection
        .execute_batch("DROP TRIGGER fail_publication")
        .unwrap();
    drop(connection);
    assert_eq!(
        h.request("POST", path, oldest, b"first").await.body,
        first.body,
        "a full window still replays a record it holds"
    );
    let recent = "X-Goog-Gcs-Idempotency-Token: recent\r\n";
    let second = h.request("POST", path, recent, b"second").await;
    assert_eq!(second.status, 200);
    assert_eq!(
        h.request("POST", path, recent, b"second").await.body,
        second.body
    );
    let republished = h.request("POST", path, oldest, b"first").await;
    assert_eq!(republished.status, 200);
    assert_ne!(
        republished.json()["generation"],
        first.json()["generation"],
        "the dropped record no longer answers, as after its lifetime"
    );
    h.stop().await;
}

#[tokio::test]
async fn upload_replay_full_projection_retains_acl_after_mutation_and_deletion() {
    let h = Harness::start(1000, Permissive, None).await;
    let path = "/upload/storage/v1/b/bucket/o?uploadType=media&name=acl&projection=full&fields=name,generation,acl,owner";
    let token = "X-Goog-Gcs-Idempotency-Token: acl\r\n";
    let original = h.request("POST", path, token, b"data").await;
    assert_eq!(original.status, 200);
    assert!(original.json()["acl"].is_array());
    let changed = h
        .request(
            "POST",
            "/storage/v1/b/bucket/o/acl/acl",
            "Content-Type: application/json\r\n",
            br#"{"entity":"allUsers","role":"READER"}"#,
        )
        .await;
    assert_eq!(changed.status, 200);
    assert_eq!(
        h.request("POST", path, token, b"data").await.body,
        original.body
    );
    assert_eq!(
        h.request("DELETE", "/storage/v1/b/bucket/o/acl", "", b"")
            .await
            .status,
        204
    );
    assert_eq!(
        h.request("POST", path, token, b"data").await.body,
        original.body
    );
    h.request("GET", "/storage/v1/b/bucket/o/acl", "", b"")
        .await
        .error(404, "notFound");
    h.stop().await;
}

#[tokio::test]
async fn upload_replay_full_projection_rechecks_revoked_acl_permission() {
    let h = Harness::start(1000, Strict, None).await;
    let admin = "Authorization: Bearer admin\r\nContent-Type: application/json\r\n";
    assert_eq!(h.request("PUT", "/storage/v1/b/bucket/iam", admin, br#"{"bindings":[{"role":"roles/storage.objectAdmin","members":["user:viewer@example.test"]}]}"#).await.status, 200);
    let mut completions = Vec::new();
    for (fields, token) in [("", "revoke"), ("&fields=name,generation", "revoke-fields")] {
        let path = format!(
            "/upload/storage/v1/b/bucket/o?uploadType=media&name=revoked&projection=full{fields}"
        );
        let headers =
            format!("Authorization: Bearer viewer\r\nX-Goog-Gcs-Idempotency-Token: {token}\r\n");
        let original = h.request("POST", &path, &headers, b"data").await;
        assert_eq!(original.status, 200);
        if fields.is_empty() {
            assert!(original.json()["acl"].is_array());
        }
        completions.push((path, headers, original));
    }
    assert_eq!(h.request("PUT", "/storage/v1/b/bucket/iam", admin, br#"{"bindings":[{"role":"roles/storage.objectCreator","members":["user:viewer@example.test"]}]}"#).await.status, 200);
    for (path, headers, original) in &completions {
        let retry = h.request("POST", path, headers, b"data").await;
        assert_eq!(retry.status, 200);
        assert_eq!(retry.json(), original.json());
    }
    h.request(
        "POST",
        &completions[0].0,
        "Authorization: Bearer viewer\r\nX-Goog-Gcs-Idempotency-Token: fresh\r\n",
        b"data",
    )
    .await
    .error(403, "forbidden");
    assert_eq!(h.request("PUT", "/storage/v1/b/bucket/iam", admin, br#"{"bindings":[{"role":"roles/storage.objectAdmin","members":["user:viewer@example.test"]}]}"#).await.status, 200);
    for (path, headers, original) in &completions {
        assert_eq!(
            h.request("POST", path, headers, b"data").await.body,
            original.body
        );
    }
    assert_eq!(
        h.request(
            "GET",
            "/storage/v1/b/bucket/o/revoked",
            "Authorization: Bearer admin\r\n",
            b""
        )
        .await
        .json()["generation"],
        completions.last().unwrap().2.json()["generation"]
    );
    assert_eq!(
        h.request(
            "PATCH",
            "/storage/v1/b/bucket",
            admin,
            br#"{"iamConfiguration":{"uniformBucketLevelAccess":{"enabled":true}}}"#
        )
        .await
        .status,
        200
    );
    for (path, headers, original) in &completions {
        let retry = h.request("POST", path, headers, b"data").await;
        assert_eq!(retry.status, 200);
        let mut expected = original.json();
        expected.as_object_mut().unwrap().remove("acl");
        expected.as_object_mut().unwrap().remove("owner");
        assert_eq!(retry.json(), expected);
    }
    h.stop().await;
}

#[tokio::test]
async fn python_advisory_content_type_rejects_empty_malformed_and_duplicate_values() {
    let h = Harness::start(1000, Permissive, None).await;
    for headers in [
        "X-Upload-Content-Type: \r\n",
        "X-Upload-Content-Type: not-a-mime\r\n",
        "X-Upload-Content-Type: text/plain\r\nX-Upload-Content-Type: text/plain\r\n",
    ] {
        for upload_type in ["media", "multipart"] {
            h.request(
                "POST",
                &format!("/upload/storage/v1/b/bucket/o?uploadType={upload_type}&name=advisory"),
                &format!("{headers}Content-Type: multipart/related; boundary=unused\r\n"),
                b"invalid body",
            )
            .await
            .error(400, "invalidParameter");
        }
        // Invalid chunk headers terminate a session, so each rejection needs a fresh one.
        let init = h
            .initiate("name=advisory", "X-Upload-Content-Type: \r\n", b"")
            .await;
        assert_eq!(init.status, 200);
        h.request("PUT", &h.path(&init), headers, b"abc")
            .await
            .error(400, "invalidParameter");
        h.request("GET", "/storage/v1/b/bucket/o/advisory", "", b"")
            .await
            .error(404, "notFound");
    }
    // Initiation retains the existing Ruby-compatible empty-header fallback.
    let init = h
        .initiate("name=advisory", "X-Upload-Content-Type: \r\n", b"")
        .await;
    assert_eq!(init.status, 200);
    let reply = h.request("PUT", &h.path(&init), "", b"abc").await;
    assert_eq!(reply.status, 200);
    assert_eq!(reply.json()["contentType"], "application/octet-stream");
    assert_eq!(
        h.request("GET", "/storage/v1/b/bucket/o/advisory?alt=media", "", b"")
            .await
            .body,
        b"abc"
    );
    h.stop().await;
}

#[tokio::test]
async fn python_upload_content_type_is_advisory_after_initiation() {
    let h = Harness::start(1000, Permissive, None).await;
    // The initiation's two types must agree (recorded 2026-11-17); the chunk's own types are
    // then ignored.
    let init = h
        .initiate(
            "name=python",
            "Content-Type: application/json\r\nX-Upload-Content-Type: text/metadata\r\nX-Upload-Content-Length: 3\r\n",
            br#"{"contentType":"text/metadata"}"#,
        )
        .await;
    assert_eq!(init.status, 200);
    let reply = h
        .request(
            "PUT",
            &h.path(&init),
            "Content-Type: text/chunk\r\nX-Upload-Content-Type: text/repeated\r\n",
            b"abc",
        )
        .await;
    assert_eq!(reply.status, 200);
    assert_eq!(reply.json()["contentType"], "text/metadata");
    assert_eq!(reply.json()["size"], "3");
    h.stop().await;
}

#[tokio::test]
async fn php_chunk_hashes_persist_and_validate_the_whole_object() {
    for hashes in [
        "md5=rXaC3/oyxEygvmW1+8ETpQ==,crc32c=srP9bA==",
        "md5=AAAAAAAAAAAAAAAAAAAAAA==,crc32c=srP9bA==",
        "md5=rXaC3/oyxEygvmW1+8ETpQ==,crc32c=AAAAAA==",
    ] {
        let h = Harness::start(1024 * 1024, Permissive, None).await;
        let old = h
            .request(
                "POST",
                "/upload/storage/v1/b/bucket/o?uploadType=media&name=php",
                "",
                b"old",
            )
            .await
            .json();
        let init = h.initiate("name=php", "", b"").await;
        let path = h.path(&init);
        h.request(
            "PUT",
            &path,
            "Content-Range: bytes */*\r\nX-Goog-Hash: crc32c=srP9bA==\r\n",
            b"",
        )
        .await
        .error(400, "invalidParameter");
        let header = format!("Content-Range: bytes 0-262143/262145\r\nX-Goog-Hash: {hashes}\r\n");
        assert_eq!(
            h.request("PUT", &path, &header, &vec![0; 262144])
                .await
                .status,
            308
        );
        let status = h
            .request(
                "PUT",
                &path,
                &format!("Content-Range: bytes */262145\r\nX-Goog-Hash: {hashes}\r\n"),
                b"",
            )
            .await;
        assert_eq!(status.status, 308);
        assert_eq!(status.headers["range"], "bytes=0-262143");
        h.request(
            "PUT",
            &path,
            "Content-Range: bytes */262145\r\nX-Goog-Hash: md5=/////////////////////w==\r\n",
            b"",
        )
        .await
        .error(400, "invalidParameter");
        let unchanged = h
            .request("PUT", &path, "Content-Range: bytes */262145\r\n", b"")
            .await;
        assert_eq!(unchanged.status, 308);
        assert_eq!(unchanged.headers["range"], status.headers["range"]);
        assert_eq!(
            h.request("PUT", &path, &header, &vec![0; 262144])
                .await
                .status,
            308
        );
        h.request(
            "PUT",
            &path,
            "Content-Range: bytes 0-262143/262145\r\nX-Goog-Hash: md5=/////////////////////w==\r\n",
            &vec![0; 262144],
        )
        .await
        .error(400, "invalidParameter");
        let id = path.split("upload_id=").nth(1).unwrap();
        let persisted = h
            .state
            .catalog
            .resumable_session(id, "bucket")
            .await
            .unwrap();
        assert!(persisted.options.expected.md5.is_some());
        assert!(persisted.options.expected.crc32c.is_some());
        // Reopen the catalog to verify declarations survive without a final header.
        h.state.catalog.close().await.unwrap();
        let catalog = Catalog::open_with_clock(&h.dir.0, h.clock.clone())
            .await
            .unwrap();
        let lease = catalog.lock_resumable_session(id, "bucket").await.unwrap();
        let options = lease.session.options.clone();
        let (catalog_wait, _) = tokio::sync::watch::channel(crate::storage::ChunkWait::Transfer);
        let chunk = crate::storage::ResumableChunk {
            start: 262144,
            length: 1,
            end: crate::storage::ChunkEnd::Exact {
                total: Some(262145),
                finalize: true,
            },
            options,
            catalog_wait,
            refusal: crate::storage::FinalRefusal::Abort,
        };
        let body = crate::storage::test_fixtures::body(vec![bytes::Bytes::from_static(&[0])]);
        let permit = catalog.admit_object_upload().unwrap();
        let result = catalog
            .write_resumable_session(lease, chunk, body, permit, |record| {
                Ok(json!({"generation":record.generation}))
            })
            .await;
        if hashes.starts_with("md5=rXa") && hashes.ends_with("srP9bA==") {
            assert!(result.unwrap().into_completion().is_some());
        } else {
            assert_matches!(
                result,
                Err(crate::storage::ResumableError::Object(
                    crate::object::ObjectError::HashMismatch(_)
                ))
            );
            let record = catalog
                .get_object(live("bucket", "php"), Default::default(), PERMISSIVE)
                .await
                .unwrap();
            assert_eq!(
                record.generation.to_string(),
                old["generation"].as_str().unwrap()
            );
            let (_, mut reader) = catalog
                .open_object(live("bucket", "php"), Default::default(), PERMISSIVE)
                .await
                .unwrap();
            assert_eq!(reader.next_chunk().await.unwrap().unwrap().as_ref(), b"old");
            assert!(reader.next_chunk().await.unwrap().is_none());
        }
        catalog.close().await.unwrap();
        h.stop().await;
    }
}
