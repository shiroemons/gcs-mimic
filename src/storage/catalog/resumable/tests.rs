use super::*;
use crate::object::{MapPatch, Patch};

pub(in crate::storage::catalog) mod golden;

#[test]
fn stored_completion_shapes_round_trip_as_the_original_json_value() {
    for (text, expected) in [
        ("{}", StoredCompletion::Json(Map::new())),
        ("[]", StoredCompletion::Proto(vec![])),
        ("[0,255]", StoredCompletion::Proto(vec![0, 255])),
    ] {
        let original: Value = serde_json::from_str(text).unwrap();
        let completion = StoredCompletion::from(original.clone());
        assert_eq!(completion, expected, "{text}");
        assert_eq!(completion.into_value(), original, "{text}");
    }
    for text in [
        "[256]",
        "[-1]",
        "[1.0]",
        "[1,\"a\"]",
        "[-0]",
        "null",
        "true",
        "1",
        "\"text\"",
    ] {
        let original: Value = serde_json::from_str(text).unwrap();
        let completion = StoredCompletion::from(original.clone());
        assert!(
            matches!(completion, StoredCompletion::Unrecognized(_)),
            "{text}"
        );
        assert_eq!(completion.into_value(), original, "{text}");
    }
}

/// The JSON and XML session URIs answer from the JSON resource and from any value earlier
/// readers accepted, and refuse the Storage v2 bytes a gRPC completion stores.
#[test]
fn only_a_grpc_completion_is_refused_as_a_json_resource() {
    for text in ["{}", "{\"name\":\"o\"}", "null", "[256]", "\"text\""] {
        let original: Value = serde_json::from_str(text).unwrap();
        assert_eq!(
            StoredCompletion::from(original.clone()).into_json_resource(),
            Ok(original),
            "{text}"
        );
    }
    for text in ["[]", "[0,255]"] {
        let original: Value = serde_json::from_str(text).unwrap();
        assert_eq!(
            StoredCompletion::from(original).into_json_resource(),
            Err(ResumableError::CompletedElsewhere(CompletedThrough::Grpc)),
            "{text}"
        );
    }
}

/// Only a memory catalog's probe can show that a failed commit left nothing; a failed probe
/// reports its own error and keeps the draft.
#[test]
fn a_failed_session_commit_is_rejected_only_when_a_memory_probe_finds_nothing() {
    use crate::config::Backend;
    let busy = || {
        rusqlite::Error::SqliteFailure(rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_BUSY), None)
    };
    let blob_id: BlobId = "00000000000000000000000000000001".parse().unwrap();
    let sessions = |rows: &str| {
        let connection = Connection::open_in_memory().unwrap();
        connection
            .execute_batch(&format!(
                "CREATE TABLE resumable_sessions (blob_id TEXT); {rows}"
            ))
            .unwrap();
        connection
    };
    let empty = sessions("");
    let committed =
        sessions("INSERT INTO resumable_sessions VALUES ('00000000000000000000000000000001');");
    let unprobed = Connection::open_in_memory().unwrap();
    let commit_error = busy().to_string();
    for (connection, backend, rejected) in [
        (&empty, Backend::Disk, false),
        (&committed, Backend::Disk, false),
        (&empty, Backend::Memory, true),
        (&committed, Backend::Memory, false),
    ] {
        let (CommitFailure::Rejected(error) | CommitFailure::Ambiguous(error)) =
            failed_commit(connection, backend, &blob_id, busy());
        assert!(error.to_string().ends_with(&commit_error), "{error}");
        assert_eq!(
            matches!(
                failed_commit(connection, backend, &blob_id, busy()),
                CommitFailure::Rejected(_)
            ),
            rejected,
            "{backend:?}"
        );
    }
    let CommitFailure::Ambiguous(error) =
        failed_commit(&unprobed, Backend::Memory, &blob_id, busy())
    else {
        panic!("a failed probe keeps the draft");
    };
    assert!(
        error.to_string().contains("no such table"),
        "the probe's own error: {error}"
    );
}

#[tokio::test]
async fn rejected_creation_releases_the_draft_but_post_commit_failure_retains_it() {
    use super::super::fault::{Fault, Step};
    for memory in [false, true] {
        let dir = crate::test_support::TestDir::new();
        let backing = if memory {
            super::super::open::Backing::test_memory(dir.0.clone())
        } else {
            super::super::open::Backing::test_disk(dir.0.clone())
        };
        let catalog = Catalog::open_backend(
            backing,
            std::sync::Arc::new(crate::clock::SystemClock),
            super::super::admin::LocalAdmin::Disabled,
        )
        .await
        .unwrap();
        catalog
            .insert_bucket(crate::storage::test_fixtures::bucket("bucket", "project"))
            .await
            .unwrap();
        catalog.run::<_, CatalogError>(|connection| {
            connection.execute_batch("CREATE TEMP TRIGGER reject_session BEFORE INSERT ON resumable_sessions BEGIN SELECT RAISE(ABORT,'session rejected'); END;")?;
            Ok(())
        }).await.unwrap();
        let options = ResumableOptions::new(BucketAccess::Permissive);
        assert!(
            catalog
                .create_resumable_session(
                    ObjectKey::from_parts_unchecked("bucket", "object"),
                    options.clone(),
                    None
                )
                .await
                .is_err()
        );
        let rows: i64 = catalog
            .run(|connection| {
                sql::scalar(connection, "SELECT count(*) FROM resumable_sessions", [])
                    .map_err(unavailable)
            })
            .await
            .unwrap();
        assert_eq!(rows, 0);
        if !memory {
            assert_eq!(std::fs::read_dir(dir.0.join("staging")).unwrap().count(), 0);
        }
        catalog
            .run::<_, CatalogError>(|connection| {
                connection.execute_batch("DROP TRIGGER reject_session")?;
                Ok(())
            })
            .await
            .unwrap();
        catalog.inject(
            Step::SessionCreated,
            0,
            Fault::Io(std::io::ErrorKind::Other),
        );
        assert!(
            catalog
                .create_resumable_session(
                    ObjectKey::from_parts_unchecked("bucket", "object"),
                    options,
                    None
                )
                .await
                .is_err()
        );
        let session = catalog
            .run(|connection| {
                sql::row(
                    connection,
                    concat!("SELECT ", session_columns!(), " FROM resumable_sessions"),
                    [],
                    read_session,
                )
                .map_err(unavailable)
            })
            .await
            .unwrap();
        catalog
            .0
            .storage
            .backend
            .open_output(
                &session.blob_id,
                0,
                super::super::blob_backend::ReadAccess::WriteOnly,
                std::sync::Arc::new(()),
            )
            .await
            .unwrap();
        assert_eq!(
            catalog
                .resumable_session(&session.id.to_string(), "bucket")
                .await
                .unwrap()
                .state,
            SessionState::Active
        );
        catalog.close().await.unwrap();
    }
}

const OPTIONS_JSON: &str = r#"{"version":2,"content_type":"text/plain","metadata":{"replace":false,"eventBasedHold":null,"temporaryHold":null,"customTime":null,"contentType":null,"contentEncoding":null,"contentDisposition":null,"contentLanguage":null,"cacheControl":null,"metadata":null,"retention":null,"customerKeySha256":null},"md5":null,"crc32c":null,"conditions":[null,null,null,null],"access":null,"origin":null,"full":false,"response_fields":null}"#;

#[test]
fn persisted_options_keep_their_json_bytes() {
    let mut options = ResumableOptions::new(BucketAccess::Permissive);
    options.content_type = "text/plain".into();
    let encoded = encode_options(&options).unwrap().to_string();
    assert_eq!(encoded, OPTIONS_JSON);
    assert_eq!(
        decode_options(&serde_json::from_str(&encoded).unwrap()).unwrap(),
        options
    );
}

#[test]
fn legacy_options_keep_nullable_metadata_and_conditions() {
    let legacy = json!({"content_type":"text/plain","metadata":{"contentType":"text/custom","metadata":{"key":"value"}},"conditions":[0,null,1,null],"access":null,"full":true});
    let options = decode_options(&legacy).unwrap();
    assert_eq!(
        options.metadata.content_type,
        Patch::Set("text/custom".into())
    );
    assert_eq!(
        options.metadata.metadata,
        MapPatch::Merge(std::collections::BTreeMap::from([(
            "key".into(),
            Some("value".into())
        )]))
    );
    assert_eq!(options.conditions.if_generation_match, Some(0));
    assert_eq!(options.projection, crate::acl::Projection::Full);
}

#[test]
fn nullable_updates_keep_removal_distinct_from_omission() {
    let mut options = ResumableOptions::new(BucketAccess::Permissive);
    options.metadata.content_type = Patch::Clear;
    options.metadata.metadata = MapPatch::Clear;
    options.metadata.retention = Patch::Clear;
    let encoded = encode_options(&options).unwrap();
    assert_eq!(
        encoded["metadata"]["contentType"].to_string(),
        r#"{"value":null}"#
    );
    assert_eq!(
        encoded["metadata"]["metadata"].to_string(),
        r#"{"value":null}"#
    );
    assert_eq!(
        encoded["metadata"]["retention"].to_string(),
        r#"{"value":null}"#
    );
    assert_eq!(decode_options(&encoded).unwrap(), options);
    for field in ["contentType", "metadata"] {
        let mut invalid = encoded.clone();
        invalid["metadata"][field] = json!({});
        let error = decode_options(&invalid).unwrap_err();
        assert_eq!(error.to_string(), "invalid resumable options");
        assert!(std::error::Error::source(&error).is_some());
    }
}

#[test]
fn failed_session_migration_rolls_back_tables_indexes_and_version() {
    let mut connection = Connection::open_in_memory().unwrap();
    connection.execute_batch("CREATE TABLE buckets(name TEXT); CREATE TABLE resumable_sessions(sentinel TEXT); PRAGMA user_version = 6;").unwrap();
    assert!(migrate(&mut connection).is_err());
    assert_eq!(
        connection
            .pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))
            .unwrap(),
        6
    );
    assert_eq!(connection.query_row("SELECT count(*) FROM sqlite_schema WHERE name IN ('bucket_incarnations','resumable_sessions_deadline')",[],|r|r.get::<_,i64>(0)).unwrap(),0);
}
