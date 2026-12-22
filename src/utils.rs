/// Runs a Future.
///
/// On native, it creates a second thread to be non-blocking.
///
/// On WASM, it is ran on the current thread, still non-blocking.
#[cfg(not(target_arch = "wasm32"))]
pub fn spawn_future(fut: impl Future<Output = ()> + Send + 'static) {
    std::thread::spawn(move || block_on(fut).unwrap());
}

/// Runs a Future.
///
/// On native, it creates a second thread to be non-blocking.
///
/// On WASM, it is ran on the current thread, still non-blocking.
#[cfg(target_arch = "wasm32")]
pub fn spawn_future(fut: impl Future<Output = ()> + 'static) {
    wasm_bindgen_futures::spawn_local(fut);
}

/// Blocks this current thread to run a Future.
///
/// Unsupported on WASM.
#[allow(unused_variables)]
pub fn block_on<F>(fut: F) -> Result<F::Output, crate::error::Error>
where
    F: Future,
{
    #[cfg(target_arch = "wasm32")]
    {
        Err(crate::error::CoreError::NotWASMCompatabile.into())
    }

    #[cfg(not(target_arch = "wasm32"))]
    {
        use std::{
            pin::pin,
            sync::Arc,
            task::{Context, Poll, Wake, Waker},
            thread::{self, Thread},
        };

        struct ThreadWaker(Thread);

        impl Wake for ThreadWaker {
            fn wake(self: Arc<Self>) {
                self.0.unpark();
            }
        }

        let mut fut = pin!(fut);
        let waker = Waker::from(Arc::new(ThreadWaker(thread::current())));
        let mut cx = Context::from_waker(&waker);

        loop {
            match fut.as_mut().poll(&mut cx) {
                Poll::Ready(r) => return Ok(r),
                Poll::Pending => thread::park(),
            }
        }
    }
}
