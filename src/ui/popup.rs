//! The popup: four tabs (CPU, RAM, GPU, Temp), laid out and drawn in one
//! pass so that layout and drawing can never disagree.

use alloc::string::String;
use alloc::vec::Vec;

use super::canvas::*;
use super::format::*;
use super::theme::Theme;
use super::widgets::{Graphic, WidgetData};
use crate::sampler::engine::Engine;
use crate::sampler::history::UsageHistory;
use crate::sampler::memory::MemoryUsage;
use crate::sys::cg::*;
use crate::sys::os::roundf;

#[derive(Clone, Copy, PartialEq, Default)]
pub enum Tab {
    #[default]
    Cpu,
    Ram,
    Gpu,
    Sensors,
}

pub const TAB_COUNT: usize = 4;
pub const POPUP_WIDTH: f64 = 300.0;
pub const POPUP_RADIUS: f64 = 16.0;

impl Tab {
    pub const ALL: [Tab; TAB_COUNT] = [Tab::Cpu, Tab::Ram, Tab::Gpu, Tab::Sensors];

    pub fn from_index(i: usize) -> Tab {
        Tab::ALL[i.min(TAB_COUNT - 1)]
    }

    pub fn index(self) -> usize {
        self as usize
    }

    pub fn name(self) -> &'static str {
        ["CPU", "RAM", "GPU", "Temp"][self.index()]
    }

    /// Number of process rows a tab reserves (5 for CPU, 8 for RAM).
    pub fn process_slots(self) -> usize {
        match self {
            Tab::Cpu => 5,
            Tab::Ram => 8,
            _ => 0,
        }
    }
}

const PAD: f64 = 10.0; // popup edge to cards
const CARD_WIDTH: f64 = POPUP_WIDTH - 2.0 * PAD;
const INSET: f64 = 12.0; // card edge to content
const GAP: f64 = 8.0; // between cards
const RADIUS: f64 = 12.0;
const TABS_HEIGHT: f64 = 50.0;
const MORE_SIZE: f64 = 30.0;
const TITLE_BAND: f64 = 30.0; // a card's title
const ROW: f64 = 22.0;
const PROCESS_ROW: f64 = 26.0;
const CHART_HEIGHT: f64 = 64.0;

pub struct ProcessRow {
    pub name: String,
    pub value: String,
    pub icon: CFRef<CGImage>,
}

pub struct PopupContent {
    pub tab: Tab,
    pub processes: Vec<ProcessRow>,
    pub fahrenheit: bool,
    pub scale: f64, // backing scale, for hairlines
}

impl Default for PopupContent {
    fn default() -> PopupContent {
        PopupContent { tab: Tab::Cpu, processes: Vec::new(), fahrenheit: false, scale: 2.0 }
    }
}

#[derive(Clone, Copy, Default)]
pub struct PopupHover {
    pub inside: bool,
    pub point: CGPoint,
}

#[derive(Default)]
pub struct PopupLayout {
    pub height: f64,
    pub tabs: [CGRect; TAB_COUNT],
    pub menu_button: CGRect,
    pub hover_areas: Vec<CGRect>, // tabs and the menu button react to the pointer
}

impl PopupLayout {
    pub fn tab_at(&self, p: CGPoint) -> Option<Tab> {
        self.tabs.iter().position(|r| r.contains(p)).map(Tab::from_index)
    }

    pub fn is_over_hover_area(&self, p: CGPoint) -> bool {
        self.hover_areas.iter().any(|r| r.contains(p))
    }
}

fn clamp01(v: f64) -> f64 {
    if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 }
}

/// Load (or temperature as a share of 100 °C) high enough to call out in red.
fn critical(fraction: f64) -> bool {
    fraction >= 0.9
}

struct Headline {
    number: String,
    unit: &'static str,
    title: &'static str,
    subtitle: String,
    critical: bool,
}

/// "37%" -> "37"
fn without_last_char(mut s: String) -> String {
    s.pop();
    s
}

struct Painter<'a> {
    g: *mut CGContext,
    t: &'a Theme,
    hover: PopupHover,
    hairline: f64,
    y: f64,
    layout: PopupLayout,
}

impl<'a> Painter<'a> {
    fn hovering(&self, r: CGRect) -> bool {
        self.hover.inside && r.contains(self.hover.point)
    }

    /// A segmented control (icon and name over the live value), the menu button to the right.
    fn tabs(&mut self, selected: Tab, e: &Engine, fahrenheit: bool) {
        let (g, t) = (self.g, self.t);
        let bar = rect(PAD, PAD, CARD_WIDTH - MORE_SIZE - 6.0, TABS_HEIGHT);
        if !g.is_null() {
            fill_rounded(g, bar, RADIUS, t.segment_track.get());
        }
        let width = bar.size.width / TAB_COUNT as f64;
        for tab in Tab::ALL {
            let i = tab.index();
            let r = rect(bar.origin.x + i as f64 * width, bar.origin.y, width, bar.size.height);
            self.layout.tabs[i] = r;
            self.layout.hover_areas.push(r);
            if g.is_null() {
                continue;
            }
            let on = selected == tab;
            let pill = r.inset(3.0, 3.0);
            if on {
                unsafe {
                    CGContextSaveGState(g);
                    if !t.dark {
                        // A light segment lifts off the track, as in AppKit.
                        let shadow = CFRef::adopt(CGColorCreateSRGB(0.0, 0.0, 0.0, 0.12));
                        CGContextSetShadowWithColor(g, size(0.0, 1.0), 3.0, shadow.get());
                    }
                }
                fill_rounded(g, pill, RADIUS - 3.0, t.segment_selected.get());
                unsafe { CGContextRestoreGState(g) };
            }

            let ink = if on { &t.text } else { &t.secondary };
            let name_style = style(&t.tab_name_font, ink);
            let name = make_line(tab.name(), name_style);
            let (icon, gap, top) = (13.0, 3.0, r.origin.y + 8.0);
            let x = roundf(r.mid_x() - (icon + gap + line_width(&name)) / 2.0);
            let icons = if on { &t.selected_tab_icons } else { &t.tab_icons };
            draw_image_flipped(g, icons[i].get(), rect(x, top, icon, icon));
            let cap = unsafe { CTFontGetCapHeight(name_style.font) };
            draw_line(g, &name, x + icon + gap, top + icon / 2.0 + roundf(cap / 2.0), true);
            draw_text(
                g,
                &tab_value(tab, e, fahrenheit),
                style(&t.tab_value_font, ink),
                rect(r.origin.x, r.origin.y + 25.0, r.size.width, 18.0),
                Align::Center,
                false,
            );
        }

        let menu = rect(POPUP_WIDTH - PAD - MORE_SIZE, PAD + (TABS_HEIGHT - MORE_SIZE) / 2.0, MORE_SIZE, MORE_SIZE);
        self.layout.menu_button = menu;
        self.layout.hover_areas.push(menu);
        if !g.is_null() {
            if self.hovering(menu) {
                fill_rounded(g, menu, MORE_SIZE / 2.0, t.segment_track.get());
            }
            draw_image_flipped(g, t.more_icon.get(), menu.inset(6.0, 6.0));
        }
        self.y = PAD + TABS_HEIGHT + 4.0;
    }

    /// The tab's big number with a title and a one-line summary beside it.
    fn headline(&mut self, h: &Headline) {
        let (g, t) = (self.g, self.t);
        if !g.is_null() {
            let number = make_line(&h.number, style(&t.hero_font, if h.critical { &t.critical } else { &t.text }));
            // A degree sign reads best at full size, right against the number.
            let degrees = h.unit == "°";
            let unit = make_line(
                h.unit,
                style(
                    if degrees { &t.hero_font } else { &t.hero_unit_font },
                    if h.critical { &t.critical } else { &t.secondary },
                ),
            );
            let baseline = self.y + 41.0;
            let mut x = PAD + 4.0;
            draw_line(g, &number, x, baseline, true);
            x += line_width(&number) + if degrees { 0.0 } else { 1.0 };
            draw_line(g, &unit, x, baseline, true);
            x += line_width(&unit) + 14.0;
            let width = POPUP_WIDTH - PAD - 4.0 - x;
            draw_text(g, h.title, style(&t.hero_title_font, &t.text), rect(x, self.y + 12.0, width, 18.0), Align::Left, true);
            draw_text(
                g,
                &h.subtitle,
                style(&t.caption_font, &t.secondary),
                rect(x, self.y + 31.0, width, 16.0),
                Align::Left,
                true,
            );
        }
        self.y += 58.0;
    }

    /// A rounded card with a small title; returns the rectangle for its content.
    fn card(&mut self, title: &str, content_height: f64) -> CGRect {
        let (g, t) = (self.g, self.t);
        let r = rect(PAD, self.y, CARD_WIDTH, TITLE_BAND + content_height + INSET);
        if !g.is_null() {
            fill_rounded(g, r, RADIUS, t.platter.get());
            draw_text(
                g,
                title,
                style(&t.card_title_font, &t.secondary),
                rect(r.origin.x + INSET, r.origin.y + 9.0, r.size.width - 2.0 * INSET, 16.0),
                Align::Left,
                false,
            );
        }
        self.y += r.size.height + GAP;
        rect(r.origin.x + INSET, r.origin.y + TITLE_BAND, r.size.width - 2.0 * INSET, content_height)
    }

    /// Area chart of the last three minutes, newest sample on the right.
    fn history(&mut self, r: CGRect, h: &UsageHistory, color: *mut CGColor) {
        let (g, t) = (self.g, self.t);
        if g.is_null() {
            return;
        }
        unsafe {
            CGContextSaveGState(g);
            CGContextSetStrokeColorWithColor(g, t.track.get());
            CGContextSetLineWidth(g, 1.0);
            let dash = [2.0f64, 3.0];
            CGContextSetLineDash(g, 0.0, dash.as_ptr(), 2);
            for f in [0.0, 0.5] {
                let gy = roundf(r.origin.y + r.size.height * f) + 0.5;
                CGContextMoveToPoint(g, r.origin.x, gy);
                CGContextAddLineToPoint(g, r.max_x(), gy);
            }
            CGContextStrokePath(g);
            CGContextRestoreGState(g);
        }
        fill_rect(g, rect(r.origin.x, r.max_y() - 1.0, r.size.width, 1.0), t.track.get());
        let axis = style(&t.small_font, &t.tertiary);
        draw_text(g, "100%", axis, rect(r.origin.x, r.origin.y + 2.0, 40.0, 12.0), Align::Left, false);
        draw_text(g, "50%", axis, rect(r.origin.x, r.origin.y + r.size.height / 2.0 + 2.0, 40.0, 12.0), Align::Left, false);

        let n = h.len();
        if n < 2 {
            return;
        }
        let step = r.size.width / (UsageHistory::CAPACITY - 1) as f64;
        let (right, bottom, height) = (r.max_x(), r.max_y() - 1.0, r.size.height - 2.0);
        let px = |i: usize| right - step * (n - 1 - i) as f64;
        let py = |i: usize| bottom - clamp01(h.get(i) as f64) * height;

        unsafe {
            let line = CFRef::adopt(CGPathCreateMutable());
            CGPathMoveToPoint(line.get(), core::ptr::null(), px(0), py(0));
            for i in 1..n {
                CGPathAddLineToPoint(line.get(), core::ptr::null(), px(i), py(i));
            }
            let area = CFRef::adopt(CGPathCreateMutableCopy(line.get()));
            CGPathAddLineToPoint(area.get(), core::ptr::null(), px(n - 1), bottom);
            CGPathAddLineToPoint(area.get(), core::ptr::null(), px(0), bottom);
            CGPathCloseSubpath(area.get());

            CGContextSaveGState(g);
            CGContextAddPath(g, area.get());
            CGContextClip(g);
            let top = with_alpha(color, 0.35);
            let low = with_alpha(color, 0.02);
            fill_vertical_gradient(g, r, top.get(), low.get(), true);
            CGContextRestoreGState(g);

            CGContextAddPath(g, line.get());
            CGContextSetStrokeColorWithColor(g, color);
            CGContextSetLineWidth(g, 1.5);
            CGContextSetLineJoin(g, K_CG_LINE_JOIN_ROUND);
            CGContextSetLineCap(g, K_CG_LINE_CAP_ROUND);
            CGContextStrokePath(g);
        }
        fill_rounded(g, rect(px(n - 1) - 3.0, py(n - 1) - 3.0, 6.0, 6.0), 3.0, color);
    }

    /// Name, bar and value on one line.
    #[allow(clippy::too_many_arguments)]
    fn meter(
        &self,
        r: CGRect,
        label: &str,
        fraction: f64,
        color: *mut CGColor,
        value: &str,
        label_width: f64,
        value_width: f64,
        label_font: &CFRef<CTFont>,
        value_font: &CFRef<CTFont>,
    ) {
        let (g, t) = (self.g, self.t);
        if g.is_null() {
            return;
        }
        draw_text(g, label, style(label_font, &t.secondary), rect(r.origin.x, r.origin.y, label_width, r.size.height), Align::Left, true);
        draw_text(
            g,
            value,
            style(value_font, &t.text),
            rect(r.max_x() - value_width, r.origin.y, value_width, r.size.height),
            Align::Right,
            false,
        );
        let x = r.origin.x + label_width + 6.0;
        let track = rect(x, roundf(r.mid_y()) - 3.0, r.max_x() - value_width - 8.0 - x, 6.0);
        fill_rounded(g, track, 3.0, t.track.get());
        let w = clamp01(fraction) * track.size.width;
        if w >= 0.5 {
            fill_rounded(g, rect(track.origin.x, track.origin.y, w, track.size.height), 3.0, color);
        }
    }

    /// Per-core load in two columns; efficiency cores first, in a lighter shade.
    fn cores(&self, r: CGRect, values: &[f64], efficiency: &[bool]) {
        let t = self.t;
        if self.g.is_null() || values.is_empty() {
            return;
        }
        let rows = values.len().div_ceil(2);
        let column = (r.size.width - 16.0) / 2.0;
        let (mut e_index, mut p_index) = (0i64, 0i64);
        for (i, &value) in values.iter().enumerate() {
            let e = efficiency.get(i).copied().unwrap_or(false);
            let mut label = String::from(if e { "E" } else { "P" });
            let counter = if e { &mut e_index } else { &mut p_index };
            *counter += 1;
            push_int(&mut label, *counter);
            let cell = rect(
                r.origin.x + (i / rows) as f64 * (column + 16.0),
                r.origin.y + (i % rows) as f64 * ROW,
                column,
                ROW,
            );
            let fill = if critical(value) { &t.critical } else if e { &t.fill_soft } else { &t.fill };
            self.meter(cell, &label, value, fill.get(), &format_percent(value), 20.0, 32.0, &t.small_font, &t.small_value_font);
        }
    }

    fn processes(&self, r: CGRect, rows: &[ProcessRow], slots: usize) {
        let (g, t) = (self.g, self.t);
        if g.is_null() {
            return;
        }
        let count = rows.len().min(slots);
        for (i, process) in rows.iter().take(count).enumerate() {
            let row = rect(r.origin.x, r.origin.y + i as f64 * PROCESS_ROW, r.size.width, PROCESS_ROW);
            draw_image_flipped(g, process.icon.get(), rect(row.origin.x, roundf(row.mid_y()) - 8.0, 16.0, 16.0));
            let name_x = row.origin.x + 24.0;
            let mut text = rect(name_x, row.origin.y, row.max_x() - name_x, row.size.height);
            let value_width = draw_text(g, &process.value, style(&t.row_value_font, &t.text), text, Align::Right, false);
            text.size.width -= value_width + 10.0;
            draw_text(g, &process.name, style(&t.row_font, &t.text), text, Align::Left, true);
            if i + 1 < count {
                fill_rect(
                    g,
                    rect(name_x, row.max_y() - self.hairline, row.max_x() - name_x, self.hairline),
                    t.separator.get(),
                );
            }
        }
    }

    fn row(&self, r: CGRect, label: &str, value: &str) {
        let (g, t) = (self.g, self.t);
        if g.is_null() {
            return;
        }
        draw_text(g, label, style(&t.row_font, &t.secondary), r, Align::Left, false);
        draw_text(g, value, style(&t.row_value_font, &t.text), r, Align::Right, false);
    }

    /// A segmented bar of the memory in use, with its legend below.
    fn memory_breakdown(&self, r: CGRect, m: &MemoryUsage) {
        let (g, t) = (self.g, self.t);
        if g.is_null() {
            return;
        }
        let total = if m.total > 0.0 { m.total } else { 1.0 };
        let bar = rect(r.origin.x, r.origin.y + 2.0, r.size.width, 10.0);
        unsafe {
            CGContextSaveGState(g);
            let clip = rounded_path(bar, 5.0);
            CGContextAddPath(g, clip.get());
            CGContextClip(g);
        }
        fill_rect(g, bar, t.track.get());
        let parts = [(m.app, &t.memory[0]), (m.wired, &t.memory[1]), (m.compressed, &t.memory[2])];
        let mut x = bar.origin.x;
        for (bytes, color) in parts {
            let w = clamp01(bytes / total) * bar.size.width;
            fill_rect(g, rect(x, bar.origin.y, w, bar.size.height), color.get());
            x += w;
        }
        unsafe { CGContextRestoreGState(g) };

        let legend = [
            ("App", m.app, &t.memory[0]),
            ("Wired", m.wired, &t.memory[1]),
            ("Compressed", m.compressed, &t.memory[2]),
            ("Free", m.free, &t.track),
        ];
        for (i, (name, bytes, color)) in legend.into_iter().enumerate() {
            let cell = rect(r.origin.x, r.origin.y + 20.0 + i as f64 * ROW, r.size.width, ROW);
            fill_rounded(g, rect(cell.origin.x, roundf(cell.mid_y()) - 4.0, 8.0, 8.0), 4.0, color.get());
            let text = rect(cell.origin.x + 16.0, cell.origin.y, cell.size.width - 16.0, cell.size.height);
            draw_text(g, name, style(&t.row_font, &t.secondary), text, Align::Left, false);
            draw_text(g, &format_bytes(bytes), style(&t.row_value_font, &t.text), text, Align::Right, false);
        }
    }
}

fn rows(n: usize) -> f64 {
    n as f64 * ROW
}

fn cpu_tab(p: &mut Painter, c: &PopupContent, e: &Engine) {
    let t = p.t;
    let cpu = e.cpu.usage();
    let efficiency = e.cpu.efficiency_cores();
    let e_cores = efficiency.iter().filter(|&&e| e).count();
    let count = cpu.cores.len();
    let mut summary = int(count as i64);
    summary.push_str(" cores");
    if e_cores > 0 && e_cores < count {
        summary = int((count - e_cores) as i64);
        summary.push_str(" performance, ");
        push_int(&mut summary, e_cores as i64);
        summary.push_str(" efficiency");
    }
    p.headline(&Headline {
        number: without_last_char(format_percent(cpu.total)),
        unit: "%",
        title: "CPU load",
        subtitle: summary,
        critical: critical(cpu.total),
    });
    let r = p.card("History", CHART_HEIGHT);
    p.history(r, &e.cpu_history, t.accent.get());
    let r = p.card("Cores", rows(count.div_ceil(2)));
    p.cores(r, &cpu.cores, efficiency);
    let slots = Tab::Cpu.process_slots();
    let r = p.card("Top processes", slots as f64 * PROCESS_ROW);
    p.processes(r, &c.processes, slots);
}

fn ram_tab(p: &mut Painter, c: &PopupContent, e: &Engine) {
    let t = p.t;
    let m = e.memory.usage();
    let used = if m.total > 0.0 { m.used / m.total } else { 0.0 };
    let mut subtitle = format_bytes(m.used);
    subtitle.push_str(" of ");
    subtitle.push_str(&format_bytes(m.total));
    subtitle.push_str(" · swap ");
    subtitle.push_str(&format_bytes(m.swap));
    p.headline(&Headline {
        number: without_last_char(format_percent(used)),
        unit: "%",
        title: "Memory used",
        subtitle,
        critical: critical(used),
    });
    let r = p.card("History", CHART_HEIGHT);
    p.history(r, &e.memory_history, t.accent.get());
    let r = p.card("Breakdown", 20.0 + rows(4));
    p.memory_breakdown(r, m);
    let slots = Tab::Ram.process_slots();
    let r = p.card("Top processes", slots as f64 * PROCESS_ROW);
    p.processes(r, &c.processes, slots);
}

fn gpu_tab(p: &mut Painter, e: &Engine) {
    let t = p.t;
    let u = e.gpu.usage();
    let mut summary = String::from(if e.gpu.model().is_empty() { "Graphics" } else { e.gpu.model() });
    if e.gpu.cores() > 0 {
        summary.push_str(" · ");
        push_int(&mut summary, e.gpu.cores() as i64);
        summary.push_str(" cores");
    }
    p.headline(&Headline {
        number: without_last_char(format_percent(u.utilization)),
        unit: "%",
        title: "GPU load",
        subtitle: summary,
        critical: critical(u.utilization),
    });
    let r = p.card("History", CHART_HEIGHT);
    p.history(r, &e.gpu_history, t.accent.get());
    let engines = p.card("Engines", rows(2));
    for (i, (name, load)) in [("Renderer", u.renderer), ("Tiler", u.tiler)].into_iter().enumerate() {
        p.meter(
            rect(engines.origin.x, engines.origin.y, engines.size.width, ROW).offset(0.0, rows(i)),
            name,
            load,
            if critical(load) { t.critical.get() } else { t.fill.get() },
            &format_percent(load),
            70.0,
            40.0,
            &t.row_font,
            &t.row_value_font,
        );
    }
}

fn sensors_tab(p: &mut Painter, c: &PopupContent, e: &Engine) {
    let t = p.t;
    let s = e.sensors.readings();

    let mut fans = String::new();
    for fan in &s.fans {
        fans.push_str(if fans.is_empty() { "Fans " } else { " · " });
        let rpm = format_rpm(fan.rpm);
        fans.push_str(&rpm[..rpm.len() - 4]);
    }
    if !fans.is_empty() {
        fans.push_str(" RPM");
    }
    let degrees = if s.cpu.is_nan() { String::from("–") } else { format_degrees(s.cpu, c.fahrenheit) };
    p.headline(&Headline {
        number: String::from(degrees.split('°').next().unwrap_or("")),
        unit: "°",
        title: "CPU temperature",
        subtitle: if fans.is_empty() { String::from("Hottest core") } else { fans },
        critical: !s.cpu.is_nan() && s.cpu >= 90.0,
    });

    let temperatures =
        [("CPU", s.cpu), ("GPU", s.gpu), ("Memory", s.memory), ("Battery", s.battery), ("Airflow", s.airflow)];
    let shown = temperatures.iter().filter(|(_, v)| !v.is_nan()).count();
    if shown > 0 {
        let r = p.card("Temperatures", rows(shown));
        for (i, (name, celsius)) in temperatures.into_iter().filter(|(_, v)| !v.is_nan()).enumerate() {
            p.meter(
                rect(r.origin.x, r.origin.y + rows(i), r.size.width, ROW),
                name,
                celsius / 100.0,
                if celsius >= 90.0 { t.critical.get() } else { t.fill.get() },
                &format_temperature(celsius, c.fahrenheit),
                70.0,
                46.0,
                &t.row_font,
                &t.row_value_font,
            );
        }
    }

    if !s.fans.is_empty() {
        let r = p.card("Fans", rows(s.fans.len()));
        for (i, fan) in s.fans.iter().enumerate() {
            let name = fan.name.strip_suffix(" fan").filter(|_| fan.name.len() > 4).unwrap_or(&fan.name);
            p.meter(
                rect(r.origin.x, r.origin.y + rows(i), r.size.width, ROW),
                name,
                if fan.max_rpm > 0.0 { fan.rpm / fan.max_rpm } else { 0.0 },
                t.fill.get(),
                &format_rpm(fan.rpm),
                70.0,
                80.0,
                &t.row_font,
                &t.row_value_font,
            );
        }
    }

    let mut power = Vec::from([("Power in", s.power_in), ("System total", s.system_total)]);
    power.extend(s.ports.iter().map(|port| (port.name.as_str(), port.watts)));
    value_card(p, "Power", &power, format_watts);

    // Only there while something is plugged in that has a link.
    let speeds: Vec<(&str, f64)> = s.ports.iter().map(|port| (port.name.as_str(), port.mbps)).collect();
    value_card(p, "Speed", &speeds, format_speed);
}

/// A card with a row for every value there is; no card when there are none.
fn value_card(p: &mut Painter, title: &str, values: &[(&str, f64)], format: fn(f64) -> String) {
    let shown = || values.iter().filter(|(_, value)| !value.is_nan());
    if shown().count() == 0 {
        return;
    }
    let r = p.card(title, rows(shown().count()));
    for (i, (name, value)) in shown().enumerate() {
        p.row(rect(r.origin.x, r.origin.y + rows(i), r.size.width, ROW), name, &format(*value));
    }
}

/// The headline number of a tab ("37%", "73°"), shown on the tab and in the menu bar.
pub fn tab_value(tab: Tab, e: &Engine, fahrenheit: bool) -> String {
    match tab {
        Tab::Cpu => format_percent(e.cpu.usage().total),
        Tab::Ram => {
            let m = e.memory.usage();
            format_percent(if m.total > 0.0 { m.used / m.total } else { 0.0 })
        }
        Tab::Gpu => format_percent(e.gpu.usage().utilization),
        Tab::Sensors => {
            let celsius = e.sensors.readings().cpu;
            if celsius.is_nan() { String::from("–") } else { format_degrees(celsius, fahrenheit) }
        }
    }
}

/// The menu bar widget for a tab (the menu bar follows the last tab hovered).
pub fn widget_for(tab: Tab, e: &Engine, fahrenheit: bool) -> WidgetData {
    let mut w = WidgetData { value: tab_value(tab, e, fahrenheit), ..WidgetData::default() };
    match tab {
        Tab::Cpu => {
            let cpu = e.cpu.usage();
            w.cores = cpu.cores.clone();
            w.number = cpu.total * 100.0;
            w.critical = critical(cpu.total);
        }
        Tab::Ram => {
            let m = e.memory.usage();
            let used = if m.total > 0.0 { m.used / m.total } else { 0.0 };
            w.graphic = Graphic::Symbol;
            w.symbol = 1;
            w.number = used * 100.0;
            w.critical = critical(used);
        }
        Tab::Gpu => {
            let utilization = e.gpu.usage().utilization;
            w.graphic = Graphic::Symbol;
            w.symbol = 2;
            w.number = utilization * 100.0;
            w.critical = critical(utilization);
        }
        Tab::Sensors => {
            let celsius = e.sensors.readings().cpu;
            w.graphic = Graphic::Symbol;
            w.symbol = 3;
            w.number = if celsius.is_nan() { 0.0 } else { celsius };
            w.critical = !celsius.is_nan() && celsius >= 90.0;
        }
    }
    w
}

/// Lays out the popup (null context) or draws it into a flipped, y-down context.
pub fn render_popup(g: *mut CGContext, content: &PopupContent, e: &Engine, hover: PopupHover, t: &Theme) -> PopupLayout {
    let mut p = Painter { g, t, hover, hairline: 1.0 / content.scale.max(1.0), y: 0.0, layout: PopupLayout::default() };
    p.tabs(content.tab, e, content.fahrenheit);
    match content.tab {
        Tab::Cpu => cpu_tab(&mut p, content, e),
        Tab::Ram => ram_tab(&mut p, content, e),
        Tab::Gpu => gpu_tab(&mut p, e),
        Tab::Sensors => sensors_tab(&mut p, content, e),
    }
    p.layout.height = p.y - GAP + PAD;
    p.layout
}

/// Stands in for the system popover material where there is none (snapshots).
pub fn draw_popup_background(g: *mut CGContext, sz: CGSize, t: &Theme) {
    let path = rounded_path(rect(0.0, 0.0, sz.width, sz.height), POPUP_RADIUS);
    unsafe {
        CGContextAddPath(g, path.get());
        CGContextSetFillColorWithColor(g, t.background.get());
        CGContextFillPath(g);
    }
}
