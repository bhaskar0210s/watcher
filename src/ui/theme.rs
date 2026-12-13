use crate::sys::cg::{CFRef, CGColor, CGImage, CTFont};

/// Colors, fonts and icons resolved for one appearance (light or dark). The
/// palette is deliberately quiet: neutral greys, the system accent colour for
/// history charts only, and red only for values that need attention.
#[derive(Default)]
pub struct Theme {
    pub dark: bool,

    // Surfaces. `background` is only painted where there is no system material
    // (snapshots); in the app the popup sits on the native popover material.
    pub background: CFRef<CGColor>,
    pub platter: CFRef<CGColor>,
    pub segment_track: CFRef<CGColor>,
    pub segment_selected: CFRef<CGColor>,
    pub separator: CFRef<CGColor>,
    pub track: CFRef<CGColor>,
    // Text and data.
    pub text: CFRef<CGColor>,
    pub secondary: CFRef<CGColor>,
    pub tertiary: CFRef<CGColor>,
    pub critical: CFRef<CGColor>,
    pub accent: CFRef<CGColor>,
    pub fill: CFRef<CGColor>,
    pub fill_soft: CFRef<CGColor>,
    // Memory breakdown, as three shades of one neutral.
    pub memory: [CFRef<CGColor>; 3],
    // Menu bar foreground (white on a dark bar, black on a light one).
    pub menu_text: CFRef<CGColor>,

    pub hero_font: CFRef<CTFont>,
    pub hero_unit_font: CFRef<CTFont>,
    pub hero_title_font: CFRef<CTFont>,
    pub caption_font: CFRef<CTFont>,
    pub card_title_font: CFRef<CTFont>,
    pub row_font: CFRef<CTFont>,
    pub row_value_font: CFRef<CTFont>,
    pub small_font: CFRef<CTFont>,
    pub small_value_font: CFRef<CTFont>,
    pub tab_name_font: CFRef<CTFont>,
    pub tab_value_font: CFRef<CTFont>,
    pub menu_value_font: CFRef<CTFont>,
    /// Width of the widest menu bar number ("100%"), so the item never changes width.
    pub menu_value_width: f64,

    // SF Symbols for the CPU / RAM / GPU / Sensors tabs (plain and selected),
    // the menu bar, and the "more" button.
    pub tab_icons: [CFRef<CGImage>; 4],
    pub selected_tab_icons: [CFRef<CGImage>; 4],
    pub menu_icons: [CFRef<CGImage>; 4],
    pub more_icon: CFRef<CGImage>,
}
