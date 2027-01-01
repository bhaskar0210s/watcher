//! The samplers: plain reads of the kernel, the IORegistry and the SMC.

pub mod cpu;
pub mod engine;
pub mod gpu;
pub mod history;
pub mod memory;
pub mod ports;
pub mod processes;
pub mod sensors;
pub mod smc;

use crate::sys::cg::*;

/// An integer IORegistry property: a CFNumber, or a little-endian CFData of at
/// least four bytes. -1 when missing.
pub(crate) fn int_property(value: *const CFType) -> i32 {
    let mut result: i32 = -1;
    if value.is_null() {
        return result;
    }
    unsafe {
        let kind = CFGetTypeID(value.cast());
        if kind == CFNumberGetTypeID() {
            CFNumberGetValue(value.cast(), K_CF_NUMBER_INT_TYPE, (&raw mut result).cast());
        } else if kind == CFDataGetTypeID() && CFDataGetLength(value.cast()) >= 4 {
            let b = core::slice::from_raw_parts(CFDataGetBytePtr(value.cast()), 4);
            result = i32::from_le_bytes([b[0], b[1], b[2], b[3]]);
        }
    }
    result
}
