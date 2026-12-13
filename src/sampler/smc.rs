use alloc::string::String;
use alloc::vec::Vec;

use crate::sys::os::*;

pub const fn fourcc(s: &[u8; 4]) -> u32 {
    (s[0] as u32) << 24 | (s[1] as u32) << 16 | (s[2] as u32) << 8 | s[3] as u32
}

// The AppleSMC user-client ABI: one 80-byte struct in, one out.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct SmcVersion {
    major: u8,
    minor: u8,
    build: u8,
    reserved: u8,
    release: u16,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct SmcPLimitData {
    version: u16,
    length: u16,
    cpu_p_limit: u32,
    gpu_p_limit: u32,
    mem_p_limit: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct SmcKeyInfoData {
    data_size: u32,
    data_type: u32,
    data_attributes: u8,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct SmcParam {
    key: u32,
    vers: SmcVersion,
    p_limit_data: SmcPLimitData,
    key_info: SmcKeyInfoData,
    result: u8,
    status: u8,
    data8: u8,
    data32: u32,
    bytes: [u8; 32],
}
const _: () = assert!(core::mem::size_of::<SmcParam>() == 80, "SmcParam must match the AppleSMC ABI");

const USER_CLIENT_METHOD: u32 = 2;
const READ_BYTES: u8 = 5;
const READ_KEY_INFO: u8 = 9;

#[derive(Clone, Copy)]
struct KeyInfo {
    key: u32,
    size: u32,
    kind: u32,
    exists: bool,
}

/// Read-only client for the AppleSMC kernel service (fans, temperatures, power).
pub struct Smc {
    connection: u32, // io_connect_t
    cache: Vec<KeyInfo>,
}

impl Smc {
    pub fn new() -> Smc {
        let mut smc = Smc { connection: 0, cache: Vec::new() };
        unsafe {
            let service = IOServiceGetMatchingService(K_IO_MAIN_PORT_DEFAULT, IOServiceMatching(c"AppleSMC".as_ptr()));
            if service == 0 {
                return smc;
            }
            let mut connection = 0u32;
            if IOServiceOpen(service, mach_task_self_, 0, &mut connection) == 0 {
                smc.connection = connection;
            }
            IOObjectRelease(service);
        }
        smc
    }

    pub fn is_open(&self) -> bool {
        self.connection != 0
    }

    fn call(&self, input: &SmcParam) -> Option<SmcParam> {
        let mut output = SmcParam::default();
        let mut size = core::mem::size_of::<SmcParam>();
        let rc = unsafe {
            IOConnectCallStructMethod(
                self.connection,
                USER_CLIENT_METHOD,
                (input as *const SmcParam).cast(),
                core::mem::size_of::<SmcParam>(),
                (&raw mut output).cast(),
                &mut size,
            )
        };
        (rc == 0 && output.result == 0).then_some(output)
    }

    fn info(&mut self, key: u32) -> Option<KeyInfo> {
        if let Some(cached) = self.cache.iter().find(|k| k.key == key) {
            return cached.exists.then_some(*cached);
        }
        let mut info = KeyInfo { key, size: 0, kind: 0, exists: false };
        if self.connection != 0 {
            let input = SmcParam { key, data8: READ_KEY_INFO, ..SmcParam::default() };
            if let Some(out) = self.call(&input) {
                if out.key_info.data_size > 0 && out.key_info.data_size <= 32 {
                    info.size = out.key_info.data_size;
                    info.kind = out.key_info.data_type;
                    info.exists = true;
                }
            }
        }
        self.cache.push(info);
        info.exists.then_some(info)
    }

    fn read_bytes(&self, info: &KeyInfo) -> Option<[u8; 32]> {
        let mut input = SmcParam { key: info.key, data8: READ_BYTES, ..SmcParam::default() };
        input.key_info.data_size = info.size;
        self.call(&input).map(|out| out.bytes)
    }

    /// Decodes flt, fpXY/spXY, ui* and si* keys. None if the key is missing.
    pub fn read(&mut self, key: u32) -> Option<f64> {
        let info = self.info(key)?;
        let bytes = self.read_bytes(&info)?;
        decode(info.kind, &bytes, info.size)
    }

    pub fn read_str(&mut self, key: &[u8; 4]) -> Option<f64> {
        self.read(fourcc(key))
    }

    /// A text key such as a fan's name, trimmed; empty if missing.
    pub fn read_string(&mut self, key: &[u8; 4]) -> String {
        let Some(info) = self.info(fourcc(key)) else { return String::new() };
        let Some(bytes) = self.read_bytes(&info) else { return String::new() };
        // Intel fan IDs are "{fds" structs with the name after a 4-byte header.
        let start = if info.kind == fourcc(b"{fds") { 4 } else { 0 };
        let mut s = String::new();
        for &b in &bytes[start.min(info.size as usize)..info.size as usize] {
            if (0x20..0x7f).contains(&b) {
                s.push(b as char);
            }
        }
        String::from(s.trim_matches(' '))
    }
}

impl Drop for Smc {
    fn drop(&mut self) {
        if self.connection != 0 {
            unsafe { IOServiceClose(self.connection) };
        }
    }
}

fn hex_digit(c: u8) -> Option<u32> {
    (c as char).to_digit(16)
}

fn decode(kind: u32, b: &[u8; 32], size: u32) -> Option<f64> {
    let t = kind.to_be_bytes();
    if &t == b"flt " && size == 4 {
        // native-endian float on Apple Silicon
        return Some(f32::from_ne_bytes([b[0], b[1], b[2], b[3]]) as f64);
    }
    if t[0] == b'u' && t[1] == b'i' {
        // ui8 / ui16 / ui32, big-endian
        let mut v: u64 = 0;
        for &byte in b.iter().take(size.min(8) as usize) {
            v = (v << 8) | byte as u64;
        }
        return Some(v as f64);
    }
    if &t == b"si8 " && size == 1 {
        return Some(b[0] as i8 as f64);
    }
    if &t == b"si16" && size == 2 {
        return Some(i16::from_be_bytes([b[0], b[1]]) as f64);
    }
    if (t[0] == b'f' || t[0] == b's') && t[1] == b'p' && size == 2 {
        // fixed point, e.g. sp78, fpe2
        let fraction = hex_digit(t[3])?;
        let raw = u16::from_be_bytes([b[0], b[1]]);
        let value = if t[0] == b's' { raw as i16 as f64 } else { raw as f64 };
        return Some(value / (1u32 << fraction) as f64);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::{decode, fourcc};

    fn bytes(prefix: &[u8]) -> [u8; 32] {
        let mut b = [0u8; 32];
        b[..prefix.len()].copy_from_slice(prefix);
        b
    }

    #[test]
    fn decodes_each_type() {
        assert_eq!(decode(fourcc(b"flt "), &bytes(&42.5f32.to_ne_bytes()), 4), Some(42.5));
        assert_eq!(decode(fourcc(b"ui16"), &bytes(&[0x01, 0x02]), 2), Some(258.0));
        assert_eq!(decode(fourcc(b"ui8 "), &bytes(&[7]), 1), Some(7.0));
        assert_eq!(decode(fourcc(b"si8 "), &bytes(&[0xfe]), 1), Some(-2.0));
        assert_eq!(decode(fourcc(b"si16"), &bytes(&[0xff, 0xfe]), 2), Some(-2.0));
        assert_eq!(decode(fourcc(b"sp78"), &bytes(&[0x2a, 0x80]), 2), Some(42.5));
        assert_eq!(decode(fourcc(b"fpe2"), &bytes(&[0x00, 0x0a]), 2), Some(2.5));
        assert_eq!(decode(fourcc(b"spxx"), &bytes(&[0, 1]), 2), None);
        assert_eq!(decode(fourcc(b"ch8*"), &bytes(b"abc"), 3), None);
    }
}
