//! AppKit, Foundation and ServiceManagement constants.

use super::objc::Id;

#[link(name = "AppKit", kind = "framework")]
unsafe extern "C" {
    pub static NSAppearanceNameAqua: Id;
    pub static NSAppearanceNameDarkAqua: Id;
    pub static NSWorkspaceWillSleepNotification: Id;
    pub static NSWorkspaceScreensDidSleepNotification: Id;
    pub static NSWorkspaceDidWakeNotification: Id;
    pub static NSWorkspaceScreensDidWakeNotification: Id;
    pub static NSSystemColorsDidChangeNotification: Id;
    pub static NSFontFeatureSettingsAttribute: Id;
    pub static NSFontFeatureTypeIdentifierKey: Id;
    pub static NSFontFeatureSelectorIdentifierKey: Id;
    pub static NSFontDescriptorSystemDesignRounded: Id;
    pub static NSFontWeightRegular: f64;
    pub static NSFontWeightMedium: f64;
    pub static NSFontWeightSemibold: f64;
}

#[link(name = "Foundation", kind = "framework")]
unsafe extern "C" {
    pub static NSRunLoopCommonModes: Id;
    pub fn NSLog(format: Id, ...);
}

// SMAppService lives here; linking it makes the class available.
#[link(name = "ServiceManagement", kind = "framework")]
unsafe extern "C" {}

pub const NS_UTF8_STRING_ENCODING: usize = 4;
pub const NS_EVENT_MASK_LEFT_MOUSE_DOWN: u64 = 1 << 1;
pub const NS_EVENT_MASK_RIGHT_MOUSE_DOWN: u64 = 1 << 3;
pub const NS_EVENT_TYPE_RIGHT_MOUSE_DOWN: usize = 3;
pub const NS_EVENT_MODIFIER_FLAG_CONTROL: usize = 1 << 18;
pub const NS_TRACKING_MOUSE_ENTERED_AND_EXITED: usize = 0x01;
pub const NS_TRACKING_MOUSE_MOVED: usize = 0x02;
pub const NS_TRACKING_ACTIVE_ALWAYS: usize = 0x80;
pub const NS_TRACKING_IN_VISIBLE_RECT: usize = 0x200;
pub const NS_WINDOW_STYLE_MASK_NONACTIVATING_PANEL: usize = 1 << 7;
pub const NS_BACKING_STORE_BUFFERED: usize = 2;
pub const NS_WINDOW_ANIMATION_BEHAVIOR_NONE: isize = 2;
pub const NS_WINDOW_DEPTH_TWENTYFOUR_BIT_RGB: i32 = 0x208;
pub const NS_POP_UP_MENU_WINDOW_LEVEL: isize = 101;
pub const NS_WINDOW_COLLECTION_BEHAVIOR_CAN_JOIN_ALL_SPACES: usize = 1 << 0;
pub const NS_WINDOW_COLLECTION_BEHAVIOR_TRANSIENT: usize = 1 << 3;
pub const NS_WINDOW_COLLECTION_BEHAVIOR_IGNORES_CYCLE: usize = 1 << 6;
pub const NS_WINDOW_COLLECTION_BEHAVIOR_FULL_SCREEN_AUXILIARY: usize = 1 << 8;
pub const NS_VISUAL_EFFECT_MATERIAL_POPOVER: isize = 6;
pub const NS_VISUAL_EFFECT_BLENDING_MODE_BEHIND_WINDOW: isize = 0;
pub const NS_VISUAL_EFFECT_STATE_ACTIVE: isize = 1;
pub const NS_IMAGE_RESIZING_MODE_STRETCH: isize = 1;
pub const NS_VIEW_WIDTH_SIZABLE: usize = 2;
pub const NS_VIEW_HEIGHT_SIZABLE: usize = 16;
pub const NS_APPLICATION_ACTIVATION_POLICY_ACCESSORY: isize = 1;
pub const NS_CONTROL_STATE_VALUE_ON: isize = 1;
pub const NS_CONTROL_STATE_VALUE_OFF: isize = 0;
pub const NS_COMPOSITING_OPERATION_SOURCE_OVER: usize = 2;
pub const NS_VARIABLE_STATUS_ITEM_LENGTH: f64 = -1.0;
pub const SM_APP_SERVICE_STATUS_ENABLED: isize = 1;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct NSEdgeInsets {
    pub top: f64,
    pub left: f64,
    pub bottom: f64,
    pub right: f64,
}
