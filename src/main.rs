//! Watcher: a quiet, native system monitor for the Mac menu bar.
//!
//! It runs without Rust's standard library: AppKit, CoreGraphics and the
//! kernel are reached through the small hand-written bindings in `sys`, and
//! memory comes from the system allocator. That keeps the app tiny.

#![cfg_attr(not(test), no_std)]
#![cfg_attr(not(test), no_main)]
// Tests exercise the samplers and drawing only; the AppKit shell is unused there.
#![cfg_attr(test, allow(dead_code))]

extern crate alloc;

#[macro_use]
mod sys;
mod app;
mod sampler;
mod ui;

#[cfg(not(test))]
mod runtime {
    use core::alloc::{GlobalAlloc, Layout};
    use core::ffi::c_void;
    use core::ptr;

    use crate::sys::os;

    /// The system malloc, which already aligns to 16 bytes.
    struct Malloc;

    const MALLOC_ALIGN: usize = 16;

    unsafe impl GlobalAlloc for Malloc {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            unsafe {
                if layout.align() <= MALLOC_ALIGN {
                    return os::malloc(layout.size()).cast();
                }
                let mut out: *mut c_void = ptr::null_mut();
                if os::posix_memalign(&mut out, layout.align(), layout.size()) != 0 {
                    return ptr::null_mut();
                }
                out.cast()
            }
        }

        unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
            unsafe {
                if layout.align() <= MALLOC_ALIGN {
                    return os::calloc(1, layout.size()).cast();
                }
                let p = self.alloc(layout);
                if !p.is_null() {
                    ptr::write_bytes(p, 0, layout.size());
                }
                p
            }
        }

        unsafe fn dealloc(&self, p: *mut u8, _: Layout) {
            unsafe { os::free(p.cast()) }
        }

        unsafe fn realloc(&self, p: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
            unsafe {
                if layout.align() <= MALLOC_ALIGN {
                    return os::realloc(p.cast(), new_size).cast();
                }
                let new = self.alloc(Layout::from_size_align_unchecked(new_size, layout.align()));
                if !new.is_null() {
                    ptr::copy_nonoverlapping(p, new, layout.size().min(new_size));
                    os::free(p.cast());
                }
                new
            }
        }
    }

    #[global_allocator]
    static ALLOCATOR: Malloc = Malloc;

    #[panic_handler]
    fn panic(_: &core::panic::PanicInfo) -> ! {
        unsafe { os::abort() }
    }

    /// The prebuilt `alloc` refers to this even though nothing unwinds (panics
    /// abort); release builds optimise the reference away, debug builds need it.
    #[unsafe(no_mangle)]
    extern "C" fn rust_eh_personality() {}
}

#[cfg(not(test))]
#[unsafe(no_mangle)]
extern "C" fn main(argc: i32, argv: *const *const core::ffi::c_char) -> i32 {
    app::main(argc, argv)
}
