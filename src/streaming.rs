use std::pin::Pin;
use std::task::{Context, Poll};

use axum::body::{Body, Bytes, HttpBody};
use http_body::{Frame, SizeHint};

pub struct OnEnd<F: FnOnce()> {
    body: Body,
    end: Option<F>,
}

impl<F: FnOnce()> OnEnd<F> {
    pub const fn new(body: Body, end: F) -> Self {
        Self { body, end: Some(end) }
    }

    fn end(&mut self) {
        if let Some(end) = self.end.take() {
            end();
        }
    }
}

impl<F: FnOnce() + Unpin> HttpBody for OnEnd<F> {
    type Data = Bytes;
    type Error = axum::Error;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, axum::Error>>> {
        let polled = Pin::new(&mut self.body).poll_frame(context);
        if matches!(polled, Poll::Ready(None | Some(Err(_)))) {
            self.end();
        }
        polled
    }

    fn is_end_stream(&self) -> bool {
        self.body.is_end_stream()
    }

    fn size_hint(&self) -> SizeHint {
        self.body.size_hint()
    }
}

impl<F: FnOnce()> Drop for OnEnd<F> {
    fn drop(&mut self) {
        self.end();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use axum::body::{Body, to_bytes};

    use super::OnEnd;

    fn counted() -> (Arc<AtomicUsize>, impl FnOnce() + Unpin + Send + 'static) {
        let ends = Arc::new(AtomicUsize::new(0));
        let counter = ends.clone();
        (ends, move || {
            counter.fetch_add(1, Ordering::SeqCst);
        })
    }

    #[tokio::test]
    async fn a_body_read_to_its_end_runs_the_callback_once() {
        let (ends, end) = counted();

        let bytes = to_bytes(Body::new(OnEnd::new(Body::from("done"), end)), usize::MAX)
            .await
            .unwrap();

        assert_eq!(bytes, "done");
        assert_eq!(ends.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn a_body_dropped_before_its_end_still_runs_the_callback() {
        let (ends, end) = counted();

        drop(OnEnd::new(Body::from("unread"), end));

        assert_eq!(ends.load(Ordering::SeqCst), 1);
    }
}
