//! Injected storage failures and crash snapshots on every durable write path.
//!
//! Each case arms one fault at a durable step boundary, drives the write through the HTTP
//! router and checks what the client sees and what remains on disk: a failed write never
//! publishes, the previous object stays readable, and staging and blob files do not leak.
//! Crash cases snapshot the data directory at a boundary and reopen the snapshot, which is
//! the state a process abort at that boundary leaves for startup recovery. Power-loss cases
//! keep only what the write path synced, so they also fail when an fsync goes missing.

use super::*;
use crate::storage::catalog::fault::Crash;
use crate::storage::catalog::fault::{Fault, MID_WRITE_BODY_BYTES, Step};
use crate::storage::test_fixtures::{PERMISSIVE, live, read_all as read_body};
use crate::test_support::{StoredObjects, UploadCleanup, blob_count, eventually_async};
use std::{io::ErrorKind, path::Path};

const CORRUPT: &str =
    "Object storage is unavailable: stored data is corrupt; restore a valid data directory";

fn io_message(kind: ErrorKind) -> String {
    // These faults fill a disk data directory, so only the disk remedy may appear.
    if kind == ErrorKind::StorageFull {
        return concat!(
            "Storage capacity exhausted; free space in the data directory, where data kept by ",
            "soft delete uses space until it expires (set softDeletePolicy.retentionDurationSeconds ",
            "to 0 on buckets that retain deletions), then retry with generation preconditions"
        )
        .into();
    }
    format!(
        "Object storage is unavailable: storage I/O error ({kind}); check data directory permissions and available disk space"
    )
}

/// The client-visible outcome a fault must produce.
enum Expect {
    /// 503 backendError with exactly this message.
    Message(String),
    /// 503 backendError; the message is the generic backend text.
    Backend,
}

fn expect_for(fault: &Fault) -> Expect {
    match fault {
        Fault::Block { .. } => Expect::Backend,
        Fault::Io(kind) => Expect::Message(io_message(*kind)),
        Fault::Corrupt => Expect::Message(CORRUPT.into()),
        Fault::Busy | Fault::RollBack | Fault::Panic | Fault::Snapshot(_) => Expect::Backend,
        #[cfg(unix)]
        Fault::PowerLoss(_) => Expect::Backend,
    }
}

#[track_caller]
fn assert_backend_failure(reply: &Reply, expect: &Expect, case: &str) {
    reply.error(503, "backendError");
    let message = reply.json()["error"]["message"]
        .as_str()
        .unwrap()
        .to_owned();
    match expect {
        Expect::Message(expected) => assert_eq!(&message, expected, "{case}"),
        Expect::Backend => assert!(
            message.starts_with("Object storage is unavailable: "),
            "{case}: {message}"
        ),
    }
}

fn staged(dir: &Path) -> Vec<String> {
    let mut names: Vec<_> = std::fs::read_dir(dir.join("staging"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

fn count(dir: &Path, sql: &str) -> usize {
    let connection = rusqlite::Connection::open(dir.join("catalog.sqlite3")).unwrap();
    let count: i64 = connection.query_row(sql, [], |row| row.get(0)).unwrap();
    usize::try_from(count).unwrap()
}

/// Staged bodies that no active upload session or derived transfer owns.
fn unowned_staging(dir: &Path) -> Vec<String> {
    let connection = rusqlite::Connection::open(dir.join("catalog.sqlite3")).unwrap();
    staged(dir)
        .into_iter()
        .filter(|name| {
            !connection
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM resumable_sessions WHERE blob_id = ?1 AND state = 'ACTIVE') OR EXISTS(SELECT 1 FROM derived_transfers WHERE id = ?1) OR EXISTS(SELECT 1 FROM derived_inputs WHERE blob_id = ?1)",
                    [name],
                    |row| row.get::<_, bool>(0),
                )
                .unwrap()
        })
        .collect()
}

/// No unowned staged body and no blob without a live row or a journaled deletion.
#[track_caller]
fn assert_no_leaks(dir: &Path, case: &str) {
    assert_eq!(
        unowned_staging(dir),
        Vec::<String>::new(),
        "{case}: staging leaked"
    );
    let referenced = count(dir, "SELECT count(*) FROM objects")
        + count(dir, "SELECT count(*) FROM pending_blob_deletions");
    assert_eq!(blob_count(dir), referenced, "{case}: blob leaked");
}

impl Harness {
    async fn media(&self, name: &str, body: &[u8]) -> Reply {
        self.request(
            "POST",
            &format!("/upload/storage/v1/b/bucket/o?uploadType=media&name={name}"),
            "",
            body,
        )
        .await
    }

    async fn multipart(&self, name: &str, body: &[u8]) -> Reply {
        let mut payload = format!(
            "--b\r\nContent-Type: application/json\r\n\r\n{{\"name\":\"{name}\"}}\r\n--b\r\nContent-Type: application/octet-stream\r\n\r\n"
        )
        .into_bytes();
        payload.extend_from_slice(body);
        payload.extend_from_slice(b"\r\n--b--\r\n");
        self.request(
            "POST",
            "/upload/storage/v1/b/bucket/o?uploadType=multipart",
            "Content-Type: multipart/related; boundary=b\r\n",
            &payload,
        )
        .await
    }

    async fn media_bytes(&self, name: &str) -> Reply {
        self.request(
            "GET",
            &format!("/storage/v1/b/bucket/o/{name}?alt=media"),
            "",
            b"",
        )
        .await
    }

    async fn resource(&self, name: &str) -> Reply {
        self.request("GET", &format!("/storage/v1/b/bucket/o/{name}"), "", b"")
            .await
    }

    fn inject(&self, step: Step, skip: usize, fault: Fault) {
        self.state.catalog.inject(step, skip, fault);
    }

    #[track_caller]
    fn assert_fired(&self, case: &str) {
        assert_eq!(
            self.state.catalog.pending_faults(),
            0,
            "{case}: the write never reached the armed step"
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cleanup_waits_for_owned_work_before_its_first_journal_entry() {
    let h = Harness::start(1024 * 1024, Permissive, None).await;
    assert_eq!(h.media("target", b"old").await.status, 200);
    let before = StoredObjects::read(&h.dir.0);
    let (entered, waiting) = tokio::sync::oneshot::channel();
    let (release, released) = std::sync::mpsc::channel();
    h.inject(
        Step::DiscardProbe,
        0,
        Fault::Block {
            entered: Arc::new(std::sync::Mutex::new(Some(entered))),
            release: Arc::new(std::sync::Mutex::new(released)),
        },
    );
    let mut stream = TcpStream::connect(&h.address).await.unwrap();
    stream.write_all(b"POST /upload/storage/v1/b/bucket/o?uploadType=media&name=target HTTP/1.1\r\nHost: local\r\nContent-Length: 100\r\nConnection: close\r\n\r\npartial").await.unwrap();
    stream.shutdown().await.unwrap();
    drop(stream);
    tokio::time::timeout(Duration::from_secs(3), waiting)
        .await
        .unwrap()
        .unwrap();
    let observed = UploadCleanup::observe(&h.dir.0, h.state.catalog.active_uploads());
    assert_eq!(observed.staging, 0);
    assert_eq!(observed.blobs, observed.objects);
    assert_eq!(observed.pending, 0);
    assert_eq!(observed.derived, 0);
    assert!(observed.active > 0);
    assert!(
        !observed.is_complete(),
        "owned cleanup is still blocked: {observed:?}"
    );
    release.send(()).unwrap();
    eventually_async("owned upload cleanup to complete", || async {
        UploadCleanup::observe(&h.dir.0, h.state.catalog.active_uploads()).is_complete()
    })
    .await;
    assert_eq!(StoredObjects::read(&h.dir.0), before);
    h.stop().await;
}

/// Faults at every step of a single-request upload, from the first body write to the
/// publication commit. Each one fails the request, keeps the previous generation and
/// leaves no staged or orphaned file.
fn upload_failures() -> Vec<(&'static str, Step, usize, Fault)> {
    vec![
        (
            "first body write",
            Step::BodyWrite,
            0,
            Fault::Io(ErrorKind::Other),
        ),
        (
            "mid-body write, disk full",
            Step::BodyWrite,
            2,
            Fault::Io(ErrorKind::StorageFull),
        ),
        (
            "final tail write, disk full",
            Step::BodyFlush,
            0,
            Fault::Io(ErrorKind::StorageFull),
        ),
        ("file fsync", Step::BodySync, 0, Fault::Io(ErrorKind::Other)),
        (
            "rename",
            Step::BeforePublish,
            0,
            Fault::Io(ErrorKind::PermissionDenied),
        ),
        (
            "after rename",
            Step::AfterPublish,
            0,
            Fault::Io(ErrorKind::Other),
        ),
        ("commit, busy", Step::BeforeCommit, 0, Fault::Busy),
        ("commit, corrupt", Step::BeforeCommit, 0, Fault::Corrupt),
        (
            "commit, disk full",
            Step::BeforeCommit,
            0,
            Fault::Io(ErrorKind::StorageFull),
        ),
    ]
}

#[tokio::test]
async fn single_request_upload_failures_never_publish_and_keep_the_previous_object() {
    let h = Harness::start(1024 * 1024, Permissive, None).await;
    let original = h.media("target", b"old").await;
    assert_eq!(original.status, 200);
    let original = original.json();
    let body = vec![b'n'; MID_WRITE_BODY_BYTES];
    for multipart in [false, true] {
        for (case, step, skip, fault) in upload_failures() {
            let case = format!("{case} (multipart: {multipart})");
            let expect = expect_for(&fault);
            h.inject(step, skip, fault);
            let reply = if multipart {
                h.multipart("target", &body).await
            } else {
                h.media("target", &body).await
            };
            assert_backend_failure(&reply, &expect, &case);
            h.assert_fired(&case);
            assert_eq!(h.resource("target").await.json(), original, "{case}");
            assert_eq!(h.media_bytes("target").await.body, b"old", "{case}");
            assert_no_leaks(&h.dir.0, &case);
        }
    }
    // The same request succeeds once the fault is gone.
    let replaced = h.media("target", &body).await;
    assert_eq!(replaced.status, 200);
    assert_eq!(h.media_bytes("target").await.body, body);
    assert_no_leaks(&h.dir.0, "after the fault is gone");
    h.stop().await;
}

/// A body larger than the write-behind window is synced before its end. A failure of that
/// sync fails the request like any other body write, in a single request and in a
/// resumable chunk.
#[tokio::test]
async fn a_failed_write_behind_sync_never_publishes_and_keeps_the_previous_object() {
    let h = Harness::start(16 * 1024 * 1024, Permissive, None).await;
    let original = h.media("target", b"old").await;
    assert_eq!(original.status, 200);
    let original = original.json();
    let body = vec![b'n'; 9 * 1024 * 1024];
    let fault = Fault::Io(ErrorKind::Other);
    let expect = expect_for(&fault);
    h.inject(Step::BodyWriteBehind, 0, fault);
    let reply = h.media("target", &body).await;
    assert_backend_failure(&reply, &expect, "single request");
    h.assert_fired("single request");
    assert_eq!(h.resource("target").await.json(), original);
    assert_eq!(h.media_bytes("target").await.body, b"old");
    assert_no_leaks(&h.dir.0, "single request");

    let replaced = h.media("target", &body).await;
    assert_eq!(replaced.status, 200);
    assert_eq!(h.media_bytes("target").await.body, body);
    assert_no_leaks(&h.dir.0, "after the fault is gone");
    h.stop().await;
}

#[cfg(unix)]
#[tokio::test]
async fn a_crash_before_final_sync_keeps_only_synced_windows_after_power_loss() {
    let h = Harness::start(16 * 1024 * 1024, Permissive, None).await;
    let body = vec![b'x'; 9 * 1024 * 1024 + 1];
    for crash in Crash::ALL {
        let snapshot = TestDir::new();
        h.inject(Step::BodySync, 0, crash.fault(snapshot.0.clone()));
        assert_eq!(h.media("target", &body).await.status, 200);
        h.assert_fired("before final sync");
        let files = staged(&snapshot.0);
        let [name] = files.as_slice() else {
            panic!("expected one staged body: {files:?}")
        };
        let length = std::fs::metadata(snapshot.0.join("staging").join(name))
            .unwrap()
            .len();
        let expected = match crash {
            Crash::Abort => body.len() as u64,
            Crash::PowerLoss => 8 * 1024 * 1024,
        };
        assert_eq!(length, expected, "{crash:?}");
        assert_recovers(&snapshot.0, "target", None, "before final sync").await;
        assert_eq!(
            h.request("DELETE", "/storage/v1/b/bucket/o/target", "", b"")
                .await
                .status,
            204
        );
    }
    h.stop().await;
}

/// A commit that succeeded but reported an error is ambiguous. Cleanup must probe the
/// committed reference instead of deleting the live blob as though the write failed.
#[tokio::test]
async fn ambiguous_upload_commit_error_keeps_the_committed_object_readable() {
    let h = Harness::start(1024 * 1024, Permissive, None).await;
    assert_eq!(h.media("target", b"old").await.status, 200);
    h.inject(Step::AfterCommit, 0, Fault::Io(ErrorKind::Other));
    let reply = h.media("target", b"committed").await;
    assert_backend_failure(
        &reply,
        &Expect::Message(io_message(ErrorKind::Other)),
        "after commit",
    );
    h.assert_fired("after commit");
    assert_eq!(h.media_bytes("target").await.body, b"committed");
    assert_eq!(staged(&h.dir.0), Vec::<String>::new());
    assert_eq!(count(&h.dir.0, "SELECT count(*) FROM objects"), 1);
    h.stop().await;
}

async fn read_all(catalog: &Catalog, name: &str) -> Option<Vec<u8>> {
    let (_, mut reader) = match catalog
        .open_object(live("bucket", name), Default::default(), PERMISSIVE)
        .await
    {
        Ok(opened) => opened,
        Err(crate::object::ObjectError::ObjectNotFound) => return None,
        Err(error) => panic!("{name}: {error}"),
    };
    Some(read_body(&mut reader).await)
}

/// Reopens a crash snapshot, which runs startup recovery, and checks that it holds
/// exactly `expected` for `name` and no staged or unreferenced file.
async fn assert_recovers(snapshot: &Path, name: &str, expected: Option<&[u8]>, case: &str) {
    assert_recovers_objects(snapshot, &[(name, expected)], case).await;
}

/// [`assert_recovers`] for several objects of one snapshot.
async fn assert_recovers_objects(snapshot: &Path, objects: &[(&str, Option<&[u8]>)], case: &str) {
    let catalog = Catalog::open(snapshot)
        .await
        .unwrap_or_else(|error| panic!("{case}: recovery failed: {error}"));
    for (name, expected) in objects {
        assert_eq!(
            read_all(&catalog, name).await.as_deref(),
            *expected,
            "{case}: {name}"
        );
    }
    catalog.close().await.unwrap();
    assert_no_leaks(snapshot, case);
}

#[tokio::test]
async fn upload_crash_at_each_durable_step_recovers_the_old_or_new_object() {
    upload_crash_recovery(Crash::Abort).await;
}

#[cfg(unix)]
#[tokio::test]
async fn upload_power_loss_at_each_durable_step_keeps_the_old_or_new_object() {
    upload_crash_recovery(Crash::PowerLoss).await;
}

async fn upload_crash_recovery(crash: Crash) {
    let crashes = TestDir::new();
    let h = Harness::start(16 * 1024 * 1024, Permissive, None).await;
    assert_eq!(h.media("target", b"old").await.status, 200);
    let small = vec![b'n'; MID_WRITE_BODY_BYTES];
    let large = vec![b'n'; 9 * 1024 * 1024 + 1];
    for (index, (case, step, skip, new)) in [
        ("second full batch", Step::BodyWrite, 1, false),
        ("full write-behind window", Step::BodyWriteBehind, 0, false),
        ("buffered tail before flush", Step::BodyFlush, 0, false),
        ("staged body written, not synced", Step::BodySync, 0, false),
        ("staged body durable", Step::BeforePublish, 0, false),
        ("blob renamed, no catalog row", Step::AfterPublish, 0, false),
        ("publication transaction open", Step::BeforeCommit, 0, false),
        (
            "committed, old blob not reclaimed",
            Step::AfterCommit,
            0,
            true,
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let body = if step == Step::BodyWriteBehind {
            &large
        } else {
            &small
        };
        let snapshot = crashes.0.join(index.to_string());
        h.inject(step, skip, crash.fault(snapshot.clone()));
        assert_eq!(h.media("target", body).await.status, 200, "{case}");
        h.assert_fired(case);
        let expected: &[u8] = if new { body } else { b"old" };
        assert_recovers(&snapshot, "target", Some(expected), case).await;
        assert_eq!(h.media("target", b"old").await.status, 200);
    }
    h.stop().await;
}

/// Uploads a first chunk of a resumable session and returns its path.
async fn resumable_prefix(h: &Harness, name: &str, chunk: &[u8]) -> String {
    let init = h.initiate(&format!("name={name}"), "", b"").await;
    assert_eq!(init.status, 200);
    let path = h.path(&init);
    let range = format!("Content-Range: bytes 0-{}/*\r\n", chunk.len() - 1);
    assert_eq!(h.request("PUT", &path, &range, chunk).await.status, 308);
    path
}

async fn assert_prefix(h: &Harness, path: &str, length: usize, case: &str) {
    let status = h
        .request("PUT", path, "Content-Range: bytes */*\r\n", b"")
        .await;
    assert_eq!(status.status, 308, "{case}");
    assert_eq!(
        status.headers["range"],
        format!("bytes=0-{}", length - 1),
        "{case}"
    );
}

#[tokio::test]
async fn resumable_terminal_commit_failure_preserves_the_acknowledged_prefix() {
    let h = Harness::start(1024 * 1024, Permissive, None).await;
    let chunk = vec![b'a'; 256 * 1024];
    let path = resumable_prefix(&h, "poison", &chunk).await;
    h.inject(Step::SessionFailureCommit, 0, Fault::Io(ErrorKind::Other));
    let reply = h
        .request("PUT", &path, "Content-Range: invalid\r\n", b"")
        .await;
    assert_backend_failure(
        &reply,
        &Expect::Message(io_message(ErrorKind::Other)),
        "terminal commit",
    );
    h.assert_fired("terminal commit");
    assert_prefix(&h, &path, chunk.len(), "terminal commit").await;
    h.stop().await;
}

#[cfg(unix)]
#[tokio::test]
async fn resumable_terminal_error_survives_crash_and_power_loss() {
    let crashes = TestDir::new();
    let h = Harness::start(1024 * 1024, Permissive, None).await;
    let chunk = vec![b'a'; 256 * 1024];
    for &crash in Crash::ALL {
        for (step, committed) in [
            (Step::SessionFailureCommit, false),
            (Step::SessionFailureCommitted, true),
        ] {
            let path = resumable_prefix(&h, "poison", &chunk).await;
            let id = path.split("upload_id=").nth(1).unwrap();
            let blob = session_blob(&h, &path).await;
            let case = format!("{step:?}-{crash:?}");
            let snapshot = crashes.0.join(&case);
            h.inject(step, 0, crash.fault(snapshot.clone()));
            assert_eq!(
                h.request("PUT", &path, "Content-Range: invalid\r\n", b"")
                    .await
                    .status,
                400,
                "{case}"
            );
            h.assert_fired(&case);
            let recovered = Catalog::open_with_clock(&snapshot, h.clock.clone())
                .await
                .unwrap();
            let session = recovered.resumable_session(id, "bucket").await;
            if committed {
                assert_eq!(
                    session.unwrap_err(),
                    crate::storage::ResumableError::InvalidContentRange,
                    "{case}"
                );
                assert!(!snapshot.join("staging").join(&blob).exists(), "{case}");
                assert_eq!(
                    count(&snapshot, "SELECT count(*) FROM pending_blob_deletions"),
                    0,
                    "{case}"
                );
            } else {
                assert_eq!(session.unwrap().offset, chunk.len() as u64, "{case}");
                assert_resumable_prefix(&snapshot, &blob, &chunk, &case);
            }
            assert_eq!(read_all(&recovered, "poison").await, None, "{case}");
            recovered.close().await.unwrap();
        }
    }
    h.stop().await;
}

/// A final request on the XML session URI of a JSON-initiated session whose malformed declared
/// MD5 ends the session with a refusal the session keeps.
const XML_REFUSED_FINAL: &str = "Content-Range: bytes */262144\r\nx-goog-hash: md5=!\r\n";

/// The kept refusal commits with the cancellation of the session. A crash or power loss before
/// the commit leaves the session open with its prefix; one after it leaves the refusal, which
/// is the answer later PUTs on the XML session URI repeat.
#[cfg(unix)]
#[tokio::test]
async fn xml_session_refusal_survives_crash_and_power_loss() {
    let crashes = TestDir::new();
    let h = Harness::start(1024 * 1024, Permissive, None).await;
    let chunk = vec![b'a'; 256 * 1024];
    for &crash in Crash::ALL {
        for (step, committed) in [
            (Step::SessionFailureCommit, false),
            (Step::SessionFailureCommitted, true),
        ] {
            let path = resumable_prefix(&h, "poison", &chunk).await;
            let id = path.split("upload_id=").nth(1).unwrap();
            let xml = format!("/bucket/poison?upload_id={id}");
            let blob = session_blob(&h, &path).await;
            let case = format!("xml-{step:?}-{crash:?}");
            let snapshot = crashes.0.join(&case);
            h.inject(step, 0, crash.fault(snapshot.clone()));
            let refused = h.request("PUT", &xml, XML_REFUSED_FINAL, b"").await;
            assert_eq!(refused.status, 400, "{case}");
            h.assert_fired(&case);
            let repeated = h.request("PUT", &xml, "", b"").await;
            assert_eq!(
                (repeated.status, &repeated.body),
                (400, &refused.body),
                "{case}"
            );
            let kept = h
                .state
                .catalog
                .resumable_session(id, "bucket")
                .await
                .unwrap_err();
            assert!(
                matches!(kept, crate::storage::ResumableError::Refused(_)),
                "{case}"
            );
            let recovered = Catalog::open_with_clock(&snapshot, h.clock.clone())
                .await
                .unwrap();
            let session = recovered.resumable_session(id, "bucket").await;
            if committed {
                assert_eq!(session.unwrap_err(), kept, "{case}");
                assert!(!snapshot.join("staging").join(&blob).exists(), "{case}");
                assert_eq!(
                    count(&snapshot, "SELECT count(*) FROM pending_blob_deletions"),
                    0,
                    "{case}"
                );
            } else {
                assert_eq!(session.unwrap().offset, chunk.len() as u64, "{case}");
                assert_resumable_prefix(&snapshot, &blob, &chunk, &case);
            }
            assert_eq!(read_all(&recovered, "poison").await, None, "{case}");
            recovered.close().await.unwrap();
        }
    }
    h.stop().await;
}

/// A failed commit of the kept refusal leaves the session open with its prefix and answers as
/// unavailable, so the refused request can be retried; the retry ends the session with it.
#[tokio::test]
async fn xml_session_refusal_commit_failure_preserves_the_acknowledged_prefix() {
    let h = Harness::start(1024 * 1024, Permissive, None).await;
    let chunk = vec![b'a'; 256 * 1024];
    let path = resumable_prefix(&h, "poison", &chunk).await;
    let id = path.split("upload_id=").nth(1).unwrap();
    let xml = format!("/bucket/poison?upload_id={id}");
    h.inject(Step::SessionFailureCommit, 0, Fault::Io(ErrorKind::Other));
    let reply = h.request("PUT", &xml, XML_REFUSED_FINAL, b"").await;
    assert_eq!(reply.status, 503);
    let body = String::from_utf8_lossy(&reply.body);
    assert!(body.contains("<Code>ServiceUnavailable</Code>"), "{body}");
    h.assert_fired("refusal commit");
    assert_prefix(&h, &path, chunk.len(), "refusal commit").await;
    let refused = h.request("PUT", &xml, XML_REFUSED_FINAL, b"").await;
    assert_eq!(refused.status, 400);
    let repeated = h.request("PUT", &xml, "", b"").await;
    assert_eq!((repeated.status, repeated.body), (400, refused.body));
    assert_eq!(read_all(&h.state.catalog, "poison").await, None);
    h.stop().await;
}

#[tokio::test]
async fn resumable_chunk_and_finalization_failures_keep_the_acknowledged_prefix() {
    let h = Harness::start(4 * 1024 * 1024, Permissive, None).await;
    let chunk = vec![b'a'; 256 * 1024];
    let path = resumable_prefix(&h, "resumable", &chunk).await;
    let id = path.split("upload_id=").nth(1).unwrap();
    let session = h
        .state
        .catalog
        .resumable_session(id, "bucket")
        .await
        .unwrap();
    let stage = session.blob_id.staging_path(&h.dir.0);
    let next_body = vec![b'x'; MID_WRITE_BODY_BYTES.next_multiple_of(256 * 1024)];
    let next = format!(
        "Content-Range: bytes 262144-{}/*\r\n",
        chunk.len() + next_body.len() - 1
    );
    for (case, step, skip, fault) in [
        (
            "first chunk write, disk full",
            Step::BodyWrite,
            0,
            Fault::Io(ErrorKind::StorageFull),
        ),
        (
            "mid-chunk write",
            Step::BodyWrite,
            2,
            Fault::Io(ErrorKind::Other),
        ),
        (
            "final tail write, disk full",
            Step::BodyFlush,
            0,
            Fault::Io(ErrorKind::StorageFull),
        ),
        (
            "chunk fsync",
            Step::BodySync,
            0,
            Fault::Io(ErrorKind::Other),
        ),
    ] {
        let expect = expect_for(&fault);
        h.inject(step, skip, fault);
        let reply = h.request("PUT", &path, &next, &next_body).await;
        assert_backend_failure(&reply, &expect, case);
        h.assert_fired(case);
        assert_prefix(&h, &path, chunk.len(), case).await;
        assert_eq!(
            std::fs::metadata(&stage).unwrap().len(),
            256 * 1024,
            "{case}"
        );
    }
    let last = "Content-Range: bytes 262144-262147/262148\r\n";
    for (case, step, fault) in [
        (
            "final chunk write, disk full",
            Step::BodyWrite,
            Fault::Io(ErrorKind::StorageFull),
        ),
        (
            "rename",
            Step::BeforePublish,
            Fault::Io(ErrorKind::PermissionDenied),
        ),
        (
            "after rename",
            Step::AfterPublish,
            Fault::Io(ErrorKind::Other),
        ),
        ("commit, busy", Step::BeforeCommit, Fault::Busy),
        ("commit, corrupt", Step::BeforeCommit, Fault::Corrupt),
        (
            "commit, disk full",
            Step::BeforeCommit,
            Fault::Io(ErrorKind::StorageFull),
        ),
    ] {
        let expect = expect_for(&fault);
        h.inject(step, 0, fault);
        let catalog_io = crate::storage::catalog::fault::catalog_thread_io(&h.dir.0);
        let reply = h.request("PUT", &path, last, b"tail").await;
        assert_backend_failure(&reply, &expect, case);
        h.assert_fired(case);
        assert_eq!(
            crate::storage::catalog::fault::catalog_thread_io(&h.dir.0),
            catalog_io,
            "{case}"
        );
        assert_eq!(h.resource("resumable").await.status, 404, "{case}");
        // The final bytes were checkpointed before publication failed, or discarded
        // with the failed write; either way the acknowledged range stays readable.
        let status = h
            .request("PUT", &path, "Content-Range: bytes */*\r\n", b"")
            .await;
        assert_eq!(status.status, 308, "{case}");
        assert!(
            stage.is_file(),
            "{case}: staging must be restored for a retry"
        );
        assert_eq!(count(&h.dir.0, "SELECT count(*) FROM objects"), 0, "{case}");
        assert_eq!(blob_count(&h.dir.0), 0, "{case}: blob leaked");
    }
    // An error reported after the commit resolves to the stored completion.
    h.inject(Step::AfterCommit, 0, Fault::Io(ErrorKind::Other));
    let completed = h.request("PUT", &path, last, b"tail").await;
    h.assert_fired("after commit");
    assert_eq!(completed.status, 200);
    let mut expected = chunk.clone();
    expected.extend_from_slice(b"tail");
    assert_eq!(h.media_bytes("resumable").await.body, expected);
    assert_eq!(h.resource("resumable").await.json(), completed.json());
    h.stop().await;
}

/// Sends the rest of the object after a 256 KiB prefix as an open-ended chunked final
/// request (`bytes 262144-*/*`), whose length the server learns only at EOF.
async fn put_open_tail(h: &Harness, path: &str, tail: &[u8]) -> Reply {
    let mut stream = TcpStream::connect(&h.address).await.unwrap();
    let mut request = format!(
        "PUT {path} HTTP/1.1\r\nHost: local\r\nTransfer-Encoding: chunked\r\nContent-Range: bytes 262144-*/*\r\n\r\n{:x}\r\n",
        tail.len()
    )
    .into_bytes();
    request.extend_from_slice(tail);
    request.extend_from_slice(b"\r\n0\r\n\r\n");
    stream.write_all(&request).await.unwrap();
    Harness::read_response(stream).await
}

#[tokio::test]
async fn open_ended_final_chunk_failures_keep_the_acknowledged_prefix() {
    let h = Harness::start(4 * 1024 * 1024, Permissive, None).await;
    let chunk = vec![b'a'; 256 * 1024];
    let path = resumable_prefix(&h, "open", &chunk).await;
    for (case, step, fault) in [
        (
            "open tail write, disk full",
            Step::BodyWrite,
            Fault::Io(ErrorKind::StorageFull),
        ),
        (
            "open tail flush",
            Step::BodyFlush,
            Fault::Io(ErrorKind::Other),
        ),
        (
            "open tail fsync",
            Step::BodySync,
            Fault::Io(ErrorKind::Other),
        ),
        ("open checkpoint, busy", Step::Checkpoint, Fault::Busy),
    ] {
        let expect = expect_for(&fault);
        h.inject(step, 0, fault);
        let reply = put_open_tail(&h, &path, b"tail").await;
        assert_backend_failure(&reply, &expect, case);
        h.assert_fired(case);
        assert_prefix(&h, &path, chunk.len(), case).await;
        assert_eq!(h.resource("open").await.status, 404, "{case}");
    }
    let completed = put_open_tail(&h, &path, b"tail").await;
    assert_eq!(completed.status, 200);
    let mut expected = chunk.clone();
    expected.extend_from_slice(b"tail");
    assert_eq!(h.media_bytes("open").await.body, expected);
    h.stop().await;
}

/// Power loss while an open-ended final chunk is unsynced or not yet checkpointed resumes
/// from the earlier prefix; after the commit the whole object is durable.
#[cfg(unix)]
#[tokio::test]
async fn open_ended_final_chunk_power_loss_keeps_the_old_or_new_object() {
    let crashes = TestDir::new();
    let h = Harness::start(4 * 1024 * 1024, Permissive, None).await;
    assert_eq!(h.media("target", b"old").await.status, 200);
    let chunk = vec![b'a'; 256 * 1024];
    let mut body = chunk.clone();
    body.extend_from_slice(b"tail");
    for (index, (case, step, committed)) in [
        ("open tail written, not synced", Step::BodySync, false),
        ("open tail durable, no checkpoint", Step::Checkpoint, false),
        ("open upload committed", Step::AfterCommit, true),
    ]
    .into_iter()
    .enumerate()
    {
        let path = resumable_prefix(&h, "target", &chunk).await;
        let blob = session_blob(&h, &path).await;
        let snapshot = crashes.0.join(index.to_string());
        h.inject(step, 0, Fault::PowerLoss(snapshot.clone()));
        assert_eq!(
            put_open_tail(&h, &path, b"tail").await.status,
            200,
            "{case}"
        );
        h.assert_fired(case);
        let expected: &[u8] = if committed { &body } else { b"old" };
        assert_recovers(&snapshot, "target", Some(expected), case).await;
        if !committed {
            assert_resumable_prefix(&snapshot, &blob, &chunk, case);
        }
        assert_eq!(h.media("target", b"old").await.status, 200);
    }
    h.stop().await;
}

/// The staged blob ID of the session at `path`.
#[cfg(unix)]
async fn session_blob(h: &Harness, path: &str) -> String {
    let id = path.split("upload_id=").nth(1).unwrap();
    h.state
        .catalog
        .resumable_session(id, "bucket")
        .await
        .unwrap()
        .blob_id
        .to_hex()
}

/// After recovery an uncommitted session is still active, and its staged body holds exactly
/// the acknowledged prefix, so the client can query the offset and resume.
#[cfg(unix)]
#[track_caller]
fn assert_resumable_prefix(snapshot: &Path, blob_id: &str, prefix: &[u8], case: &str) {
    let connection = rusqlite::Connection::open(snapshot.join("catalog.sqlite3")).unwrap();
    let (state, offset): (String, i64) = connection
        .query_row(
            "SELECT state, offset FROM resumable_sessions WHERE blob_id = ?1",
            [blob_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(state, "ACTIVE", "{case}");
    assert_eq!(usize::try_from(offset).unwrap(), prefix.len(), "{case}");
    let staged = std::fs::read(snapshot.join("staging").join(blob_id)).unwrap();
    assert!(staged == prefix, "{case}: staged prefix differs");
}

/// Power loss at each durable step of a resumable finalization: before the commit the old
/// object stays and the session resumes from its last checkpoint; after it the new object is
/// complete. Without the final chunk's `sync_all` the committed blob comes back short, and
/// without the shard sync it is back in staging, so the committed case fails.
#[cfg(unix)]
#[tokio::test]
async fn resumable_power_loss_at_each_durable_step_keeps_the_old_or_new_object() {
    let crashes = TestDir::new();
    let h = Harness::start(4 * 1024 * 1024, Permissive, None).await;
    assert_eq!(h.media("target", b"old").await.status, 200);
    let chunk = vec![b'a'; 256 * 1024];
    let mut body = chunk.clone();
    body.extend_from_slice(b"tail");
    let last = "Content-Range: bytes 262144-262147/262148\r\n";
    for (index, (case, step, acknowledged)) in [
        (
            "final chunk written, not synced",
            Step::BodySync,
            Some(chunk.len()),
        ),
        (
            "final chunk durable, no checkpoint",
            Step::Checkpoint,
            Some(chunk.len()),
        ),
        ("staged body durable", Step::BeforePublish, Some(body.len())),
        (
            "blob renamed, no catalog row",
            Step::AfterPublish,
            Some(body.len()),
        ),
        (
            "publication transaction open",
            Step::BeforeCommit,
            Some(body.len()),
        ),
        ("committed", Step::AfterCommit, None),
    ]
    .into_iter()
    .enumerate()
    {
        let path = resumable_prefix(&h, "target", &chunk).await;
        let blob = session_blob(&h, &path).await;
        let snapshot = crashes.0.join(index.to_string());
        h.inject(step, 0, Fault::PowerLoss(snapshot.clone()));
        assert_eq!(
            h.request("PUT", &path, last, b"tail").await.status,
            200,
            "{case}"
        );
        h.assert_fired(case);
        let expected: &[u8] = if acknowledged.is_some() {
            b"old"
        } else {
            &body
        };
        assert_recovers(&snapshot, "target", Some(expected), case).await;
        if let Some(length) = acknowledged {
            assert_resumable_prefix(&snapshot, &blob, &body[..length], case);
        }
        assert_eq!(h.media("target", b"old").await.status, 200);
    }
    h.stop().await;
}

#[cfg(unix)]
#[tokio::test]
async fn interrupted_resumable_batches_recover_the_acknowledged_prefix() {
    let snapshots = TestDir::new();
    let h = Harness::start(16 * 1024 * 1024, Permissive, None).await;
    let prefix = vec![b'a'; 256 * 1024];
    assert_eq!(h.media("target", b"old").await.status, 200);
    for &crash in Crash::ALL {
        for (step, skip, size) in [
            (Step::BodyWrite, 1, MID_WRITE_BODY_BYTES),
            (Step::BodyFlush, 0, MID_WRITE_BODY_BYTES),
            (Step::BodyWriteBehind, 0, 9 * 1024 * 1024 + 1),
        ] {
            let case = format!("{step:?}-{crash:?}");
            let path = resumable_prefix(&h, "target", &prefix).await;
            let blob = session_blob(&h, &path).await;
            let snapshot = snapshots.0.join(&case);
            h.inject(step, skip, crash.fault(snapshot.clone()));
            assert_eq!(
                put_open_tail(&h, &path, &vec![b't'; size]).await.status,
                200,
                "{case}"
            );
            h.assert_fired(&case);
            assert_recovers(&snapshot, "target", Some(b"old"), &case).await;
            assert_resumable_prefix(&snapshot, &blob, &prefix, &case);
            assert_eq!(h.media("target", b"old").await.status, 200);
        }
    }
    h.stop().await;
}

/// A chunk that was synced but whose checkpoint failed is cut back and written again by the
/// retry. The bytes it rewrites were durable before the cut, so only the retry's own sync may
/// make them durable again; power loss after the commit must still find the whole object.
#[cfg(unix)]
#[tokio::test]
async fn resumable_retry_after_a_failed_checkpoint_syncs_the_rewritten_chunk() {
    let crashes = TestDir::new();
    let h = Harness::start(4 * 1024 * 1024, Permissive, None).await;
    let chunk = vec![b'a'; 256 * 1024];
    let path = resumable_prefix(&h, "retried", &chunk).await;
    let blob = session_blob(&h, &path).await;
    let last = "Content-Range: bytes 262144-524287/524288\r\n";
    let tail = vec![b'b'; 256 * 1024];
    h.inject(Step::Checkpoint, 0, Fault::Io(ErrorKind::Other));
    let reply = h.request("PUT", &path, last, &tail).await;
    assert_backend_failure(
        &reply,
        &Expect::Message(io_message(ErrorKind::Other)),
        "checkpoint",
    );
    h.assert_fired("checkpoint");
    // The unacknowledged chunk is durable on disk beyond the acknowledged offset. A status
    // query would cut and sync the file first, so the retry follows directly, as a client
    // that retries the same range without querying does.
    assert_eq!(
        std::fs::metadata(h.dir.0.join("staging").join(&blob))
            .unwrap()
            .len(),
        512 * 1024
    );
    let snapshot = crashes.0.join("retry");
    h.inject(Step::AfterCommit, 0, Fault::PowerLoss(snapshot.clone()));
    assert_eq!(h.request("PUT", &path, last, &tail).await.status, 200);
    h.assert_fired("retry");
    let expected = [chunk, tail].concat();
    assert_recovers(&snapshot, "retried", Some(&expected), "retry").await;
    h.stop().await;
}

async fn seed_sources(h: &Harness) {
    assert_eq!(
        h.media("a", &vec![b'a'; MID_WRITE_BODY_BYTES]).await.status,
        200
    );
    assert_eq!(h.media("b", &vec![b'b'; 100 * 1024]).await.status, 200);
}

/// The derived write paths: compose, copy and rewrite all stream into a derived transfer
/// and publish it through the shared derived publication.
async fn derive(h: &Harness, operation: &str) -> Reply {
    match operation {
        "compose" => {
            h.request(
                "POST",
                "/storage/v1/b/bucket/o/derived/compose",
                "Content-Type: application/json\r\n",
                br#"{"sourceObjects":[{"name":"a"},{"name":"b"}]}"#,
            )
            .await
        }
        "copy" => {
            h.request(
                "POST",
                "/storage/v1/b/bucket/o/a/copyTo/b/bucket/o/derived",
                "",
                b"",
            )
            .await
        }
        "rewrite" => {
            h.request(
                "POST",
                "/storage/v1/b/bucket/o/a/rewriteTo/b/bucket/o/derived",
                "",
                b"",
            )
            .await
        }
        _ => unreachable!("{operation}"),
    }
}

fn derived_failures() -> Vec<(&'static str, Step, usize, Fault)> {
    vec![
        (
            "body write, disk full",
            Step::BodyWrite,
            0,
            Fault::Io(ErrorKind::StorageFull),
        ),
        (
            "mid-body write",
            Step::BodyWrite,
            1,
            Fault::Io(ErrorKind::Other),
        ),
        (
            "final tail write, disk full",
            Step::BodyFlush,
            0,
            Fault::Io(ErrorKind::StorageFull),
        ),
        ("fsync", Step::BodySync, 0, Fault::Io(ErrorKind::Other)),
        (
            "rename",
            Step::BeforePublish,
            0,
            Fault::Io(ErrorKind::PermissionDenied),
        ),
        (
            "after rename",
            Step::AfterPublish,
            0,
            Fault::Io(ErrorKind::Other),
        ),
        ("commit, busy", Step::BeforeCommit, 0, Fault::Busy),
        ("commit, corrupt", Step::BeforeCommit, 0, Fault::Corrupt),
        (
            "commit, disk full",
            Step::BeforeCommit,
            0,
            Fault::Io(ErrorKind::StorageFull),
        ),
    ]
}

fn inject_derived(h: &Harness, operation: &str, step: Step, skip: usize, fault: Fault) {
    if operation != "compose" && matches!(step, Step::BodyWrite | Step::BodyFlush | Step::BodySync)
    {
        // Only the streaming fallback writes bytes. Publication faults exercise the linked body.
        h.inject(Step::CopyLink, 1, Fault::Io(ErrorKind::Unsupported));
    }
    h.inject(step, skip, fault);
}

#[tokio::test]
async fn compose_copy_and_rewrite_failures_are_classified_and_never_publish() {
    let h = Harness::start(1024 * 1024, Permissive, None).await;
    let a = vec![b'a'; MID_WRITE_BODY_BYTES];
    assert_eq!(h.media("a", &a).await.status, 200);
    assert_eq!(h.media("b", b"b").await.status, 200);
    for operation in ["compose", "copy", "rewrite"] {
        for (case, step, skip, fault) in derived_failures() {
            let case = format!("{operation}: {case}");
            let expect = expect_for(&fault);
            inject_derived(&h, operation, step, skip, fault);
            let reply = derive(&h, operation).await;
            assert_backend_failure(&reply, &expect, &case);
            h.assert_fired(&case);
            assert_eq!(h.resource("derived").await.status, 404, "{case}");
            assert_eq!(h.media_bytes("a").await.body, a, "{case}");
            let before_cleanup = StoredObjects::read(&h.dir.0);
            eventually_async(&format!("{case}: derived cleanup to finish"), || async {
                // Observe SQL before the final writer check so newly started cleanup cannot look idle.
                UploadCleanup::observe(&h.dir.0, h.state.catalog.active_uploads()).is_complete()
                    && h.state.catalog.session_writers_idle()
            })
            .await;
            assert_eq!(
                count(&h.dir.0, "SELECT count(*) FROM derived_transfers"),
                0,
                "{case}"
            );
            assert_no_leaks(&h.dir.0, &case);
            assert_eq!(StoredObjects::read(&h.dir.0), before_cleanup, "{case}");
        }
        let reply = derive(&h, operation).await;
        assert_eq!(reply.status, 200, "{operation}");
        assert_eq!(
            h.request("DELETE", "/storage/v1/b/bucket/o/derived", "", b"")
                .await
                .status,
            204
        );
    }
    h.stop().await;
}

#[tokio::test]
async fn ambiguous_derived_commit_error_keeps_the_committed_destination() {
    let h = Harness::start(1024 * 1024, Permissive, None).await;
    seed_sources(&h).await;
    for operation in ["compose", "copy", "rewrite"] {
        h.inject(Step::AfterCommit, 0, Fault::Io(ErrorKind::Other));
        let reply = derive(&h, operation).await;
        assert_backend_failure(
            &reply,
            &Expect::Message(io_message(ErrorKind::Other)),
            operation,
        );
        h.assert_fired(operation);
        let expected = match operation {
            "compose" => [vec![b'a'; MID_WRITE_BODY_BYTES], vec![b'b'; 100 * 1024]].concat(),
            _ => vec![b'a'; MID_WRITE_BODY_BYTES],
        };
        assert_eq!(h.media_bytes("derived").await.body, expected, "{operation}");
        assert_eq!(
            h.request("DELETE", "/storage/v1/b/bucket/o/derived", "", b"")
                .await
                .status,
            204
        );
    }
    h.stop().await;
}

#[tokio::test]
async fn compose_write_behind_failure_and_crashes_leave_the_destination_unpublished() {
    let a = vec![b'a'; 9 * 1024 * 1024 + 1];
    let h = Harness::start(10 * 1024 * 1024, Permissive, None).await;
    assert_eq!(h.media("a", &a).await.status, 200);
    assert_eq!(h.media("b", b"b").await.status, 200);
    h.inject(Step::BodyWriteBehind, 0, Fault::Io(ErrorKind::Other));
    let reply = derive(&h, "compose").await;
    assert_backend_failure(
        &reply,
        &Expect::Message(io_message(ErrorKind::Other)),
        "write-behind",
    );
    h.assert_fired("write-behind");
    assert_eq!(h.resource("derived").await.status, 404);
    eventually_async("write-behind cleanup", || async {
        UploadCleanup::observe(&h.dir.0, h.state.catalog.active_uploads()).is_complete()
            && h.state.catalog.session_writers_idle()
    })
    .await;
    assert_eq!(count(&h.dir.0, "SELECT count(*) FROM derived_transfers"), 0);
    assert_no_leaks(&h.dir.0, "write-behind");
    for crash in Crash::ALL {
        let snapshot = TestDir::new();
        h.inject(Step::BodyWriteBehind, 0, crash.fault(snapshot.0.clone()));
        assert_eq!(derive(&h, "compose").await.status, 200);
        h.assert_fired("write-behind");
        assert_recovers_objects(
            &snapshot.0,
            &[("derived", None), ("a", Some(&a)), ("b", Some(b"b"))],
            "write-behind",
        )
        .await;
        assert_eq!(
            h.request("DELETE", "/storage/v1/b/bucket/o/derived", "", b"")
                .await
                .status,
            204
        );
    }
    h.stop().await;
}

#[tokio::test]
async fn derived_crash_at_each_durable_step_recovers_without_a_partial_destination() {
    let crashes = TestDir::new();
    let h = Harness::start(1024 * 1024, Permissive, None).await;
    seed_sources(&h).await;
    let mut index = 0;
    for operation in ["compose", "copy", "rewrite"] {
        for (case, step, committed) in [
            ("second full batch", Step::BodyWrite, false),
            ("buffered tail", Step::BodyFlush, false),
            ("body written, not synced", Step::BodySync, false),
            ("blob renamed, no catalog row", Step::AfterPublish, false),
            ("publication transaction open", Step::BeforeCommit, false),
            ("committed, sources not cleaned", Step::AfterCommit, true),
        ] {
            let case = format!("{operation}: {case}");
            let snapshot = crashes.0.join(index.to_string());
            index += 1;
            inject_derived(
                &h,
                operation,
                step,
                usize::from(step == Step::BodyWrite),
                Fault::Snapshot(snapshot.clone()),
            );
            assert_eq!(derive(&h, operation).await.status, 200, "{case}");
            h.assert_fired(&case);
            let expected = match operation {
                "compose" => [vec![b'a'; MID_WRITE_BODY_BYTES], vec![b'b'; 100 * 1024]].concat(),
                _ => vec![b'a'; MID_WRITE_BODY_BYTES],
            };
            assert_recovers(
                &snapshot,
                "derived",
                committed.then_some(&expected[..]),
                &case,
            )
            .await;
            assert_eq!(
                h.request("DELETE", "/storage/v1/b/bucket/o/derived", "", b"")
                    .await
                    .status,
                204
            );
        }
    }
    h.stop().await;
}

/// Power loss at each durable step of compose, copy and rewrite publication. The destination
/// is absent until the commit and complete after it, and the sources stay intact. Without the
/// derived body's `sync_all` the committed destination comes back short, and without the shard
/// sync its blob is back in staging, so the committed cases fail.
#[cfg(unix)]
#[tokio::test]
async fn derived_power_loss_at_each_durable_step_keeps_no_partial_destination() {
    let crashes = TestDir::new();
    let h = Harness::start(1024 * 1024, Permissive, None).await;
    seed_sources(&h).await;
    let (a, b) = (vec![b'a'; MID_WRITE_BODY_BYTES], vec![b'b'; 100 * 1024]);
    let mut index = 0;
    for operation in ["compose", "copy", "rewrite"] {
        let expected = match operation {
            "compose" => [a.clone(), b.clone()].concat(),
            _ => a.clone(),
        };
        for (case, step, committed) in [
            ("second full batch", Step::BodyWrite, false),
            ("buffered tail", Step::BodyFlush, false),
            ("body written, not synced", Step::BodySync, false),
            ("body durable, not renamed", Step::BeforePublish, false),
            ("blob renamed, no catalog row", Step::AfterPublish, false),
            ("publication transaction open", Step::BeforeCommit, false),
            ("committed, sources not cleaned", Step::AfterCommit, true),
        ] {
            let case = format!("{operation}: {case}");
            let snapshot = crashes.0.join(index.to_string());
            index += 1;
            inject_derived(
                &h,
                operation,
                step,
                usize::from(step == Step::BodyWrite),
                Fault::PowerLoss(snapshot.clone()),
            );
            assert_eq!(derive(&h, operation).await.status, 200, "{case}");
            h.assert_fired(&case);
            assert_recovers_objects(
                &snapshot,
                &[
                    ("derived", committed.then_some(&expected[..])),
                    ("a", Some(&a)),
                    ("b", Some(&b)),
                ],
                &case,
            )
            .await;
            assert_eq!(
                h.request("DELETE", "/storage/v1/b/bucket/o/derived", "", b"")
                    .await
                    .status,
                204
            );
        }
    }
    h.stop().await;
}
