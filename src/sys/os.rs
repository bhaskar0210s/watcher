//! libSystem (the C library, Mach, libproc, libdispatch, libm) and IOKit.

use alloc::boxed::Box;
use core::ffi::{CStr, c_char, c_void};

use super::cg::{CFDictionary, CFString, CFType};
use super::objc::Pool;

#[link(name = "System")]
unsafe extern "C" {
    pub fn malloc(size: usize) -> *mut c_void;
    pub fn calloc(count: usize, size: usize) -> *mut c_void;
    pub fn realloc(ptr: *mut c_void, size: usize) -> *mut c_void;
    pub fn free(ptr: *mut c_void);
    pub fn posix_memalign(out: *mut *mut c_void, alignment: usize, size: usize) -> i32;
    pub fn abort() -> !;
    pub fn malloc_zone_pressure_relief(zone: *mut c_void, goal: usize) -> usize;

    pub fn snprintf(buffer: *mut c_char, size: usize, format: *const c_char, ...) -> i32;
    pub fn strtod(s: *const c_char, end: *mut *mut c_char) -> f64;
    pub fn strtol(s: *const c_char, end: *mut *mut c_char, base: i32) -> i64;
    pub fn atoi(s: *const c_char) -> i32;
    pub fn strcmp(a: *const c_char, b: *const c_char) -> i32;

    pub fn write(fd: i32, buffer: *const c_void, count: usize) -> isize;
    pub fn read(fd: i32, buffer: *mut c_void, count: usize) -> isize;
    pub fn close(fd: i32) -> i32;
    pub fn pipe(fds: *mut i32) -> i32;
    pub fn waitpid(pid: i32, status: *mut i32, options: i32) -> i32;
    pub fn kill(pid: i32, signal: i32) -> i32;
    pub fn usleep(microseconds: u32) -> i32;
    pub fn __error() -> *mut i32;

    pub fn posix_spawn(
        pid: *mut i32,
        path: *const c_char,
        actions: *const *mut c_void,
        attributes: *const *mut c_void,
        argv: *const *const c_char,
        envp: *const *const c_char,
    ) -> i32;
    pub fn posix_spawn_file_actions_init(actions: *mut *mut c_void) -> i32;
    pub fn posix_spawn_file_actions_addopen(
        actions: *mut *mut c_void,
        fd: i32,
        path: *const c_char,
        flags: i32,
        mode: u16,
    ) -> i32;
    pub fn posix_spawn_file_actions_adddup2(actions: *mut *mut c_void, fd: i32, new_fd: i32) -> i32;
    pub fn posix_spawn_file_actions_destroy(actions: *mut *mut c_void) -> i32;
    pub fn posix_spawnattr_init(attributes: *mut *mut c_void) -> i32;
    pub fn posix_spawnattr_setflags(attributes: *mut *mut c_void, flags: i16) -> i32;
    pub fn posix_spawnattr_set_qos_class_np(attributes: *mut *mut c_void, qos: u32) -> i32;
    pub fn posix_spawnattr_destroy(attributes: *mut *mut c_void) -> i32;

    pub fn proc_listallpids(buffer: *mut c_void, size: i32) -> i32;
    pub fn proc_pid_rusage(pid: i32, flavor: i32, buffer: *mut c_void) -> i32;
    pub fn proc_name(pid: i32, buffer: *mut c_void, size: u32) -> i32;
    pub fn proc_pidpath(pid: i32, buffer: *mut c_void, size: u32) -> i32;
    pub fn sysctlbyname(
        name: *const c_char,
        old: *mut c_void,
        old_len: *mut usize,
        new: *mut c_void,
        new_len: usize,
    ) -> i32;

    pub fn mach_host_self() -> u32;
    pub static mach_task_self_: u32;
    pub static vm_page_size: usize;
    pub fn host_processor_info(
        host: u32,
        flavor: i32,
        count: *mut u32,
        info: *mut *mut i32,
        info_count: *mut u32,
    ) -> i32;
    pub fn host_statistics64(host: u32, flavor: i32, info: *mut i32, count: *mut u32) -> i32;
    pub fn vm_deallocate(task: u32, address: usize, size: usize) -> i32;

    pub fn round(x: f64) -> f64;
    pub fn ceil(x: f64) -> f64;
    pub fn lround(x: f64) -> i64;
}

pub const O_RDONLY: i32 = 0;
pub const O_WRONLY: i32 = 1;
pub const EINTR: i32 = 4;
pub const EPERM: i32 = 1;
pub const POSIX_SPAWN_CLOEXEC_DEFAULT: i16 = 0x4000;
pub const QOS_CLASS_UTILITY: u32 = 0x11;
pub const RUSAGE_INFO_V0: i32 = 0;
pub const PROC_PIDPATHINFO_MAXSIZE: usize = 4096;
pub const MAXCOMLEN: usize = 16;

pub fn errno() -> i32 {
    unsafe { *__error() }
}

/// `sysctlbyname` into a plain value. Returns false if the name is unknown.
pub fn sysctl<T>(name: &CStr, value: &mut T) -> bool {
    let mut len = core::mem::size_of::<T>();
    unsafe { sysctlbyname(name.as_ptr(), (value as *mut T).cast(), &mut len, core::ptr::null_mut(), 0) == 0 }
}

/// The calling process's phys_footprint etc. (`struct rusage_info_v0`).
#[repr(C)]
pub struct RusageInfoV0 {
    pub uuid: [u8; 16],
    pub user_time: u64,
    pub system_time: u64,
    pub pkg_idle_wkups: u64,
    pub interrupt_wkups: u64,
    pub pageins: u64,
    pub wired_size: u64,
    pub resident_size: u64,
    pub phys_footprint: u64,
    pub proc_start_abstime: u64,
    pub proc_exit_abstime: u64,
}
const _: () = assert!(core::mem::size_of::<RusageInfoV0>() == 96);

/// A process's physical footprint, or None if it belongs to another user.
pub fn footprint(pid: i32) -> Option<u64> {
    let mut info = core::mem::MaybeUninit::<RusageInfoV0>::uninit();
    if unsafe { proc_pid_rusage(pid, RUSAGE_INFO_V0, info.as_mut_ptr().cast()) } != 0 {
        return None;
    }
    Some(unsafe { info.assume_init() }.phys_footprint)
}

// ---------------------------------------------------------------------------
// Math (libm, which core lacks)

pub fn roundf(x: f64) -> f64 {
    unsafe { round(x) }
}

pub fn ceilf(x: f64) -> f64 {
    unsafe { ceil(x) }
}

pub fn lroundf(x: f64) -> i64 {
    unsafe { lround(x) }
}

// ---------------------------------------------------------------------------
// libdispatch

unsafe extern "C" {
    static _dispatch_main_q: u8;
    fn dispatch_async_f(queue: *mut c_void, context: *mut c_void, work: unsafe extern "C" fn(*mut c_void));
    fn dispatch_after_f(when: u64, queue: *mut c_void, context: *mut c_void, work: unsafe extern "C" fn(*mut c_void));
    fn dispatch_time(when: u64, delta: i64) -> u64;
    fn dispatch_queue_create(label: *const c_char, attributes: *mut c_void) -> *mut c_void;
    fn dispatch_queue_attr_make_with_qos_class(attributes: *mut c_void, qos: u32, priority: i32) -> *mut c_void;
}

/// A dispatch queue. Queues made here live for the rest of the process.
#[derive(Clone, Copy)]
pub struct Queue(*mut c_void);

unsafe impl Send for Queue {}

impl Queue {
    pub fn main() -> Queue {
        Queue(&raw const _dispatch_main_q as *mut c_void)
    }

    /// A serial queue at utility QoS.
    pub fn utility(label: &'static CStr) -> Queue {
        unsafe {
            let attributes = dispatch_queue_attr_make_with_qos_class(core::ptr::null_mut(), QOS_CLASS_UTILITY, 0);
            Queue(dispatch_queue_create(label.as_ptr(), attributes))
        }
    }

    /// Runs `work` on this queue, inside an autorelease pool.
    pub fn run<F: FnOnce() + Send + 'static>(self, work: F) {
        let context = Box::into_raw(Box::new(work));
        unsafe { dispatch_async_f(self.0, context.cast(), trampoline::<F>) }
    }

    /// Runs `work` on this queue after `seconds`.
    pub fn run_after<F: FnOnce() + Send + 'static>(self, seconds: f64, work: F) {
        let context = Box::into_raw(Box::new(work));
        unsafe {
            let when = dispatch_time(0, (seconds * 1e9) as i64);
            dispatch_after_f(when, self.0, context.cast(), trampoline::<F>)
        }
    }
}

unsafe extern "C" fn trampoline<F: FnOnce()>(context: *mut c_void) {
    let work = unsafe { Box::from_raw(context.cast::<F>()) };
    let _pool = Pool::new();
    work();
}

// ---------------------------------------------------------------------------
// IOKit

pub const K_IO_MAIN_PORT_DEFAULT: u32 = 0;
pub const K_IO_REGISTRY_ITERATE_RECURSIVELY: u32 = 1;
pub const K_IO_REGISTRY_ITERATE_PARENTS: u32 = 2;

#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    pub fn IOServiceMatching(name: *const c_char) -> *mut CFDictionary;
    pub fn IOServiceGetMatchingServices(main_port: u32, matching: *mut CFDictionary, iterator: *mut u32) -> i32;
    pub fn IOServiceGetMatchingService(main_port: u32, matching: *mut CFDictionary) -> u32;
    pub fn IOIteratorNext(iterator: u32) -> u32;
    pub fn IOObjectRelease(object: u32) -> i32;
    pub fn IORegistryEntryCreateCFProperty(
        entry: u32,
        key: *const CFString,
        allocator: *const c_void,
        options: u32,
    ) -> *mut CFType;
    pub fn IORegistryEntrySearchCFProperty(
        entry: u32,
        plane: *const c_char,
        key: *const CFString,
        allocator: *const c_void,
        options: u32,
    ) -> *mut CFType;
    pub fn IORegistryEntryFromPath(main_port: u32, path: *const c_char) -> u32;
    pub fn IORegistryEntryGetChildIterator(entry: u32, plane: *const c_char, iterator: *mut u32) -> i32;
    pub fn IOServiceOpen(service: u32, owning_task: u32, kind: u32, connection: *mut u32) -> i32;
    pub fn IOServiceClose(connection: u32) -> i32;
    pub fn IOConnectCallStructMethod(
        connection: u32,
        selector: u32,
        input: *const c_void,
        input_size: usize,
        output: *mut c_void,
        output_size: *mut usize,
    ) -> i32;
}
