//! BidiReadObject's data messages: how much each carries, the turns ranges take and when the
//! stream takes the next request.

use super::super::*;
use crate::grpc::test_support::{bucket_routing, put_keyed, routed_rpc_status};
use crate::{auth::Auth, service::state::State, storage::Catalog, test_support::TestDir};
use std::sync::Arc;

const BUCKET: &str = "bidi-frames";
const FRAME: i64 = 256 * 1024;

/// A disk-backed catalog holding `contents` as `object`, so that every read fills its frame.
async fn setup(contents: &[u8]) -> (TestDir, Arc<State>) {
    let dir = TestDir::new();
    let catalog = Catalog::open(&dir.0).await.unwrap();
    catalog
        .insert_bucket(crate::storage::test_fixtures::bucket(BUCKET, "p"))
        .await
        .unwrap();
    put_keyed(&catalog, BUCKET, "object", contents, None).await;
    let state = Arc::new(State::for_test(catalog, Auth::permissive()));
    (dir, state)
}

/// Runs one stream that sends `requests`, all of which have arrived before the first read, and
/// returns its final status and responses.
async fn exchange(
    state: &Arc<State>,
    requests: &[pb::BidiReadObjectRequest],
) -> (Status, Vec<pb::BidiReadObjectResponse>) {
    routed_rpc_status(
        "/google.storage.v2.Storage/BidiReadObject",
        None,
        &bucket_routing(BUCKET),
        requests,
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
    .await
}

fn opening(read_ranges: Vec<pb::ReadRange>) -> pb::BidiReadObjectRequest {
    pb::BidiReadObjectRequest {
        read_object_spec: Some(pb::BidiReadObjectSpec {
            bucket: format!("projects/_/buckets/{BUCKET}"),
            object: "object".into(),
            ..Default::default()
        }),
        read_ranges,
    }
}

fn range(read_id: i64, read_offset: i64, read_length: i64) -> pb::ReadRange {
    pb::ReadRange {
        read_id,
        read_offset,
        read_length,
    }
}

/// Each data message carries one checksummed frame of up to 256 KiB, as ReadObject's messages
/// do, and no more than its range has left. A range that is not finished goes to the back of the
/// queue, so ranges longer than a frame take turns, and a range with nothing left still gets one
/// message that ends it.
#[tokio::test]
async fn data_messages_carry_up_to_256_kib_and_ranges_take_turns() {
    const LENGTH: i64 = 600 * 1024;
    let contents: Vec<u8> = (0..700 * 1024).map(|index| (index % 251) as u8).collect();
    let size = i64::try_from(contents.len()).unwrap();
    let (_dir, state) = setup(&contents).await;
    let ranges = vec![
        range(1, 0, LENGTH),
        range(2, 100, LENGTH),
        range(3, size, 0),
        range(4, -10, 0),
    ];
    let (status, responses) = exchange(&state, &[opening(ranges)]).await;
    assert_eq!(status.code(), tonic::Code::Ok, "{status}");
    let (first, data) = responses.split_first().unwrap();
    assert!(first.metadata.is_some() && first.read_handle.is_some());
    assert!(first.object_data_ranges.is_empty());
    let sent: Vec<_> = data
        .iter()
        .map(|response| {
            assert!(response.metadata.is_none() && response.read_handle.is_none());
            let [part] = response.object_data_ranges.as_slice() else {
                panic!("{response:?}");
            };
            let selected = part.read_range.unwrap();
            let checksummed = part.checksummed_data.as_ref().unwrap();
            let content = &checksummed.content;
            assert_eq!(checksummed.crc32c, Some(crc32c::crc32c(content)));
            assert_eq!(i64::try_from(content.len()).unwrap(), selected.read_length);
            let start = usize::try_from(selected.read_offset).unwrap();
            assert_eq!(content, &contents[start..start + content.len()]);
            (
                selected.read_id,
                selected.read_offset,
                selected.read_length,
                part.range_end,
            )
        })
        .collect();
    let tail = LENGTH - 2 * FRAME;
    assert_eq!(
        sent,
        [
            (1, 0, FRAME, false),
            (2, 100, FRAME, false),
            (3, size, 0, true),
            (4, size - 10, 10, true),
            (1, FRAME, FRAME, false),
            (2, 100 + FRAME, FRAME, false),
            (1, 2 * FRAME, tail, true),
            (2, 100 + 2 * FRAME, tail, true),
        ]
    );
    state.catalog.close().await.unwrap();
}

/// Requests that have arrived are queued before the next read, until 100 ranges wait; then the
/// stream reads no request until a finished range leaves fewer, and a request taken while 99 wait
/// can raise the queue to 199. A late `read_object_spec`, which fails the stream, shows when the
/// stream took it: after the ranges it sent and before the ones it reports ABORTED.
#[tokio::test]
async fn arrived_requests_are_taken_before_reads_until_100_ranges_wait() {
    let (_dir, state) = setup(&[7; 300]).await;
    let ranges = |ids: std::ops::Range<i64>| ids.map(|id| range(id, id, 1)).collect::<Vec<_>>();
    // How many ranges the opening request and the next one queue, and how many finish before
    // the stream takes the late spec.
    for (opened, later, finished) in [(10, 10, 0), (100, 0, 1), (99, 100, 100)] {
        let total = opened + later;
        let mut requests = vec![opening(ranges(0..opened))];
        if later > 0 {
            requests.push(pb::BidiReadObjectRequest {
                read_ranges: ranges(opened..total),
                ..Default::default()
            });
        }
        requests.push(opening(Vec::new()));
        let (status, responses) = exchange(&state, &requests).await;
        assert_eq!(status.code(), tonic::Code::InvalidArgument, "{status}");
        assert_eq!(status.message(), LATE_SPEC);
        let sent: Vec<_> = responses
            .iter()
            .skip(1)
            .flat_map(|response| &response.object_data_ranges)
            .map(|part| part.read_range.unwrap().read_id)
            .collect();
        assert_eq!(sent, (0..finished).collect::<Vec<_>>(), "{opened} {later}");
        let rpc = RpcStatus::decode(status.details()).unwrap();
        let detail = pb::BidiReadObjectError::decode(rpc.details[0].value.as_slice()).unwrap();
        let aborted: Vec<_> = detail
            .read_range_errors
            .iter()
            .map(|error| (error.read_id, error.status.as_ref().unwrap().code))
            .collect();
        let expected: Vec<_> = (finished..total)
            .map(|id| (id, tonic::Code::Aborted as i32))
            .collect();
        assert_eq!(aborted, expected, "{opened} {later}");
    }
    state.catalog.close().await.unwrap();
}
