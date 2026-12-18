//! What Luau's C runtime needs from the module it is linked into, as the browser spike
//! found (`.claude/docs/spikes.md`, "Three rules for the client crate"):
//!
//! 1. One allocator: Rust allocates through the C runtime's `posix_memalign` and
//!    `free`, so both sides manage the same memory.
//! 2. The C runtime is initialised once, by [`initialise`]. Referring to
//!    `__wasm_call_ctors` here is also what stops the linker from wrapping every
//!    exported function in a constructor and destructor call.
//!
//! Calling a foreign function is `unsafe`, which the workspace denies; it is allowed in
//! this module alone, and each block says why it is sound.
#![allow(unsafe_code)]

use std::alloc::{GlobalAlloc, Layout};
use std::ffi::c_void;
use std::sync::Once;

extern "C" {
    fn posix_memalign(out: *mut *mut c_void, align: usize, size: usize) -> i32;
    fn free(pointer: *mut c_void);
    fn __wasm_call_ctors();
}

struct CAllocator;

// SAFETY: `posix_memalign` returns memory of at least `size` bytes aligned to `align`,
// or fails and is reported as null, which `GlobalAlloc` allows. `align` is raised to
// the pointer size, the least `posix_memalign` accepts; a layout's alignment is always
// a power of two. `free` takes exactly what `posix_memalign` gave.
unsafe impl GlobalAlloc for CAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let mut pointer = std::ptr::null_mut();
        let align = layout.align().max(std::mem::size_of::<usize>());
        // SAFETY: `pointer` is a valid place to write the result; see above.
        if unsafe { posix_memalign(&mut pointer, align, layout.size()) } != 0 {
            return std::ptr::null_mut();
        }
        pointer.cast()
    }

    unsafe fn dealloc(&self, pointer: *mut u8, _: Layout) {
        // SAFETY: `pointer` came from `alloc`, so from `posix_memalign`.
        unsafe { free(pointer.cast()) }
    }
}

#[global_allocator]
static ALLOCATOR: CAllocator = CAllocator;

/// Initialises the C runtime, the first time it is called. The page must have handed
/// the WASI functions the module's memory first.
pub fn initialise() {
    static ONCE: Once = Once::new();
    // SAFETY: the linker made `__wasm_call_ctors` to run the C runtime's constructors,
    // which must run once before any C code; `Once` sees that they do.
    ONCE.call_once(|| unsafe { __wasm_call_ctors() });
}
