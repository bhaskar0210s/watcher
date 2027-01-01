//! The Mac's own USB-C/Thunderbolt and HDMI ports: the power each one gives out
//! and how fast its link runs. The SMC measures the power; the links are
//! `IOPortTransportState*` services that come and go with whatever is plugged in.

use alloc::string::String;
use alloc::vec::Vec;
use core::ffi::{CStr, c_void};
use core::ptr;

use super::int_property;
use super::smc::{Smc, fourcc};
use crate::sys::cg::*;
use crate::sys::os::*;
use crate::ui::format::push_int;

// PortType
const USB_C: i32 = 2;
const HDMI: i32 = 6;

// TransportType
const USB2: i32 = 2;
const USB3: i32 = 3;
const THUNDERBOLT: i32 = 4;
const DISPLAY_PORT: i32 = 5;

/// The bits HDMI sends per pixel: three channels of ten, for 8-bit colour.
const HDMI_BITS_PER_PIXEL: f64 = 30.0;

pub struct Port {
    /// "Thunderbolt left top", "HDMI"
    pub name: String,
    /// Power going out of the port; NaN when it has no sensor.
    pub watts: f64,
    /// Link speed in Mbps: NaN with no link, 0 when the link doesn't say.
    pub mbps: f64,
    kind: i32,
    number: i32,
    volts: u32,
    amps: u32,
    picture: Picture,
}

/// What an HDMI display is being sent. Kept, because finding it takes reading
/// every mode the display offers.
#[derive(Default)]
struct Picture {
    display: u32,
    mode: i32,
    mbps: f64,
}

impl Port {
    fn new(kind: i32, number: i32, name: String) -> Port {
        // D1JV and D1JI are the volts and amps out of USB-C port 1, and so on.
        let digit = if kind == USB_C && (1..=9).contains(&number) { b'0' + number as u8 } else { 0 };
        Port {
            name,
            watts: f64::NAN,
            mbps: f64::NAN,
            kind,
            number,
            volts: fourcc(&[b'D', digit, b'J', b'V']),
            amps: fourcc(&[b'D', digit, b'J', b'I']),
            picture: Picture::default(),
        }
    }

    #[cfg(feature = "demo")]
    pub fn demo(name: &str, watts: f64, mbps: f64) -> Port {
        Port { watts, mbps, ..Port::new(USB_C, 0, String::from(name)) }
    }

    /// The speed of one link of this port, in Mbps; 0 when it doesn't say.
    fn speed(&mut self, link: u32) -> f64 {
        let described = |key| text(property(link, key).get(), parse_rate);
        match int(link, cfstr!("TransportType")) {
            USB2 => described(cfstr!("DataRateDescription")),
            USB3 => match described(cfstr!("DataRateDescription")) {
                0.0 => [0.0, 5_000.0, 10_000.0]
                    .get(int(link, cfstr!("SuperSpeedSignaling")) as usize)
                    .copied()
                    .unwrap_or(0.0),
                rate => rate,
            },
            THUNDERBOLT => thunderbolt_speed(self.number),
            DISPLAY_PORT if self.kind == HDMI => self.picture.update(link),
            DISPLAY_PORT => described(cfstr!("LinkRateDescription")) * int(link, cfstr!("LaneCount")).max(0) as f64,
            _ => f64::NAN, // power negotiation, an SD card
        }
    }
}

/// The ports of this Mac, USB-C first, each kind in the order of its numbers.
pub fn find() -> Vec<Port> {
    let mut ports: Vec<Port> = Vec::new();
    each_service(c"IOPort", &mut |service| {
        let (kind, number) = (int(service, cfstr!("PortType")), int(service, cfstr!("PortNumber")));
        let name = match kind {
            USB_C => {
                // The port's hardware node, a parent, knows where it is and what it carries.
                let location = inherited(service, cfstr!("port-location"));
                let transports = inherited(service, cfstr!("transports-supported"));
                let location = data(&location).split(|&b| b == 0).next().unwrap_or(&[]);
                let thunderbolt = data(&transports).chunks_exact(4).any(|t| t == THUNDERBOLT.to_le_bytes());
                port_name(thunderbolt, core::str::from_utf8(location).unwrap_or(""), number)
            }
            HDMI => String::from("HDMI"),
            _ => return,
        };
        let at = ports.iter().position(|p| (p.kind, p.number) > (kind, number)).unwrap_or(ports.len());
        ports.insert(at, Port::new(kind, number, name));
    });
    ports
}

pub fn sample(ports: &mut [Port], smc: &mut Smc) {
    for port in ports.iter_mut() {
        port.mbps = f64::NAN;
        port.watts = match (smc.read(port.volts), smc.read(port.amps)) {
            (Some(volts), Some(amps)) => (volts * amps).max(0.0),
            _ => f64::NAN,
        };
    }
    each_service(c"IOPortTransportState", &mut |link| {
        // A dock's own links are tunnelled: they share the Thunderbolt one.
        if !is_true(link, cfstr!("Active")) || is_true(link, cfstr!("Tunneled")) {
            return;
        }
        let kind = int(link, cfstr!("ParentBuiltInPortType"));
        let number = int(link, cfstr!("ParentBuiltInPortNumber"));
        if let Some(port) = ports.iter_mut().find(|p| p.kind == kind && p.number == number) {
            // The fastest link of the port; max() passes over NaN.
            port.mbps = port.mbps.max(port.speed(link));
        }
    });
}

/// Names a USB-C port by its place on the Mac. A notebook's sides run from the
/// back (the hinge) to the front, so "left-back" is the top one on the left.
fn port_name(thunderbolt: bool, location: &str, number: i32) -> String {
    let mut name = String::from(if thunderbolt { "Thunderbolt" } else { "USB-C" });
    if location.is_empty() {
        name.push(' ');
        push_int(&mut name, number as i64);
        return name;
    }
    let place = match location {
        "left-back" => "left top",
        "left-front" => "left bottom",
        "right-back" => "right top",
        "right-front" => "right bottom",
        other => other,
    };
    name.push(' ');
    name.extend(place.chars().map(|c| if c == '-' { ' ' } else { c }));
    name
}

/// "480 Mbps (High Speed)" -> 480, "5.4 Gbps (HBR2)" -> 5400, "None" -> 0
fn parse_rate(rate: &CStr) -> f64 {
    let number = unsafe { strtod(rate.as_ptr(), ptr::null_mut()) };
    if rate.to_bytes().contains(&b'G') { number * 1000.0 } else { number }
}

/// The rate of the Thunderbolt link on a port, both lanes together.
fn thunderbolt_speed(number: i32) -> f64 {
    let mut mbps = 0.0f64;
    each_service(c"IOThunderboltPort", &mut |lane| {
        let socket = text(property(lane, cfstr!("Socket ID")).get(), |id| unsafe { strtod(id.as_ptr(), ptr::null_mut()) });
        if socket == number as f64 {
            mbps = mbps.max(100.0 * int(lane, cfstr!("Link Bandwidth")) as f64); // in units of 100 Mbps
        }
    });
    mbps
}

impl Picture {
    /// The registry has the link inside the Mac that feeds the HDMI port, which
    /// runs at one speed whatever is plugged in. What goes down the cable follows
    /// from the picture: its pixel clock × the bits HDMI sends per pixel.
    fn update(&mut self, link: u32) -> f64 {
        let edid = property(link, cfstr!("EDID"));
        // Bytes 8 to 11 of a display's EDID are its maker and model.
        let Some(&[a, b, c, d]) = data(&edid).get(8..12) else { return 0.0 };
        let display = u32::from_be_bytes([a, b, c, d]);
        let mut mbps = 0.0;
        for class in [c"AppleCLCD2", c"IOMobileFramebufferShim"] {
            each_service(class, &mut |screen| {
                // "10ac2ca1-0000-…": the same four bytes.
                let id = text(property(screen, cfstr!("EDID UUID")).get(), |id| {
                    id.to_bytes().iter().take(8).fold(0u32, |n, &c| n << 4 | (c as char).to_digit(16).unwrap_or(0)) as f64
                });
                if id != display as f64 {
                    return;
                }
                let mode = int(screen, cfstr!("DPTimingModeId"));
                // Still 0 when the modes weren't there yet, right after plugging in.
                if (display, mode) != (self.display, self.mode) || self.mbps == 0.0 {
                    let modes = property(screen, cfstr!("TimingElements"));
                    let pixels = pixel_clock(modes.get(), mode);
                    *self = Picture { display, mode, mbps: pixels * HDMI_BITS_PER_PIXEL / 1e6 };
                }
                mbps = self.mbps;
            });
        }
        mbps
    }
}

/// Pixels per second of one of a display's modes, blanking included.
fn pixel_clock(modes: *const CFType, id: i32) -> f64 {
    unsafe {
        if modes.is_null() || CFGetTypeID(modes.cast()) != CFArrayGetTypeID() {
            return 0.0;
        }
        for i in 0..CFArrayGetCount(modes.cast()) {
            let mode: *const CFType = CFArrayGetValueAtIndex(modes.cast(), i).cast();
            if int_property(entry(mode, cfstr!("ID"))) == id {
                let across = entry(mode, cfstr!("HorizontalAttributes"));
                let down = entry(mode, cfstr!("VerticalAttributes"));
                let value = |axis, key| int_property(entry(axis, key)).max(0) as f64;
                let refresh_rate = value(down, cfstr!("PreciseSyncRate")) / 65536.0;
                return value(across, cfstr!("Total")) * value(down, cfstr!("Total")) * refresh_rate;
            }
        }
    }
    0.0
}

// ---------------------------------------------------------------------------
// The IORegistry

/// Calls `visit` with every service of a class or of one derived from it.
fn each_service(class: &CStr, visit: &mut dyn FnMut(u32)) {
    let mut iterator = 0u32;
    unsafe {
        if IOServiceGetMatchingServices(K_IO_MAIN_PORT_DEFAULT, IOServiceMatching(class.as_ptr()), &mut iterator) != 0 {
            return;
        }
        loop {
            let service = IOIteratorNext(iterator);
            if service == 0 {
                break;
            }
            visit(service);
            IOObjectRelease(service);
        }
        IOObjectRelease(iterator);
    }
}

/// A property of a service; null when it has none of that name.
#[inline(never)]
fn property(service: u32, key: *mut CFString) -> CFRef<CFType> {
    unsafe { CFRef::adopt(IORegistryEntryCreateCFProperty(service, key, ptr::null(), 0)) }
}

/// A property of a service or of its nearest parent that has one.
fn inherited(service: u32, key: *mut CFString) -> CFRef<CFType> {
    let options = K_IO_REGISTRY_ITERATE_RECURSIVELY | K_IO_REGISTRY_ITERATE_PARENTS;
    unsafe { CFRef::adopt(IORegistryEntrySearchCFProperty(service, c"IOService".as_ptr(), key, ptr::null(), options)) }
}

#[inline(never)]
fn int(service: u32, key: *mut CFString) -> i32 {
    int_property(property(service, key).get())
}

#[inline(never)]
fn is_true(service: u32, key: *mut CFString) -> bool {
    unsafe { property(service, key).get() as *const c_void == kCFBooleanTrue }
}

/// `read` applied to a CFString; 0 for anything else.
fn text(value: *const CFType, read: impl Fn(&CStr) -> f64) -> f64 {
    let mut buffer = [0u8; 64];
    unsafe {
        if value.is_null()
            || CFGetTypeID(value.cast()) != CFStringGetTypeID()
            || CFStringGetCString(value.cast(), buffer.as_mut_ptr().cast(), 64, K_CF_STRING_ENCODING_UTF8) == 0
        {
            return 0.0;
        }
        read(CStr::from_ptr(buffer.as_ptr().cast()))
    }
}

/// The bytes of a CFData; none for anything else.
fn data(value: &CFRef<CFType>) -> &[u8] {
    unsafe {
        let value: *const c_void = value.get().cast();
        if value.is_null() || CFGetTypeID(value) != CFDataGetTypeID() || CFDataGetLength(value) <= 0 {
            return &[];
        }
        core::slice::from_raw_parts(CFDataGetBytePtr(value), CFDataGetLength(value) as usize)
    }
}

/// An entry of a CFDictionary; null for anything else.
#[inline(never)]
fn entry(dictionary: *const CFType, key: *mut CFString) -> *const CFType {
    unsafe {
        if dictionary.is_null() || CFGetTypeID(dictionary.cast()) != CFDictionaryGetTypeID() {
            return ptr::null();
        }
        CFDictionaryGetValue(dictionary.cast(), key.cast()).cast()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_ports_by_place() {
        assert_eq!(port_name(true, "left-back", 1), "Thunderbolt left top");
        assert_eq!(port_name(true, "left-front", 2), "Thunderbolt left bottom");
        assert_eq!(port_name(true, "right", 3), "Thunderbolt right");
        assert_eq!(port_name(false, "front-left", 5), "USB-C front left");
        assert_eq!(port_name(true, "", 4), "Thunderbolt 4");
    }

    #[test]
    fn parses_rates() {
        assert_eq!(parse_rate(c"1.5 Mbps (Low Speed)"), 1.5);
        assert_eq!(parse_rate(c"480 Mbps (High Speed)"), 480.0);
        assert_eq!(parse_rate(c"10 Gbps"), 10_000.0);
        assert_eq!(parse_rate(c"8.1 Gbps (HBR3)") * 4.0, 32_400.0);
        assert_eq!(parse_rate(c"None"), 0.0);
        assert_eq!(parse_rate(c"No Link"), 0.0);
    }

    fn number(value: i32) -> CFRef<CFType> {
        unsafe {
            let value = (&raw const value).cast();
            CFRef::adopt(CFNumberCreate(ptr::null(), K_CF_NUMBER_INT_TYPE, value).cast())
        }
    }

    fn dictionary(entries: &[(&str, CFRef<CFType>)]) -> CFRef<CFType> {
        let names: Vec<CFRef<CFString>> = entries.iter().map(|(name, _)| cf_string(name)).collect();
        let keys: Vec<*const c_void> = names.iter().map(|name| name.get() as *const c_void).collect();
        let values: Vec<*const c_void> = entries.iter().map(|(_, value)| value.get() as *const c_void).collect();
        unsafe {
            CFRef::adopt(
                CFDictionaryCreate(
                    ptr::null(),
                    keys.as_ptr(),
                    values.as_ptr(),
                    keys.len() as isize,
                    (&raw const kCFTypeDictionaryKeyCallBacks).cast(),
                    (&raw const kCFTypeDictionaryValueCallBacks).cast(),
                )
                .cast(),
            )
        }
    }

    fn mode(id: i32, across: i32, down: i32, refresh_rate: i32) -> CFRef<CFType> {
        dictionary(&[
            ("ID", number(id)),
            ("HorizontalAttributes", dictionary(&[("Total", number(across))])),
            ("VerticalAttributes", dictionary(&[("Total", number(down)), ("PreciseSyncRate", number(refresh_rate << 16))])),
        ])
    }

    #[test]
    fn finds_the_pixel_clock_of_a_mode() {
        let modes = [mode(7, 2200, 1125, 60), mode(51, 4400, 2250, 60)];
        let pointers = modes.each_ref().map(|m| m.get() as *const c_void);
        let list: CFRef<CFType> = unsafe {
            CFRef::adopt(CFArrayCreate(ptr::null(), pointers.as_ptr(), 2, (&raw const kCFTypeArrayCallBacks).cast()).cast())
        };
        // 4K at 60 Hz: 594 MHz, which HDMI carries at 17.82 Gbps.
        assert_eq!(pixel_clock(list.get(), 51), 594e6);
        assert_eq!(pixel_clock(list.get(), 51) * HDMI_BITS_PER_PIXEL, 17.82e9);
        assert_eq!(pixel_clock(list.get(), 7), 148.5e6);
        assert_eq!(pixel_clock(list.get(), 8), 0.0);
        assert_eq!(pixel_clock(modes[0].get(), 7), 0.0);
        assert_eq!(pixel_clock(ptr::null(), 7), 0.0);
    }
}
