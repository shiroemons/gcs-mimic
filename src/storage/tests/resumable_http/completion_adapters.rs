use super::*;
use crate::{
    grpc::{generated::google::storage::v2 as pb, test_support::routed_rpc_status, v2},
    profile::CompatProfile,
};
use prost::Message;
use tonic::{Code, Status};

async fn grpc<M: Message, R: Message + Default>(
    h: &Harness,
    method: &str,
    message: M,
) -> (Status, Vec<R>) {
    routed_rpc_status(
        &format!("/google.storage.v2.Storage/{method}"),
        None,
        "bucket=projects%2F_%2Fbuckets%2Fbucket",
        &[message],
        async |request| {
            v2::dispatch(
                v2::service(h.state.clone(), 1000, CompatProfile::Native),
                request,
            )
            .await
            .unwrap()
        },
    )
    .await
}

async fn query(h: &Harness, upload_id: &str) -> Status {
    let (status, replies): (_, Vec<pb::QueryWriteStatusResponse>) = grpc(
        h,
        "QueryWriteStatus",
        pb::QueryWriteStatusRequest {
            upload_id: upload_id.into(),
            ..Default::default()
        },
    )
    .await;
    assert!(replies.is_empty(), "{replies:?}");
    status
}

async fn complete_json(h: &Harness) -> String {
    let initiated = h.initiate("name=json", "", b"").await;
    assert_eq!(initiated.status, 200);
    let path = h.path(&initiated);
    let reply = h.request("PUT", &path, "", b"abc").await;
    assert_eq!(reply.status, 200);
    assert_eq!(reply.json()["name"], "json");
    path
}

/// The refusal of a gRPC call on a session a JSON or XML session URI completed.
const COMPLETED_AT_A_SESSION_URI: &str = "Upload was completed through a JSON or XML session URI, and gRPC cannot report that result; call GetObject instead";
/// The refusal of a request on a JSON or XML session URI for a session gRPC completed.
const COMPLETED_OVER_GRPC: &str = "Upload was completed over gRPC, and this session URI cannot report that result; get the object instead";

fn resumed_write(upload_id: &str) -> pb::WriteObjectRequest {
    pb::WriteObjectRequest {
        first_message: Some(pb::write_object_request::FirstMessage::UploadId(
            upload_id.into(),
        )),
        data: Some(pb::write_object_request::Data::ChecksummedData(
            pb::ChecksummedData {
                content: bytes::Bytes::from_static(b"abc"),
                crc32c: None,
            },
        )),
        finish_write: true,
        ..Default::default()
    }
}

/// A completed session answers status and cancellation requests only on the API whose adapter
/// stored its resource. The other API's adapter cannot answer from that form, and no retry
/// changes it, so it refuses with a code its clients do not retry: 400 on the JSON and XML
/// session URIs and FAILED_PRECONDITION on gRPC, as the owner decided on 2026-11-29. Each API
/// keeps answering its own completion.
#[tokio::test]
async fn completed_resumable_sessions_refuse_status_requests_from_another_api() {
    let h = Harness::start(1000, Permissive, None).await;
    let json_path = complete_json(&h).await;
    let (_, json_id) = json_path.split_once("upload_id=").unwrap();
    let json_upload = format!("bucket/{json_id}");
    let status = query(&h, &json_upload).await;
    assert_eq!(status.code(), Code::FailedPrecondition, "{status}");
    assert_eq!(status.message(), COMPLETED_AT_A_SESSION_URI);
    assert!(status.details().is_empty());
    let (status, replies): (_, Vec<pb::WriteObjectResponse>) =
        grpc(&h, "WriteObject", resumed_write(&json_upload)).await;
    assert!(replies.is_empty(), "{replies:?}");
    assert_eq!(status.code(), Code::FailedPrecondition, "{status}");
    assert_eq!(status.message(), COMPLETED_AT_A_SESSION_URI);
    // CancelResumableWrite does not read the completion, so it answers this session as it
    // answers every completed one (recorded 2026-11-18).
    let (status, replies): (_, Vec<pb::CancelResumableWriteResponse>) = grpc(
        &h,
        "CancelResumableWrite",
        pb::CancelResumableWriteRequest {
            upload_id: json_upload.clone(),
        },
    )
    .await;
    assert!(replies.is_empty(), "{replies:?}");
    assert_eq!(status.code(), Code::FailedPrecondition, "{status}");
    assert_eq!(status.message(), "Upload has already been completed.");
    let reply = h
        .request("PUT", &json_path, "Content-Range: bytes */*\r\n", b"")
        .await;
    assert_eq!(reply.status, 200);
    assert_eq!(reply.json()["name"], "json");

    let (status, started): (_, Vec<pb::StartResumableWriteResponse>) = grpc(
        &h,
        "StartResumableWrite",
        pb::StartResumableWriteRequest {
            write_object_spec: Some(pb::WriteObjectSpec {
                resource: Some(pb::Object {
                    name: "proto".into(),
                    bucket: "projects/_/buckets/bucket".into(),
                    ..Default::default()
                }),
                ..Default::default()
            }),
            ..Default::default()
        },
    )
    .await;
    assert_eq!(status.code(), Code::Ok, "{status}");
    let [started] = started.as_slice() else {
        panic!("{started:?}")
    };
    let write = resumed_write(&started.upload_id);
    let (status, finished): (_, Vec<pb::WriteObjectResponse>) =
        grpc(&h, "WriteObject", write.clone()).await;
    assert_eq!(status.code(), Code::Ok, "{status}");
    let [
        pb::WriteObjectResponse {
            write_status: Some(pb::write_object_response::WriteStatus::Resource(resource)),
            ..
        },
    ] = finished.as_slice()
    else {
        panic!("{finished:?}");
    };
    let replay = async || {
        let (status, replayed): (_, Vec<pb::WriteObjectResponse>) =
            grpc(&h, "WriteObject", write.clone()).await;
        assert_eq!(status.code(), Code::Ok, "{status}");
        assert_eq!(replayed.len(), 1);
        assert_eq!(replayed[0].encode_to_vec(), finished[0].encode_to_vec());
    };
    replay().await;

    let (_, proto_id) = started.upload_id.split_once('/').unwrap();
    let path = format!("/upload/storage/v1/b/bucket/o?upload_id={proto_id}");
    for (method, headers) in [("PUT", "Content-Range: bytes */*\r\n"), ("DELETE", "")] {
        h.request(method, &path, headers, b"")
            .await
            .session_error(400, COMPLETED_OVER_GRPC);
    }
    let xml_path = format!("/bucket/proto?upload_id={proto_id}");
    let reply = h
        .request("PUT", &xml_path, "Content-Range: bytes */*\r\n", b"")
        .await;
    let body = String::from_utf8_lossy(&reply.body);
    assert_eq!(reply.status, 400, "{body}");
    assert!(body.contains("<Code>InvalidArgument</Code>"), "{body}");
    assert!(
        body.contains(&format!("<Message>{COMPLETED_OVER_GRPC}</Message>")),
        "{body}"
    );
    // An XML DELETE does not read the completion: it answers every session that is no longer
    // active with 204.
    assert_eq!(h.request("DELETE", &xml_path, "", b"").await.status, 204);
    // The refusals leave the session and its object alone.
    replay().await;
    let object = h
        .request("GET", "/storage/v1/b/bucket/o/proto", "", b"")
        .await
        .json();
    assert_eq!(object["generation"], resource.generation.to_string());
    h.stop().await;
}

/// The schema's CHECK forbids a complete session without a stored response, so a catalog that
/// holds one is damaged: every API answers the session as corrupt stored data, which tells the
/// operator to restore the data directory.
#[tokio::test]
async fn a_completed_session_without_a_stored_response_is_corrupt() {
    let h = Harness::start(1000, Permissive, None).await;
    let path = complete_json(&h).await;
    let (_, id) = path.split_once("upload_id=").unwrap();
    let connection = rusqlite::Connection::open(h.dir.0.join("catalog.sqlite3")).unwrap();
    connection
        .pragma_update(None, "ignore_check_constraints", true)
        .unwrap();
    assert_eq!(
        connection
            .execute(
                "UPDATE resumable_sessions SET completion = NULL WHERE id = ?1",
                [id],
            )
            .unwrap(),
        1
    );
    drop(connection);
    let message =
        "Object storage is unavailable: stored data is corrupt; restore a valid data directory";
    for (method, headers) in [("PUT", "Content-Range: bytes */*\r\n"), ("DELETE", "")] {
        let reply = h.request(method, &path, headers, b"").await;
        assert_eq!(reply.status, 503, "{method}");
        assert_eq!(reply.json()["error"]["message"], message, "{method}");
    }
    let reply = h
        .request(
            "PUT",
            &format!("/bucket/json?upload_id={id}"),
            "Content-Range: bytes */*\r\n",
            b"",
        )
        .await;
    assert_eq!(reply.status, 503);
    let body = String::from_utf8_lossy(&reply.body);
    assert!(
        body.contains(&format!("<Message>{message}</Message>")),
        "{body}"
    );
    let status = query(&h, &format!("bucket/{id}")).await;
    assert_eq!(status.code(), Code::Unavailable);
    assert_eq!(status.message(), message);
    h.stop().await;
}

#[tokio::test]
async fn unrecognized_resumable_completion_text_keeps_its_responses() {
    let h = Harness::start(1000, Permissive, None).await;
    let path = complete_json(&h).await;
    let (_, id) = path.split_once("upload_id=").unwrap();
    let upload_id = format!("bucket/{id}");
    let connection = rusqlite::Connection::open(h.dir.0.join("catalog.sqlite3")).unwrap();
    let replace = |text: &str| {
        assert_eq!(
            connection
                .execute(
                    "UPDATE resumable_sessions SET completion = ?1 WHERE id = ?2",
                    [text, id],
                )
                .unwrap(),
            1
        );
    };
    for (text, expected) in [
        ("null", "null"),
        ("\"not bytes\"", "\"not bytes\""),
        ("[256]", "[\n  256\n]"),
    ] {
        replace(text);
        let reply = h
            .request("PUT", &path, "Content-Range: bytes */*\r\n", b"")
            .await;
        assert_eq!(reply.status, 200, "{text}");
        assert_eq!(reply.body, expected.as_bytes());
        let status = query(&h, &upload_id).await;
        assert_eq!(status.code(), Code::Internal, "{text}");
        assert_eq!(status.message(), "Invalid upload completion");
    }
    replace("{");
    drop(connection);
    let reply = h
        .request("PUT", &path, "Content-Range: bytes */*\r\n", b"")
        .await;
    let message =
        "Object storage is unavailable: stored data is corrupt; restore a valid data directory";
    assert_eq!(reply.status, 503);
    assert_eq!(reply.json()["error"]["message"], message);
    let status = query(&h, &upload_id).await;
    assert_eq!(status.code(), Code::Unavailable);
    assert_eq!(status.message(), message);
    h.stop().await;
}
