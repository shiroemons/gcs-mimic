//! Authentication that the Storage v1 and v2 services share.

use crate::{
    auth::{AuthError, Caller, ListenerRole},
    service::state::State,
};
use std::sync::Arc;
use tonic::Status;

/// Authenticates a call by the headers its metadata converts to. gRPC has no trusted listener,
/// so a call without credentials is always anonymous.
pub(super) async fn authenticate<'a>(
    state: &'a State,
    headers: &hyper::HeaderMap,
) -> Result<Option<Caller<'a>>, Status> {
    state
        .auth
        .authenticate_request(headers, None, state.clock.as_ref(), ListenerRole::Public)
        .await
        .map_err(auth_error)
}

pub(super) fn auth_error(error: AuthError) -> Status {
    if let AuthError::Unavailable(cause) = error {
        let mut status = Status::unavailable("The credential verifier is unavailable");
        status.set_source(Arc::new(cause));
        return status;
    }
    Status::unauthenticated(
        "gcs-mimic strict authentication requires a registered local Bearer token; supply authorization: Bearer local-admin-token with a matching identity_file",
    )
}

#[cfg(test)]
mod tests;
