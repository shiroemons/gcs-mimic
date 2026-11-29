use super::super::*;
use crate::object::{MapPatch, Patch};

#[test]
fn unknown_stored_storage_class_is_catalog_corruption() {
    let connection = Connection::open_in_memory().unwrap();
    for class in ["unknown", "RAPID"] {
        let mut options = encode_options(&populated_options()).unwrap();
        options["metadata"]["storageClass"] = json!(class);
        let error = connection.query_row("SELECT ?1,?2,'bucket','object','00000000000000000000000000000001',?3,NULL,0,0,604800000,'ACTIVE',NULL,NULL", params!["0".repeat(64), "0".repeat(32), options.to_string()], read_session).unwrap_err();
        assert!(
            matches!(
                crate::storage::failure::unavailable(error),
                CatalogError::Corrupt(_)
            ),
            "{class}"
        );
    }
}

#[test]
fn hold_update_states_keep_their_stored_json_presence() {
    for (hold, expected) in [
        (None, json!(null)),
        (Some(false), json!(false)),
        (Some(true), json!(true)),
    ] {
        let mut options = populated_options();
        options.metadata.event_based_hold = hold;
        options.metadata.temporary_hold = hold;
        let encoded = encode_options(&options).unwrap();
        assert_eq!(
            encoded["metadata"].get("eventBasedHold"),
            Some(&expected),
            "{hold:?}"
        );
        assert_eq!(
            encoded["metadata"].get("temporaryHold"),
            Some(&expected),
            "{hold:?}"
        );
        assert_eq!(decode_options(&encoded).unwrap(), options, "{hold:?}");
        if hold.is_none() {
            let mut absent = encoded;
            absent["metadata"]
                .as_object_mut()
                .unwrap()
                .remove("eventBasedHold");
            absent["metadata"]
                .as_object_mut()
                .unwrap()
                .remove("temporaryHold");
            assert_eq!(decode_options(&absent).unwrap(), options, "omitted holds");
        }
    }
}

pub(in crate::storage::catalog) fn populated_options() -> ResumableOptions {
    let identity = crate::auth::Identity::from_upload_snapshot(&json!({"id":"uploader","projects":{"project":["storage.objects.create","storage.objects.delete"]}})).unwrap();
    ResumableOptions {
        content_type: "text/plain".into(),
        metadata: ObjectMetadataUpdate {
            acl: crate::acl::AclRequest::Predefined(crate::acl::PredefinedObjectAcl::PublicRead),
            write: crate::object::WriteMode::Replace,
            content_type: Patch::Set("text/custom".into()),
            content_encoding: Patch::Set("gzip".into()),
            content_disposition: Patch::Set("inline".into()),
            content_language: Patch::Set("en".into()),
            cache_control: Patch::Set("private".into()),
            metadata: MapPatch::Merge(std::collections::BTreeMap::from([
                ("alpha".into(), Some("one".into())),
                ("removed".into(), None),
            ])),
            event_based_hold: Some(false),
            temporary_hold: Some(true),
            custom_time: Patch::Set("2026-01-02T03:04:05Z".into()),
            retention: Patch::Set(crate::object::retention::ObjectRetention {
                mode: crate::object::retention::RetentionMode::Unlocked,
                retain_until: crate::object::unix_nanos::UnixNanos::new(4_000_000_000, 123_456_789)
                    .unwrap(),
            }),
            override_unlocked_retention: crate::object::retention::UnlockedOverride::NotRequested,
            customer_key_sha256: Some([2; 32]),
            storage_class: Some(crate::bucket::StorageClass::Nearline),
        },
        expected: ExpectedHashes {
            md5: Some([1; 16]),
            crc32c: Some(123),
        },
        conditions: ObjectConditions {
            if_generation_match: Some(7),
            if_generation_not_match: Some(8),
            if_metageneration_match: Some(9),
            if_metageneration_not_match: Some(10),
        },
        access: BucketAccess::Policy {
            identity: Some(identity),
            permission: crate::auth::Permission::ObjectsCreate,
            project: Some("project".into()),
        },
        origin: Some("https://example.test".into()),
        projection: crate::acl::Projection::Full,
        response_fields: Some("id,name".into()),
    }
}

#[test]
fn populated_options_keep_their_json_bytes() {
    let options = populated_options();
    let encoded = encode_options(&options).unwrap().to_string();
    assert_eq!(
        encoded,
        r#"{"version":2,"content_type":"text/plain","metadata":{"replace":true,"eventBasedHold":false,"temporaryHold":true,"customTime":{"value":"2026-01-02T03:04:05Z"},"contentType":{"value":"text/custom"},"contentEncoding":{"value":"gzip"},"contentDisposition":{"value":"inline"},"contentLanguage":{"value":"en"},"cacheControl":{"value":"private"},"metadata":{"value":{"alpha":"one","removed":null}},"retention":{"value":{"mode":"Unlocked","retainUntilMicros":4000000000123456,"retainUntilSubMicroNanos":789}},"customerKeySha256":[2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2],"storageClass":"NEARLINE","predefinedAcl":"publicRead"},"md5":[1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1],"crc32c":123,"conditions":[7,8,9,10],"access":{"identity":{"id":"uploader","projects":{"project":["storage.objects.create","storage.objects.delete"]}},"permission":"storage.objects.create","project":"project"},"origin":"https://example.test","full":true,"response_fields":"id,name"}"#
    );
    assert_eq!(
        decode_options(&serde_json::from_str(&encoded).unwrap()).unwrap(),
        options
    );
}

/// The document never stored the map mode, so a replacement keeps the bytes of a merge of the
/// same values and reads back as that merge.
#[test]
fn custom_metadata_replacement_is_stored_as_a_merge_of_its_values() {
    let mut replace = populated_options();
    replace.metadata.metadata = MapPatch::Replace([("alpha".into(), "one".into())].into());
    let mut merge = populated_options();
    merge.metadata.metadata = MapPatch::Merge([("alpha".into(), Some("one".into()))].into());
    let encoded = encode_options(&replace).unwrap();
    assert_eq!(
        encoded["metadata"]["metadata"].to_string(),
        r#"{"value":{"alpha":"one"}}"#
    );
    assert_eq!(
        encoded.to_string(),
        encode_options(&merge).unwrap().to_string()
    );
    assert_eq!(decode_options(&encoded).unwrap(), merge);
}

#[test]
fn invalid_predefined_acl_keeps_its_corruption_reason() {
    for predefined in [json!(5), json!("bogus")] {
        let mut encoded = encode_options(&populated_options()).unwrap();
        encoded["metadata"]["predefinedAcl"] = predefined;
        assert_eq!(
            decode_options(&encoded).unwrap_err().to_string(),
            "invalid resumable predefinedAcl"
        );
    }
}

#[test]
fn invalid_session_identifiers_report_their_own_columns() {
    let connection = Connection::open_in_memory().unwrap();
    let options = encode_options(&populated_options()).unwrap().to_string();
    for (id, blob, column) in [
        ("invalid".into(), "0".repeat(32), 0),
        ("0".repeat(64), "invalid".into(), 1),
        ("0".repeat(64), "A".repeat(32), 1),
    ] {
        let error = connection.query_row("SELECT ?1,?2,'bucket','object','00000000000000000000000000000001',?3,NULL,0,0,604800000,'ACTIVE',NULL,NULL", params![id,blob,options], read_session).unwrap_err();
        assert!(
            matches!(error, rusqlite::Error::FromSqlConversionFailure(index, rusqlite::types::Type::Text, _) if index == column)
        );
        assert!(matches!(
            crate::storage::failure::unavailable(error),
            CatalogError::Corrupt(_)
        ));
    }
}

#[test]
fn terminal_reasons_keep_the_strings_earlier_releases_stored() {
    let overrun = Overrun {
        received: 262_144,
        room: 5,
    };
    for (reason, stored, state) in [
        (
            TerminalReason::Aborted,
            json!("aborted"),
            SessionState::Aborted,
        ),
        (
            TerminalReason::ContentRange,
            json!("content-range"),
            SessionState::InvalidContentRange,
        ),
        (
            TerminalReason::Overrun(overrun),
            json!({"overrun": {"received": 262_144, "room": 5}}),
            SessionState::Overrun(overrun),
        ),
        // The answer an XML session URI keeps, in the form that adapter writes.
        (
            TerminalReason::Refused(refusal()),
            json!({"refused": {"status": 400, "code": "InvalidArgument", "message": "Invalid base64 checksum"}}),
            SessionState::Refused(refusal()),
        ),
    ] {
        assert_eq!(serde_json::to_value(reason).unwrap(), stored);
        let mut options = encode_options(&populated_options()).unwrap();
        options["terminal_error"] = stored;
        assert_eq!(
            session_row(&options, "CANCELLED", 0, None).unwrap().state,
            state
        );
        // Only a cancelled session carries a terminal reason.
        assert!(session_row(&options, "ACTIVE", 0, None).is_err());
    }
    let mut options = encode_options(&populated_options()).unwrap();
    for unknown in [
        json!("expired"),
        json!({"overrun": {"received": 1}}),
        json!(5),
        json!("refused"),
        json!({"refused": "Invalid base64 checksum"}),
    ] {
        options["terminal_error"] = unknown;
        assert!(session_row(&options, "CANCELLED", 0, None).is_err());
    }
}

fn refusal() -> SessionRefusal {
    let answer =
        json!({"status": 400, "code": "InvalidArgument", "message": "Invalid base64 checksum"});
    SessionRefusal::from(answer.as_object().unwrap().clone())
}

/// A refusal that would make the options document overflow its column ends the session as
/// aborted instead of failing the request, and the shorter reasons are kept as they are.
#[test]
fn only_a_refusal_is_shortened_to_fit_the_options_column() {
    let overrun = Overrun {
        received: 2,
        room: 1,
    };
    for (reason, shortened) in [
        (TerminalReason::Refused(refusal()), TerminalReason::Aborted),
        (TerminalReason::Aborted, TerminalReason::Aborted),
        (TerminalReason::ContentRange, TerminalReason::ContentRange),
        (
            TerminalReason::Overrun(overrun),
            TerminalReason::Overrun(overrun),
        ),
    ] {
        assert_eq!(reason.shortened(), shortened);
    }
}

#[test]
fn a_running_hash_must_cover_the_persisted_offset() {
    let options = encode_options(&populated_options()).unwrap();
    let mut hasher = Hasher::default();
    hasher.update(b"abc");
    let state = hasher.save();
    let stored = state.to_bytes();
    let session = session_row(&options, "ACTIVE", 3, Some(&stored)).unwrap();
    assert_eq!(session.running_hash, Some(state));
    assert_eq!(
        session.progress().unwrap(),
        Progress {
            offset: 3,
            hashes: Some(hasher.finish()),
        }
    );
    // A session an earlier release staged has no digest.
    let legacy = session_row(&options, "ACTIVE", 3, None).unwrap();
    assert_eq!(legacy.progress().unwrap().hashes, None);
    let mut unknown_format = stored;
    unknown_format[0] = 2;
    for (offset, bytes) in [
        (4, &stored[..]),
        (3, &unknown_format[..]),
        (3, &stored[..100]),
    ] {
        let error = session_row(&options, "ACTIVE", offset, Some(bytes)).unwrap_err();
        assert!(
            matches!(
                error,
                rusqlite::Error::FromSqlConversionFailure(12, rusqlite::types::Type::Blob, _)
            ),
            "{offset} {error}"
        );
        assert!(matches!(
            crate::storage::failure::unavailable(error),
            CatalogError::Corrupt(_)
        ));
    }
}

/// Reads one session row with `options`, `state`, `offset` and the stored running digest.
fn session_row(
    options: &Value,
    state: &str,
    offset: u64,
    running_hash: Option<&[u8]>,
) -> rusqlite::Result<ResumableSession> {
    Connection::open_in_memory().unwrap().query_row(
        "SELECT ?1,?2,'bucket','object','00000000000000000000000000000001',?3,NULL,?4,0,604800000,?5,NULL,?6",
        params![
            "0".repeat(64),
            "0".repeat(32),
            options.to_string(),
            offset,
            state,
            running_hash
        ],
        read_session,
    )
}
