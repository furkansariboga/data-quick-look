//! An allocator with an upper limit for all memory that the Rust code holds.
//!
//! A small damaged or hostile file can unpack to many gigabytes. Decompressors
//! that fill a growing buffer get an error at the limit, and the file is
//! reported as too large. Other code ends the process, which is still better than
//! a Mac without free memory.

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};

const LIMIT: usize = 3 << 30;

struct Limited;

static USED: AtomicUsize = AtomicUsize::new(0);

/// All memory that the Rust code holds now.
pub fn used() -> usize {
    USED.load(Ordering::Relaxed)
}

fn reserve(size: usize) -> bool {
    if USED.fetch_add(size, Ordering::Relaxed).saturating_add(size) <= LIMIT {
        return true;
    }
    USED.fetch_sub(size, Ordering::Relaxed);
    false
}

// SAFETY: every request goes to the system allocator unchanged, or fails with null.
unsafe impl GlobalAlloc for Limited {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if !reserve(layout.size()) {
            return std::ptr::null_mut();
        }
        let p = unsafe { System.alloc(layout) };
        if p.is_null() {
            USED.fetch_sub(layout.size(), Ordering::Relaxed);
        }
        p
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        if !reserve(layout.size()) {
            return std::ptr::null_mut();
        }
        let p = unsafe { System.alloc_zeroed(layout) };
        if p.is_null() {
            USED.fetch_sub(layout.size(), Ordering::Relaxed);
        }
        p
    }

    unsafe fn dealloc(&self, p: *mut u8, layout: Layout) {
        unsafe { System.dealloc(p, layout) };
        USED.fetch_sub(layout.size(), Ordering::Relaxed);
    }

    unsafe fn realloc(&self, p: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        let more = size.saturating_sub(layout.size());
        if !reserve(more) {
            return std::ptr::null_mut();
        }
        let new = unsafe { System.realloc(p, layout, size) };
        if new.is_null() {
            USED.fetch_sub(more, Ordering::Relaxed);
        } else {
            USED.fetch_sub(layout.size().saturating_sub(size), Ordering::Relaxed);
        }
        new
    }
}

#[global_allocator]
static ALLOCATOR: Limited = Limited;
