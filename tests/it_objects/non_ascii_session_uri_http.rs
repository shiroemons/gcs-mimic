//! Resumable initiations whose request target holds raw UTF-8, which HTTP parsing admits: the
//! session URI echoes those bytes, as earlier http releases let it, and completes the upload.
//! http 1.6 refuses non-ASCII in `HeaderValue`'s string constructors, so a session URI built
//! through them would fail after the session was created.

use crate::common;
use common::TestDir;

use common::effects::{Reply, Server};

/// The path and query of a successful initiation's `Location`, without its scheme and authority.
fn session_path(reply: &Reply, status: u16) -> String {
    reply.expect(status);
    let location = &reply.headers["location"];
    let (_, rest) = location.split_once("://").unwrap();
    let (_, path) = rest.split_once('/').unwrap();
    format!("/{path}")
}

#[test]
fn a_json_initiation_with_a_raw_utf8_query_returns_a_working_session_uri() {
    let dir = TestDir::new();
    let server = Server::start(&dir, false);
    server.bucket();
    let reply = server.request(
        "POST",
        "/upload/storage/v1/b/test-bucket/o?uploadType=resumable&name=café.txt",
        "",
        b"",
    );
    let path = session_path(&reply, 200);
    assert!(path.contains("name=café.txt"), "{path}");
    let object = server
        .request("PUT", &path, "Content-Range: bytes 0-4/5\r\n", b"hello")
        .json_ok();
    assert_eq!(object["name"], "café.txt");
}

#[test]
fn an_xml_initiation_with_a_raw_utf8_path_returns_a_working_session_uri() {
    let dir = TestDir::new();
    let server = Server::start(&dir, false);
    server.bucket();
    let reply = server.request(
        "POST",
        "/test-bucket/Zürich.txt",
        "x-goog-resumable: start\r\n",
        b"",
    );
    let path = session_path(&reply, 201);
    assert!(
        path.starts_with("/test-bucket/Zürich.txt?upload_id="),
        "{path}"
    );
    server
        .request("PUT", &path, "Content-Range: bytes 0-4/5\r\n", b"hello")
        .expect(200);
    let object = server
        .request(
            "GET",
            "/storage/v1/b/test-bucket/o/Z%C3%BCrich.txt",
            "",
            b"",
        )
        .json_ok();
    assert_eq!(object["name"], "Zürich.txt");
}
