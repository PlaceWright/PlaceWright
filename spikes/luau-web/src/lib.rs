//! Spike: Luau through mlua, in the browser, in a wasm-bindgen module.
//! Throwaway code.

use mlua::thread::ThreadStatus;
use mlua::{Lua, MultiValue, Value};
use wasm_bindgen::prelude::*;

mod allocator {
    //! Rust and the WASI libc that Luau links against must share one allocator.
    use std::alloc::{GlobalAlloc, Layout};
    use std::ffi::c_void;

    struct LibcAllocator;

    extern "C" {
        fn posix_memalign(ptr: *mut *mut c_void, align: usize, size: usize) -> i32;
        fn free(ptr: *mut c_void);
    }

    unsafe impl GlobalAlloc for LibcAllocator {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            let mut ptr = std::ptr::null_mut();
            let align = layout.align().max(std::mem::size_of::<usize>());
            if posix_memalign(&mut ptr, align, layout.size()) != 0 {
                return std::ptr::null_mut();
            }
            ptr.cast()
        }
        unsafe fn dealloc(&self, ptr: *mut u8, _: Layout) {
            free(ptr.cast())
        }
    }

    #[global_allocator]
    static ALLOCATOR: LibcAllocator = LibcAllocator;
}

fn show(values: &MultiValue) -> String {
    values
        .iter()
        .map(|v| match v {
            Value::String(s) => s.to_string_lossy().to_string(),
            other => format!("{other:?}"),
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// Runs a script as a coroutine, resuming it each time it yields.
#[wasm_bindgen]
pub fn run_luau(source: &str) -> String {
    let mut log = Vec::new();
    let result = (|| -> mlua::Result<()> {
        let lua = Lua::new();
        let host_add = lua.create_function(|_, (a, b): (f64, f64)| Ok(a + b))?;
        lua.globals().set("host_add", host_add)?;
        let thread = lua.create_thread(lua.load(source).into_function()?)?;
        loop {
            let out: MultiValue = thread.resume(())?;
            if thread.status() == ThreadStatus::Resumable {
                log.push(format!("yielded: {}", show(&out)));
            } else {
                log.push(format!("returned: {}", show(&out)));
                return Ok(());
            }
        }
    })();
    if let Err(e) = result {
        log.push(format!("error: {e}"));
    }
    log.join("\n")
}

/// Diagnostic stages, callable without any wasm-bindgen glue.
#[no_mangle]
pub extern "C" fn stage(n: i32) -> i32 {
    match n {
        0 => 7,
        1 => vec![1u8; 1000].len() as i32,
        2 => { let _lua = Lua::new(); 1 }
        3 => Lua::new().load("return 6 * 7").eval::<i32>().unwrap_or(-1),
        4 => {
            let lua = Lua::new();
            let f = lua.load("coroutine.yield(1) return 2").into_function().unwrap();
            let t = lua.create_thread(f).unwrap();
            let mut n = 0;
            for _ in 0..10 {
                let _: MultiValue = t.resume(()).unwrap();
                n += 1;
                if t.status() != ThreadStatus::Resumable {
                    break;
                }
            }
            n
        }
        5 => run_luau("return 6 * 7").len() as i32,
        _ => -2,
    }
}

// The module is called many times, so the C runtime's constructors must run exactly
// once. Referencing `__wasm_call_ctors` here stops the linker from wrapping every
// export in a constructor and destructor call, which corrupts libc state on the
// second call.
extern "C" {
    fn __wasm_call_ctors();
}

/// Call once, after the page has given the WASI shim the module memory.
#[wasm_bindgen]
pub fn init_runtime() {
    unsafe { __wasm_call_ctors() }
}
