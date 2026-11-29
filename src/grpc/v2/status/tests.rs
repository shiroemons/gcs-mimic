use super::*;
use crate::grpc::generated::google::rpc::Status as RpcStatus;

mod domain;
mod golden;

fn rpc_status(status: &Status) -> RpcStatus {
    RpcStatus::decode(status.details()).unwrap()
}

#[test]
fn unsupported_iam_inputs_offer_supported_policy_members() {
    use crate::auth::policy_input::{parse_member, parse_role};
    for error in [
        parse_role("roles/owner").unwrap_err(),
        parse_member("group:team@example.invalid").unwrap_err(),
    ] {
        let status = Status::from(error);
        assert_eq!(status.code(), Code::Unimplemented);
        assert!(status.message().contains("omit it"));
        assert!(
            status
                .message()
                .contains("roles/storage.objectViewer with user: members")
        );
        assert!(!status.message().contains("JSON API"));
        let rpc = rpc_status(&status);
        assert_eq!(rpc.message, status.message());
        let info = ErrorInfo::decode(rpc.details[0].value.as_slice()).unwrap();
        assert!(!info.metadata["remedy"].contains("JSON API"));
        assert!(info.metadata["remedy"].contains("Omit"));
    }
}

#[test]
fn unsupported_errors_keep_their_details() {
    let status = unsupported("example");
    assert_eq!(status.code(), Code::Unimplemented);
    assert_eq!(
        status.message(),
        "gcs-mimic does not support gRPC example; use the JSON API instead. Set STORAGE_EMULATOR_HOST to the server's api_base_url reported in its ready event."
    );
    let details = rpc_status(&status);
    assert_eq!(details.code, Code::Unimplemented as i32);
    assert_eq!(details.message, status.message());
    assert_eq!(details.details.len(), 1);
    let detail = &details.details[0];
    assert_eq!(detail.type_url, "type.googleapis.com/google.rpc.ErrorInfo");
    let info = ErrorInfo::decode(detail.value.as_slice()).unwrap();
    assert_eq!(info.reason, "badRequest");
    assert_eq!(info.domain, "global");
    assert_eq!(info.metadata["service"], "gcs-mimic");
    assert_eq!(
        info.metadata["remedy"],
        "Use the JSON API; set STORAGE_EMULATOR_HOST to api_base_url from the server ready event"
    );
}

#[test]
fn unsupported_inputs_keep_their_messages_and_details() {
    for (label, actual, message) in [
        (
            "bucket",
            Status::from(CatalogError::UnsupportedMetadata(
                "storageClass requires a region or zone".into(),
            )),
            "gcs-mimic does not support bucket API setting storageClass requires a region or zone; omit this setting (for example, create a bucket with only name).",
        ),
        (
            "object",
            Status::from(ObjectError::UnsupportedMetadata("metadata".into())),
            "gcs-mimic does not support object API setting metadata; omit this option or header (for example, use projection=noAcl).",
        ),
        (
            "custom",
            unsupported_message("gcs-mimic does not support this setting; omit it.".into()),
            "gcs-mimic does not support this setting; omit it.",
        ),
        (
            "plain 501",
            unsupported_message("Unsupported object option".into()),
            "Unsupported object option",
        ),
    ] {
        let expected = unsupported("example");
        assert_eq!(actual.code(), expected.code(), "{label}");
        assert_eq!(actual.message(), message, "{label}");
        let actual = rpc_status(&actual);
        assert_eq!(actual.message, message, "{label}");
        assert_eq!(actual.code, Code::Unimplemented as i32, "{label}");
        assert_eq!(actual.details.len(), 1, "{label}");
        let expected = rpc_status(&expected);
        assert_eq!(
            actual.details[0].type_url, expected.details[0].type_url,
            "{label}"
        );
        assert_eq!(
            ErrorInfo::decode(actual.details[0].value.as_slice()).unwrap(),
            ErrorInfo::decode(expected.details[0].value.as_slice()).unwrap(),
            "{label}"
        );
    }
}

#[test]
fn precondition_failures_use_the_grpc_wording() {
    let not_empty = Status::from(crate::bucket::CatalogError::NotEmpty);
    assert_eq!(not_empty.code(), Code::FailedPrecondition);
    let failed = Status::from(crate::object::ObjectError::PreconditionFailed);
    assert_eq!(failed.code(), Code::FailedPrecondition);
    assert_eq!(failed.message(), wording::PRECONDITION_NOT_HELD);
    let unmodified = Status::from(crate::object::ObjectError::NotModified);
    assert_eq!(unmodified.message(), NOT_MODIFIED);
    // A write's matching not-match condition, 304 over JSON, is worded as a read's (recorded
    // 2026-11-18 on DeleteObject, UpdateObject, WriteObject and RewriteObject).
    let unchanged = Status::from(crate::object::ObjectError::WriteNotModified);
    assert_eq!(unchanged.code(), Code::FailedPrecondition);
    assert_eq!(unchanged.message(), NOT_MODIFIED);
    // A 412 that is not a failed condition keeps its own message.
    let pap = Status::from(crate::bucket::CatalogError::PublicAccessPrevention);
    assert_eq!(pap.code(), Code::FailedPrecondition);
    assert_eq!(pap.message(), "Public access prevention is enforced");
    assert_eq!(
        not_empty.message(),
        "The bucket you tried to delete is not empty."
    );
}

#[test]
fn customer_key_failures_use_the_recorded_grpc_contract() {
    use crate::csek::CsekError;
    // Recorded against Cloud Storage over gRPC on 2026-11-15.
    for (error, message) in [
        (
            CsekError::AlgorithmInvalid,
            "Missing an encryption algorithm, or the provided algorithm is not \"AES256\".",
        ),
        (
            CsekError::KeyFormatInvalid,
            "Missing an encryption key, or it is not base64 encoded, or it does not meet the required length of the encryption algorithm.",
        ),
        (
            CsekError::KeySha256Invalid,
            "Missing a SHA256 hash of the encryption key, or it is not base64 encoded, or it does not match the encryption key.",
        ),
        (
            CsekError::KeyIncorrect,
            "The provided encryption key is incorrect.",
        ),
        (
            CsekError::ResourceIsEncrypted,
            "The target object is encrypted by a customer-supplied encryption key.",
        ),
        (
            CsekError::ResourceNotEncrypted,
            "The target object is not encrypted by a customer-supplied encryption key.",
        ),
    ] {
        // Directly, and through the storage error every catalog call returns.
        for status in [
            Status::from(error),
            Status::from(crate::object::ObjectError::CustomerEncryption(error)),
        ] {
            assert_eq!(status.code(), Code::InvalidArgument, "{error:?}");
            assert_eq!(status.message(), message, "{error:?}");
            let rpc = rpc_status(&status);
            assert_eq!(rpc.details.len(), 1, "{error:?}");
            assert_eq!(
                rpc.details[0].type_url,
                "type.googleapis.com/google.rpc.BadRequest"
            );
            let violations = BadRequest::decode(rpc.details[0].value.as_slice()).unwrap();
            assert_eq!(violations.field_violations.len(), 1);
            assert_eq!(violations.field_violations[0].description, message);
            assert_eq!(violations.field_violations[0].field, "");
        }
    }
}

#[test]
fn resource_name_errors_carry_their_details() {
    let bucket = crate::grpc::v2::names::bucket_name("x").unwrap_err();
    assert_eq!(bucket.code(), Code::InvalidArgument);
    assert!(bucket.message().starts_with("Invalid bucket name 'x'."));
    let detail = &rpc_status(&bucket).details[0];
    let info = ErrorInfo::decode(detail.value.as_slice()).unwrap();
    assert_eq!(info.reason, "GRPC_INVALID_BUCKET");
    assert_eq!(info.domain, ERROR_DOMAIN);

    let object = crate::grpc::v2::names::object_name("projects/_/buckets/bucket", "").unwrap_err();
    assert_eq!(object.message(), "No object name");
    let detail = &rpc_status(&object).details[0];
    let violations = BadRequest::decode(detail.value.as_slice()).unwrap();
    assert_eq!(violations.field_violations[0].description, "No object name");
}
