use super::*;
use tonic::codegen::tokio_stream::StreamExt;

const FAILURE: &str = "test producer failed; retry the call";

#[tokio::test]
async fn a_panicking_producer_ends_the_stream_with_internal_after_its_responses() {
    let mut responses =
        TaskResponses::spawn("test-panicking-producer", 1, FAILURE, |tx| async move {
            tx.send(Ok(1)).await.unwrap();
            panic!("injected producer panic");
        });
    assert_eq!(responses.next().await.unwrap().unwrap(), 1);
    let status = responses.next().await.unwrap().unwrap_err();
    assert_eq!(status.code(), tonic::Code::Internal);
    assert_eq!(status.message(), FAILURE);
    let source = std::error::Error::source(&status).unwrap();
    assert!(
        source
            .downcast_ref::<tokio::task::JoinError>()
            .unwrap()
            .is_panic()
    );
    assert!(responses.next().await.is_none());
}

#[tokio::test]
async fn a_returning_producer_ends_the_stream_cleanly() {
    let responses = TaskResponses::spawn("test-returning-producer", 1, FAILURE, |tx| async move {
        for value in [1, 2] {
            tx.send(Ok(value)).await.unwrap();
        }
    });
    let collected: Vec<_> = responses.collect().await;
    assert_eq!(
        collected
            .into_iter()
            .map(Result::unwrap)
            .collect::<Vec<_>>(),
        [1, 2]
    );
}

#[tokio::test]
async fn a_producer_error_is_the_last_response() {
    let responses =
        TaskResponses::<u8>::spawn("test-failing-producer", 1, FAILURE, |tx| async move {
            let _ = tx.send(Err(Status::not_found("missing"))).await;
        });
    let collected: Vec<_> = responses.collect().await;
    let [Err(status)] = collected.as_slice() else {
        panic!("{collected:?}");
    };
    assert_eq!(status.code(), tonic::Code::NotFound);
}

/// A client that cancels drops the stream, and the producer sees its channel close, so watching
/// the task never keeps a cancelled producer running.
#[tokio::test]
async fn dropping_the_stream_closes_the_producers_channel() {
    let (ended, ending) = tokio::sync::oneshot::channel();
    let mut responses =
        TaskResponses::spawn("test-cancelled-producer", 1, FAILURE, |tx| async move {
            tx.send(Ok(1)).await.unwrap();
            tx.closed().await;
            ended.send(()).unwrap();
        });
    assert_eq!(responses.next().await.unwrap().unwrap(), 1);
    drop(responses);
    tokio::time::timeout(crate::test_support::HANG_GUARD, ending)
        .await
        .unwrap()
        .unwrap();
}
