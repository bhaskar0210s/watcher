//! The menu bar item: a small graphic followed by a readable number, e.g. live
//! per-core bars and "37%", or a thermometer and "73°".

use alloc::string::String;
use alloc::vec::Vec;

use super::canvas::*;
use super::theme::Theme;
use crate::sys::cg::*;
use crate::sys::os::{lroundf, roundf};

const GRAPHIC_HEIGHT: f64 = 14.0;
const BAR_WIDTH: f64 = 2.0;
const BAR_GAP: f64 = 1.0;
const SYMBOL_SIZE: f64 = 15.0;
const SPACING: f64 = 4.0; // between graphic and number

#[derive(Clone, Copy, PartialEq, Default)]
pub enum Graphic {
    #[default]
    CoreBars,
    Symbol,
}

#[derive(Clone, Default)]
pub struct WidgetData {
    pub graphic: Graphic,
    pub symbol: usize,    // Theme::menu_icons index for Graphic::Symbol
    pub cores: Vec<f64>,  // Graphic::CoreBars, 0...1 each
    pub value: String,    // "37%", "73°"
    pub number: f64,      // the value as a number, for change detection
    pub critical: bool,   // shown in red
}

fn clamp01(v: f64) -> f64 {
    if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 }
}

fn graphic_width(data: &WidgetData) -> f64 {
    if data.graphic == Graphic::Symbol {
        return SYMBOL_SIZE;
    }
    let n = data.cores.len().max(1) as f64;
    n * BAR_WIDTH + (n - 1.0) * BAR_GAP
}

pub fn widget_width(data: &WidgetData, t: &Theme) -> f64 {
    graphic_width(data) + SPACING + t.menu_value_width
}

/// Draws in AppKit's default y-up coordinates, centred vertically in `size`.
pub fn draw_widget(g: *mut CGContext, size: CGSize, data: &WidgetData, t: &Theme) {
    let bottom = roundf((size.height - GRAPHIC_HEIGHT) / 2.0);
    if data.graphic == Graphic::CoreBars {
        let mut x = 0.0;
        for &v in &data.cores {
            let h = (roundf(clamp01(v) * GRAPHIC_HEIGHT * 2.0) / 2.0).max(1.0);
            fill_rounded(g, rect(x, bottom, BAR_WIDTH, h), 1.0, t.menu_text.get());
            x += BAR_WIDTH + BAR_GAP;
        }
    } else if data.symbol < t.menu_icons.len() {
        unsafe {
            CGContextDrawImage(
                g,
                rect(0.0, roundf((size.height - SYMBOL_SIZE) / 2.0), SYMBOL_SIZE, SYMBOL_SIZE),
                t.menu_icons[data.symbol].get(),
            )
        };
    }
    let x = graphic_width(data) + SPACING;
    let color = if data.critical { &t.critical } else { &t.menu_text };
    draw_text_up(g, &data.value, style(&t.menu_value_font, color), rect(x, 0.0, size.width - x, size.height), Align::Left);
}

/// How different `next` would look from what is on screen: Minor is a small
/// change that can wait a moment, Major is a jump a glance would catch.
#[derive(Clone, Copy, PartialEq)]
pub enum WidgetChange {
    None,
    Minor,
    Major,
}

pub fn compare_widgets(shown: &WidgetData, next: &WidgetData) -> WidgetChange {
    if shown.graphic != next.graphic
        || shown.symbol != next.symbol
        || shown.critical != next.critical
        || shown.cores.len() != next.cores.len()
    {
        return WidgetChange::Major;
    }
    if (shown.number - next.number).abs() >= 3.0 {
        return WidgetChange::Major;
    }
    let mut change = if shown.value != next.value { WidgetChange::Minor } else { WidgetChange::None };
    let pixels = GRAPHIC_HEIGHT * 2.0; // bar heights in 2x pixels
    for (a, b) in shown.cores.iter().zip(&next.cores) {
        let delta = (lroundf(clamp01(*a) * pixels) - lroundf(clamp01(*b) * pixels)).abs();
        if delta >= 4 {
            return WidgetChange::Major;
        }
        if delta > 0 {
            change = WidgetChange::Minor;
        }
    }
    change
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bars(cores: &[f64], value: &str, number: f64) -> WidgetData {
        WidgetData { cores: cores.to_vec(), value: value.into(), number, ..WidgetData::default() }
    }

    #[test]
    fn grades_changes() {
        let shown = bars(&[0.10, 0.50], "30%", 30.0);
        assert!(compare_widgets(&shown, &shown) == WidgetChange::None);
        assert!(compare_widgets(&shown, &bars(&[0.10, 0.50], "31%", 31.0)) == WidgetChange::Minor);
        assert!(compare_widgets(&shown, &bars(&[0.10, 0.54], "30%", 30.0)) == WidgetChange::Minor);
        assert!(compare_widgets(&shown, &bars(&[0.10, 0.70], "30%", 30.0)) == WidgetChange::Major);
        assert!(compare_widgets(&shown, &bars(&[0.10, 0.50], "33%", 33.0)) == WidgetChange::Major);
        assert!(compare_widgets(&shown, &bars(&[0.10], "30%", 30.0)) == WidgetChange::Major);
        let red = WidgetData { critical: true, ..shown.clone() };
        assert!(compare_widgets(&shown, &red) == WidgetChange::Major);
    }
}
