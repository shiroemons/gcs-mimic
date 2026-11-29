//! The response stream of a bidirectional RPC whose responses a spawned task produces.

use std::{
    future::Future,
    pin::Pin,
    sync::Arc,
    task::{Context, Poll, ready},
};
use tokio::{sync::mpsc, task::JoinHandle};
use tonic::{Status, codegen::tokio_stream::Stream};

/// Where a producing task sends its responses.
pub(super) type Sender<T> = mpsc::Sender<Result<T, Status>>;

/// The responses a supervised task sends through a channel, ending the call cleanly only when the
/// task returned.
///
/// The channel closes when the task ends, whether it returned or panicked. A stream that only
/// forwarded the channel would end a call whose task panicked with OK trailers, and the client
/// would take the responses it got, missing ranges or the final resource, for the whole answer.
/// So once the channel closes this stream waits for the task, and a task that panicked or was
/// cancelled ends the call with one INTERNAL status. ReadObject produces inside its own stream,
/// so a panic there resets the HTTP/2 stream instead; both are failures a client can see.
pub(crate) struct TaskResponses<T> {
    responses: mpsc::Receiver<Result<T, Status>>,
    /// The producing task, until it has ended.
    task: Option<JoinHandle<()>>,
    /// The message of the status a task that did not return ends the call with.
    failure: &'static str,
}

impl<T: Send + 'static> TaskResponses<T> {
    /// Runs `producer` in a supervised task named `name`; it sends through a channel that holds
    /// `capacity` responses. A client whose task does not return gets `failure` as an INTERNAL
    /// status after the responses the task sent.
    pub(super) fn spawn<F>(
        name: &'static str,
        capacity: usize,
        failure: &'static str,
        producer: impl FnOnce(Sender<T>) -> F,
    ) -> Self
    where
        F: Future<Output = ()> + Send + 'static,
    {
        let (sender, responses) = mpsc::channel(capacity);
        let task = crate::task::spawn_supervised(name, producer(sender));
        Self {
            responses,
            task: Some(task),
            failure,
        }
    }
}

impl<T> Stream for TaskResponses<T> {
    type Item = Result<T, Status>;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        if let Some(response) = ready!(self.responses.poll_recv(cx)) {
            return Poll::Ready(Some(response));
        }
        let Some(task) = self.task.as_mut() else {
            return Poll::Ready(None);
        };
        // The task drops its sender as it ends, so it finishes right after the channel closes.
        let ended = ready!(Pin::new(task).poll(cx));
        self.task = None;
        Poll::Ready(ended.err().map(|error| {
            // The supervisor already reported the panic; the cause stays for logs.
            let mut status = Status::internal(self.failure);
            status.set_source(Arc::new(error));
            Err(status)
        }))
    }
}

#[cfg(test)]
mod tests;
