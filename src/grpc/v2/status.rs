// The statuses every gRPC service shares are named here too, so the Storage v2 handlers find
// all of theirs in one module.
pub(in crate::grpc) use crate::grpc::status::{
    anonymous, unsupported, unsupported_message, unsupported_with_remedy,
};

use crate::{
    bounded_body::BodyError,
    bucket::CatalogError,
    cause::BackendCause,
    grpc::{
        authentication::auth_error,
        generated::google::rpc::{BadRequest, ErrorInfo, bad_request},
        status::{ERROR_INFO_TYPE, with_detail, with_source},
    },
    input::InputKind,
    metadata_error::MetadataError,
    multipart::MultipartError,
    object::{
        ComponentFailure, ComponentFailureKind, ObjectError, upload_headers::UploadHeaderError,
    },
    service::ServiceError,
    storage::failure::wording,
};
use prost::Message;
use tonic::{Code, Status};

impl From<ServiceError> for Status {
    fn from(error: ServiceError) -> Self {
        match error {
            ServiceError::Input(error) => match error.kind {
                InputKind::Invalid
                | InputKind::Required
                | InputKind::SessionProtocol
                | InputKind::FieldMaskSyntax
                | InputKind::Parameter => Self::invalid_argument(error.message),
                InputKind::Unsupported => unsupported_message(error.message),
            },
            ServiceError::Project(error) => error.into(),
            ServiceError::Catalog(error) => error.into(),
            ServiceError::Object(error) => (*error).into(),
            ServiceError::Resumable(error) => super::object_io::session_status(*error),
            ServiceError::Csek(error) => error.into(),
            ServiceError::UploadHeader(error) | ServiceError::SessionHeader(error) => match error {
                UploadHeaderError::UnsupportedAlgorithm => unsupported_message(error.to_string()),
                UploadHeaderError::CustomMetadata { .. }
                | UploadHeaderError::InvalidContentType
                | UploadHeaderError::DuplicateContentType
                | UploadHeaderError::DuplicateAlgorithm
                | UploadHeaderError::MalformedHash(_)
                | UploadHeaderError::Digest(_)
                | UploadHeaderError::Conflicting(_) => Self::invalid_argument(error.to_string()),
            },
            ServiceError::Multipart(error) => match error {
                MultipartError::UnsupportedParameter(_) => unsupported_message(error.to_string()),
                MultipartError::Framing
                | MultipartError::MissingEnd
                | MultipartError::BadContentType
                | MultipartError::Unreadable(_) => Self::invalid_argument(error.to_string()),
            },
            ServiceError::Body(error) => match error {
                BodyError::TooLarge => Self::resource_exhausted(error.to_string()),
                BodyError::OutOfMemory => Self::unavailable(error.to_string()),
                BodyError::Unreadable(_) => Self::invalid_argument(error.to_string()),
            },
            ServiceError::StoredHeader(error) => {
                with_source(Self::unavailable(error.to_string()), error)
            }
            ServiceError::Time(error) => with_source(Self::unavailable(error.to_string()), error),
        }
    }
}

/// The gRPC message of a request whose `if_*_not_match` named the current value: a read
/// (recorded on `GetObject`) and, unlike the JSON API's 304, a write (recorded 2026-11-18 on
/// DeleteObject, UpdateObject, WriteObject and RewriteObject).
const NOT_MODIFIED: &str =
    "The resource you requested has not been modified according to the condition you specified.";

/// The failed precondition of a request whose not-match condition named the current value.
pub(super) fn not_modified() -> Status {
    Status::failed_precondition(NOT_MODIFIED)
}

/// A request for soft-deleted generations in a bucket without a soft delete policy. Cloud
/// Storage repeats the GetObject and RestoreObject refusals in a `BadRequest` (recorded
/// 2026-11-18); no ListObjects refusal was recorded over gRPC, so it keeps the bare message.
fn soft_delete_policy_required(request: crate::object::SoftDeletedRequest) -> Status {
    use crate::object::SoftDeletedRequest;
    let message = request.policy_required_message();
    match request {
        SoftDeletedRequest::List => Status::invalid_argument(message),
        SoftDeletedRequest::Get | SoftDeletedRequest::Restore => invalid_field(message),
    }
}

/// Cloud Storage's refusal to delete a bucket that still holds objects (recorded 2026-11-18).
const BUCKET_NOT_EMPTY: &str = "The bucket you tried to delete is not empty.";

/// Reader failures keep the storage classification and record the underlying I/O cause.
pub(super) fn read_failure(error: crate::storage::BlobError) -> Status {
    crate::diagnostics::emit(
        crate::diagnostics::LogLevel::Error,
        crate::diagnostics::Event::GrpcObjectReadFailure,
        serde_json::json!({"cause": error.to_string()}),
    );
    super::object_io::object_status(error.into())
}

pub(super) fn list_query_status(error: crate::storage::ListQueryError) -> Status {
    use crate::storage::ListQueryError;
    Status::invalid_argument(match error {
        ListQueryError::SoftDeletedWithVersions => {
            "soft_deleted=true cannot be combined with versions=true; omit versions"
        }
        ListQueryError::FoldersAsPrefixesNeedSlash => {
            "include_folders_as_prefixes requires delimiter=/; use include_folders_as_prefixes=true and delimiter=/"
        }
        ListQueryError::GlobNeedsSlashDelimiter => {
            "match_glob requires delimiter=/ or no delimiter; use match_glob=**/*.txt and delimiter=/"
        }
    })
}

pub(super) fn glob_status(error: &crate::match_glob::GlobError) -> Status {
    Status::invalid_argument(error.message("match_glob"))
}

/// Every object failure picks its gRPC code here; the text it shares with the JSON API comes
/// from [`wording`].
impl From<ObjectError> for Status {
    fn from(error: ObjectError) -> Self {
        match error {
            ObjectError::BucketNotFound => Status::not_found(wording::BUCKET_NOT_FOUND),
            ObjectError::ObjectNotFound => Status::not_found(wording::OBJECT_NOT_FOUND),
            ObjectError::DerivedTransferNotFound => {
                Status::not_found(wording::DERIVED_TRANSFER_NOT_FOUND)
            }
            ObjectError::Component(failure) => component(&failure),
            ObjectError::PreconditionFailed => {
                Status::failed_precondition(wording::PRECONDITION_NOT_HELD)
            }
            // The JSON API answers a write's matching not-match condition with 304 and a copy
            // source's with 412; gRPC has one status and one wording for them and for a read's.
            ObjectError::NotModified
            | ObjectError::WriteNotModified
            | ObjectError::SourceNotModified => not_modified(),
            ObjectError::PublicAccessPrevention => {
                Status::failed_precondition(wording::PUBLIC_ACCESS_PREVENTED)
            }
            error @ ObjectError::ObjectNotSoftDeleted => {
                Status::failed_precondition(error.to_string())
            }
            ObjectError::DerivedTransferExpired => {
                Status::failed_precondition(wording::DERIVED_TRANSFER_EXPIRED)
            }
            ObjectError::OverwriteForbidden(denied) | ObjectError::Denied(denied) => {
                refused(&denied)
            }
            ObjectError::Forbidden => Status::permission_denied(wording::FORBIDDEN),
            ObjectError::ActiveHold(held) => Status::permission_denied(wording::held_object(&held)),
            ObjectError::ObjectRetentionNotMet(retained) => {
                Status::permission_denied(wording::retained_object(&retained))
            }
            ObjectError::UnlockedRetentionOverrideRequired => {
                Status::permission_denied(crate::object::UNLOCKED_RETENTION_OVERRIDE_MESSAGE)
            }
            ObjectError::LockedRetention => {
                Status::permission_denied(crate::object::LOCKED_RETENTION_MESSAGE)
            }
            ObjectError::SoftDeletePolicyRequired(request) => soft_delete_policy_required(request),
            ObjectError::ChecksumMismatch => Status::invalid_argument(wording::CHECKSUM_MISMATCH),
            ObjectError::HashMismatch(mismatch) => {
                Status::invalid_argument(wording::hash_mismatch(&mismatch))
            }
            ObjectError::BodyAborted(_) => Status::invalid_argument(wording::BODY_ABORTED),
            ObjectError::InvalidFixedMetadata(reason)
            | ObjectError::InvalidDerivedArgument(reason) => Status::invalid_argument(reason),
            ObjectError::UniformAccessPredefinedAcl => {
                Status::invalid_argument(crate::acl::UNIFORM_ACCESS_UPLOAD_ACL)
            }
            ObjectError::UniformAccessAclUpdate => {
                Status::invalid_argument(crate::acl::UNIFORM_ACCESS_UPDATE_OBJECT_ACL)
            }
            // Cloud Storage repeats this refusal in a BadRequest (recorded 2026-11-18).
            error @ ObjectError::ComposeClassMismatch { .. } => invalid_field(error.to_string()),
            ObjectError::DerivedTransferIncomplete => {
                Status::invalid_argument(wording::DERIVED_TRANSFER_INCOMPLETE)
            }
            ObjectError::CustomerEncryption(error) => customer_encryption(error),
            ObjectError::Metadata(error) => metadata(&error, wording::unsupported_object_setting),
            ObjectError::UnsupportedMetadata(field) => {
                unsupported_message(wording::unsupported_object_setting(&field))
            }
            ObjectError::TooLarge => Status::resource_exhausted(wording::UPLOAD_TOO_LARGE),
            ObjectError::DerivedTransferBusy => Status::unavailable(wording::DERIVED_TRANSFER_BUSY),
            ObjectError::Io(cause) => {
                with_source(Status::unavailable(wording::object_io(&cause)), cause)
            }
            ObjectError::Corrupt(cause) => {
                let message = wording::corrupt_object(&cause).message;
                with_source(Status::unavailable(message), cause)
            }
            ObjectError::Unavailable(cause) => {
                let message = wording::object_backend(&cause).message;
                with_source(Status::unavailable(message), cause)
            }
        }
    }
}

/// A bucket setting refusal answers as the catalog error of the same wording.
impl From<crate::bucket::InvalidMetadata> for Status {
    fn from(error: crate::bucket::InvalidMetadata) -> Self {
        CatalogError::from(error).into()
    }
}

/// Every bucket catalog failure picks its gRPC code here; the text it shares with the JSON API
/// comes from [`wording`].
impl From<CatalogError> for Status {
    fn from(error: CatalogError) -> Self {
        match error {
            CatalogError::NotFound => Status::not_found(wording::BUCKET_NOT_FOUND),
            CatalogError::AlreadyExists => Status::already_exists(wording::BUCKET_ALREADY_OWNED),
            CatalogError::RestoreConflict => Status::already_exists(wording::RESTORE_CONFLICT),
            CatalogError::NotEmpty => Status::failed_precondition(BUCKET_NOT_EMPTY),
            CatalogError::PreconditionFailed => {
                Status::failed_precondition(wording::PRECONDITION_NOT_HELD)
            }
            // A not-match that alone fails is worded as a resource that has not been modified
            // (recorded on DeleteBucket, case grpc-probe-bucket-conditions, and on GetBucket and
            // UpdateBucket, case grpc-probe-inferred-bucket-masks). The legacy v1 service keeps
            // the failed-condition wording and maps this variant itself.
            CatalogError::NotModified => not_modified(),
            CatalogError::PublicAccessPrevention => {
                Status::failed_precondition(wording::PUBLIC_ACCESS_PREVENTED)
            }
            CatalogError::Denied(denied) => refused(&denied),
            CatalogError::Forbidden => Status::permission_denied(wording::FORBIDDEN),
            error @ (CatalogError::RetentionPolicyLocked(_)
            | CatalogError::RetentionPolicyNotSet) => Status::invalid_argument(error.to_string()),
            CatalogError::InvalidMetadata(reason) => Status::invalid_argument(reason),
            CatalogError::Metadata(error) => metadata(&error, wording::unsupported_bucket_setting),
            CatalogError::UnsupportedMetadata(field) => {
                unsupported_message(wording::unsupported_bucket_setting(&field))
            }
            CatalogError::Io(cause) if cause.kind() == std::io::ErrorKind::StorageFull => {
                with_source(
                    Status::unavailable(wording::storage_capacity(&cause)),
                    cause,
                )
            }
            CatalogError::Unavailable(cause) | CatalogError::Corrupt(cause) => {
                let message = wording::catalog_backend(&cause).message;
                with_source(Status::unavailable(message), cause)
            }
            // These hold no backend cause; wrapped in one, a fixed failure in their chain still
            // names its remedy and any other cause is logged, as the JSON API does.
            error @ (CatalogError::Io(_) | CatalogError::NewerSchema { .. }) => {
                let cause = BackendCause::from_error(error);
                let message = wording::catalog_backend(&cause).message;
                with_source(Status::unavailable(message), cause)
            }
        }
    }
}

/// A compose component's failure names the component, as Cloud Storage's wording does.
fn component(failure: &ComponentFailure) -> Status {
    match failure.kind {
        ComponentFailureKind::NotFound => Status::not_found(wording::missing_named_object(
            &failure.bucket,
            &failure.name,
        )),
        ComponentFailureKind::GenerationMismatch { required, actual } => {
            Status::failed_precondition(wording::component_generation_mismatch(
                &failure.bucket,
                &failure.name,
                required,
                actual,
            ))
        }
    }
}

/// A metadata refusal. A class the bucket's location cannot hold repeats its message in a
/// `BadRequest`, as Cloud Storage does (recorded 2026-11-17); a recognized setting gcs-mimic
/// lacks is unsupported in the wording of the API that refused it.
fn metadata(error: &MetadataError, unsupported: fn(&str) -> String) -> Status {
    let message = error.to_string();
    if matches!(error, MetadataError::ClassLocation(_)) {
        invalid_field(message)
    } else if error.unsupported() {
        unsupported_message(unsupported(&message))
    } else {
        Status::invalid_argument(message)
    }
}

/// A permission no supported operation checks is unsupported, worded as the JSON API words an
/// unsupported bucket setting; any other refusal is an invalid argument.
impl From<crate::auth::testable::UntestablePermission> for Status {
    fn from(error: crate::auth::testable::UntestablePermission) -> Self {
        use crate::auth::testable::UntestablePermission;
        match error {
            UntestablePermission::Unsupported(_) => {
                unsupported_message(wording::unsupported_bucket_setting(&error.to_string()))
            }
            UntestablePermission::Unknown(_) | UntestablePermission::ProjectScoped => {
                Status::invalid_argument(error.to_string())
            }
        }
    }
}

impl From<crate::page_token::PageTokenError> for Status {
    fn from(error: crate::page_token::PageTokenError) -> Self {
        Status::invalid_argument(error.to_string())
    }
}

impl From<crate::auth::InvalidProjectId> for Status {
    fn from(error: crate::auth::InvalidProjectId) -> Self {
        Status::invalid_argument(error.to_string())
    }
}

impl From<crate::bucket::name::ProfileNameError> for Status {
    fn from(error: crate::bucket::name::ProfileNameError) -> Self {
        Status::invalid_argument(error.to_string())
    }
}

/// A routing value or resource name whose percent-encoding cannot be decoded.
impl From<crate::percent::MalformedEncoding> for Status {
    fn from(error: crate::percent::MalformedEncoding) -> Self {
        Status::invalid_argument(error.to_string())
    }
}

/// A missing or unverifiable credential is unauthenticated and a refusal is permission denied,
/// with the messages the JSON API sends.
impl From<crate::auth::AuthFailure> for Status {
    fn from(error: crate::auth::AuthFailure) -> Self {
        use crate::auth::AuthFailure;
        match error {
            AuthFailure::LoginRequired => Status::unauthenticated(wording::LOGIN_REQUIRED),
            AuthFailure::InvalidCredentials => {
                Status::unauthenticated(wording::INVALID_CREDENTIALS)
            }
            AuthFailure::Denied(denied) => refused(&denied),
            AuthFailure::Forbidden => Status::permission_denied(wording::FORBIDDEN),
        }
    }
}

impl From<crate::auth::policy_input::PolicyInputError> for Status {
    fn from(error: crate::auth::policy_input::PolicyInputError) -> Self {
        match error {
            crate::auth::policy_input::PolicyInputError::InvalidInput(message) => {
                Status::invalid_argument(message)
            }
            crate::auth::policy_input::PolicyInputError::UnsupportedInput(input) => {
                unsupported_with_remedy(
                    wording::unsupported_iam_policy(&input),
                    wording::UNSUPPORTED_IAM_POLICY_REMEDY,
                )
            }
        }
    }
}

/// Cloud Storage answers every customer-supplied key failure over gRPC with `INVALID_ARGUMENT`
/// and one `BadRequest` field violation that repeats the message (recorded 2026-11-15).
pub(crate) fn customer_encryption(error: crate::csek::CsekError) -> Status {
    invalid_field(customer_encryption_message(error))
}

/// The gRPC wording, which differs from the JSON API's for four of the six failures
/// (recorded 2026-11-15).
fn customer_encryption_message(error: crate::csek::CsekError) -> &'static str {
    use crate::csek::CsekError;
    match error {
        CsekError::AlgorithmInvalid => {
            "Missing an encryption algorithm, or the provided algorithm is not \"AES256\"."
        }
        CsekError::KeyFormatInvalid => {
            "Missing an encryption key, or it is not base64 encoded, or it does not meet the required length of the encryption algorithm."
        }
        CsekError::KeySha256Invalid => {
            "Missing a SHA256 hash of the encryption key, or it is not base64 encoded, or it does not match the encryption key."
        }
        CsekError::KeyIncorrect => "The provided encryption key is incorrect.",
        CsekError::ResourceIsEncrypted => {
            "The target object is encrypted by a customer-supplied encryption key."
        }
        CsekError::ResourceNotEncrypted => {
            "The target object is not encrypted by a customer-supplied encryption key."
        }
    }
}

impl From<crate::csek::CsekError> for Status {
    fn from(error: crate::csek::CsekError) -> Self {
        customer_encryption(error)
    }
}

/// A refused permission. A refusal of the anonymous caller is a missing credential, so, as in
/// the JSON and XML APIs, it is unauthenticated and still names the permission and the caller
/// rather than answering `Login Required`. Only a caller without an identity is refused this way.
fn refused(denied: &crate::auth::Denied) -> Status {
    let message = denied.to_string();
    if denied.is_anonymous() {
        Status::unauthenticated(message)
    } else {
        Status::permission_denied(message)
    }
}

pub(super) fn unsupported_for(method: &str, caller: Option<crate::auth::Caller<'_>>) -> Status {
    if matches!(caller, Some(crate::auth::Caller::Anonymous)) {
        return auth_error(crate::auth::AuthFailure::InvalidCredentials.into());
    }
    unsupported(method)
}

/// The domain Cloud Storage puts in the `ErrorInfo` of a rejected request. It names the service,
/// not the endpoint the client dialed, so an emulator on another host keeps the same value.
const ERROR_DOMAIN: &str = "storage.googleapis.com";

/// A status that carries one `google.rpc.ErrorInfo` naming `reason` in Cloud Storage's domain.
pub(super) fn with_reason(code: Code, message: impl Into<String>, reason: &str) -> Status {
    let info = ErrorInfo {
        reason: reason.into(),
        domain: ERROR_DOMAIN.into(),
        metadata: Default::default(),
    };
    with_detail(code, message.into(), ERROR_INFO_TYPE, info.encode_to_vec())
}

/// An `INVALID_ARGUMENT` status that carries one `google.rpc.ErrorInfo`, as Cloud Storage does
/// for malformed resource names.
pub(crate) fn invalid_with_reason(message: impl Into<String>, reason: &str) -> Status {
    with_reason(Code::InvalidArgument, message, reason)
}

/// An `INVALID_ARGUMENT` status that carries a `google.rpc.BadRequest` with one field violation
/// whose description repeats the message, as Cloud Storage does for an empty object name.
pub(crate) fn invalid_field(message: impl Into<String>) -> Status {
    let message = message.into();
    let violation = BadRequest {
        field_violations: vec![bad_request::FieldViolation {
            description: message.clone(),
            ..Default::default()
        }],
    };
    with_detail(
        Code::InvalidArgument,
        message,
        "type.googleapis.com/google.rpc.BadRequest",
        violation.encode_to_vec(),
    )
}

#[cfg(test)]
mod tests;
