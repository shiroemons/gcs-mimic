use crate::common;
use crate::common::process::declare_server;

mod phase_deadlines;
mod resumable_open_end;
mod resumable_progress;
mod upload_admission;
mod upload_replay;

use common::process::{Reply, http_command, request_head};
use common::{TestDir, closed_by_server};
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::TcpStream,
    thread,
    time::{Duration, Instant},
};

impl Server {
    fn start(dir: &TestDir, limit: u64, timeout: u64) -> Self {
        Self::with_timeouts(dir, limit, timeout, 900_000, 30_000)
    }

    fn with_timeouts(
        dir: &TestDir,
        limit: u64,
        timeout: u64,
        object_timeout: u64,
        catalog_timeout: u64,
    ) -> Self {
        Self::with_connections(dir, limit, timeout, object_timeout, catalog_timeout, 32)
    }

    fn with_connections(
        dir: &TestDir,
        limit: u64,
        timeout: u64,
        object_timeout: u64,
        catalog_timeout: u64,
        connections: usize,
    ) -> Self {
        let server = Self::launch(http_command(&dir.0).args([
            "--api-base-url",
            "https://advertised.invalid/api",
            "--max-object-bytes",
            &limit.to_string(),
            "--header-read-timeout-ms",
            &timeout.to_string(),
            "--body-inactivity-timeout-ms",
            &timeout.to_string(),
            "--request-timeout-ms",
            &timeout.to_string(),
            "--object-request-timeout-ms",
            &object_timeout.to_string(),
            "--catalog-wait-timeout-ms",
            &catalog_timeout.to_string(),
            "--max-connections",
            &connections.to_string(),
        ]));
        let ready = &server.ready;
        assert_eq!(ready["max_object_bytes"], limit);
        assert_eq!(ready["object_request_timeout_ms"], object_timeout);
        assert_eq!(ready["catalog_wait_timeout_ms"], catalog_timeout);
        server
    }

    fn stream(&self) -> TcpStream {
        let stream = TcpStream::connect(&self.address).unwrap();
        // A hang guard, not a latency bound: concurrent suites on slow x86 macOS
        // runners exceeded 5 s for ordinary responses.
        stream
            .set_read_timeout(Some(Duration::from_secs(30)))
            .unwrap();
        stream
            .set_write_timeout(Some(Duration::from_secs(30)))
            .unwrap();
        stream
    }

    fn raw(&self, request: &[u8]) -> Reply {
        let mut stream = self.stream();
        stream.write_all(request).unwrap();
        Reply::framed(stream)
    }

    /// One-shot requests ask for `Connection: close`, so the server closes first
    /// (see [`common::await_server_close`]).
    fn request(&self, method: &str, path: &str, headers: &str, body: &[u8]) -> Reply {
        let mut request = request_head(
            method,
            path,
            "untrusted.invalid",
            &format!("X-Forwarded-Host: evil.invalid\r\nConnection: close\r\n{headers}"),
            body.len(),
        )
        .into_bytes();
        request.extend_from_slice(body);
        self.raw(&request)
    }

    fn bucket(&self) {
        self.request(
            "POST",
            "/storage/v1/b?project=local",
            "Content-Type: application/json\r\n",
            br#"{"name":"test-bucket","storageClass":"NEARLINE"}"#,
        )
        .expect(200);
    }

    fn upload(&self, query: &str, headers: &str, body: &[u8]) -> Reply {
        self.request(
            "POST",
            &format!("/upload/storage/v1/b/test-bucket/o?uploadType=media&{query}"),
            headers,
            body,
        )
    }

    fn get(&self, name: &str) -> Reply {
        self.request(
            "GET",
            &format!("/storage/v1/b/test-bucket/o/{name}"),
            "",
            b"",
        )
    }

    fn stop(&mut self) {
        self.0.stop();
    }

    /// Repeats `send` while it answers the retryable deadline 503 (`backendError`)
    /// and returns the first other reply. Right after cancelled uploads, their
    /// cleanup can hold the catalog past a short request deadline on a loaded
    /// runner. Any other status, including a 503 with another reason, returns at
    /// once so the caller's assertion still fails.
    fn once_settled(&self, send: impl Fn(&Self) -> Reply) -> Reply {
        common::input_fixtures::eventually_some("a reply other than the deadline 503", || {
            let reply = send(self);
            let deadline_reply = reply.status == 503
                && serde_json::from_slice::<Value>(&reply.body)
                    .is_ok_and(|body| body["error"]["errors"][0]["reason"] == "backendError");
            (!deadline_reply).then_some(reply)
        })
    }
}

/// Creates the test bucket and runs `setup` on a server with the default deadlines,
/// then stops it. A short request deadline under test also bounds a whole bucket
/// insert, which loaded runs exceeded with 503 before the scenario even started.
fn before_short_deadline<T>(dir: &TestDir, setup: impl FnOnce(&Server) -> T) -> T {
    let mut server = Server::start(dir, 1000, 5000);
    server.bucket();
    let result = setup(&server);
    server.stop();
    result
}

impl Reply {
    /// A session-continuation failure: a bare `text/plain` page that carries none of the JSON
    /// API cache fields or `Vary`, as the upload front end sends it.
    fn session_error(&self, status: u16, body: &str) {
        self.plain_error(status, "text/plain; charset=utf-8", body);
        for name in ["cache-control", "expires", "pragma", "vary"] {
            assert!(
                !self.headers.contains_key(name),
                "{name}: {:?}",
                self.headers
            );
        }
    }
}

#[test]
fn obj_http_round_trip_exact_metadata_media_headers_and_nonempty_bucket() {
    let dir = TestDir::new();
    let server = Server::start(&dir, 1_000_000, 5000);
    server.bucket();
    let reply = server.upload(
        "name=notes%2Fhello%20%E6%97%A5.txt",
        "Content-Type: text/plain\r\nX-Goog-Hash: crc32c=4waSgw==,md5=JfnnlDI7RTiF9RgfG2JNCw==\r\n",
        b"123456789",
    );
    reply.expect(200);
    assert_eq!(
        reply.headers["content-type"],
        "application/json; charset=UTF-8"
    );
    let value = reply.json();
    let generation = value["generation"].as_str().unwrap();
    assert!(generation.parse::<i64>().unwrap() > 0);
    let time = value["timeCreated"].as_str().unwrap();
    assert!(time.ends_with('Z') && (24..=27).contains(&time.len()));
    assert_eq!(time.as_bytes()[19], b'.');
    assert!(
        time.as_bytes()[20..time.len() - 1]
            .iter()
            .all(u8::is_ascii_digit)
    );
    assert_eq!(
        value,
        json!({
            "kind":"storage#object", "id":format!("test-bucket/notes/hello 日.txt/{generation}"),
            "name":"notes/hello 日.txt", "bucket":"test-bucket", "generation":generation,
            "metageneration":"1", "contentType":"text/plain", "storageClass":"NEARLINE", "size":"9",
            "md5Hash":"JfnnlDI7RTiF9RgfG2JNCw==", "crc32c":"4waSgw==", "etag":value["etag"],
            "timeCreated":time, "updated":time, "timeStorageClassUpdated":time, "timeFinalized":time,
            "selfLink":"https://advertised.invalid/api/storage/v1/b/test-bucket/o/notes%2Fhello%20%E6%97%A5.txt",
            "mediaLink":format!("https://advertised.invalid/api/download/storage/v1/b/test-bucket/o/notes%2Fhello%20%E6%97%A5.txt?generation={generation}&alt=media")
        })
    );
    assert_eq!(server.get("notes%2Fhello%20%E6%97%A5.txt").json(), value);
    for prefix in ["storage", "download/storage"] {
        let media = server.request("GET", &format!("/{prefix}/v1/b/test-bucket/o/notes%2Fhello%20%E6%97%A5.txt?alt=media&generation={generation}"), "", b"");
        media.expect(200);
        assert_eq!(media.body, b"123456789");
        for (name, expected) in [
            ("content-type", "text/plain"),
            ("content-length", "9"),
            ("x-goog-generation", generation),
            ("x-goog-metageneration", "1"),
            (
                "x-goog-hash",
                "crc32c=4waSgw==,md5=JfnnlDI7RTiF9RgfG2JNCw==",
            ),
            ("x-goog-stored-content-length", "9"),
            ("x-goog-stored-content-encoding", "identity"),
            ("etag", value["etag"].as_str().unwrap()),
        ] {
            assert_eq!(media.headers[name], expected, "{name}");
        }
    }
    server
        .request("DELETE", "/storage/v1/b/test-bucket", "", b"")
        .json_error(409, "conflict");
    let deleted = server.request(
        "DELETE",
        "/storage/v1/b/test-bucket/o/notes%2Fhello%20%E6%97%A5.txt",
        "",
        b"",
    );
    deleted.expect(204);
    assert!(deleted.body.is_empty());
    server
        .get("notes%2Fhello%20%E6%97%A5.txt")
        .json_error(404, "notFound");
    server
        .request("DELETE", "/storage/v1/b/test-bucket", "", b"")
        .expect(204);
}

#[test]
fn obj_http_zero_multichunk_binary_and_size_limits() {
    let dir = TestDir::new();
    let server = Server::start(&dir, 200_000, 5000);
    server.bucket();
    let empty = server.upload("name=empty", "", b"");
    empty.expect(200);
    // An upload without a Content-Type stores none (recorded).
    assert!(empty.json().get("contentType").is_none());
    assert_eq!(empty.json()["size"], "0");
    assert!(server.get("empty?alt=media").body.is_empty());
    let payload: Vec<u8> = (0..150_000).map(|n| (n % 256) as u8).collect();
    let mut request = b"POST /upload/storage/v1/b/test-bucket/o?uploadType=media&name=chunks HTTP/1.1\r\nHost: local\r\nTransfer-Encoding: chunked\r\n\r\n".to_vec();
    for part in payload.chunks(17_000) {
        request.extend_from_slice(format!("{:x}\r\n", part.len()).as_bytes());
        request.extend_from_slice(part);
        request.extend_from_slice(b"\r\n");
    }
    request.extend_from_slice(b"0\r\n\r\n");
    assert_eq!(server.raw(&request).json()["size"], "150000");
    assert_eq!(server.get("chunks?alt=media").body, payload);
    server.raw(b"POST /upload/storage/v1/b/test-bucket/o?uploadType=media&name=early HTTP/1.1\r\nHost: local\r\nContent-Length: 200001\r\n\r\n").json_error(413, "uploadTooLarge");
    server.get("early").json_error(404, "notFound");
    let small = TestDir::new();
    let limited = Server::start(&small, 5, 5000);
    limited.bucket();
    limited.raw(b"POST /upload/storage/v1/b/test-bucket/o?uploadType=media&name=over HTTP/1.1\r\nHost: local\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n3\r\ndef\r\n0\r\n\r\n").json_error(413, "uploadTooLarge");
    limited.get("over").json_error(404, "notFound");
    limited.upload("name=exact", "", b"12345").expect(200);
}

#[test]
fn obj_http_bad_hashes_and_unsupported_requests_never_publish() {
    let dir = TestDir::new();
    let server = Server::start(&dir, 1000, 5000);
    server.bucket();
    // A JSON media upload does not examine X-Goog-Hash (recorded): the computed hashes win.
    for (index, hash) in ["md5=AAAAAAAAAAAAAAAAAAAAAA==", "crc32c=AAAAAA=="]
        .into_iter()
        .enumerate()
    {
        let reply = server.upload(
            &format!("name=ignored-{index}"),
            &format!("X-Goog-Hash: {hash}\r\n"),
            b"payload",
        );
        reply.expect(200);
        assert_ne!(reply.json()["crc32c"], "AAAAAA==");
    }
    server.raw(b"POST /upload/storage/v1/b/test-bucket/o?uploadType=multipart&name=unsupported HTTP/1.1\r\nHost: local\r\nContent-Type: multipart/related\r\nContent-Length: 999\r\n\r\n").plain_error(
        400,
        "text/plain; charset=utf-8",
        "Bad content type.  Please use multipart.",
    );
    server.get("unsupported").json_error(404, "notFound");
    let existing = server.upload("name=existing", "", b"old");
    existing.expect(200);
    let generation = existing.json()["generation"].as_str().unwrap().to_owned();
    for (header, read_status, read_reason) in [
        ("If-Match: opaque tag\r\n", 400, "invalidParameter"),
        ("If-None-Match: *\r\n", 304, "notModified"),
        ("X-Goog-Encryption-Kms-Key-Name: key\r\n", 400, "badRequest"),
        ("X-Goog-Meta-Example: value\r\n", 400, "badRequest"),
    ] {
        server
            .upload("name=existing", header, b"new")
            .json_error(400, "badRequest");
        server.raw(format!("POST /upload/storage/v1/b/test-bucket/o?uploadType=media&name=existing HTTP/1.1\r\nHost: local\r\nContent-Length: 900\r\n{header}\r\n").as_bytes()).json_error(400, "badRequest");
        server
            .request(
                "DELETE",
                "/storage/v1/b/test-bucket/o/existing",
                header,
                b"",
            )
            .json_error(400, "badRequest");
        for query in ["", "?alt=media"] {
            let reply = server.request(
                "GET",
                &format!("/storage/v1/b/test-bucket/o/existing{query}"),
                header,
                b"",
            );
            if read_status == 304 {
                reply.expect(304);
                assert!(reply.body.is_empty());
            } else {
                reply.json_error(read_status, read_reason);
            }
        }
    }
    server
        .request(
            "GET",
            &format!(
                "/storage/v1/b/test-bucket/o/existing?alt=media&ifGenerationNotMatch={generation}"
            ),
            "If-Match: \"x\"\r\n",
            b"",
        )
        .plain_error(412, "text/html; charset=UTF-8", "Precondition Failed");
    // An incomplete customer-supplied key fails validation before any object lookup or upload;
    // DELETE does not take keys and rejects them as unsupported.
    let key = "X-Goog-Encryption-Key: key\r\n";
    server
        .upload("name=existing", key, b"new")
        .json_error(400, "customerEncryptionAlgorithmIsInvalid");
    server
        .request("DELETE", "/storage/v1/b/test-bucket/o/existing", key, b"")
        .json_error(400, "badRequest");
    for name in ["existing", "missing"] {
        server
            .request(
                "GET",
                &format!("/storage/v1/b/test-bucket/o/{name}?alt=media"),
                key,
                b"",
            )
            .json_error(400, "customerEncryptionAlgorithmIsInvalid");
    }
    assert_eq!(server.get("existing").json()["generation"], generation);
    let partial = server.request(
        "GET",
        "/storage/v1/b/test-bucket/o/existing?alt=media",
        "Range: bytes=0-1\r\n",
        b"",
    );
    partial.expect(206);
    assert_eq!(partial.body, b"ol");
    // If-Range is not evaluated (recorded): without a Range the whole object is sent.
    let if_range = server.request(
        "GET",
        "/storage/v1/b/test-bucket/o/existing?alt=media",
        "If-Range: opaque\r\n",
        b"",
    );
    assert_eq!(
        (if_range.status, if_range.body.as_slice()),
        (200, &b"old"[..])
    );
    server
        .request(
            "GET",
            "/download/storage/v1/b/test-bucket/o/existing",
            "",
            b"",
        )
        .json_error(400, "notDownload");
    // objects.insert does not declare `generation`, so it is ignored like any undeclared name
    // (case obj-undeclared-query-writes) rather than selecting or guarding a generation.
    let ignored = server
        .upload("name=other&generation=1", "", b"new")
        .expect(200)
        .json();
    assert_eq!(ignored["name"], "other");
    assert_ne!(ignored["generation"], "1");
    server
        .request(
            "DELETE",
            "/storage/v1/b/test-bucket/o/existing?callback=billing",
            "",
            b"",
        )
        .json_error(400, "badRequest");
    assert_eq!(server.get("existing?alt=media").body, b"old");
    // The Requester Pays billing project is ignored, so the delete takes effect.
    server
        .request(
            "DELETE",
            "/storage/v1/b/test-bucket/o/existing?userProject=billing",
            "",
            b"",
        )
        .expect(204);
    server.get("existing").expect(404);
}

#[test]
fn obj_http_all_preconditions_answer_not_match_with_304_and_keep_missing_precedence() {
    let dir = TestDir::new();
    let server = Server::start(&dir, 1000, 5000);
    server.bucket();
    let original = server.upload("name=conditions", "", b"original").json();
    let generation = original["generation"]
        .as_str()
        .unwrap()
        .parse::<i64>()
        .unwrap();
    for (key, passing, failing, status) in [
        ("ifGenerationMatch", generation, generation + 1, 412),
        ("ifGenerationNotMatch", generation + 1, generation, 304),
        ("ifMetagenerationMatch", 1, 2, 412),
        ("ifMetagenerationNotMatch", 2, 1, 304),
    ] {
        for alt in ["json", "media"] {
            server
                .get(&format!("conditions?alt={alt}&{key}={passing}"))
                .expect(200);
            let failed = server.get(&format!("conditions?alt={alt}&{key}={failing}"));
            if status == 304 {
                failed.expect(304);
                assert!(failed.body.is_empty());
            } else {
                failed.json_error(412, "conditionNotMet");
            }
        }
        // Cloud Storage answers a mutation whose not-match names the current value with an
        // empty 304, like a read (recorded 2026-11).
        let upload = server.upload(&format!("name=conditions&{key}={failing}"), "", b"bad");
        let delete = server.request(
            "DELETE",
            &format!("/storage/v1/b/test-bucket/o/conditions?{key}={failing}"),
            "",
            b"",
        );
        for failed in [upload, delete] {
            if status == 304 {
                failed.expect(304);
                assert!(failed.body.is_empty(), "{key}");
            } else {
                failed.json_error(412, "conditionNotMet");
            }
        }
        assert_eq!(server.get("conditions").json(), original);
        server
            .get(&format!("absent?{key}={failing}"))
            .json_error(404, "notFound");
    }
    server
        .get("conditions?ifGenerationMatch=0&ifMetagenerationNotMatch=1")
        .json_error(412, "conditionNotMet");
    server
        .get(&format!("conditions?generation={}", generation + 1))
        .json_error(404, "notFound");
    assert_eq!(
        server
            .get(&format!("conditions?generation={generation}"))
            .json(),
        original
    );
    server
        .upload("name=conditions&ifGenerationMatch=0", "", b"bad")
        .json_error(412, "conditionNotMet");
    for query in [
        format!("ifGenerationMatch={generation}"),
        format!("ifGenerationNotMatch={}", generation + 1),
        "ifMetagenerationMatch=1".into(),
        "ifMetagenerationNotMatch=2".into(),
    ] {
        server
            .upload(&format!("name=pass&{query}"), "", b"new")
            .json_error(412, "conditionNotMet");
    }
    let replaced = server.upload(&format!("name=conditions&ifGenerationMatch={generation}&ifGenerationNotMatch={}&ifMetagenerationMatch=1&ifMetagenerationNotMatch=2", generation + 1), "", b"replacement");
    replaced.expect(200);
    let next_generation = replaced.json()["generation"].as_str().unwrap().to_owned();
    assert_ne!(next_generation, generation.to_string());
    server.request("DELETE", &format!("/storage/v1/b/test-bucket/o/conditions?generation={next_generation}&ifGenerationMatch={next_generation}&ifMetagenerationMatch=1&ifMetagenerationNotMatch=2"), "", b"").expect(204);
}

#[test]
fn obj_http_idempotency_token_local_read_delete_rule_and_upload_replay() {
    let dir = TestDir::new();
    let server = Server::start(&dir, 1000, 5000);
    server.bucket();
    let token = "X-Goog-Gcs-Idempotency-Token: retry-token\r\n";
    let replay = server
        .upload("name=replayed-token", token, b"payload")
        .json();
    assert_eq!(
        server
            .upload("name=replayed-token", token, b"payload")
            .json(),
        replay
    );
    let original = server.upload("name=token", "", b"payload").json();
    let path = "/storage/v1/b/test-bucket/o/token";
    let metadata = server.request("GET", path, token, b"");
    metadata.expect(200);
    assert_eq!(metadata.json(), original);
    let media = server.request("GET", &format!("{path}?alt=media"), token, b"");
    media.expect(200);
    assert_eq!(media.body, b"payload");
    for headers in [
        "X-Goog-Gcs-Idempotency-Token:\r\n".to_owned(),
        format!("{token}{token}"),
    ] {
        for method in ["GET", "DELETE"] {
            server
                .request(method, path, &headers, b"")
                .json_error(400, "invalidParameter");
        }
    }
    assert_eq!(server.get("token").json(), original);
    let deleted = server.request("DELETE", path, token, b"");
    deleted.expect(204);
    assert!(deleted.body.is_empty());
    // Tokens are accepted locally without deduplication: a retry executes the delete again.
    server
        .request("DELETE", path, token, b"")
        .json_error(404, "notFound");
    server
        .request("GET", path, token, b"")
        .json_error(404, "notFound");
}

#[test]
fn obj_http_disconnected_overwrite_preserves_the_previous_generation() {
    let dir = TestDir::new();
    let server = Server::start(&dir, 1000, 5000);
    server.bucket();
    let original = server.upload("name=preserved", "", b"original").json();
    let mut stream = server.stream();
    stream.write_all(b"POST /upload/storage/v1/b/test-bucket/o?uploadType=media&name=preserved HTTP/1.1\r\nHost: local\r\nContent-Length: 100\r\n\r\npartial").unwrap();
    stream.shutdown(std::net::Shutdown::Write).unwrap();
    Reply::framed(stream).json_error(400, "badRequest");
    assert_eq!(server.get("preserved").json(), original);
    assert_eq!(server.get("preserved?alt=media").body, b"original");
}

#[test]
fn obj_http_encoded_names_and_invalid_names() {
    let dir = TestDir::new();
    let server = Server::start(&dir, 1000, 5000);
    server.bucket();
    for (encoded, decoded) in [
        ("folder%2Ffile", "folder/file"),
        ("space%20name", "space name"),
        ("%E6%97%A5", "日"),
        ("literal%252F", "literal%2F"),
    ] {
        let value = server
            .upload(&format!("name={encoded}"), "", decoded.as_bytes())
            .json();
        assert_eq!(value["name"], decoded);
        assert_eq!(server.get(encoded).json(), value);
        assert_eq!(
            server.get(&format!("{encoded}?alt=media")).body,
            decoded.as_bytes()
        );
    }
    for name in [
        "",
        ".",
        "..",
        "%0A",
        "%0D",
        "%FF",
        "%GG",
        ".well-known%2Facme-challenge%2Fbad",
        &"x".repeat(1025),
    ] {
        server
            .upload(&format!("name={name}"), "", b"bad")
            .json_error(400, "invalidParameter");
    }
}

#[test]
fn obj_http_concurrent_create_if_absent_has_one_winner() {
    let dir = TestDir::new();
    let server = Server::start(&dir, 1000, 5000);
    server.bucket();
    let barrier = std::sync::Arc::new(std::sync::Barrier::new(8));
    let results = thread::scope(|scope| {
        let handles: Vec<_> = (0..8)
            .map(|_| {
                let barrier = barrier.clone();
                let server = &server;
                scope.spawn(move || {
                    barrier.wait();
                    server
                        .upload("name=race&ifGenerationMatch=0", "", b"winner")
                        .status
                })
            })
            .collect();
        handles
            .into_iter()
            .map(|handle| handle.join().unwrap())
            .collect::<Vec<_>>()
    });
    assert_eq!(
        results.iter().filter(|status| **status == 200).count(),
        1,
        "{results:?}"
    );
    assert_eq!(
        results.iter().filter(|status| **status == 412).count(),
        7,
        "{results:?}"
    );
    assert_eq!(server.get("race?alt=media").body, b"winner");
}

#[test]
fn obj_http_restart_and_sigkill_mid_upload_clean_staging() {
    let dir = TestDir::new();
    let mut server = Server::start(&dir, 1_000_000, 5000);
    server.bucket();
    let original = server.upload("name=durable", "", b"survives").json();
    server.stop();
    let mut server = Server::start(&dir, 1_000_000, 5000);
    assert_eq!(server.get("durable").json(), original);
    let mut interrupted = server.stream();
    interrupted.write_all(b"POST /upload/storage/v1/b/test-bucket/o?uploadType=media&name=partial HTTP/1.1\r\nHost: local\r\nContent-Length: 900000\r\n\r\npartial").unwrap();
    common::eventually("upload reached staging", || {
        common::process::staging_count(&dir) != 0
    });
    server.child.kill().unwrap();
    assert!(!server.child.wait().unwrap().success());
    drop(interrupted);
    drop(server);
    let server = Server::start(&dir, 1_000_000, 5000);
    assert_eq!(common::process::staging_count(&dir), 0);
    server.get("partial").json_error(404, "notFound");
    assert_eq!(server.get("durable").json(), original);
    assert_eq!(server.get("durable?alt=media").body, b"survives");
}

#[test]
fn obj_http_active_upload_outlives_total_deadline_then_idle_body_times_out() {
    let dir = TestDir::new();
    // The 80 ms chunk gap stays far below the 600 ms timeout so scheduler
    // stalls on shared CI runners cannot turn activity into inactivity.
    before_short_deadline(&dir, |_| ());
    let server = Server::start(&dir, 1000, 600);
    let mut stream = server.stream();
    stream.write_all(b"POST /upload/storage/v1/b/test-bucket/o?uploadType=media&name=slow HTTP/1.1\r\nHost: local\r\nTransfer-Encoding: chunked\r\n\r\n").unwrap();
    for _ in 0..10 {
        stream.write_all(b"1\r\na\r\n").unwrap();
        thread::sleep(Duration::from_millis(80));
    }
    stream.write_all(b"0\r\n\r\n").unwrap();
    Reply::framed(stream).expect(200);
    assert_eq!(server.get("slow?alt=media").body, b"aaaaaaaaaa");
    let mut stream = server.stream();
    stream.write_all(b"POST /upload/storage/v1/b/test-bucket/o?uploadType=media&name=idle HTTP/1.1\r\nHost: local\r\nContent-Length: 100\r\n\r\nx").unwrap();
    let start = Instant::now();
    let timed_out = Reply::framed(stream);
    assert!(start.elapsed() >= Duration::from_millis(500));
    assert!(
        start.elapsed() < Duration::from_secs(20),
        "bounded by the 600 ms idle deadline, not a hang"
    );
    timed_out.json_error(408, "uploadBrokenConnection");
    server.get("idle").json_error(404, "notFound");
    server.upload("name=after-timeout", "", b"ok").expect(200);
}

#[test]
fn obj_http_trickle_upload_deadline_releases_permits_without_publication() {
    let dir = TestDir::new();
    let original = before_short_deadline(&dir, |setup| {
        setup.upload("name=held-0", "", b"original").json()
    });
    // The trickle must renew the short body inactivity limit until the object deadline ends it.
    // The server's own work on each chunk counts against the request limit instead, so that
    // limit stays far above the deadline under test: a write held up on a loaded runner answers
    // 503 under a short one.
    let server = Server::launch(http_command(&dir.0).args([
        "--api-base-url",
        "https://advertised.invalid/api",
        "--max-object-bytes",
        "1000",
        "--header-read-timeout-ms",
        "300",
        "--body-inactivity-timeout-ms",
        "300",
        "--request-timeout-ms",
        "30000",
        "--object-request-timeout-ms",
        "900",
        "--catalog-wait-timeout-ms",
        "5000",
    ]));
    let started = Instant::now();
    let mut uploads: Vec<_> = (0..8).map(|index| {
        let mut stream = server.stream();
        stream.write_all(format!("POST /upload/storage/v1/b/test-bucket/o?uploadType=media&name=held-{index} HTTP/1.1\r\nHost: local\r\nTransfer-Encoding: chunked\r\n\r\n1\r\na\r\n").as_bytes()).unwrap();
        stream
    }).collect();
    common::eventually("all eight uploads admitted", || {
        common::process::staging_count(&dir) >= 8
    });
    for _ in 0..10 {
        thread::sleep(Duration::from_millis(70));
        for stream in &mut uploads {
            // A slow runner can reach the deadline while the client still
            // trickles; the server closing first is the outcome under test.
            if let Err(error) = stream.write_all(b"1\r\na\r\n") {
                assert!(closed_by_server(&error), "{error}");
            }
        }
    }
    for stream in uploads {
        // Lingering close lets the timeout response survive the client's late writes.
        Reply::framed(stream).json_error(408, "uploadBrokenConnection");
    }
    assert!(started.elapsed() >= Duration::from_millis(800));
    assert!(
        started.elapsed() < Duration::from_secs(20),
        "bounded by the 900 ms request deadline, not a hang"
    );
    common::eventually("cancelled stages cleaned", || {
        common::process::staging_count(&dir) == 0
    });
    assert_eq!(server.once_settled(|s| s.get("held-0")).json(), original);
    assert_eq!(
        server.once_settled(|s| s.get("held-0?alt=media")).body,
        b"original"
    );
    for index in 1..8 {
        server
            .once_settled(|s| s.get(&format!("held-{index}")))
            .json_error(404, "notFound");
    }
    assert_eq!(common::process::blob_count(&dir), 1);
    // Released permits admit a new upload. A 503 does not prove that an attempt
    // was not committed (see
    // obj_http_catalog_wait_deadlines_return_backend_error_and_commit_can_finish),
    // so a retry may add a generation; only reaching 200 is asserted here.
    server
        .once_settled(|s| s.upload("name=after-deadline", "", b"ok"))
        .expect(200);
}

#[test]
fn obj_http_trickle_download_stops_at_absolute_deadline() {
    let dir = TestDir::new();
    let size = 32 * 1024 * 1024;
    // Setup only: a slow runner can need more than 5 s to upload 32 MiB.
    let mut server = Server::start(&dir, size as u64, 30_000);
    server.bucket();
    server
        .upload("name=large", "", &vec![b'x'; size])
        .expect(200);
    server.stop();
    let server = Server::with_timeouts(&dir, size as u64, 3000, 1200, 5000);
    let mut stream = server.stream();
    let started = Instant::now();
    stream
        .write_all(
            b"GET /storage/v1/b/test-bucket/o/large?alt=media HTTP/1.1\r\nHost: local\r\n\r\n",
        )
        .unwrap();
    let mut reader = BufReader::new(stream);
    let mut headers = Vec::new();
    while !headers.ends_with(b"\r\n\r\n") {
        assert_ne!(reader.read_until(b'\n', &mut headers).unwrap(), 0);
    }
    assert!(headers.starts_with(b"HTTP/1.1 200"));
    let mut received = 0;
    let mut chunk = vec![0; 256 * 1024];
    // The client sees the server's close only after draining the socket buffers,
    // which can hold megabytes; draining them at the trickle pace made the
    // measured close follow runner load instead of the server. Trickling well
    // past the 1.2 s deadline and then reading without pauses keeps that wait
    // short, and a server without the deadline would finish the download.
    let trickle = Duration::from_millis(2000);
    let closed = loop {
        match reader.read(&mut chunk) {
            Ok(0) => break started.elapsed(),
            Ok(read) => received += read,
            Err(error) if closed_by_server(&error) => break started.elapsed(),
            Err(error) => panic!("{error}"),
        }
        assert!(received < size, "trickled download completed");
        if started.elapsed() < trickle {
            thread::sleep(Duration::from_millis(80));
        }
    };
    assert!(
        received > 0 && received < size,
        "truncated media: {received}/{size}"
    );
    assert!(
        closed < Duration::from_millis(2800),
        "deadline precedes inactivity: closed after {closed:?}"
    );
    assert_eq!(server.get("large").json()["size"], size.to_string());
}

// Truncating a file the server holds open is Unix-only; Windows denies the resize.
#[cfg(unix)]
#[test]
fn obj_http_media_read_failure_after_headers_names_its_cause() {
    let dir = TestDir::new();
    let mut server = Server::launch(http_command(&dir.0).stderr(std::process::Stdio::piped()));
    let mut stderr = server.child.stderr.take().unwrap();
    server.bucket();
    let size = 8 * 1024 * 1024;
    server
        .upload("name=large", "", &vec![b'r'; size])
        .expect(200);
    let blob = std::fs::read_dir(dir.0.join("blobs"))
        .unwrap()
        .flat_map(|shard| std::fs::read_dir(shard.unwrap().path()).unwrap())
        .map(|entry| entry.unwrap().path())
        .next()
        .unwrap();
    let mut stream = server.stream();
    stream
        .write_all(
            b"GET /storage/v1/b/test-bucket/o/large?alt=media HTTP/1.1\r\nHost: local\r\n\r\n",
        )
        .unwrap();
    let mut reader = BufReader::new(stream);
    let mut headers = Vec::new();
    while !headers.ends_with(b"\r\n\r\n") {
        assert_ne!(reader.read_until(b'\n', &mut headers).unwrap(), 0);
    }
    assert!(headers.starts_with(b"HTTP/1.1 200"));
    let mut chunk = vec![0; 64 * 1024];
    let mut received = reader.read(&mut chunk).unwrap();
    std::fs::OpenOptions::new()
        .write(true)
        .open(&blob)
        .unwrap()
        .set_len(0)
        .unwrap();
    loop {
        match reader.read(&mut chunk) {
            Ok(0) => break,
            Ok(read) => received += read,
            Err(error) if closed_by_server(&error) => break,
            Err(error) => panic!("{error}"),
        }
    }
    assert!(received < size, "truncated media: {received}/{size}");
    drop(server);
    let mut events = String::new();
    stderr.read_to_string(&mut events).unwrap();
    let records: Vec<Value> = events
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let failure = records
        .iter()
        .find(|event| event["event"] == "object_body_read_failed")
        .unwrap_or_else(|| panic!("no body read event in {events}"));
    assert_eq!(failure["level"], "warn");
    assert_eq!(failure["cause"], "unexpected end of file");
    // Startup names the operator's data directory; request failures must keep internal paths private.
    for event in records
        .iter()
        .filter(|event| event["event"] != "data_dir_created")
    {
        assert!(!event.to_string().contains(dir.0.to_str().unwrap()));
    }
}

#[test]
fn obj_http_catalog_wait_deadlines_return_backend_error_and_commit_can_finish() {
    let dir = TestDir::new();
    // The inactivity timeout stays below the catalog budget, so the waits prove
    // that inactivity is suspended during them. It also bounds the header read of
    // every request, including setup; at 100 ms a CPU-starved runner closed the
    // bucket request before its headers were dispatched.
    let server = Server::with_timeouts(&dir, 1000, 500, 5000, 2000);
    server.bucket();
    let database = rusqlite::Connection::open(dir.0.join("catalog.sqlite3")).unwrap();
    database.execute_batch("BEGIN IMMEDIATE").unwrap();
    let started = Instant::now();
    let mut first = server.stream();
    first.write_all(b"POST /upload/storage/v1/b/test-bucket/o?uploadType=media&name=committing HTTP/1.1\r\nHost: local\r\nContent-Length: 3\r\n\r\none").unwrap();
    common::eventually("first upload reached publication", || {
        common::process::blob_count(&dir) != 0
    });
    // The first commit owns the serialized catalog slot while the external lock is held.
    thread::sleep(Duration::from_millis(250));
    let mut second = server.stream();
    second.write_all(b"POST /upload/storage/v1/b/test-bucket/o?uploadType=media&name=queued HTTP/1.1\r\nHost: local\r\nContent-Length: 3\r\n\r\ntwo").unwrap();
    // Both replies arrive while the lock is still held, so the catalog budget,
    // not the lock release, ended both waits.
    for reply in [Reply::framed(first), Reply::framed(second)] {
        reply.json_error(503, "backendError");
        assert!(
            reply.json()["error"]["message"]
                .as_str()
                .unwrap()
                .contains("upload catalog wait timed out")
        );
        assert!(
            reply.json()["error"]["message"]
                .as_str()
                .unwrap()
                .contains("catalog_wait_timeout_ms")
        );
    }
    assert!(started.elapsed() >= Duration::from_secs(2));
    database.execute_batch("ROLLBACK").unwrap();
    // GET response startup still has the inactivity deadline; let SQLite's busy retry finish first.
    common::eventually("timed-out upload committed", || {
        database
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM objects WHERE bucket = 'test-bucket' AND name = 'committing')",
                [],
                |row| row.get::<_, bool>(0),
            )
            .unwrap()
    });
    assert_eq!(server.get("committing?alt=media").body, b"one");
    server.get("queued").json_error(404, "notFound");
    server
        .upload("name=after-catalog-timeout", "", b"ok")
        .expect(200);
}

#[test]
fn obj_http_completed_body_waits_for_commit_past_inactivity_deadline() {
    let dir = TestDir::new();
    // Holding the lock for four inactivity timeouts shows the completed body is
    // exempt; 500 ms keeps setup header reads clear of CPU starvation.
    before_short_deadline(&dir, |_| ());
    let server = Server::start(&dir, 1000, 500);
    let database = rusqlite::Connection::open(dir.0.join("catalog.sqlite3")).unwrap();
    database.execute_batch("BEGIN IMMEDIATE").unwrap();
    let mut stream = server.stream();
    stream.write_all(b"POST /upload/storage/v1/b/test-bucket/o?uploadType=media&name=committed&ifGenerationMatch=0 HTTP/1.1\r\nHost: local\r\nContent-Length: 3\r\n\r\nnew").unwrap();
    thread::sleep(Duration::from_secs(2));
    database.execute_batch("ROLLBACK").unwrap();
    Reply::framed(stream).expect(200);
    assert_eq!(server.get("committed?alt=media").body, b"new");
}

#[test]
fn obj_http_queued_precheck_waits_past_body_inactivity_deadline() {
    let dir = TestDir::new();
    // As above: four inactivity timeouts of queueing, and 500 ms for header reads.
    before_short_deadline(&dir, |_| ());
    let server = Server::start(&dir, 1000, 500);
    let database = rusqlite::Connection::open(dir.0.join("catalog.sqlite3")).unwrap();
    database.execute_batch("BEGIN IMMEDIATE").unwrap();
    let mut first = server.stream();
    first.write_all(b"POST /upload/storage/v1/b/test-bucket/o?uploadType=media&name=first HTTP/1.1\r\nHost: local\r\nContent-Length: 3\r\n\r\none").unwrap();
    common::eventually("first upload reached publication", || {
        common::process::blob_count(&dir) != 0
    });
    // Let the first commit take the serialized catalog slot while SQLite is locked.
    thread::sleep(Duration::from_millis(250));
    let mut second = server.stream();
    second.write_all(b"POST /upload/storage/v1/b/test-bucket/o?uploadType=media&name=second HTTP/1.1\r\nHost: local\r\nContent-Length: 3\r\n\r\ntwo").unwrap();
    let waiting = Instant::now();
    thread::sleep(Duration::from_secs(2));
    database.execute_batch("ROLLBACK").unwrap();
    Reply::framed(second).expect(200);
    assert!(waiting.elapsed() >= Duration::from_secs(2));
    Reply::framed(first).expect(200);
    assert_eq!(server.get("first?alt=media").body, b"one");
    assert_eq!(server.get("second?alt=media").body, b"two");
}

#[test]
fn obj_http_additional_upload_waits_for_advisory_check() {
    let dir = TestDir::new();
    let server = Server::start(&dir, 1000, 5000);
    server.bucket();
    let mut uploads = Vec::new();
    for index in 0..8 {
        let mut stream = server.stream();
        stream.write_all(format!("POST /upload/storage/v1/b/test-bucket/o?uploadType=media&name=held-{index} HTTP/1.1\r\nHost: local\r\nContent-Length: 3\r\n\r\n").as_bytes()).unwrap();
        uploads.push(stream);
    }
    common::eventually("all upload bodies admitted", || {
        common::process::staging_count(&dir) >= 8
    });
    let database = rusqlite::Connection::open(dir.0.join("catalog.sqlite3")).unwrap();
    database.execute_batch("BEGIN IMMEDIATE").unwrap();
    uploads[0].write_all(b"one").unwrap();
    thread::sleep(Duration::from_millis(100));
    let reply = thread::scope(|scope| {
        let reply = scope.spawn(|| {
            server.request(
                "POST",
                "/upload/storage/v1/b/missing-bucket/o?uploadType=media&name=excess",
                "",
                b"two",
            )
        });
        database.execute_batch("ROLLBACK").unwrap();
        reply.join().unwrap()
    });
    reply.json_error(404, "notFound");
    Reply::framed(uploads.remove(0)).expect(200);
}

#[test]
fn obj_http_precheck_and_method_alt_reject_before_consuming_body() {
    let dir = TestDir::new();
    // A server that waited for the body would answer only after this 30 s idle deadline,
    // far beyond the bound below, so the bound tolerates a stalled runner.
    let server = Server::start(&dir, 1_000_000, 30_000);
    server.bucket();
    server.upload("name=exists", "", b"old").expect(200);
    for (path, status, reason) in [
        (
            "/upload/storage/v1/b/missing-bucket/o?uploadType=media&name=exists",
            404,
            "notFound",
        ),
        (
            "/upload/storage/v1/b/test-bucket/o?uploadType=media&name=exists&ifGenerationMatch=0",
            412,
            "conditionNotMet",
        ),
        (
            "/upload/storage/v1/b/test-bucket/o?uploadType=media&name=exists&alt=media",
            400,
            "invalidParameter",
        ),
    ] {
        let start = Instant::now();
        server
            .raw(
                format!("POST {path} HTTP/1.1\r\nHost: local\r\nContent-Length: 900000\r\n\r\n")
                    .as_bytes(),
            )
            .json_error(status, reason);
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "response must not wait for the advertised body"
        );
    }
    server
        .request(
            "DELETE",
            "/storage/v1/b/test-bucket/o/exists?alt=media",
            "",
            b"",
        )
        .json_error(400, "invalidParameter");
    assert_eq!(server.get("exists?alt=media").body, b"old");
    assert_eq!(common::process::staging_count(&dir), 0);
}

#[test]
fn obj_http_advisory_failures_precede_chunked_body_errors_regardless_of_timing() {
    let dir = TestDir::new();
    let server = Server::start(&dir, 1000, 2000);
    server.bucket();
    server.upload("name=exists", "", b"old").expect(200);
    let bad_hash = "X-Goog-Hash: md5=AAAAAAAAAAAAAAAAAAAAAA==\r\n";
    server
        .upload("name=exists&ifGenerationMatch=0", bad_hash, b"bad")
        .json_error(412, "conditionNotMet");
    server
        .request(
            "POST",
            "/upload/storage/v1/b/missing-bucket/o?uploadType=media&name=exists",
            bad_hash,
            b"bad",
        )
        .json_error(404, "notFound");
    for delay in [0, 300] {
        for _ in 0..3 {
            let mut stream = server.stream();
            let mut request = b"POST /upload/storage/v1/b/missing-bucket/o?uploadType=media&name=large HTTP/1.1\r\nHost: local\r\nTransfer-Encoding: chunked\r\n\r\n".to_vec();
            let mut body = b"1388\r\n".to_vec();
            body.extend_from_slice(&vec![b'x'; 5000]);
            body.extend_from_slice(b"\r\n0\r\n\r\n");
            if delay == 0 {
                request.extend_from_slice(&body);
                stream.write_all(&request).unwrap();
                Reply::framed(stream).json_error(404, "notFound");
            } else {
                stream.write_all(&request).unwrap();
                Reply::framed(stream.try_clone().unwrap()).json_error(404, "notFound");
                thread::sleep(Duration::from_millis(delay));
                // An early 404 may have closed the connection before this delayed body.
                let _ = stream.write_all(&body);
            }
        }
    }
    assert_eq!(server.get("exists?alt=media").body, b"old");
    assert_eq!(common::process::staging_count(&dir), 0);
}

#[test]
fn obj_http_early_rejections_survive_body_larger_than_socket_buffers() {
    let dir = TestDir::new();
    let server = Server::start(&dir, 1000, 2000);
    server.bucket();
    for (query, status, reason) in [
        ("uploadType=media&name=large", 413, "uploadTooLarge"),
        // Without a multipart Content-Type the body is a media upload and hits the size limit.
        ("uploadType=multipart&name=large", 413, "uploadTooLarge"),
        ("uploadType=media", 400, "required"),
    ] {
        let mut stream = server.stream();
        stream.write_all(format!("POST /upload/storage/v1/b/test-bucket/o?{query} HTTP/1.1\r\nHost: local\r\nContent-Length: 8388608\r\n\r\n").as_bytes()).unwrap();
        let mut writer = stream.try_clone().unwrap();
        // Lingering close discards the rest of the body, so neither the write nor
        // the early response is lost to a reset.
        let sending = thread::spawn(move || writer.write_all(&vec![b'x'; 8 * 1024 * 1024]));
        Reply::framed(stream).json_error(status, reason);
        sending.join().unwrap().unwrap();
    }
}

#[test]
fn obj_http_expect_continue_rejection_skips_the_interim_response() {
    let dir = TestDir::new();
    let server = Server::start(&dir, 1000, 2000);
    server.bucket();
    let mut stream = server.stream();
    stream.write_all(b"POST /upload/storage/v1/b/test-bucket/o?uploadType=media&name=large HTTP/1.1\r\nHost: local\r\nExpect: 100-continue\r\nContent-Length: 8388608\r\n\r\n").unwrap();
    // A rejection before the body is polled answers without 100 Continue, so the
    // client never sends the body; the first response is already the final one.
    Reply::framed(stream).json_error(413, "uploadTooLarge");
    server.get("large").json_error(404, "notFound");
}

#[test]
fn obj_http_sigkill_after_blob_rename_before_commit_and_after_success() {
    let dir = TestDir::new();
    let mut server = Server::start(&dir, 1000, 5000);
    server.bucket();
    let original = server.upload("name=durable", "", b"old").json();
    let database = rusqlite::Connection::open(dir.0.join("catalog.sqlite3")).unwrap();
    // An external reserved lock blocks the catalog transaction after durable blob publication.
    database.execute_batch("BEGIN IMMEDIATE").unwrap();
    let mut upload = server.stream();
    upload.write_all(b"POST /upload/storage/v1/b/test-bucket/o?uploadType=media&name=durable HTTP/1.1\r\nHost: local\r\nContent-Length: 3\r\n\r\nnew").unwrap();
    let count_blobs = || common::process::blob_count(&dir);
    common::eventually("upload reached blob publication before commit", || {
        count_blobs() >= 2
    });
    assert_eq!(
        database
            .query_row(
                "SELECT generation FROM objects WHERE name='durable'",
                [],
                |row| row.get::<_, i64>(0)
            )
            .unwrap()
            .to_string(),
        original["generation"].as_str().unwrap()
    );
    server.child.kill().unwrap();
    assert!(!server.child.wait().unwrap().success());
    drop(upload);
    database.execute_batch("ROLLBACK").unwrap();
    drop(database);
    drop(server);
    let mut server = Server::start(&dir, 1000, 5000);
    assert_eq!(count_blobs(), 1);
    assert_eq!(server.get("durable").json(), original);
    assert_eq!(server.get("durable?alt=media").body, b"old");
    let committed = server.upload("name=durable", "", b"committed").json();
    server.child.kill().unwrap();
    assert!(!server.child.wait().unwrap().success());
    drop(server);
    let server = Server::start(&dir, 1000, 5000);
    assert_eq!(server.get("durable").json(), committed);
    assert_eq!(server.get("durable?alt=media").body, b"committed");
    assert_eq!(count_blobs(), 1);
}

fn resumable_path(server: &Server) -> String {
    let reply = server.request(
        "POST",
        "/upload/storage/v1/b/test-bucket/o?uploadType=resumable&name=durable",
        "Content-Type: application/json\r\n",
        br#"{"contentType":"application/test","metadata":{"source":"initiation"}}"#,
    );
    reply.expect(200);
    reply.headers["location"]
        .strip_prefix("https://advertised.invalid/api")
        .unwrap()
        .to_owned()
}

fn resumable_progress(database: &rusqlite::Connection) -> (u64, String) {
    database
        .query_row("SELECT offset, state FROM resumable_sessions", [], |row| {
            Ok((u64::try_from(row.get::<_, i64>(0)?).unwrap(), row.get(1)?))
        })
        .unwrap()
}

fn resumable_files(
    dir: &TestDir,
    database: &rusqlite::Connection,
) -> (std::path::PathBuf, std::path::PathBuf) {
    let id: String = database
        .query_row("SELECT blob_id FROM resumable_sessions", [], |row| {
            row.get(0)
        })
        .unwrap();
    (
        dir.0.join("staging").join(&id),
        dir.0.join("blobs").join(&id[..2]).join(&id),
    )
}

fn send_resumable_chunk(
    server: &Server,
    path: &str,
    start: u64,
    length: u64,
    total: &str,
    byte: u8,
) -> TcpStream {
    let mut stream = server.stream();
    write!(stream, "PUT {path} HTTP/1.1\r\nHost: local\r\nContent-Length: {length}\r\nContent-Range: bytes {start}-{}/{total}\r\n\r\n", start + length - 1).unwrap();
    let buffer = [byte; 64 * 1024];
    let mut remaining = length;
    while remaining > 0 {
        let n = remaining.min(buffer.len() as u64) as usize;
        // Crash tests kill the server at a checkpoint, possibly before the body
        // ends; callers then assert the response or recovered state.
        if let Err(error) = stream.write_all(&buffer[..n]) {
            assert!(closed_by_server(&error), "{error}");
            break;
        }
        remaining -= n as u64;
    }
    stream
}

fn assert_resumable_complete(server: &Server, dir: &TestDir, resource: &Value) {
    assert_eq!(server.get("durable").json(), *resource);
    let database = rusqlite::Connection::open(dir.0.join("catalog.sqlite3")).unwrap();
    let (offset, state) = resumable_progress(&database);
    assert_eq!(state, "COMPLETE");
    assert_eq!(offset.to_string(), resource["size"].as_str().unwrap());
    let (objects, generation): (i64, i64) = database
        .query_row("SELECT count(*), max(generation) FROM objects", [], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })
        .unwrap();
    assert_eq!(objects, 1);
    assert_eq!(
        generation.to_string(),
        resource["generation"].as_str().unwrap()
    );
    let last: i64 = database
        .query_row("SELECT last_generation FROM object_generation", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(last, generation);
    assert_eq!(common::process::staging_count(dir), 0);
    assert_eq!(
        common::process::blob_count(dir),
        1,
        "only the committed object blob remains"
    );
}

#[test]
fn resumable_sigkill_before_offset_commit_truncates_unacknowledged_tail() {
    let dir = TestDir::new();
    let mut server = Server::start(&dir, 1024 * 1024, 5000);
    server.bucket();
    let path = resumable_path(&server);
    let prefix = 256 * 1024;
    Reply::framed(send_resumable_chunk(&server, &path, 0, prefix, "*", b'a')).expect(308);
    let database = rusqlite::Connection::open(dir.0.join("catalog.sqlite3")).unwrap();
    let (stage, _) = resumable_files(&dir, &database);
    database.execute_batch("BEGIN IMMEDIATE").unwrap();
    let sending = send_resumable_chunk(&server, &path, prefix, prefix, "*", b'x');
    common::eventually(
        "chunk bytes must reach staging before the offset commit",
        || std::fs::metadata(&stage).unwrap().len() > prefix,
    );
    assert_eq!(resumable_progress(&database), (prefix, "ACTIVE".into()));
    server.child.kill().unwrap();
    assert!(!server.child.wait().unwrap().success());
    drop(sending);
    database.execute_batch("ROLLBACK").unwrap();
    drop(server);

    let server = Server::start(&dir, 1024 * 1024, 5000);
    assert_eq!(std::fs::metadata(&stage).unwrap().len(), prefix);
    let status = server.request("PUT", &path, "Content-Range: bytes */*\r\n", b"");
    status.expect(308);
    assert_eq!(status.headers["range"], format!("bytes=0-{}", prefix - 1));
    // The digests were checkpointed with the offset, so the lost tail is not in them.
    let (crc32c, md5) = resumable_progress::RECORDED_DIGESTS;
    assert_eq!(
        resumable_progress::digests(&status),
        (Some(crc32c), Some(md5))
    );
    let final_reply = Reply::framed(send_resumable_chunk(
        &server,
        &path,
        prefix,
        prefix,
        &(prefix * 2).to_string(),
        b'b',
    ));
    final_reply.expect(200);
    let mut expected = vec![b'a'; prefix as usize];
    expected.extend(vec![b'b'; prefix as usize]);
    assert_eq!(server.get("durable?alt=media").body, expected);
    assert_resumable_complete(&server, &dir, &final_reply.json());
}

#[test]
fn resumable_sigkill_after_chunk_acknowledgment_preserves_range_and_bytes() {
    for no_308 in [false, true] {
        let dir = TestDir::new();
        let mut server = Server::start(&dir, 1024 * 1024, 5000);
        server.bucket();
        let path = resumable_path(&server);
        let prefix = vec![b'a'; 256 * 1024];
        let headers = format!(
            "Content-Range: bytes 0-{}/*\r\n{}",
            prefix.len() - 1,
            if no_308 {
                "X-GUploader-No-308: yes\r\n"
            } else {
                ""
            }
        );
        let acknowledged = server.request("PUT", &path, &headers, &prefix);
        assert_eq!(acknowledged.status, if no_308 { 200 } else { 308 });
        if no_308 {
            assert_eq!(acknowledged.headers["x-http-status-code-override"], "308");
        }
        assert!(acknowledged.body.is_empty());
        let (crc32c, md5) = resumable_progress::RECORDED_DIGESTS;
        assert_eq!(
            resumable_progress::digests(&acknowledged),
            (Some(crc32c), Some(md5))
        );
        server.child.kill().unwrap();
        assert!(!server.child.wait().unwrap().success());
        drop(server);

        let server = Server::start(&dir, 1024 * 1024, 5000);
        let status = server.request("PUT", &path, "Content-Range: bytes */*\r\n", b"");
        status.expect(308);
        assert_eq!(status.headers["range"], acknowledged.headers["range"]);
        // A restart resumes the checkpointed digests without rereading the staged bytes.
        assert_eq!(
            resumable_progress::digests(&status),
            resumable_progress::digests(&acknowledged)
        );
        let total = prefix.len() + 4;
        let final_reply = server.request(
            "PUT",
            &path,
            &format!(
                "Content-Range: bytes {}-{}/{total}\r\n",
                prefix.len(),
                total - 1
            ),
            b"tail",
        );
        final_reply.expect(200);
        let mut expected = prefix;
        expected.extend_from_slice(b"tail");
        assert_eq!(server.get("durable?alt=media").body, expected);
        assert_resumable_complete(&server, &dir, &final_reply.json());
    }
}

#[test]
fn resumable_sigkill_after_final_checkpoint_restores_active_staging() {
    assert_resumable_precommit_recovery(false);
}

#[test]
fn resumable_sigkill_after_final_rename_restores_staging_and_preserves_old_object() {
    assert_resumable_precommit_recovery(true);
}

/// Whether one attempt of [`resumable_precommit_attempt`] caught the window it kills the server
/// in.
#[derive(PartialEq)]
enum PrecommitWindow {
    Caught,
    Missed,
}

/// Completion reads the staged file back for its CRC32C alone before it renames the blob and
/// publishes, a few milliseconds for a 64 MiB prefix. A test thread that a busy runner stalls
/// for longer misses that window, so a miss retries with a fresh server instead of failing the
/// test; every other unexpected state still fails it.
fn assert_resumable_precommit_recovery(after_rename: bool) {
    const ATTEMPTS: usize = 5;
    for _ in 0..ATTEMPTS {
        if resumable_precommit_attempt(after_rename) == PrecommitWindow::Caught {
            return;
        }
    }
    panic!("missed the final checkpoint-to-publication window {ATTEMPTS} times");
}

fn resumable_precommit_attempt(after_rename: bool) -> PrecommitWindow {
    let dir = TestDir::new();
    let prefix = 64 * 1024 * 1024;
    let total = prefix + 4;
    let mut server = Server::start(&dir, total, 5000);
    server.bucket();
    let original = server.upload("name=durable", "", b"old").json();
    let path = resumable_path(&server);
    Reply::framed(send_resumable_chunk(&server, &path, 0, prefix, "*", b'a')).expect(308);
    let database = rusqlite::Connection::open(dir.0.join("catalog.sqlite3")).unwrap();
    let (stage, blob) = resumable_files(&dir, &database);
    let sending = send_resumable_chunk(&server, &path, prefix, 4, &total.to_string(), b'b');
    common::input_fixtures::eventually_promptly(
        "final chunk must checkpoint before its read-back and publication",
        || resumable_progress(&database).0 == total,
    );
    database.execute_batch("BEGIN IMMEDIATE").unwrap();
    let progress = resumable_progress(&database);
    if progress == (total, "COMPLETE".into()) {
        database.execute_batch("ROLLBACK").unwrap();
        return PrecommitWindow::Missed;
    }
    assert_eq!(progress, (total, "ACTIVE".into()));
    if after_rename {
        common::eventually(
            "final blob rename must precede the blocked Object/COMPLETE commit",
            || blob.is_file(),
        );
        assert!(!stage.exists());
    }
    let generation: i64 = database
        .query_row(
            "SELECT generation FROM objects WHERE name='durable'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(
        generation.to_string(),
        original["generation"].as_str().unwrap()
    );
    server.child.kill().unwrap();
    assert!(!server.child.wait().unwrap().success());
    if !after_rename {
        if blob.is_file() && !stage.exists() {
            database.execute_batch("ROLLBACK").unwrap();
            return PrecommitWindow::Missed;
        }
        assert!(stage.is_file() && !blob.exists());
    }
    drop(sending);
    database.execute_batch("ROLLBACK").unwrap();
    drop(server);

    let server = Server::start(&dir, total, 5000);
    assert_eq!(resumable_progress(&database), (total, "ACTIVE".into()));
    assert_eq!(std::fs::metadata(&stage).unwrap().len(), total);
    assert!(
        !blob.exists(),
        "uncommitted blob must be restored to staging"
    );
    assert_eq!(server.get("durable").json(), original);
    assert_eq!(server.get("durable?alt=media").body, b"old");
    let status = server.request("PUT", &path, "Content-Range: bytes */*\r\n", b"");
    status.expect(308);
    assert_eq!(status.headers["range"], format!("bytes=0-{}", total - 1));
    let completed = Reply::framed(send_resumable_chunk(
        &server,
        &path,
        prefix,
        4,
        &total.to_string(),
        b'b',
    ));
    completed.expect(200);
    let resource = completed.json();
    assert_ne!(resource["generation"], original["generation"]);
    let bytes = server.get("durable?alt=media").body;
    assert_eq!(bytes.len() as u64, total);
    assert!(bytes[..prefix as usize].iter().all(|byte| *byte == b'a'));
    assert_eq!(&bytes[prefix as usize..], b"bbbb");
    let repeated = server.request("PUT", &path, "Content-Range: bytes */*\r\n", b"");
    repeated.expect(200);
    assert_eq!(repeated.json(), resource);
    assert_resumable_complete(&server, &dir, &resource);
    PrecommitWindow::Caught
}

#[test]
fn resumable_sigkill_after_final_commit_preserves_object_and_completion_snapshot() {
    let dir = TestDir::new();
    let mut server = Server::start(&dir, 1000, 5000);
    server.bucket();
    let path = resumable_path(&server);
    let headers = "Content-Range: bytes 0-4/5\r\nX-Goog-Meta-final: committed\r\n";
    let completed = server.request("PUT", &path, headers, b"exact");
    completed.expect(200);
    let resource = completed.json();
    assert_eq!(
        resource["metadata"],
        json!({"source":"initiation", "final":"committed"})
    );
    server.child.kill().unwrap();
    assert!(!server.child.wait().unwrap().success());
    drop(server);

    let server = Server::start(&dir, 1000, 5000);
    assert_eq!(server.get("durable?alt=media").body, b"exact");
    let status = server.request("PUT", &path, "Content-Range: bytes */5\r\n", b"");
    status.expect(200);
    assert!(!status.headers.contains_key("x-http-status-code-override"));
    assert_eq!(status.json(), resource);
    let repeated = server.request("PUT", &path, headers, b"exact");
    repeated.expect(200);
    assert_eq!(repeated.json(), resource);
    assert_resumable_complete(&server, &dir, &resource);
}

declare_server!();
