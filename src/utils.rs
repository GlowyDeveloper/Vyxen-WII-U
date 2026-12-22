use alloc::{sync::Arc, task::Wake};
use core::{
    future::Future,
    pin::pin,
    task::{Context, Poll, Waker},
};

/// Blocks this current thread to run a Future.
pub fn block_on<F>(fut: F) -> Result<F::Output, crate::error::Error>
where
    F: Future,
{
    struct NoopWaker;

    impl Wake for NoopWaker {
        fn wake(self: Arc<Self>) {}
    }

    let mut fut = pin!(fut);
    let waker = Waker::from(Arc::new(NoopWaker));
    let mut cx = Context::from_waker(&waker);

    loop {
        match fut.as_mut().poll(&mut cx) {
            Poll::Ready(r) => return Ok(r),
            Poll::Pending => {
                core::hint::spin_loop();
            }
        }
    }
}
