use super::*;
use crate::grpc::test_support::assert_code;
use crate::grpc::v2::access_status;
use crate::object::{ObjectKey, ObjectTarget};
use crate::storage::test_fixtures::PERMISSIVE;
use std::sync::Arc;
use tokio::sync::mpsc;

mod csek;
mod frames;
mod mask;

/// [`add_ranges`] as a client sees it: a failure is encoded against the ranges left queued.
fn submit(
    queue: &mut VecDeque<pb::ReadRange>,
    ranges: Vec<pb::ReadRange>,
    size: u64,
) -> Result<(), Status> {
    add_ranges(queue, &ranges, size).map_err(|failure| failure.into_status(queued_ids(queue)))
}

async fn readable_state() -> Arc<crate::service::state::State> {
    readable_state_with_budget(1024 * 1024).await
}

async fn readable_state_with_budget(budget: u64) -> Arc<crate::service::state::State> {
    use crate::{
        auth::Auth,
        clock::SystemClock,
        storage::{Catalog, admin::LocalAdmin},
    };
    let catalog = Catalog::open_memory_for_server(
        budget,
        1024 * 1024,
        Arc::new(SystemClock),
        LocalAdmin::Enabled,
    )
    .await
    .unwrap();
    catalog
        .insert_bucket(crate::storage::test_fixtures::bucket("handle-bucket", "p"))
        .await
        .unwrap();
    let (tx, rx) = mpsc::channel(2);
    tx.send(Ok(crate::object::UploadChunk::Data(
        bytes::Bytes::from_static(b"handle data"),
    )))
    .await
    .unwrap();
    tx.send(Ok(crate::object::UploadChunk::End)).await.unwrap();
    drop(tx);
    catalog
        .put_object(
            crate::storage::test_fixtures::permissive_upload("handle-bucket", "object", 1024),
            rx,
        )
        .await
        .unwrap();
    Arc::new(crate::service::state::State::for_test(
        catalog,
        Auth::permissive(),
    ))
}

/// The generation BidiReadObject parses from `spec` before resuming its handle.
fn issued_generation(spec: &pb::BidiReadObjectSpec) -> Option<Generation> {
    validate_spec(spec).unwrap().generation
}

async fn issued_spec(
    state: &Arc<crate::service::state::State>,
    object: &str,
) -> pb::BidiReadObjectSpec {
    let spec = pb::BidiReadObjectSpec {
        bucket: "projects/_/buckets/handle-bucket".into(),
        object: object.into(),
        ..Default::default()
    };
    let (status, responses): (_, Vec<pb::BidiReadObjectResponse>) =
        crate::grpc::test_support::routed_rpc_status(
            "/google.storage.v2.Storage/BidiReadObject",
            None,
            &crate::grpc::test_support::bucket_routing("handle-bucket"),
            &[pb::BidiReadObjectRequest {
                read_object_spec: Some(spec.clone()),
                ..Default::default()
            }],
            async |request| {
                crate::grpc::v2::dispatch(
                    crate::grpc::v2::service(
                        state.clone(),
                        1024 * 1024,
                        crate::profile::CompatProfile::Native,
                    ),
                    request,
                )
                .await
                .unwrap()
            },
        )
        .await;
    assert_eq!(status.code(), tonic::Code::Ok, "{status}");
    pb::BidiReadObjectSpec {
        generation: responses[0].metadata.as_ref().unwrap().generation,
        read_handle: responses[0].read_handle.clone(),
        ..spec
    }
}

fn spec_for(object: &str) -> pb::BidiReadObjectRequest {
    pb::BidiReadObjectRequest {
        read_object_spec: Some(pb::BidiReadObjectSpec {
            bucket: "projects/_/buckets/handle-bucket".into(),
            object: object.into(),
            ..Default::default()
        }),
        ..Default::default()
    }
}

async fn dispatch(
    state: &Arc<crate::service::state::State>,
    request: hyper::Request<tonic::body::Body>,
) -> hyper::Response<tonic::body::Body> {
    let service = crate::grpc::v2::service(
        state.clone(),
        1024 * 1024,
        crate::profile::CompatProfile::Native,
    );
    crate::grpc::v2::dispatch(service, request).await.unwrap()
}

/// A read that panics after the first response resets the HTTP/2 stream, as ReadObject's does,
/// so a client never takes the responses it got for the whole read.
#[tokio::test]
async fn a_panicking_range_read_resets_its_http2_stream() {
    use tonic::codec::{Codec, EncodeBody};
    const PANIC: &str = "injected BidiReadObject poll panic";
    let dir = crate::test_support::TestDir::new();
    let file = std::fs::File::create(dir.0.join("blob")).unwrap();
    let mut codec =
        tonic_prost::ProstCodec::<pb::BidiReadObjectResponse, pb::BidiReadObjectRequest>::new();
    let input = Streaming::new_request(
        codec.decoder(),
        http_body_util::Empty::<bytes::Bytes>::new(),
        None,
        None,
    );
    let range = pb::ReadRange {
        read_id: 1,
        read_length: 1,
        ..Default::default()
    };
    let stream = BidiReadObjectStream {
        first: Some(Default::default()),
        input,
        input_ended: false,
        ranges: VecDeque::new(),
        reader: ObjectReader::bounded_for_test(file, 1),
        size: 1,
        turn: Turn::Reading(range, ObjectFrames::panicking_read(PANIC)),
    };
    let body = EncodeBody::new_server(codec.encoder(), stream, None, Default::default(), None);
    crate::server::grpc_listener::tests::assert_body_panic_resets_stream(
        tonic::body::Body::new(body),
        PANIC,
    )
    .await;
}

/// A request stream that sends its bytes and then stays open, holding `_released` until the
/// server drops it.
struct OpenInput {
    first: Option<bytes::Bytes>,
    _released: tokio::sync::oneshot::Sender<()>,
}

impl hyper::body::Body for OpenInput {
    type Data = bytes::Bytes;
    type Error = std::convert::Infallible;

    fn poll_frame(
        mut self: std::pin::Pin<&mut Self>,
        _: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<Result<hyper::body::Frame<bytes::Bytes>, Self::Error>>> {
        match self.first.take() {
            Some(data) => std::task::Poll::Ready(Some(Ok(hyper::body::Frame::data(data)))),
            None => std::task::Poll::Pending,
        }
    }
}

/// A client that cancels a read drops its response stream, which releases the request stream with
/// it.
#[tokio::test]
async fn cancelling_a_read_releases_its_request_stream() {
    use http_body_util::BodyExt;
    let state = readable_state().await;
    let (released, dropped) = tokio::sync::oneshot::channel();
    let input = OpenInput {
        first: Some(crate::grpc::test_support::encode(&[spec_for("object")])),
        _released: released,
    };
    let request = hyper::Request::builder()
        .method("POST")
        .uri("/google.storage.v2.Storage/BidiReadObject")
        .header("content-type", "application/grpc")
        .header(
            "x-goog-request-params",
            crate::grpc::test_support::bucket_routing("handle-bucket"),
        )
        .body(tonic::body::Body::new(input))
        .unwrap();
    let mut responses = dispatch(&state, request).await.into_body();
    let first = responses.frame().await.unwrap().unwrap();
    assert!(first.is_data());
    drop(responses);
    tokio::time::timeout(crate::test_support::HANG_GUARD, dropped)
        .await
        .unwrap()
        .unwrap_err();
    state.catalog.close().await.unwrap();
}

#[tokio::test]
async fn read_handle_rejects_a_deleted_generation_and_discards_the_token() {
    let state = readable_state().await;
    let spec = issued_spec(&state, "object").await;
    state
        .catalog
        .delete_object(
            ObjectTarget::new("handle-bucket", "object", Some(spec.generation)),
            Default::default(),
            PERMISSIVE,
        )
        .await
        .unwrap();
    let storage = crate::grpc::test_support::storage_with(state.clone(), 1024);
    assert_code(
        storage
            .resume_read_handle(&spec, issued_generation(&spec), PERMISSIVE, None, None)
            .await,
        tonic::Code::NotFound,
    );
    assert_code(
        storage
            .resume_read_handle(&spec, issued_generation(&spec), PERMISSIVE, None, None)
            .await,
        tonic::Code::FailedPrecondition,
    );
    state.catalog.close().await.unwrap();
}

#[tokio::test]
async fn closed_read_handles_do_not_reserve_deleted_ram_blobs() {
    // One small blob fits with its allocation overhead; retaining it prevents a new stage.
    let state = readable_state_with_budget(300).await;
    let spec = issued_spec(&state, "object").await;
    state
        .catalog
        .delete_object(
            ObjectTarget::new("handle-bucket", "object", Some(spec.generation)),
            Default::default(),
            PERMISSIVE,
        )
        .await
        .unwrap();
    let (tx, rx) = mpsc::channel(2);
    tx.send(Ok(crate::object::UploadChunk::Data(
        bytes::Bytes::from_static(b"handle data"),
    )))
    .await
    .unwrap();
    tx.send(Ok(crate::object::UploadChunk::End)).await.unwrap();
    drop(tx);
    state
        .catalog
        .put_object(
            crate::storage::test_fixtures::permissive_upload(
                "handle-bucket",
                "replacement",
                1024 * 1024,
            ),
            rx,
        )
        .await
        .unwrap();
    state.catalog.close().await.unwrap();
}

#[tokio::test]
async fn read_handles_expire_with_the_injected_clock() {
    let mut state = readable_state().await;
    let clock = Arc::new(crate::clock::ManualClock::new(std::time::SystemTime::now()));
    Arc::get_mut(&mut state).unwrap().clock = clock.clone();
    let spec = issued_spec(&state, "object").await;
    clock.advance(std::time::Duration::from_secs(600));
    let storage = crate::grpc::test_support::storage_with(state.clone(), 1024);
    assert_code(
        storage
            .resume_read_handle(&spec, issued_generation(&spec), PERMISSIVE, None, None)
            .await,
        tonic::Code::FailedPrecondition,
    );
    state.catalog.close().await.unwrap();
}

#[tokio::test]
async fn read_handles_reopen_only_generations_still_in_the_catalog() {
    for versioned in [false, true] {
        let state = readable_state().await;
        if versioned {
            state
                .catalog
                .patch_bucket(
                    "handle-bucket",
                    crate::bucket::BucketMetadataUpdate {
                        versioning: Some(crate::bucket::VersioningUpdate::Set(
                            crate::bucket::Versioning::Enabled,
                        )),
                        ..Default::default()
                    },
                    Default::default(),
                    PERMISSIVE,
                )
                .await
                .unwrap();
        }
        let spec = issued_spec(&state, "object").await;
        let (tx, rx) = mpsc::channel(2);
        tx.send(Ok(crate::object::UploadChunk::Data(
            bytes::Bytes::from_static(b"new"),
        )))
        .await
        .unwrap();
        tx.send(Ok(crate::object::UploadChunk::End)).await.unwrap();
        drop(tx);
        state
            .catalog
            .put_object(
                crate::storage::test_fixtures::permissive_upload("handle-bucket", "object", 1024),
                rx,
            )
            .await
            .unwrap();
        let storage = crate::grpc::test_support::storage_with(state.clone(), 1024);
        let resumed = storage
            .resume_read_handle(&spec, issued_generation(&spec), PERMISSIVE, None, None)
            .await;
        if versioned {
            let (mut opened, _) = resumed.unwrap();
            assert_eq!(
                opened.reader.next_chunk().await.unwrap().unwrap(),
                b"handle data".as_slice()
            );
        } else {
            assert_code(resumed, tonic::Code::NotFound);
            let spec = issued_spec(&state, "object").await;
            state
                .catalog
                .delete_object(
                    ObjectTarget::new("handle-bucket", "object", None),
                    Default::default(),
                    PERMISSIVE,
                )
                .await
                .unwrap();
            state
                .catalog
                .delete_bucket("handle-bucket", Default::default(), PERMISSIVE)
                .await
                .unwrap();
            state
                .catalog
                .insert_bucket(crate::storage::test_fixtures::bucket("handle-bucket", "p"))
                .await
                .unwrap();
            assert_code(
                storage
                    .resume_read_handle(&spec, issued_generation(&spec), PERMISSIVE, None, None)
                    .await,
                tonic::Code::NotFound,
            );
        }
        state.catalog.close().await.unwrap();
    }
}

#[tokio::test]
async fn read_handles_are_isolated_by_state_and_survive_reconnection() {
    use crate::grpc::test_support::storage_with;
    let states = [readable_state().await, readable_state().await];
    let spec = issued_spec(&states[0], "object").await;
    let reconnected = storage_with(states[0].clone(), 1024);
    let (mut resumed, token) = reconnected
        .resume_read_handle(&spec, issued_generation(&spec), PERMISSIVE, None, None)
        .await
        .unwrap();
    assert_eq!(
        token.as_bytes().as_slice(),
        spec.read_handle.as_ref().unwrap().handle
    );
    assert_eq!(resumed.record.generation.get(), spec.generation);
    assert_eq!(
        resumed.reader.next_chunk().await.unwrap().unwrap(),
        b"handle data".as_slice()
    );
    let other = storage_with(states[1].clone(), 1024);
    assert_code(
        other
            .resume_read_handle(&spec, issued_generation(&spec), PERMISSIVE, None, None)
            .await,
        tonic::Code::FailedPrecondition,
    );
    drop(resumed);
    for state in states {
        state.catalog.close().await.unwrap();
    }
}

#[tokio::test]
async fn appendable_read_handles_keep_the_issued_size_after_flush_and_finalize() {
    let state = readable_state().await;
    let mut writer = state
        .catalog
        .create_appendable(
            ObjectKey::from_parts_unchecked("handle-bucket", "log"),
            crate::storage::ResumableOptions::new(crate::bucket::BucketAccess::Permissive),
        )
        .await
        .unwrap();
    writer
        .append(0, bytes::Bytes::from_static(b"0123456789"), 1024)
        .await
        .unwrap();
    writer.flush().await.unwrap();
    let spec = issued_spec(&state, "log").await;
    writer
        .append(10, bytes::Bytes::from_static(b"abcdefghij"), 1024)
        .await
        .unwrap();
    writer.flush().await.unwrap();
    let storage = crate::grpc::test_support::storage_with(state.clone(), 1024);
    let (mut opened, _) = storage
        .resume_read_handle(&spec, issued_generation(&spec), PERMISSIVE, None, None)
        .await
        .unwrap();
    assert_eq!(opened.size, 10);
    assert_eq!(
        opened.reader.next_chunk().await.unwrap().unwrap(),
        b"0123456789".as_slice()
    );
    assert_code(
        submit(
            &mut VecDeque::new(),
            vec![pb::ReadRange {
                read_offset: 15,
                ..Default::default()
            }],
            opened.size,
        ),
        tonic::Code::OutOfRange,
    );
    drop(opened);
    writer
        .finalize(None, crate::bucket::BucketAccess::Permissive, 1024)
        .await
        .unwrap();
    let (mut opened, _) = storage
        .resume_read_handle(&spec, issued_generation(&spec), PERMISSIVE, None, None)
        .await
        .unwrap();
    assert_eq!(
        opened.reader.next_chunk().await.unwrap().unwrap(),
        b"0123456789".as_slice()
    );
    drop(opened);
    state.catalog.close().await.unwrap();
}

#[test]
fn bidi_shared_error_status() {
    let unsupported = access_status(
        crate::object::ObjectError::UnsupportedMetadata("setting".into()),
        None,
    );
    assert_eq!(unsupported.code(), tonic::Code::Unimplemented);
    assert!(!unsupported.details().is_empty());
    assert_eq!(
        access_status(
            crate::object::ObjectError::Unavailable(
                crate::cause::BackendFailure::CatalogClosed.into()
            ),
            None
        )
        .code(),
        tonic::Code::Unavailable
    );
}

#[test]
fn bidi_handle_rejects_recreated_bucket_owner() {
    let access = BucketAccess::Policy {
        identity: None,
        permission: auth::Permission::ObjectsGet,
        project: Some("new-project".into()),
    };
    assert_code(
        check_handle_project(Some("original-project"), &access),
        tonic::Code::FailedPrecondition,
    );
    assert!(check_handle_project(Some("new-project"), &access).is_ok());
    assert!(check_handle_project(None, PERMISSIVE).is_ok());
}

#[test]
fn bidi_range_errors_report_every_submitted_read_id() {
    let error = submit(
        &mut VecDeque::new(),
        vec![
            pb::ReadRange {
                read_id: 1,
                read_length: 1,
                ..Default::default()
            },
            pb::ReadRange {
                read_id: 2,
                read_offset: 20,
                ..Default::default()
            },
            pb::ReadRange {
                read_id: 3,
                read_length: 1,
                ..Default::default()
            },
        ],
        10,
    )
    .unwrap_err();
    let rpc = crate::grpc::generated::google::rpc::Status::decode(error.details()).unwrap();
    assert_eq!(rpc.code, error.code() as i32);
    assert_eq!(rpc.message, error.message());
    let detail = pb::BidiReadObjectError::decode(rpc.details[0].value.as_slice()).unwrap();
    let states = detail
        .read_range_errors
        .into_iter()
        .map(|range| (range.read_id, range.status.unwrap().code))
        .collect::<std::collections::BTreeMap<_, _>>();
    assert_eq!(
        states,
        [
            (1, tonic::Code::Aborted as i32),
            (2, tonic::Code::OutOfRange as i32),
            (3, tonic::Code::Aborted as i32)
        ]
        .into()
    );
}

/// The proto requires an entry per pending read_id without naming an order. The failed range
/// comes first, then the ranges queued by earlier messages and this one, in queue order, then
/// the rest of the rejected message in request order.
#[test]
fn bidi_range_errors_list_the_failed_range_first_then_queue_and_request_order() {
    let range = |read_id, read_offset| pb::ReadRange {
        read_id,
        read_offset,
        read_length: 1,
    };
    let mut queue = VecDeque::new();
    submit(&mut queue, vec![range(9, 0), range(4, 1)], 10).unwrap();
    let error = submit(
        &mut queue,
        vec![range(1, 0), range(2, 20), range(8, 0), range(3, 0)],
        10,
    )
    .unwrap_err();
    let rpc = crate::grpc::generated::google::rpc::Status::decode(error.details()).unwrap();
    let detail = pb::BidiReadObjectError::decode(rpc.details[0].value.as_slice()).unwrap();
    let order = detail
        .read_range_errors
        .into_iter()
        .map(|range| (range.read_id, range.status.unwrap().code))
        .collect::<Vec<_>>();
    let aborted = tonic::Code::Aborted as i32;
    assert_eq!(
        order,
        [
            (2, tonic::Code::OutOfRange as i32),
            (9, aborted),
            (4, aborted),
            (1, aborted),
            (8, aborted),
            (3, aborted),
        ]
    );
}

#[test]
fn bidi_duplicate_id_keeps_outer_error_in_details() {
    let range = pb::ReadRange {
        read_id: 7,
        ..Default::default()
    };
    let error = submit(&mut VecDeque::new(), vec![range, range], 10).unwrap_err();
    assert_eq!(error.code(), tonic::Code::InvalidArgument);
    let rpc = crate::grpc::generated::google::rpc::Status::decode(error.details()).unwrap();
    assert_eq!(rpc.code, error.code() as i32);
    assert_eq!(rpc.message, error.message());
    let detail = pb::BidiReadObjectError::decode(rpc.details[0].value.as_slice()).unwrap();
    assert_eq!(detail.read_range_errors[0].read_id, 7);
}

#[test]
fn stream_errors_normalize_existing_rich_status_and_preserve_details() {
    let failed = RangeFailure {
        read_id: 3,
        code: tonic::Code::OutOfRange,
        message: RANGE_ERROR.into(),
    };
    let detail = pb::BidiReadObjectError {
        read_range_errors: vec![failed.to_proto()],
    };
    let rpc = RpcStatus {
        code: 0,
        message: "incorrect inner message".into(),
        details: vec![prost_types::Any {
            type_url: READ_ERROR_TYPE.into(),
            value: detail.encode_to_vec(),
        }],
    };
    let error = ReadFailure {
        status: Status::with_details(
            failed.code,
            failed.message.clone(),
            rpc.encode_to_vec().into(),
        ),
        failed: Some(failed),
        unqueued: Vec::new(),
    }
    .into_status([4].into_iter());
    let rpc = RpcStatus::decode(error.details()).unwrap();
    assert_eq!(rpc.code, error.code() as i32);
    assert_eq!(rpc.message, error.message());
    let detail = pb::BidiReadObjectError::decode(rpc.details[0].value.as_slice()).unwrap();
    assert_eq!(detail.read_range_errors.len(), 2);
}

#[test]
fn bidi_range_bounds_and_ids() {
    let mut ranges = VecDeque::new();
    for (offset, length, expected) in [
        (-5, 3, (10, 3)),
        (i64::MIN, 0, (0, 15)),
        (15, 0, (15, 0)),
        (12, i64::MAX, (12, 3)),
    ] {
        submit(
            &mut ranges,
            vec![pb::ReadRange {
                read_offset: offset,
                read_length: length,
                read_id: 1,
            }],
            15,
        )
        .unwrap();
        let range = ranges.pop_front().unwrap();
        assert_eq!((range.read_offset, range.read_length), expected);
    }
    for (offset, length) in [(16, 0), (0, -1)] {
        assert_code(
            submit(
                &mut ranges,
                vec![pb::ReadRange {
                    read_offset: offset,
                    read_length: length,
                    read_id: 1,
                }],
                15,
            ),
            tonic::Code::OutOfRange,
        );
    }
    let range = pb::ReadRange {
        read_id: 7,
        ..Default::default()
    };
    submit(&mut ranges, vec![range], 15).unwrap();
    assert_code(
        submit(&mut ranges, vec![range], 15),
        tonic::Code::InvalidArgument,
    );
    assert_code(
        submit(&mut ranges, vec![range; 101], 15),
        tonic::Code::InvalidArgument,
    );
    ranges.clear();
    submit(
        &mut ranges,
        (0..100)
            .map(|read_id| pb::ReadRange {
                read_id,
                ..Default::default()
            })
            .collect(),
        15,
    )
    .unwrap();
    submit(
        &mut ranges,
        (100..200)
            .map(|read_id| pb::ReadRange {
                read_id,
                ..Default::default()
            })
            .collect(),
        15,
    )
    .unwrap();
    assert_eq!(ranges.len(), 200);
}
