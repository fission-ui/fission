use fission_core::{Bytes, FissionDataStreamError};
use futures_core::Stream;
use std::collections::VecDeque;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};

const STREAM_QUEUE_CAPACITY: usize = 2;

#[derive(Default)]
struct BrowserDataStreamState {
    chunks: VecDeque<Result<Bytes, FissionDataStreamError>>,
    consumer_waker: Option<Waker>,
    producer_waker: Option<Waker>,
    done: bool,
    cancelled: bool,
}

pub(crate) struct BrowserDataStream {
    state: Arc<Mutex<BrowserDataStreamState>>,
}

#[derive(Clone)]
pub(crate) struct BrowserDataStreamSink {
    state: Arc<Mutex<BrowserDataStreamState>>,
}

pub(crate) fn browser_data_stream() -> (BrowserDataStream, BrowserDataStreamSink) {
    let state = Arc::new(Mutex::new(BrowserDataStreamState::default()));
    (
        BrowserDataStream {
            state: state.clone(),
        },
        BrowserDataStreamSink { state },
    )
}

impl Stream for BrowserDataStream {
    type Item = Result<Bytes, FissionDataStreamError>;

    fn poll_next(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        let mut state = self.state.lock().unwrap();
        if let Some(chunk) = state.chunks.pop_front() {
            if let Some(waker) = state.producer_waker.take() {
                waker.wake();
            }
            return Poll::Ready(Some(chunk));
        }
        if state.done {
            return Poll::Ready(None);
        }
        state.consumer_waker = Some(cx.waker().clone());
        Poll::Pending
    }
}

impl Drop for BrowserDataStream {
    fn drop(&mut self) {
        let mut state = self.state.lock().unwrap();
        state.cancelled = true;
        if let Some(waker) = state.producer_waker.take() {
            waker.wake();
        }
    }
}

impl BrowserDataStreamSink {
    pub(crate) async fn push(&self, chunk: Result<Bytes, FissionDataStreamError>) -> bool {
        let mut chunk = Some(chunk);
        std::future::poll_fn(|cx| {
            let mut state = self.state.lock().unwrap();
            if state.cancelled {
                return Poll::Ready(false);
            }
            if state.chunks.len() >= STREAM_QUEUE_CAPACITY {
                state.producer_waker = Some(cx.waker().clone());
                return Poll::Pending;
            }
            state.chunks.push_back(chunk.take().unwrap());
            if let Some(waker) = state.consumer_waker.take() {
                waker.wake();
            }
            Poll::Ready(true)
        })
        .await
    }

    pub(crate) fn finish(&self) {
        let mut state = self.state.lock().unwrap();
        state.done = true;
        if let Some(waker) = state.consumer_waker.take() {
            waker.wake();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::future::Future;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::task::Wake;

    #[test]
    fn dropping_the_reader_releases_a_blocked_file_producer() {
        #[derive(Default)]
        struct Notified(AtomicBool);
        impl Wake for Notified {
            fn wake(self: Arc<Self>) {
                self.0.store(true, Ordering::SeqCst);
            }
        }

        let (reader, sink) = browser_data_stream();
        let notified = Arc::new(Notified::default());
        let waker = Waker::from(notified.clone());
        let mut cx = Context::from_waker(&waker);
        for _ in 0..STREAM_QUEUE_CAPACITY {
            let push = std::pin::pin!(sink.push(Ok(Bytes::from_static(b"chunk"))));
            assert_eq!(push.poll(&mut cx), Poll::Ready(true));
        }
        let mut blocked = std::pin::pin!(sink.push(Ok(Bytes::from_static(b"next"))));
        assert_eq!(blocked.as_mut().poll(&mut cx), Poll::Pending);
        assert!(!notified.0.load(Ordering::SeqCst));
        drop(reader);
        assert!(notified.0.load(Ordering::SeqCst));
        assert_eq!(blocked.poll(&mut cx), Poll::Ready(false));
    }

    #[test]
    fn completed_browser_stream_ends_without_a_payload() {
        let (mut stream, sink) = browser_data_stream();
        sink.finish();
        let mut cx = Context::from_waker(Waker::noop());

        assert!(matches!(
            Pin::new(&mut stream).poll_next(&mut cx),
            Poll::Ready(None)
        ));
    }
}
