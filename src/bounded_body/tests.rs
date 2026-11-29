use super::{BodyError, read_body};
use bytes::Bytes;
use hyper::body::Frame;
use std::error::Error;

#[tokio::test]
async fn a_failed_read_keeps_the_transport_cause_as_its_source() {
    let frames = [
        Ok(Frame::data(Bytes::from_static(b"12"))),
        Err(std::io::Error::new(
            std::io::ErrorKind::UnexpectedEof,
            "client closed the body",
        )),
    ];
    let body = http_body_util::StreamBody::new(tonic::codegen::tokio_stream::iter(frames));
    let error = read_body(body, 16).await.unwrap_err();
    assert!(matches!(error, BodyError::Unreadable(_)));
    assert_eq!(error.to_string(), "Could not read request body");
    assert_eq!(
        error.source().map(ToString::to_string).as_deref(),
        Some("client closed the body")
    );
}
