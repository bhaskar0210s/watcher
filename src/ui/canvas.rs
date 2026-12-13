//! Drawing helpers over CoreGraphics and CoreText.

use core::ffi::c_void;
use core::ptr;

use crate::sys::cg::*;
use crate::sys::os::roundf;

#[derive(Clone, Copy, PartialEq)]
pub enum Align {
    Left,
    Center,
    Right,
}

#[derive(Clone, Copy)]
pub struct TextStyle {
    pub font: *mut CTFont,
    pub color: *mut CGColor,
    pub kern: f64,
}

pub fn style(font: &CFRef<CTFont>, color: &CFRef<CGColor>) -> TextStyle {
    TextStyle { font: font.get(), color: color.get(), kern: 0.0 }
}

pub fn make_line(text: &str, style: TextStyle) -> CFRef<CTLine> {
    let string = cf_string(text);
    if string.is_null() {
        return CFRef::null();
    }
    unsafe {
        let kern = CFRef::adopt(CFNumberCreate(
            ptr::null(),
            K_CF_NUMBER_CGFLOAT_TYPE,
            (&raw const style.kern).cast::<c_void>(),
        ));
        let keys: [*const c_void; 3] =
            [kCTFontAttributeName.cast(), kCTForegroundColorAttributeName.cast(), kCTKernAttributeName.cast()];
        let values: [*const c_void; 3] = [style.font.cast(), style.color.cast(), kern.get().cast()];
        let attributes = CFRef::adopt(CFDictionaryCreate(
            ptr::null(),
            keys.as_ptr(),
            values.as_ptr(),
            if style.kern != 0.0 { 3 } else { 2 },
            &raw const kCFTypeDictionaryKeyCallBacks as *const c_void,
            &raw const kCFTypeDictionaryValueCallBacks as *const c_void,
        ));
        let attributed = CFRef::adopt(CFAttributedStringCreate(ptr::null(), string.get(), attributes.get()));
        CFRef::adopt(CTLineCreateWithAttributedString(attributed.get()))
    }
}

pub fn line_width(line: &CFRef<CTLine>) -> f64 {
    if line.is_null() {
        return 0.0;
    }
    unsafe { CTLineGetTypographicBounds(line.get(), ptr::null_mut(), ptr::null_mut(), ptr::null_mut()) }
}

/// Draws `line` with its baseline at y. `flipped` must match the context's y direction.
pub fn draw_line(g: *mut CGContext, line: &CFRef<CTLine>, x: f64, baseline: f64, flipped: bool) {
    if g.is_null() || line.is_null() {
        return;
    }
    unsafe {
        // The text matrix is not part of the graphics state, so always set it.
        CGContextSetTextMatrix(g, if flipped { CGAffineTransform::FLIP } else { CGAffineTransform::IDENTITY });
        CGContextSetTextPosition(g, x, baseline);
        CTLineDraw(line.get(), g);
    }
}

fn truncated_line(line: CFRef<CTLine>, max_width: f64, style: TextStyle) -> CFRef<CTLine> {
    if line_width(&line) <= max_width {
        return line;
    }
    let ellipsis = make_line("…", style);
    let cut = unsafe {
        CFRef::adopt(CTLineCreateTruncatedLine(line.get(), max_width, K_CT_LINE_TRUNCATION_END, ellipsis.get()))
    };
    if cut.is_null() { ellipsis } else { cut }
}

fn aligned_x(box_: CGRect, width: f64, align: Align) -> f64 {
    match align {
        Align::Left => box_.origin.x,
        Align::Center => box_.origin.x + roundf((box_.size.width - width) / 2.0),
        Align::Right => box_.origin.x + box_.size.width - width,
    }
}

fn cap_height(font: *mut CTFont) -> f64 {
    unsafe { CTFontGetCapHeight(font) }
}

/// Draws text centred vertically in `box_` of a flipped (y-down) context.
/// Returns the drawn width; with a null context it only measures.
pub fn draw_text(g: *mut CGContext, text: &str, style: TextStyle, box_: CGRect, align: Align, truncate: bool) -> f64 {
    let mut line = make_line(text, style);
    if truncate {
        line = truncated_line(line, box_.size.width, style);
    }
    let width = line_width(&line);
    let baseline = roundf((box_.origin.y + (box_.size.height + cap_height(style.font)) / 2.0) * 2.0) / 2.0;
    draw_line(g, &line, aligned_x(box_, width, align), baseline, true);
    width
}

/// Same for a context with AppKit's default y-up orientation.
pub fn draw_text_up(g: *mut CGContext, text: &str, style: TextStyle, box_: CGRect, align: Align) -> f64 {
    let line = make_line(text, style);
    let width = line_width(&line);
    let baseline = roundf((box_.origin.y + (box_.size.height - cap_height(style.font)) / 2.0) * 2.0) / 2.0;
    draw_line(g, &line, aligned_x(box_, width, align), baseline, false);
    width
}

pub fn rounded_path(r: CGRect, radius: f64) -> CFRef<CGPath> {
    let radius = radius.min(r.size.width / 2.0).min(r.size.height / 2.0).max(0.0);
    unsafe {
        if radius <= 0.0 {
            return CFRef::adopt(CGPathCreateWithRect(r, ptr::null()));
        }
        CFRef::adopt(CGPathCreateWithRoundedRect(r, radius, radius, ptr::null()))
    }
}

pub fn with_alpha(color: *mut CGColor, alpha: f64) -> CFRef<CGColor> {
    unsafe { CFRef::adopt(CGColorCreateCopyWithAlpha(color, alpha)) }
}

pub fn fill_rect(g: *mut CGContext, r: CGRect, color: *mut CGColor) {
    if g.is_null() || r.size.width <= 0.0 || r.size.height <= 0.0 {
        return;
    }
    unsafe {
        CGContextSetFillColorWithColor(g, color);
        CGContextFillRect(g, r);
    }
}

pub fn fill_rounded(g: *mut CGContext, r: CGRect, radius: f64, color: *mut CGColor) {
    if g.is_null() || r.size.width <= 0.0 || r.size.height <= 0.0 {
        return;
    }
    let path = rounded_path(r, radius);
    unsafe {
        CGContextAddPath(g, path.get());
        CGContextSetFillColorWithColor(g, color);
        CGContextFillPath(g);
    }
}

/// Fills `r` (within the current clip) with a vertical top-to-bottom gradient.
pub fn fill_vertical_gradient(g: *mut CGContext, r: CGRect, top: *mut CGColor, bottom: *mut CGColor, flipped: bool) {
    if g.is_null() {
        return;
    }
    unsafe {
        let colors: [*const c_void; 2] = [top.cast(), bottom.cast()];
        let array = CFRef::adopt(CFArrayCreate(
            ptr::null(),
            colors.as_ptr(),
            2,
            &raw const kCFTypeArrayCallBacks as *const c_void,
        ));
        let locations = [0.0f64, 1.0];
        let gradient = CFRef::adopt(CGGradientCreateWithColors(CGColorGetColorSpace(top), array.get(), locations.as_ptr()));
        if gradient.is_null() {
            return;
        }
        let top_y = if flipped { r.min_y() } else { r.max_y() };
        let bottom_y = if flipped { r.max_y() } else { r.min_y() };
        CGContextDrawLinearGradient(
            g,
            gradient.get(),
            point(0.0, top_y),
            point(0.0, bottom_y),
            K_CG_GRADIENT_DRAWS_BEFORE_AND_AFTER,
        );
    }
}

/// Draws an image upright into `r` of a flipped context.
pub fn draw_image_flipped(g: *mut CGContext, image: *mut CGImage, r: CGRect) {
    if g.is_null() || image.is_null() {
        return;
    }
    unsafe {
        CGContextSaveGState(g);
        CGContextTranslateCTM(g, r.origin.x, r.origin.y + r.size.height);
        CGContextScaleCTM(g, 1.0, -1.0);
        CGContextSetInterpolationQuality(g, K_CG_INTERPOLATION_HIGH);
        CGContextDrawImage(g, rect(0.0, 0.0, r.size.width, r.size.height), image);
        CGContextRestoreGState(g);
    }
}
