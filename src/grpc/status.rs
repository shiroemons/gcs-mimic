//! Statuses that every gRPC Storage service answers alike: the dispatcher's, Storage v1's and
//! Storage v2's. The Storage v2 mapping of domain errors, which Storage v1 reuses through `From`,
//! is in `v2::status`.

use crate::grpc::generated::google::rpc::{ErrorInfo, Status as RpcStatus};
use prost::Message;
use std::{error::Error, sync::Arc};
use tonic::{Code, Status};

/// `status` with `cause` as its `source()`. Tonic never sends the source, so the reply is the
/// same; the cause stays for the process's diagnostics.
pub(super) fn with_source(mut status: Status, cause: impl Error + Send + Sync + 'static) -> Status {
    status.set_source(Arc::new(cause));
    status
}

/// Object-level permissions are decided only after the catalog selects a generation and its
/// ACL, past the handlers' bucket-stage anonymous mapping; apply JSON's rule to the whole RPC.
/// A refused permission is already unauthenticated for the anonymous caller, so what remains
/// denied here, such as a hold or a refusal that names a session's stored identity, answers
/// `Login Required`, as JSON answers it.
pub(super) fn anonymous(status: Status, caller: Option<crate::auth::Caller<'_>>) -> Status {
    if matches!(caller, Some(crate::auth::Caller::Anonymous))
        && status.code() == Code::PermissionDenied
    {
        crate::auth::AuthFailure::LoginRequired.into()
    } else {
        status
    }
}

pub(super) fn unsupported(method: &str) -> Status {
    let message = format!(
        "gcs-mimic does not support gRPC {method}; use the JSON API instead. Set STORAGE_EMULATOR_HOST to the server's api_base_url reported in its ready event."
    );
    unsupported_message(message)
}

/// JSON unsupported messages already include a remedy and must not be wrapped again.
pub(super) fn unsupported_message(message: String) -> Status {
    unsupported_with_remedy(
        message,
        "Use the JSON API; set STORAGE_EMULATOR_HOST to api_base_url from the server ready event",
    )
}

pub(super) fn unsupported_with_remedy(message: String, remedy: &str) -> Status {
    let info = ErrorInfo {
        // Preserve the existing unsupported JSON contract's reason and domain.
        reason: "badRequest".into(),
        domain: "global".into(),
        metadata: [
            ("service".into(), "gcs-mimic".into()),
            ("remedy".into(), remedy.into()),
        ]
        .into(),
    };
    with_detail(
        Code::Unimplemented,
        message,
        ERROR_INFO_TYPE,
        info.encode_to_vec(),
    )
}

pub(super) const ERROR_INFO_TYPE: &str = "type.googleapis.com/google.rpc.ErrorInfo";

pub(super) fn with_detail(code: Code, message: String, type_url: &str, value: Vec<u8>) -> Status {
    let details = RpcStatus {
        code: code as i32,
        message: message.clone(),
        details: vec![prost_types::Any {
            type_url: type_url.into(),
            value,
        }],
    };
    Status::with_details(code, message, details.encode_to_vec().into())
}
