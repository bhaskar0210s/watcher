use crate::sys::os::*;

const HOST_VM_INFO64: i32 = 4;

/// `struct vm_statistics64`. Only the fields Watcher reads are named; the rest
/// of the macOS 27 SDK's 416-byte struct is kept as padding so that the kernel
/// never writes past it.
#[repr(C)]
#[allow(dead_code)]
struct VmStatistics64 {
    free_count: u32,
    active_count: u32,
    inactive_count: u32,
    wire_count: u32,
    _counters: [u64; 9],
    purgeable_count: u32,
    speculative_count: u32,
    _compressor: [u64; 4],
    compressor_page_count: u32,
    throttled_count: u32,
    external_page_count: u32,
    internal_page_count: u32,
    _rest: [u64; 34],
}
const _: () = assert!(core::mem::size_of::<VmStatistics64>() == 416);
const _: () = assert!(core::mem::offset_of!(VmStatistics64, purgeable_count) == 88);
const _: () = assert!(core::mem::offset_of!(VmStatistics64, compressor_page_count) == 128);
const _: () = assert!(core::mem::offset_of!(VmStatistics64, external_page_count) == 136);
const HOST_VM_INFO64_COUNT: u32 = (core::mem::size_of::<VmStatistics64>() / 4) as u32;

/// `struct xsw_usage`
#[repr(C)]
#[allow(dead_code)]
struct SwapUsage {
    total: u64,
    avail: u64,
    used: u64,
    page_size: u32,
    encrypted: u32,
}

/// Bytes, with the accounting Activity Monitor uses for "Memory Used".
#[derive(Clone, Copy, Default)]
pub struct MemoryUsage {
    pub total: f64,
    pub used: f64,
    pub app: f64,
    pub wired: f64,
    pub compressed: f64,
    pub free: f64,
    pub swap: f64,
}

pub struct MemoryMonitor {
    host: u32,
    usage: MemoryUsage,
}

impl MemoryMonitor {
    pub fn new() -> MemoryMonitor {
        let mut monitor = MemoryMonitor { host: unsafe { mach_host_self() }, usage: MemoryUsage::default() };
        let mut bytes: u64 = 0;
        if sysctl(c"hw.memsize", &mut bytes) {
            monitor.usage.total = bytes as f64;
        }
        monitor.sample();
        monitor
    }

    pub fn usage(&self) -> &MemoryUsage {
        &self.usage
    }

    #[cfg(feature = "demo")]
    pub fn set_demo(&mut self, usage: MemoryUsage) {
        self.usage = usage;
    }

    pub fn sample(&mut self) -> &MemoryUsage {
        let mut vm: VmStatistics64 = unsafe { core::mem::zeroed() };
        let mut count = HOST_VM_INFO64_COUNT;
        if unsafe { host_statistics64(self.host, HOST_VM_INFO64, (&raw mut vm).cast(), &mut count) } == 0 {
            let page = unsafe { vm_page_size } as f64;
            let active = vm.active_count as f64 * page;
            let inactive = vm.inactive_count as f64 * page;
            let speculative = vm.speculative_count as f64 * page;
            let wired = vm.wire_count as f64 * page;
            let compressed = vm.compressor_page_count as f64 * page;
            let purgeable = vm.purgeable_count as f64 * page;
            let external = vm.external_page_count as f64 * page;

            let u = &mut self.usage;
            u.used = active + inactive + speculative + wired + compressed - purgeable - external;
            u.wired = wired;
            u.compressed = compressed;
            u.app = u.used - wired - compressed;
            u.free = u.total - u.used;
        }

        let mut swap: SwapUsage = unsafe { core::mem::zeroed() };
        if sysctl(c"vm.swapusage", &mut swap) {
            self.usage.swap = swap.used as f64;
        }
        &self.usage
    }
}
