use std::alloc::{GlobalAlloc, Layout};
use std::cell::Cell;
use std::pin::Pin;
use std::ptr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::task::{Context, Poll};

static INSTALLED: AtomicBool = AtomicBool::new(false);

thread_local! {
    static CURRENT: Cell<*const Usage> = const { Cell::new(ptr::null()) };
}

pub struct CountingAllocator<A> {
    inner: A,
}

impl<A> CountingAllocator<A> {
    pub const fn new(inner: A) -> Self {
        Self { inner }
    }
}

unsafe impl<A: GlobalAlloc> GlobalAlloc for CountingAllocator<A> {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let pointer = unsafe { self.inner.alloc(layout) };
        if !pointer.is_null() {
            counted(|usage| usage.grow(layout.size()));
        }
        pointer
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        let pointer = unsafe { self.inner.alloc_zeroed(layout) };
        if !pointer.is_null() {
            counted(|usage| usage.grow(layout.size()));
        }
        pointer
    }

    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        unsafe { self.inner.dealloc(pointer, layout) };
        counted(|usage| usage.shrink(layout.size()));
    }

    unsafe fn realloc(&self, pointer: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let moved = unsafe { self.inner.realloc(pointer, layout, new_size) };
        if !moved.is_null() {
            counted(|usage| {
                usage.shrink(layout.size());
                usage.grow(new_size);
            });
        }
        moved
    }
}

fn counted(count: impl FnOnce(&Usage)) {
    if !INSTALLED.load(Ordering::Relaxed) {
        INSTALLED.store(true, Ordering::Relaxed);
    }
    let _ = CURRENT.try_with(|current| {
        let usage = current.get();
        if !usage.is_null() {
            count(unsafe { &*usage });
        }
    });
}

pub fn installed() -> bool {
    INSTALLED.load(Ordering::Relaxed)
}

#[derive(Default)]
pub struct Usage {
    live: AtomicU64,
    peak: AtomicU64,
}

impl Usage {
    fn grow(&self, bytes: usize) {
        let bytes = bytes as u64;
        let live = self.live.fetch_add(bytes, Ordering::Relaxed) + bytes;
        self.peak.fetch_max(live, Ordering::Relaxed);
    }

    fn shrink(&self, bytes: usize) {
        let _ = self.live.try_update(Ordering::Relaxed, Ordering::Relaxed, |live| {
            Some(live.saturating_sub(bytes as u64))
        });
    }

    pub fn peak(&self) -> u64 {
        self.peak.load(Ordering::Relaxed)
    }
}

pub struct Measured<F> {
    future: Pin<Box<F>>,
    usage: Arc<Usage>,
}

impl<F: Future> Measured<F> {
    pub fn new(future: F, usage: Arc<Usage>) -> Self {
        Self {
            future: Box::pin(future),
            usage,
        }
    }
}

impl<F: Future> Future for Measured<F> {
    type Output = F::Output;

    fn poll(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<F::Output> {
        let _polling = Polling::enter(&self.usage);
        self.future.as_mut().poll(context)
    }
}

struct Polling {
    previous: *const Usage,
}

impl Polling {
    fn enter(usage: &Arc<Usage>) -> Self {
        Self {
            previous: CURRENT.replace(Arc::as_ptr(usage)),
        }
    }
}

impl Drop for Polling {
    fn drop(&mut self) {
        CURRENT.set(self.previous);
    }
}
