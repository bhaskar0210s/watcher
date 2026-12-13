//! AppKit glue shared by the app and the snapshot renderer: themes resolved
//! from system colours and fonts, and names and icons for process rows.

use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;
use core::cell::RefCell;
use core::ffi::c_void;

use crate::sampler::processes::ProcessUsage;
use crate::sys::appkit::*;
use crate::sys::cg::*;
use crate::sys::objc::*;
use crate::sys::os::{ceilf, lroundf};
use crate::ui::canvas::{line_width, make_line, style};
use crate::ui::format::{format_bytes, format_process_cpu};
use crate::ui::popup::{ProcessRow, Tab};
use crate::ui::theme::Theme;

pub fn is_dark(appearance: Id) -> bool {
    unsafe {
        let names = [NSAppearanceNameAqua, NSAppearanceNameDarkAqua];
        let array: Id = msg![cls!(NSArray), arrayWithObjects: names.as_ptr(), count: 2usize];
        let best: Id = msg![appearance, bestMatchFromAppearancesWithNames: array];
        msg![best, isEqualToString: NSAppearanceNameDarkAqua]
    }
}

/// Resolves system colors and fonts once per appearance.
pub struct Themes {
    dark: RefCell<Option<Rc<Theme>>>,
    light: RefCell<Option<Rc<Theme>>>,
}

impl Themes {
    pub const fn new() -> Themes {
        Themes { dark: RefCell::new(None), light: RefCell::new(None) }
    }

    pub fn get(&self, dark: bool) -> Rc<Theme> {
        let slot = if dark { &self.dark } else { &self.light };
        if let Some(theme) = slot.borrow().as_ref() {
            return theme.clone();
        }
        let theme = Rc::new(make_theme(dark));
        *slot.borrow_mut() = Some(theme.clone());
        theme
    }

    pub fn for_appearance(&self, appearance: Id) -> Rc<Theme> {
        self.get(is_dark(appearance))
    }

    pub fn reset(&self) {
        *self.dark.borrow_mut() = None;
        *self.light.borrow_mut() = None;
    }
}

fn cg(color: Id) -> CFRef<CGColor> {
    unsafe { CFRef::retain(msg![color, CGColor]) }
}

fn white(white: f64, alpha: f64) -> Id {
    unsafe { msg![cls!(NSColor), colorWithWhite: white, alpha: alpha] }
}

/// Fills in the theme's colours; runs with the theme's appearance current, so
/// that dynamic system colours resolve for it.
unsafe extern "C" fn resolve_colors(block: *mut Block) {
    let t = unsafe { &mut *Block::context(block).cast::<Theme>() };
    let dark = t.dark;
    // Neutral ink: white on dark, black on light, at a few strengths.
    let ink = |alpha: f64| cg(white(if dark { 1.0 } else { 0.0 }, alpha));
    unsafe {
        t.background = cg(if dark {
            msg![cls!(NSColor), colorWithSRGBRed: 0.15f64, green: 0.15f64, blue: 0.16f64, alpha: 1.0f64]
        } else {
            msg![cls!(NSColor), colorWithSRGBRed: 0.95f64, green: 0.95f64, blue: 0.96f64, alpha: 1.0f64]
        });
        t.platter = if dark { ink(0.06) } else { cg(white(1.0, 0.7)) };
        t.segment_track = ink(if dark { 0.07 } else { 0.05 });
        t.segment_selected = if dark { ink(0.17) } else { cg(msg![cls!(NSColor), whiteColor]) };
        t.separator = cg(msg![cls!(NSColor), separatorColor]);
        t.track = ink(if dark { 0.12 } else { 0.08 });
        t.text = cg(msg![cls!(NSColor), labelColor]);
        t.secondary = cg(msg![cls!(NSColor), secondaryLabelColor]);
        t.tertiary = cg(msg![cls!(NSColor), tertiaryLabelColor]);
        t.critical = cg(msg![cls!(NSColor), systemRedColor]);
        t.accent = cg(msg![cls!(NSColor), controlAccentColor]);
        t.fill = ink(if dark { 0.88 } else { 0.62 });
        t.fill_soft = ink(if dark { 0.45 } else { 0.30 });
        t.memory = [
            ink(if dark { 0.88 } else { 0.62 }),
            ink(if dark { 0.50 } else { 0.38 }),
            ink(if dark { 0.26 } else { 0.20 }),
        ];
        t.menu_text = cg(if dark { msg![cls!(NSColor), whiteColor] } else { msg![cls!(NSColor), blackColor] });
    }
}

/// A system font, optionally SF Pro Rounded and with fixed-width digits so
/// that numbers don't jiggle as they change.
fn make_font(size: f64, weight: f64, rounded: bool, tabular_digits: bool) -> CFRef<CTFont> {
    unsafe {
        let font: Id = msg![cls!(NSFont), systemFontOfSize: size, weight: weight];
        let mut descriptor: Id = msg![font, fontDescriptor];
        if rounded {
            let design: Id = msg![descriptor, fontDescriptorWithDesign: NSFontDescriptorSystemDesignRounded];
            if !design.is_null() {
                descriptor = design;
            }
        }
        if tabular_digits {
            // @{NSFontFeatureSettingsAttribute: @[@{type: kNumberSpacingType, selector: kMonospacedNumbersSelector}]}
            let spacing: Id = msg![cls!(NSNumber), numberWithInt: 6i32];
            let monospaced: Id = msg![cls!(NSNumber), numberWithInt: 0i32];
            let keys = [NSFontFeatureTypeIdentifierKey, NSFontFeatureSelectorIdentifierKey];
            let values = [spacing, monospaced];
            let feature: Id =
                msg![cls!(NSDictionary), dictionaryWithObjects: values.as_ptr(), forKeys: keys.as_ptr(), count: 2usize];
            let features: Id = msg![cls!(NSArray), arrayWithObjects: &feature as *const Id, count: 1usize];
            let attributes: Id = msg![
                cls!(NSDictionary),
                dictionaryWithObjects: &features as *const Id,
                forKeys: &raw const NSFontFeatureSettingsAttribute,
                count: 1usize,
            ];
            descriptor = msg![descriptor, fontDescriptorByAddingAttributes: attributes];
        }
        let result: Id = msg![cls!(NSFont), fontWithDescriptor: descriptor, size: size];
        CFRef::retain((if result.is_null() { font } else { result }).cast())
    }
}

/// Draws `image` into the current CG context through AppKit.
unsafe fn draw_with_appkit(context: *mut CGContext, draw: impl FnOnce()) {
    unsafe {
        call![cls!(NSGraphicsContext), saveGraphicsState];
        let ns_context: Id = msg![cls!(NSGraphicsContext), graphicsContextWithCGContext: context, flipped: false];
        call![cls!(NSGraphicsContext), setCurrentContext: ns_context];
        draw();
        call![cls!(NSGraphicsContext), restoreGraphicsState];
    }
}

/// An SF Symbol drawn into a square @2x image of `side` points, tinted with `color`.
fn render_symbol(name: &str, color: *mut CGColor, side: f64, point_size: f64) -> CFRef<CGImage> {
    const SCALE: f64 = 2.0;
    unsafe {
        let name = ns_string(name);
        let image: Id = msg![cls!(NSImage), imageWithSystemSymbolName: name.id(), accessibilityDescription: NIL];
        let configuration: Id =
            msg![cls!(NSImageSymbolConfiguration), configurationWithPointSize: point_size, weight: NSFontWeightMedium];
        let symbol: Id = msg![image, imageWithSymbolConfiguration: configuration];
        let space = srgb();
        let context = bitmap((side * SCALE) as usize, (side * SCALE) as usize, space.get());
        if symbol.is_null() || context.is_null() {
            return CFRef::null();
        }
        let g = context.get();
        CGContextScaleCTM(g, SCALE, SCALE);
        let sz: CGSize = msg![symbol, size];
        draw_with_appkit(g, || {
            call![symbol, drawInRect: rect((side - sz.width) / 2.0, (side - sz.height) / 2.0, sz.width, sz.height)];
        });
        CGContextSetBlendMode(g, K_CG_BLEND_MODE_SOURCE_IN); // keep the glyph's alpha, swap its colour
        CGContextSetFillColorWithColor(g, color);
        CGContextFillRect(g, rect(0.0, 0.0, side, side));
        CFRef::adopt(CGBitmapContextCreateImage(g))
    }
}

pub fn make_theme(dark: bool) -> Theme {
    let mut t = Theme { dark, ..Theme::default() };
    unsafe {
        let name = if dark { NSAppearanceNameDarkAqua } else { NSAppearanceNameAqua };
        let appearance: Id = msg![cls!(NSAppearance), appearanceNamed: name];
        let block = Block::on_stack(resolve_colors as *const c_void, (&raw mut t).cast());
        call![appearance, performAsCurrentDrawingAppearance: &raw const block];
    }
    let (regular, medium, semibold) = unsafe { (NSFontWeightRegular, NSFontWeightMedium, NSFontWeightSemibold) };
    t.hero_font = make_font(30.0, semibold, false, true);
    t.hero_unit_font = make_font(17.0, semibold, false, false);
    t.hero_title_font = make_font(13.0, semibold, false, false);
    t.caption_font = make_font(12.0, regular, false, false);
    t.card_title_font = make_font(12.0, semibold, false, false);
    t.row_font = make_font(13.0, regular, false, false);
    t.row_value_font = make_font(13.0, medium, false, true);
    t.small_font = make_font(11.0, regular, false, false);
    t.small_value_font = make_font(11.0, medium, false, true);
    t.tab_name_font = make_font(11.0, medium, false, false);
    t.tab_value_font = make_font(14.0, semibold, false, true);
    t.menu_value_font = make_font(13.0, medium, false, true);
    t.menu_value_width = ceilf(line_width(&make_line("100%", style(&t.menu_value_font, &t.menu_text))));

    const SYMBOLS: [&str; 4] = ["cpu", "memorychip", "triangle", "thermometer.medium"];
    for (i, symbol) in SYMBOLS.iter().enumerate() {
        t.tab_icons[i] = render_symbol(symbol, t.secondary.get(), 13.0, 10.0);
        t.selected_tab_icons[i] = render_symbol(symbol, t.text.get(), 13.0, 10.0);
        t.menu_icons[i] = render_symbol(symbol, t.menu_text.get(), 15.0, 12.0);
    }
    t.more_icon = render_symbol("ellipsis.circle", t.secondary.get(), 18.0, 15.0);
    t
}

fn render_icon(image: Id, points: f64, scale: f64) -> CFRef<CGImage> {
    let pixels = lroundf(points * scale) as usize;
    let space = srgb();
    let context = bitmap(pixels, pixels, space.get());
    if context.is_null() || image.is_null() {
        return CFRef::null();
    }
    unsafe {
        draw_with_appkit(context.get(), || {
            call![
                image,
                drawInRect: rect(0.0, 0.0, pixels as f64, pixels as f64),
                fromRect: CGRect::default(),
                operation: NS_COMPOSITING_OPERATION_SOURCE_OVER,
                fraction: 1.0f64,
            ];
        });
        CFRef::adopt(CGBitmapContextCreateImage(context.get()))
    }
}

struct Identity {
    pid: i32,
    name: String,
    icon: CFRef<CGImage>,
}

/// Display names and small icons for process rows, cached while a popup is open.
pub struct ProcessDirectory {
    cache: Vec<Identity>,
    generic_icon: CFRef<CGImage>,
}

impl ProcessDirectory {
    pub const fn new() -> ProcessDirectory {
        ProcessDirectory { cache: Vec::new(), generic_icon: CFRef::null() }
    }

    pub fn row(&mut self, usage: &ProcessUsage, tab: Tab, scale: f64) -> ProcessRow {
        let index = match self.cache.iter().position(|identity| identity.pid == usage.pid) {
            Some(index) => index,
            None => {
                let identity = self.lookup(usage.pid, scale);
                self.cache.push(identity);
                self.cache.len() - 1
            }
        };
        let identity = &self.cache[index];
        ProcessRow {
            name: if identity.name.is_empty() { usage.name.clone() } else { identity.name.clone() },
            value: if tab == Tab::Cpu { format_process_cpu(usage.value) } else { format_bytes(usage.value) },
            icon: identity.icon.clone(),
        }
    }

    pub fn clear(&mut self) {
        self.cache.clear();
        self.generic_icon = CFRef::null();
    }

    fn lookup(&mut self, pid: i32, scale: f64) -> Identity {
        let _pool = Pool::new();
        let mut identity = Identity { pid, name: String::new(), icon: CFRef::null() };
        unsafe {
            // Apps get their real name and icon; everything else the Terminal "exec" icon.
            let app: Id = msg![cls!(NSRunningApplication), runningApplicationWithProcessIdentifier: pid];
            let name = rust_string(msg![app, localizedName]);
            // Virtualization.framework hosts show up as "Virtual Machine Service for Docker".
            identity.name = match name.strip_prefix("Virtual Machine Service for ") {
                Some(rest) => {
                    let mut vm = String::from(rest);
                    vm.push_str(" (VM)");
                    vm
                }
                None => name,
            };
            let icon: Id = msg![app, icon];
            if !icon.is_null() {
                identity.icon = render_icon(icon, 16.0, scale);
            } else {
                if self.generic_icon.is_null() {
                    let workspace: Id = msg![cls!(NSWorkspace), sharedWorkspace];
                    let bash: Id = msg![workspace, iconForFile: nsstr!("/bin/bash")];
                    self.generic_icon = render_icon(bash, 16.0, scale);
                }
                identity.icon = self.generic_icon.clone();
            }
        }
        identity
    }
}
