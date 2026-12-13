//! Renders Watcher's app icon into an .iconset directory (see `make icon`):
//! an eye whose iris is a gauge, on a graphite tile. Flat colours keep it tiny.

use std::ffi::{CString, c_char, c_void};
use std::ptr;

#[repr(C)]
#[derive(Clone, Copy)]
struct CGRect {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

type Ref = *mut c_void;

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFRelease(object: Ref);
    fn CFStringCreateWithCString(allocator: Ref, text: *const c_char, encoding: u32) -> Ref;
    fn CFURLCreateWithFileSystemPath(allocator: Ref, path: Ref, style: isize, is_directory: u8) -> Ref;
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    static kCGColorSpaceSRGB: Ref;
    fn CGColorSpaceCreateWithName(name: Ref) -> Ref;
    fn CGColorCreateSRGB(red: f64, green: f64, blue: f64, alpha: f64) -> Ref;
    fn CGBitmapContextCreate(data: Ref, width: usize, height: usize, bits: usize, row: usize, space: Ref, info: u32) -> Ref;
    fn CGBitmapContextCreateImage(context: Ref) -> Ref;
    fn CGContextScaleCTM(context: Ref, sx: f64, sy: f64);
    fn CGContextAddPath(context: Ref, path: Ref);
    fn CGContextSetFillColorWithColor(context: Ref, color: Ref);
    fn CGContextFillPath(context: Ref);
    fn CGPathCreateWithRoundedRect(rect: CGRect, width: f64, height: f64, transform: *const c_void) -> Ref;
    fn CGPathCreateWithEllipseInRect(rect: CGRect, transform: *const c_void) -> Ref;
    fn CGPathCreateMutable() -> Ref;
    fn CGPathMoveToPoint(path: Ref, transform: *const c_void, x: f64, y: f64);
    fn CGPathAddQuadCurveToPoint(path: Ref, transform: *const c_void, cx: f64, cy: f64, x: f64, y: f64);
    fn CGPathAddArc(path: Ref, transform: *const c_void, x: f64, y: f64, r: f64, from: f64, to: f64, clockwise: bool);
    fn CGPathCloseSubpath(path: Ref);
    fn CGPathCreateCopyByStrokingPath(path: Ref, transform: *const c_void, width: f64, cap: i32, join: i32, miter: f64) -> Ref;
}

#[link(name = "ImageIO", kind = "framework")]
unsafe extern "C" {
    fn CGImageDestinationCreateWithURL(url: Ref, kind: Ref, count: usize, options: Ref) -> Ref;
    fn CGImageDestinationAddImage(destination: Ref, image: Ref, properties: Ref);
    fn CGImageDestinationFinalize(destination: Ref) -> bool;
}

const UTF8: u32 = 0x0800_0100;
const PREMULTIPLIED_LAST: u32 = 1;
const ROUND: i32 = 1; // kCGLineCapRound, kCGLineJoinRound

fn cf_string(text: &str) -> Ref {
    let text = CString::new(text).expect("no NUL in text");
    unsafe { CFStringCreateWithCString(ptr::null_mut(), text.as_ptr(), UTF8) }
}

unsafe fn fill(g: Ref, path: Ref, rgb: u32, alpha: f64) {
    let channel = |shift: u32| ((rgb >> shift) & 255) as f64 / 255.0;
    unsafe {
        let color = CGColorCreateSRGB(channel(16), channel(8), channel(0), alpha);
        CGContextAddPath(g, path);
        CGContextSetFillColorWithColor(g, color);
        CGContextFillPath(g);
        CFRelease(color);
    }
}

unsafe fn circle(g: Ref, cx: f64, cy: f64, r: f64, rgb: u32, alpha: f64) {
    unsafe {
        let path = CGPathCreateWithEllipseInRect(CGRect { x: cx - r, y: cy - r, width: 2.0 * r, height: 2.0 * r }, ptr::null());
        fill(g, path, rgb, alpha);
        CFRelease(path);
    }
}

unsafe fn arc(g: Ref, cx: f64, cy: f64, r: f64, from: f64, to: f64, width: f64, rgb: u32) {
    let pi = std::f64::consts::PI;
    unsafe {
        let path = CGPathCreateMutable();
        CGPathAddArc(path, ptr::null(), cx, cy, r, from * pi / 180.0, to * pi / 180.0, true);
        let stroked = CGPathCreateCopyByStrokingPath(path, ptr::null(), width, ROUND, ROUND, 0.0);
        fill(g, stroked, rgb, 1.0);
        CFRelease(stroked);
        CFRelease(path);
    }
}

fn render(pixels: usize, file: &str) {
    unsafe {
        let space = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
        let g = CGBitmapContextCreate(ptr::null_mut(), pixels, pixels, 8, 0, space, PREMULTIPLIED_LAST);
        CGContextScaleCTM(g, pixels as f64 / 1024.0, pixels as f64 / 1024.0);

        // macOS icon grid: an 824pt rounded square centred in a 1024pt canvas.
        let tile = CGPathCreateWithRoundedRect(CGRect { x: 100.0, y: 100.0, width: 824.0, height: 824.0 }, 185.0, 185.0, ptr::null());
        fill(g, tile, 0x1C1C1E, 1.0);

        // The eye: an almond of two curves meeting at the corners.
        let eye = CGPathCreateMutable();
        CGPathMoveToPoint(eye, ptr::null(), 214.0, 512.0);
        CGPathAddQuadCurveToPoint(eye, ptr::null(), 512.0, 812.0, 810.0, 512.0);
        CGPathAddQuadCurveToPoint(eye, ptr::null(), 512.0, 212.0, 214.0, 512.0);
        CGPathCloseSubpath(eye);
        fill(g, eye, 0xF2F2F7, 1.0);
        CFRelease(eye);

        // The iris is a gauge: a dark disc with a 270° scale and a blue reading.
        circle(g, 512.0, 512.0, 156.0, 0x1C1C1E, 1.0);
        arc(g, 512.0, 512.0, 112.0, 225.0, -45.0, 34.0, 0x3A3A3C);
        arc(g, 512.0, 512.0, 112.0, 225.0, 48.0, 34.0, 0x0A84FF);
        circle(g, 512.0, 512.0, 34.0, 0xF2F2F7, 1.0);
        circle(g, 566.0, 568.0, 16.0, 0xFFFFFF, 0.85);

        let image = CGBitmapContextCreateImage(g);
        let path = cf_string(file);
        let url = CFURLCreateWithFileSystemPath(ptr::null_mut(), path, 0, 0);
        let kind = cf_string("public.png");
        let destination = CGImageDestinationCreateWithURL(url, kind, 1, ptr::null_mut());
        CGImageDestinationAddImage(destination, image, ptr::null_mut());
        CGImageDestinationFinalize(destination);

        for object in [destination, kind, url, path, image, tile, g, space] {
            CFRelease(object);
        }
    }
}

fn main() {
    let Some(dir) = std::env::args().nth(1) else {
        eprintln!("usage: icon <dir.iconset>");
        std::process::exit(1);
    };
    // Sizes above 256pt@2x are left out on purpose: Finder scales up, and the app stays small.
    // 16pt@2x and 256pt@1x are left out too: macOS picks icons by pixel size, and
    // 32pt@1x and 128pt@2x already provide those exact images.
    for (points, scale) in [(16, 1), (32, 1), (32, 2), (128, 1), (128, 2), (256, 2)] {
        let suffix = if scale == 2 { "@2x" } else { "" };
        render(points * scale, &format!("{dir}/icon_{points}x{points}{suffix}.png"));
    }
}
