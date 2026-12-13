use alloc::string::String;
use core::ptr;

use crate::sys::cg::*;
use crate::sys::os::*;

#[derive(Clone, Copy, Default)]
pub struct GpuUsage {
    pub utilization: f64, // 0...1
    pub renderer: f64,
    pub tiler: f64,
    pub available: bool,
}

/// Reads the GPU driver's PerformanceStatistics from the IORegistry.
pub struct GpuMonitor {
    service: u32, // io_service_t of the accelerator
    usage: GpuUsage,
    model: String,
    cores: i32,
}

fn find_accelerator() -> u32 {
    let mut iterator = 0u32;
    unsafe {
        if IOServiceGetMatchingServices(K_IO_MAIN_PORT_DEFAULT, IOServiceMatching(c"IOAccelerator".as_ptr()), &mut iterator)
            != 0
        {
            return 0;
        }
        let mut found = 0u32;
        loop {
            let service = IOIteratorNext(iterator);
            if service == 0 {
                break;
            }
            let stats = CFRef::adopt(IORegistryEntryCreateCFProperty(
                service,
                cfstr!("PerformanceStatistics"),
                ptr::null(),
                0,
            ));
            if !stats.is_null() && found == 0 {
                found = service;
            } else {
                IOObjectRelease(service);
            }
        }
        IOObjectRelease(iterator);
        found
    }
}

/// A "… %" entry of the statistics as 0...1.
fn percent(stats: *const CFDictionary, key: *mut CFString) -> Option<f64> {
    unsafe {
        let number = CFDictionaryGetValue(stats.cast(), key.cast());
        let mut value: f64 = 0.0;
        if number.is_null()
            || CFGetTypeID(number) != CFNumberGetTypeID()
            || CFNumberGetValue(number, K_CF_NUMBER_DOUBLE_TYPE, (&raw mut value).cast()) == 0
        {
            return None;
        }
        Some((value / 100.0).clamp(0.0, 1.0))
    }
}

impl GpuMonitor {
    pub fn new() -> GpuMonitor {
        let mut monitor = GpuMonitor { service: find_accelerator(), usage: GpuUsage::default(), model: String::new(), cores: 0 };
        if monitor.service != 0 {
            unsafe {
                let model = CFRef::adopt(IORegistryEntryCreateCFProperty(monitor.service, cfstr!("model"), ptr::null(), 0));
                if !model.is_null() && CFGetTypeID(model.get().cast()) == CFStringGetTypeID() {
                    let mut buffer = [0u8; 128];
                    if CFStringGetCString(model.get().cast(), buffer.as_mut_ptr().cast(), 128, K_CF_STRING_ENCODING_UTF8) != 0 {
                        let len = buffer.iter().position(|&b| b == 0).unwrap_or(0);
                        monitor.model = String::from(core::str::from_utf8(&buffer[..len]).unwrap_or(""));
                    }
                }
                let cores =
                    CFRef::adopt(IORegistryEntryCreateCFProperty(monitor.service, cfstr!("gpu-core-count"), ptr::null(), 0));
                if !cores.is_null() && CFGetTypeID(cores.get().cast()) == CFNumberGetTypeID() {
                    CFNumberGetValue(cores.get().cast(), K_CF_NUMBER_INT_TYPE, (&raw mut monitor.cores).cast());
                }
            }
        }
        monitor.sample();
        monitor
    }

    pub fn usage(&self) -> &GpuUsage {
        &self.usage
    }

    /// e.g. "Apple M1 Pro"
    pub fn model(&self) -> &str {
        &self.model
    }

    /// 0 when unknown
    pub fn cores(&self) -> i32 {
        self.cores
    }

    #[cfg(feature = "demo")]
    pub fn set_demo(&mut self, usage: GpuUsage, model: &str, cores: i32) {
        self.usage = usage;
        self.model = String::from(model);
        self.cores = cores;
    }

    pub fn sample(&mut self) -> &GpuUsage {
        self.usage.available = false;
        if self.service == 0 {
            self.service = find_accelerator();
            if self.service == 0 {
                return &self.usage;
            }
        }
        let stats = unsafe {
            CFRef::adopt(IORegistryEntryCreateCFProperty(self.service, cfstr!("PerformanceStatistics"), ptr::null(), 0))
        };
        if stats.is_null() {
            // The driver restarted; look it up again next tick.
            unsafe { IOObjectRelease(self.service) };
            self.service = 0;
            return &self.usage;
        }
        if unsafe { CFGetTypeID(stats.get().cast()) == CFDictionaryGetTypeID() } {
            let dict = stats.get() as *const CFDictionary;
            let u = &mut self.usage;
            match percent(dict, cfstr!("Device Utilization %")).or_else(|| percent(dict, cfstr!("GPU Activity(%)"))) {
                Some(value) => {
                    u.utilization = value;
                    u.available = true;
                }
                None => u.available = false,
            }
            if let Some(value) = percent(dict, cfstr!("Renderer Utilization %")) {
                u.renderer = value;
            }
            if let Some(value) = percent(dict, cfstr!("Tiler Utilization %")) {
                u.tiler = value;
            }
        }
        &self.usage
    }
}

impl Drop for GpuMonitor {
    fn drop(&mut self) {
        if self.service != 0 {
            unsafe { IOObjectRelease(self.service) };
        }
    }
}
