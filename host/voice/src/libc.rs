//! The C library libopus links against on wasm32 (wasm-libc/ declares
//! it): allocation over Rust's allocator, with each block's size in a
//! header word so `free`/`realloc` can rebuild its Layout. libopus only
//! allocates in `*_create`, so this is off every audio-thread path.

use std::alloc::{alloc, alloc_zeroed, dealloc, realloc as re, Layout};

const HDR: usize = 16; // keeps the payload 16-aligned, like malloc
const ALIGN: usize = 16;

unsafe fn layout(total: usize) -> Layout {
    Layout::from_size_align_unchecked(total, ALIGN)
}

unsafe fn finish(base: *mut u8, total: usize) -> *mut u8 {
    if base.is_null() {
        return base;
    }
    (base as *mut usize).write(total);
    base.add(HDR)
}

#[no_mangle]
pub unsafe extern "C" fn malloc(n: usize) -> *mut u8 {
    let total = n + HDR;
    finish(alloc(layout(total)), total)
}

#[no_mangle]
pub unsafe extern "C" fn calloc(n: usize, size: usize) -> *mut u8 {
    let total = n * size + HDR;
    finish(alloc_zeroed(layout(total)), total)
}

#[no_mangle]
pub unsafe extern "C" fn realloc(p: *mut u8, n: usize) -> *mut u8 {
    if p.is_null() {
        return malloc(n);
    }
    let base = p.sub(HDR);
    let old = (base as *const usize).read();
    let total = n + HDR;
    finish(re(base, layout(old), total), total)
}

#[no_mangle]
pub unsafe extern "C" fn free(p: *mut u8) {
    if p.is_null() {
        return;
    }
    let base = p.sub(HDR);
    dealloc(base, layout((base as *const usize).read()));
}

#[no_mangle]
pub extern "C" fn abort() -> ! {
    std::process::abort()
}
