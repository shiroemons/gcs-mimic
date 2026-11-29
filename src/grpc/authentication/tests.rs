use super::*;

#[test]
fn authentication_worker_failures_keep_their_source_and_unavailable_status() {
    use std::error::Error as _;
    let failure = || {
        AuthError::Unavailable(crate::cause::BackendCause::from_error(
            std::io::Error::other("verifier failure"),
        ))
    };
    let status = auth_error(failure());
    assert_eq!(status.code(), tonic::Code::Unavailable);
    assert_eq!(status.source().unwrap().to_string(), "verifier failure");
}
