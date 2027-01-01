//! CoreFoundation, CoreGraphics, CoreText and ImageIO: the few types and
//! functions Watcher uses, plus an owning handle for their objects.

use core::ffi::{c_char, c_void};
use core::ptr;
use core::sync::atomic::{AtomicPtr, Ordering};

// ---------------------------------------------------------------------------
// Geometry

#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq)]
pub struct CGPoint {
    pub x: f64,
    pub y: f64,
}

#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq)]
pub struct CGSize {
    pub width: f64,
    pub height: f64,
}

#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq)]
pub struct CGRect {
    pub origin: CGPoint,
    pub size: CGSize,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct CGAffineTransform {
    pub a: f64,
    pub b: f64,
    pub c: f64,
    pub d: f64,
    pub tx: f64,
    pub ty: f64,
}

impl CGAffineTransform {
    pub const IDENTITY: CGAffineTransform = CGAffineTransform { a: 1.0, b: 0.0, c: 0.0, d: 1.0, tx: 0.0, ty: 0.0 };
    pub const FLIP: CGAffineTransform = CGAffineTransform { a: 1.0, b: 0.0, c: 0.0, d: -1.0, tx: 0.0, ty: 0.0 };
}

pub const fn point(x: f64, y: f64) -> CGPoint {
    CGPoint { x, y }
}

pub const fn size(width: f64, height: f64) -> CGSize {
    CGSize { width, height }
}

pub const fn rect(x: f64, y: f64, width: f64, height: f64) -> CGRect {
    CGRect { origin: CGPoint { x, y }, size: CGSize { width, height } }
}

impl CGRect {
    pub fn min_x(&self) -> f64 {
        self.origin.x
    }
    pub fn max_x(&self) -> f64 {
        self.origin.x + self.size.width
    }
    pub fn mid_x(&self) -> f64 {
        self.origin.x + self.size.width / 2.0
    }
    pub fn min_y(&self) -> f64 {
        self.origin.y
    }
    pub fn max_y(&self) -> f64 {
        self.origin.y + self.size.height
    }
    pub fn mid_y(&self) -> f64 {
        self.origin.y + self.size.height / 2.0
    }

    pub fn inset(&self, dx: f64, dy: f64) -> CGRect {
        rect(self.origin.x + dx, self.origin.y + dy, self.size.width - 2.0 * dx, self.size.height - 2.0 * dy)
    }

    pub fn offset(&self, dx: f64, dy: f64) -> CGRect {
        rect(self.origin.x + dx, self.origin.y + dy, self.size.width, self.size.height)
    }

    /// Like CGRectContainsPoint: the minimum edges are inside, the maximum edges not.
    pub fn contains(&self, p: CGPoint) -> bool {
        p.x >= self.min_x() && p.x < self.max_x() && p.y >= self.min_y() && p.y < self.max_y()
    }
}

// ---------------------------------------------------------------------------
// Object types

macro_rules! opaque {
    ($($name:ident),* $(,)?) => {
        $(
            #[repr(C)]
            pub struct $name {
                _private: [u8; 0],
            }
        )*
    };
}

opaque!(
    CFType, CFString, CFNumber, CFDictionary, CFArray, CFAttributedString, CFURL, CGColor, CGColorSpace,
    CGContext, CGImage, CGPath, CGGradient, CGImageDestination, CTFont, CTLine,
);

/// Owning handle for a CoreFoundation-style object (CF, CG, CT types); may be null.
pub struct CFRef<T>(*mut T);

impl<T> CFRef<T> {
    pub const fn null() -> CFRef<T> {
        CFRef(ptr::null_mut())
    }

    /// Takes over a +1 reference, from a Create or Copy function.
    ///
    /// # Safety
    /// `object` must be null or a CF object the caller owns.
    pub unsafe fn adopt(object: *mut T) -> CFRef<T> {
        CFRef(object)
    }

    /// Retains an object the caller doesn't own.
    ///
    /// # Safety
    /// `object` must be null or a live CF object.
    pub unsafe fn retain(object: *mut T) -> CFRef<T> {
        if !object.is_null() {
            unsafe { CFRetain(object.cast()) };
        }
        CFRef(object)
    }

    pub fn get(&self) -> *mut T {
        self.0
    }

    pub fn is_null(&self) -> bool {
        self.0.is_null()
    }

    /// Gives up ownership without releasing.
    pub fn into_raw(self) -> *mut T {
        let object = self.0;
        core::mem::forget(self);
        object
    }
}

impl<T> Clone for CFRef<T> {
    fn clone(&self) -> CFRef<T> {
        unsafe { CFRef::retain(self.0) }
    }
}

impl<T> Drop for CFRef<T> {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { CFRelease(self.0.cast()) }
        }
    }
}

impl<T> Default for CFRef<T> {
    fn default() -> CFRef<T> {
        CFRef::null()
    }
}

/// A CFString made once and kept for good, like `CFSTR("…")`.
pub struct CFStrCache {
    text: &'static str,
    string: AtomicPtr<CFString>,
}

impl CFStrCache {
    pub const fn new(text: &'static str) -> CFStrCache {
        CFStrCache { text, string: AtomicPtr::new(ptr::null_mut()) }
    }

    #[inline(always)]
    pub fn get(&self) -> *mut CFString {
        let string = self.string.load(Ordering::Relaxed);
        if string.is_null() { self.create() } else { string }
    }

    #[cold]
    #[inline(never)]
    fn create(&self) -> *mut CFString {
        let string = cf_string(self.text).into_raw(); // kept for good
        self.string.store(string, Ordering::Relaxed);
        string
    }
}

/// `cfstr!("key")`: a constant CFString.
macro_rules! cfstr {
    ($text:literal) => {{
        static CACHE: $crate::sys::cg::CFStrCache = $crate::sys::cg::CFStrCache::new($text);
        CACHE.get()
    }};
}

/// `nsstr!("text")`: a constant NSString (a CFString, toll-free bridged).
macro_rules! nsstr {
    ($text:literal) => {
        cfstr!($text) as $crate::sys::objc::Id
    };
}

/// A new CFString holding `text`.
pub fn cf_string(text: &str) -> CFRef<CFString> {
    unsafe {
        CFRef::adopt(CFStringCreateWithBytes(
            ptr::null(),
            text.as_ptr(),
            text.len() as isize,
            K_CF_STRING_ENCODING_UTF8,
            0,
        ))
    }
}

// ---------------------------------------------------------------------------
// Constants

pub const K_CF_NUMBER_INT_TYPE: isize = 9;
pub const K_CF_NUMBER_DOUBLE_TYPE: isize = 13;
pub const K_CF_NUMBER_CGFLOAT_TYPE: isize = 16;
pub const K_CF_STRING_ENCODING_UTF8: u32 = 0x0800_0100;

/// kCGImageAlphaPremultipliedFirst | kCGBitmapByteOrder32Host
pub const BITMAP_PREMULTIPLIED_FIRST_32_HOST: u32 = 2 | 8192;
pub const K_CG_BLEND_MODE_SOURCE_IN: i32 = 18;
pub const K_CG_INTERPOLATION_HIGH: i32 = 3;
pub const K_CG_LINE_JOIN_ROUND: i32 = 1;
pub const K_CG_LINE_CAP_ROUND: i32 = 1;
pub const K_CG_GRADIENT_DRAWS_BEFORE_AND_AFTER: u32 = 1 | 2;
pub const K_CT_LINE_TRUNCATION_END: u32 = 1;

// ---------------------------------------------------------------------------
// Functions

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    pub fn CFRetain(cf: *const c_void) -> *const c_void;
    pub fn CFRelease(cf: *const c_void);
    pub fn CFGetTypeID(cf: *const c_void) -> usize;
    pub fn CFNumberGetTypeID() -> usize;
    pub fn CFDataGetTypeID() -> usize;
    pub fn CFStringGetTypeID() -> usize;
    pub fn CFDictionaryGetTypeID() -> usize;
    pub fn CFArrayGetTypeID() -> usize;
    pub fn CFNumberGetValue(number: *const c_void, kind: isize, value: *mut c_void) -> u8;
    pub fn CFNumberCreate(allocator: *const c_void, kind: isize, value: *const c_void) -> *mut CFNumber;
    pub fn CFDataGetLength(data: *const c_void) -> isize;
    pub fn CFDataGetBytePtr(data: *const c_void) -> *const u8;
    pub fn CFStringCreateWithBytes(
        allocator: *const c_void,
        bytes: *const u8,
        length: isize,
        encoding: u32,
        external: u8,
    ) -> *mut CFString;
    pub fn CFStringGetCString(string: *const c_void, buffer: *mut c_char, size: isize, encoding: u32) -> u8;
    pub fn CFDictionaryGetValue(dictionary: *const c_void, key: *const c_void) -> *const c_void;
    pub fn CFDictionaryCreate(
        allocator: *const c_void,
        keys: *const *const c_void,
        values: *const *const c_void,
        count: isize,
        key_callbacks: *const c_void,
        value_callbacks: *const c_void,
    ) -> *mut CFDictionary;
    pub fn CFArrayCreate(
        allocator: *const c_void,
        values: *const *const c_void,
        count: isize,
        callbacks: *const c_void,
    ) -> *mut CFArray;
    pub fn CFArrayGetCount(array: *const c_void) -> isize;
    pub fn CFArrayGetValueAtIndex(array: *const c_void, index: isize) -> *const c_void;
    pub fn CFAttributedStringCreate(
        allocator: *const c_void,
        string: *const CFString,
        attributes: *const CFDictionary,
    ) -> *mut CFAttributedString;
    pub fn CFAbsoluteTimeGetCurrent() -> f64;

    pub static kCFBooleanTrue: *const c_void;
    pub static kCFTypeDictionaryKeyCallBacks: u8;
    pub static kCFTypeDictionaryValueCallBacks: u8;
    pub static kCFTypeArrayCallBacks: u8;
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    pub fn CGColorCreateSRGB(red: f64, green: f64, blue: f64, alpha: f64) -> *mut CGColor;
    pub fn CGColorCreateCopyWithAlpha(color: *mut CGColor, alpha: f64) -> *mut CGColor;
    pub fn CGColorGetColorSpace(color: *mut CGColor) -> *mut CGColorSpace;
    pub fn CGColorSpaceCreateWithName(name: *const CFString) -> *mut CGColorSpace;
    pub static kCGColorSpaceSRGB: *const CFString;

    pub fn CGBitmapContextCreate(
        data: *mut c_void,
        width: usize,
        height: usize,
        bits_per_component: usize,
        bytes_per_row: usize,
        space: *mut CGColorSpace,
        bitmap_info: u32,
    ) -> *mut CGContext;
    pub fn CGBitmapContextCreateImage(context: *mut CGContext) -> *mut CGImage;

    pub fn CGContextScaleCTM(context: *mut CGContext, sx: f64, sy: f64);
    pub fn CGContextTranslateCTM(context: *mut CGContext, tx: f64, ty: f64);
    pub fn CGContextSaveGState(context: *mut CGContext);
    pub fn CGContextRestoreGState(context: *mut CGContext);
    pub fn CGContextSetShadowWithColor(context: *mut CGContext, offset: CGSize, blur: f64, color: *mut CGColor);
    pub fn CGContextSetFillColorWithColor(context: *mut CGContext, color: *mut CGColor);
    pub fn CGContextSetStrokeColorWithColor(context: *mut CGContext, color: *mut CGColor);
    pub fn CGContextFillRect(context: *mut CGContext, rect: CGRect);
    pub fn CGContextAddPath(context: *mut CGContext, path: *mut CGPath);
    pub fn CGContextFillPath(context: *mut CGContext);
    pub fn CGContextStrokePath(context: *mut CGContext);
    pub fn CGContextClip(context: *mut CGContext);
    pub fn CGContextSetLineWidth(context: *mut CGContext, width: f64);
    pub fn CGContextSetLineDash(context: *mut CGContext, phase: f64, lengths: *const f64, count: usize);
    pub fn CGContextMoveToPoint(context: *mut CGContext, x: f64, y: f64);
    pub fn CGContextAddLineToPoint(context: *mut CGContext, x: f64, y: f64);
    pub fn CGContextSetLineJoin(context: *mut CGContext, join: i32);
    pub fn CGContextSetLineCap(context: *mut CGContext, cap: i32);
    pub fn CGContextDrawLinearGradient(
        context: *mut CGContext,
        gradient: *mut CGGradient,
        start: CGPoint,
        end: CGPoint,
        options: u32,
    );
    pub fn CGContextDrawImage(context: *mut CGContext, rect: CGRect, image: *mut CGImage);
    pub fn CGContextSetInterpolationQuality(context: *mut CGContext, quality: i32);
    pub fn CGContextSetTextMatrix(context: *mut CGContext, transform: CGAffineTransform);
    pub fn CGContextSetTextPosition(context: *mut CGContext, x: f64, y: f64);
    pub fn CGContextSetShouldSmoothFonts(context: *mut CGContext, should: bool);
    pub fn CGContextSetBlendMode(context: *mut CGContext, mode: i32);

    pub fn CGPathCreateWithRect(rect: CGRect, transform: *const CGAffineTransform) -> *mut CGPath;
    pub fn CGPathCreateWithRoundedRect(
        rect: CGRect,
        corner_width: f64,
        corner_height: f64,
        transform: *const CGAffineTransform,
    ) -> *mut CGPath;
    pub fn CGPathCreateMutable() -> *mut CGPath;
    pub fn CGPathCreateMutableCopy(path: *mut CGPath) -> *mut CGPath;
    pub fn CGPathMoveToPoint(path: *mut CGPath, transform: *const CGAffineTransform, x: f64, y: f64);
    pub fn CGPathAddLineToPoint(path: *mut CGPath, transform: *const CGAffineTransform, x: f64, y: f64);
    pub fn CGPathCloseSubpath(path: *mut CGPath);

    pub fn CGGradientCreateWithColors(
        space: *mut CGColorSpace,
        colors: *const CFArray,
        locations: *const f64,
    ) -> *mut CGGradient;
}

#[link(name = "CoreText", kind = "framework")]
unsafe extern "C" {
    pub fn CTLineCreateWithAttributedString(string: *const CFAttributedString) -> *mut CTLine;
    pub fn CTLineGetTypographicBounds(
        line: *mut CTLine,
        ascent: *mut f64,
        descent: *mut f64,
        leading: *mut f64,
    ) -> f64;
    pub fn CTLineDraw(line: *mut CTLine, context: *mut CGContext);
    pub fn CTLineCreateTruncatedLine(line: *mut CTLine, width: f64, kind: u32, token: *mut CTLine) -> *mut CTLine;
    pub fn CTFontGetCapHeight(font: *mut CTFont) -> f64;

    pub static kCTFontAttributeName: *const CFString;
    pub static kCTForegroundColorAttributeName: *const CFString;
    pub static kCTKernAttributeName: *const CFString;
}

#[link(name = "ImageIO", kind = "framework")]
unsafe extern "C" {
    pub fn CGImageDestinationCreateWithURL(
        url: *const CFURL,
        kind: *const CFString,
        count: usize,
        options: *const CFDictionary,
    ) -> *mut CGImageDestination;
    pub fn CGImageDestinationAddImage(
        destination: *mut CGImageDestination,
        image: *mut CGImage,
        properties: *const CFDictionary,
    );
    pub fn CGImageDestinationFinalize(destination: *mut CGImageDestination) -> bool;
}

/// The sRGB colour space (+1).
pub fn srgb() -> CFRef<CGColorSpace> {
    unsafe { CFRef::adopt(CGColorSpaceCreateWithName(kCGColorSpaceSRGB)) }
}

/// A transparent 8-bit premultiplied ARGB bitmap of `width` × `height` pixels.
pub fn bitmap(width: usize, height: usize, space: *mut CGColorSpace) -> CFRef<CGContext> {
    unsafe {
        CFRef::adopt(CGBitmapContextCreate(
            ptr::null_mut(),
            width,
            height,
            8,
            0,
            space,
            BITMAP_PREMULTIPLIED_FIRST_32_HOST,
        ))
    }
}
