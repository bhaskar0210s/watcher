use alloc::vec;
use alloc::vec::Vec;
use core::ptr;

use crate::sys::cg::*;
use crate::sys::os::*;

const PROCESSOR_CPU_LOAD_INFO: i32 = 2;
const CPU_STATE_MAX: usize = 4;
const CPU_STATE_USER: usize = 0;
const CPU_STATE_SYSTEM: usize = 1;
const CPU_STATE_NICE: usize = 3;

pub struct CpuUsage {
    pub total: f64,     // 0...1 across all cores
    pub cores: Vec<f64>, // 0...1 per logical core
}

/// Per-core load from the kernel's tick counters (host_processor_info).
pub struct CpuMonitor {
    host: u32, // fetched once: mach_host_self() adds a port reference per call
    previous: Vec<u32>,
    efficiency: Vec<bool>,
    usage: CpuUsage,
}

impl CpuMonitor {
    pub fn new() -> CpuMonitor {
        let mut monitor = CpuMonitor {
            host: unsafe { mach_host_self() },
            previous: Vec::new(),
            efficiency: Vec::new(),
            usage: CpuUsage { total: 0.0, cores: Vec::new() },
        };
        monitor.sample(); // prime the counters so the next sample is a real delta
        monitor.efficiency = efficiency_map(monitor.usage.cores.len());
        monitor
    }

    pub fn usage(&self) -> &CpuUsage {
        &self.usage
    }

    /// true for efficiency cores, indexed like `CpuUsage::cores`.
    pub fn efficiency_cores(&self) -> &[bool] {
        &self.efficiency
    }

    #[cfg(feature = "demo")]
    pub fn set_demo(&mut self, total: f64, cores: &[f64], efficiency: &[bool]) {
        self.usage = CpuUsage { total, cores: cores.to_vec() };
        self.efficiency = efficiency.to_vec();
    }

    pub fn sample(&mut self) -> &CpuUsage {
        let mut count: u32 = 0;
        let mut info: *mut i32 = ptr::null_mut();
        let mut info_count: u32 = 0;
        let rc =
            unsafe { host_processor_info(self.host, PROCESSOR_CPU_LOAD_INFO, &mut count, &mut info, &mut info_count) };
        if rc != 0 {
            return &self.usage;
        }
        let n = count as usize;
        // One processor_cpu_load_info (CPU_STATE_MAX tick counters) per core.
        let ticks = unsafe { core::slice::from_raw_parts(info as *const u32, n * CPU_STATE_MAX) };
        if self.previous.len() != n * CPU_STATE_MAX {
            self.previous.clear();
            self.previous.resize(n * CPU_STATE_MAX, 0);
        }
        self.usage.cores.resize(n, 0.0);

        let (mut busy_all, mut total_all) = (0u64, 0u64);
        for (i, (now, before)) in ticks.chunks_exact(CPU_STATE_MAX).zip(self.previous.chunks_exact_mut(CPU_STATE_MAX)).enumerate() {
            let mut delta = [0u32; CPU_STATE_MAX];
            let mut total = 0u64;
            for s in 0..CPU_STATE_MAX {
                delta[s] = now[s].wrapping_sub(before[s]); // survives counter wrap
                before[s] = now[s];
                total += delta[s] as u64;
            }
            let busy = delta[CPU_STATE_USER] as u64 + delta[CPU_STATE_SYSTEM] as u64 + delta[CPU_STATE_NICE] as u64;
            self.usage.cores[i] = if total > 0 { busy as f64 / total as f64 } else { 0.0 };
            busy_all += busy;
            total_all += total;
        }
        self.usage.total = if total_all > 0 { busy_all as f64 / total_all as f64 } else { 0.0 };
        unsafe { vm_deallocate(mach_task_self_, info as usize, info_count as usize * 4) };
        &self.usage
    }
}

/// Each core's cluster type ("E" or "P") from the device tree. Falls back to
/// the convention that efficiency cores are numbered first.
fn efficiency_map(count: usize) -> Vec<bool> {
    let mut map = vec![false; count];
    let mut found = false;
    unsafe {
        let cpus = IORegistryEntryFromPath(K_IO_MAIN_PORT_DEFAULT, c"IODeviceTree:/cpus".as_ptr());
        let mut iterator = 0u32;
        if cpus != 0 && IORegistryEntryGetChildIterator(cpus, c"IODeviceTree".as_ptr(), &mut iterator) == 0 {
            loop {
                let cpu = IOIteratorNext(iterator);
                if cpu == 0 {
                    break;
                }
                let id = CFRef::adopt(IORegistryEntryCreateCFProperty(cpu, cfstr!("logical-cpu-id"), ptr::null(), 0));
                let kind = CFRef::adopt(IORegistryEntryCreateCFProperty(cpu, cfstr!("cluster-type"), ptr::null(), 0));
                let index = super::int_property(id.get());
                if !kind.is_null()
                    && CFGetTypeID(kind.get().cast()) == CFDataGetTypeID()
                    && CFDataGetLength(kind.get().cast()) > 0
                    && index >= 0
                    && (index as usize) < count
                {
                    map[index as usize] = *CFDataGetBytePtr(kind.get().cast()) == b'E';
                    found = true;
                }
                IOObjectRelease(cpu);
            }
            IOObjectRelease(iterator);
        }
        if cpus != 0 {
            IOObjectRelease(cpus);
        }
    }

    if !found {
        let mut e_cores: i32 = 0;
        if sysctl(c"hw.perflevel1.logicalcpu", &mut e_cores) {
            for slot in map.iter_mut().take(e_cores.max(0) as usize) {
                *slot = true;
            }
        }
    }
    map
}
