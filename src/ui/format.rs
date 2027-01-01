//! Numbers as the popup shows them. Floats go through the C library's
//! snprintf, which keeps Rust's float formatting code out of the binary.

use alloc::string::String;
use core::ffi::{CStr, c_char};

use crate::sys::os::{lroundf, snprintf};

/// Appends `value` in decimal.
pub fn push_int(s: &mut String, value: i64) {
    let mut digits = [0u8; 20];
    let mut n = value.unsigned_abs();
    let mut i = digits.len();
    loop {
        i -= 1;
        digits[i] = b'0' + (n % 10) as u8;
        n /= 10;
        if n == 0 {
            break;
        }
    }
    if value < 0 {
        s.push('-');
    }
    for &d in &digits[i..] {
        s.push(d as char);
    }
}

pub fn int(value: i64) -> String {
    let mut s = String::new();
    push_int(&mut s, value);
    s
}

/// snprintf with one double argument, e.g. `printf_f64(c"%.1f W", watts)`.
pub fn printf_f64(format: &CStr, value: f64) -> String {
    let mut buffer = [0u8; 48];
    let n = unsafe { snprintf(buffer.as_mut_ptr().cast::<c_char>(), buffer.len(), format.as_ptr(), value) };
    let len = (n.max(0) as usize).min(buffer.len() - 1);
    String::from(core::str::from_utf8(&buffer[..len]).unwrap_or(""))
}

/// `value` with `decimals` digits after the point ("%.*f").
pub fn fixed(value: f64, decimals: i32) -> String {
    let mut buffer = [0u8; 48];
    let n =
        unsafe { snprintf(buffer.as_mut_ptr().cast::<c_char>(), buffer.len(), c"%.*f".as_ptr(), decimals, value) };
    let len = (n.max(0) as usize).min(buffer.len() - 1);
    String::from(core::str::from_utf8(&buffer[..len]).unwrap_or(""))
}

/// "%.2f" -> "3.10" -> "3.1"; "370.0" -> "370".
fn trimmed(value: f64, decimals: i32) -> String {
    let mut s = fixed(value, decimals);
    if s.contains('.') {
        while s.ends_with('0') {
            s.pop();
        }
        if s.ends_with('.') {
            s.pop();
        }
    }
    s
}

/// "12.9 GB", "4.65 GB", "569.8 MB": binary units with ByteCountFormatter-like
/// precision, as macOS shows memory.
pub fn format_bytes(bytes: f64) -> String {
    let bytes = bytes.max(0.0);
    let kb = bytes / 1024.0;
    let mb = kb / 1024.0;
    let gb = mb / 1024.0;
    let (mut s, unit) = if mb < 1.0 {
        (trimmed(kb, 0), " KB")
    } else if gb < 1.0 {
        (trimmed(mb, 1), " MB")
    } else {
        (trimmed(gb, if gb < 10.0 { 2 } else if gb < 100.0 { 1 } else { 0 }), " GB")
    };
    s.push_str(unit);
    s
}

/// 0.33 -> "33%"
pub fn format_percent(fraction: f64) -> String {
    let fraction = if fraction.is_finite() { fraction } else { 0.0 };
    let mut s = int(lroundf(fraction.clamp(0.0, 1.0) * 100.0));
    s.push('%');
    s
}

/// 65.43 -> "65.4%"
pub fn format_process_cpu(percent: f64) -> String {
    printf_f64(c"%.1f%%", percent.max(0.0))
}

fn convert(celsius: f64, fahrenheit: bool) -> f64 {
    if fahrenheit { celsius * 9.0 / 5.0 + 32.0 } else { celsius }
}

/// "73°C"
pub fn format_temperature(celsius: f64, fahrenheit: bool) -> String {
    let mut s = int(lroundf(convert(celsius, fahrenheit)) as i32 as i64);
    s.push_str(if fahrenheit { "°F" } else { "°C" });
    s
}

/// "73°"
pub fn format_degrees(celsius: f64, fahrenheit: bool) -> String {
    let mut s = int(lroundf(convert(celsius, fahrenheit)) as i32 as i64);
    s.push('°');
    s
}

pub fn format_watts(watts: f64) -> String {
    if watts < 0.005 {
        return String::from("0 W");
    }
    printf_f64(if watts < 10.0 { c"%.2f W" } else { c"%.1f W" }, watts)
}

/// 480 -> "480 Mbps", 17820 -> "17.8 Gbps"; 0 is a link that doesn't say.
pub fn format_speed(mbps: f64) -> String {
    if mbps <= 0.0 {
        return String::from("Connected");
    }
    let (value, unit) = if mbps < 1000.0 { (mbps, " Mbps") } else { (mbps / 1000.0, " Gbps") };
    let mut s = trimmed(value, 1);
    s.push_str(unit);
    s
}

/// "2,301 RPM"
pub fn format_rpm(rpm: f64) -> String {
    let digits = int(rpm.max(0.0) as i32 as i64);
    let mut s = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            s.push(',');
        }
        s.push(c);
    }
    s.push_str(" RPM");
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn integers() {
        assert_eq!(int(0), "0");
        assert_eq!(int(-42), "-42");
        assert_eq!(int(i64::MIN), "-9223372036854775808");
    }

    #[test]
    fn bytes() {
        let gb = 1024.0 * 1024.0 * 1024.0;
        assert_eq!(format_bytes(12.94 * gb), "12.9 GB");
        assert_eq!(format_bytes(4.65 * gb), "4.65 GB");
        assert_eq!(format_bytes(569.8 * 1024.0 * 1024.0), "569.8 MB");
        assert_eq!(format_bytes(3.0 * gb), "3 GB");
        assert_eq!(format_bytes(160.0 * gb), "160 GB");
        assert_eq!(format_bytes(1760.0 * 1024.0), "1.7 MB");
        assert_eq!(format_bytes(512.0 * 1024.0), "512 KB");
        assert_eq!(format_bytes(-5.0), "0 KB");
    }

    #[test]
    fn percents_and_units() {
        assert_eq!(format_percent(0.33), "33%");
        assert_eq!(format_percent(1.7), "100%");
        assert_eq!(format_percent(f64::NAN), "0%");
        assert_eq!(format_process_cpu(65.43), "65.4%");
        assert_eq!(format_process_cpu(-1.0), "0.0%");
        assert_eq!(format_temperature(73.4, false), "73°C");
        assert_eq!(format_temperature(100.0, true), "212°F");
        assert_eq!(format_degrees(-3.6, false), "-4°");
        assert_eq!(format_watts(0.001), "0 W");
        assert_eq!(format_watts(4.567), "4.57 W");
        assert_eq!(format_watts(12.34), "12.3 W");
        assert_eq!(format_speed(1.5), "1.5 Mbps");
        assert_eq!(format_speed(480.0), "480 Mbps");
        assert_eq!(format_speed(5000.0), "5 Gbps");
        assert_eq!(format_speed(17820.0), "17.8 Gbps");
        assert_eq!(format_speed(40000.0), "40 Gbps");
        assert_eq!(format_speed(0.0), "Connected");
        assert_eq!(format_rpm(2301.9), "2,301 RPM");
        assert_eq!(format_rpm(123456.0), "123,456 RPM");
        assert_eq!(format_rpm(0.0), "0 RPM");
        assert_eq!(format_rpm(f64::NAN), "0 RPM");
    }
}
