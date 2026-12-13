//! The AppKit shell. One status item draws the menu bar widget; clicking it
//! opens a borderless panel with CPU, RAM, GPU and Sensors tabs.
//!
//! All state lives in one `App` on the main thread. AppKit calls back into it
//! from inside its own methods (drawing during `display`, timers during menu
//! tracking), so every field allows shared access and no borrow is held
//! across a call into AppKit.

mod platform;
mod snapshot;

use alloc::vec::Vec;
use core::cell::{Cell, OnceCell, RefCell};
use core::ffi::{c_char, c_void};
use core::ptr;

use platform::{ProcessDirectory, Themes};

use crate::sampler::engine::Engine;
use crate::sampler::processes::{ProcessUsage, foreign_memory_snapshot, top_cpu_processes, top_memory_processes};
use crate::sys::appkit::*;
use crate::sys::cg::*;
use crate::sys::objc::*;
use crate::sys::os::*;
use crate::ui::popup::*;
use crate::ui::widgets::{WidgetChange, WidgetData, compare_widgets, draw_widget, widget_width};

const INTERVAL: f64 = 1.0;
const FOREIGN_REFRESH: f64 = 15.0; // seconds between /usr/bin/top runs
const WIGGLE_DELAY: f64 = 2.0; // small menu bar changes are coalesced to this
const MENU_INDEX: isize = TAB_COUNT as isize; // the accessibility button after the tabs

/// Main-thread state shared with AppKit callbacks.
struct MainThread<T>(T);
unsafe impl<T> Sync for MainThread<T> {}

static APP: MainThread<OnceCell<App>> = MainThread(OnceCell::new());
static CLASSES: MainThread<OnceCell<Classes>> = MainThread(OnceCell::new());

fn app() -> &'static App {
    match APP.0.get() {
        Some(app) => app,
        None => unsafe { abort() },
    }
}

#[derive(Default)]
struct PopupState {
    content: PopupContent,
    hover: PopupHover,
    layout: PopupLayout,
    buttons: Option<Obj>, // NSArray of WTAccessibleButton
}

struct App {
    delegate: Id,
    engine: RefCell<Engine>,
    themes: Themes,
    item: ObjCell,
    widget: ObjCell,
    widget_data: RefCell<WidgetData>, // what is on screen
    painted_at: Cell<f64>,
    timer: ObjCell,

    panel: ObjCell,
    popup: ObjCell,
    popup_state: RefCell<PopupState>,
    popup_x: Cell<f64>, // fixed while open, even if the menu bar item changes width
    tab: Cell<Tab>,
    fahrenheit: Cell<bool>,
    click_monitor: ObjCell,

    process_queue: Queue,
    top_queue: Queue,
    process_busy: Cell<bool>,
    top_busy: Cell<bool>,
    foreign: RefCell<Vec<ProcessUsage>>,
    foreign_time: Cell<f64>,
    directory: RefCell<ProcessDirectory>,
}

fn ns_app() -> Id {
    unsafe { msg![cls!(NSApplication), sharedApplication] }
}

fn defaults() -> Id {
    unsafe { msg![cls!(NSUserDefaults), standardUserDefaults] }
}

fn set_needs_display(view: Id) {
    unsafe { call![view, setNeedsDisplay: true] }
}

fn backing_scale(window: Id) -> f64 {
    let scale: f64 = unsafe {
        if window.is_null() {
            msg![id![cls!(NSScreen), mainScreen], backingScaleFactor]
        } else {
            msg![window, backingScaleFactor]
        }
    };
    if scale > 0.0 { scale } else { 2.0 }
}

/// A view's frame on screen.
fn screen_rect(view: Id) -> CGRect {
    unsafe {
        let bounds: CGRect = msg![view, bounds];
        let in_window: CGRect = msg![view, convertRect: bounds, toView: NIL];
        let window: Id = msg![view, window];
        msg![window, convertRectToScreen: in_window]
    }
}

fn log_error(message: Id, error: Id) {
    unsafe { NSLog(message, error) }
}

fn app_service() -> Id {
    unsafe { msg![cls!(SMAppService), mainAppService] }
}

impl App {
    fn new(delegate: Id) -> App {
        App {
            delegate,
            engine: RefCell::new(Engine::new()),
            themes: Themes::new(),
            item: ObjCell::new(),
            widget: ObjCell::new(),
            widget_data: RefCell::new(WidgetData::default()),
            painted_at: Cell::new(0.0),
            timer: ObjCell::new(),
            panel: ObjCell::new(),
            popup: ObjCell::new(),
            popup_state: RefCell::new(PopupState::default()),
            popup_x: Cell::new(0.0),
            tab: Cell::new(Tab::Cpu),
            fahrenheit: Cell::new(false),
            click_monitor: ObjCell::new(),
            process_queue: Queue::utility(c"watcher.processes"),
            top_queue: Queue::utility(c"watcher.top"),
            process_busy: Cell::new(false),
            top_busy: Cell::new(false),
            foreign: RefCell::new(Vec::new()),
            foreign_time: Cell::new(0.0),
            directory: RefCell::new(ProcessDirectory::new()),
        }
    }

    fn launch(&self) {
        let classes = classes();
        unsafe {
            let tab: isize = msg![defaults(), integerForKey: nsstr!("SelectedTab")];
            self.tab.set(Tab::from_index(tab.clamp(0, TAB_COUNT as isize - 1) as usize));
            self.read_temperature_unit();

            let bar: Id = msg![cls!(NSStatusBar), systemStatusBar];
            let item: Id = msg![bar, statusItemWithLength: NS_VARIABLE_STATUS_ITEM_LENGTH];
            self.item.set(Obj::from_borrowed(item));
            call![item, setAutosaveName: nsstr!("watcher")];
            let button: Id = msg![item, button];
            call![button, setTarget: self.delegate];
            call![button, setAction: sel!("itemClicked:")];
            let _: isize = msg![button, sendActionOn: NS_EVENT_MASK_LEFT_MOUSE_DOWN | NS_EVENT_MASK_RIGHT_MOUSE_DOWN];
            call![button, setAccessibilityLabel: nsstr!("Watcher")];
            let widget: Id = msg![classes.widget, alloc];
            let bounds: CGRect = msg![button, bounds];
            let widget: Id = msg![widget, initWithFrame: bounds];
            call![widget, setAutoresizingMask: NS_VIEW_WIDTH_SIZABLE | NS_VIEW_HEIGHT_SIZABLE];
            call![button, addSubview: widget];
            self.widget.set(Obj::from_owned(widget));

            let workspace: Id = msg![cls!(NSWorkspace), sharedWorkspace];
            let center: Id = msg![workspace, notificationCenter];
            let observers = [
                (sel!("pause:"), NSWorkspaceWillSleepNotification),
                (sel!("pause:"), NSWorkspaceScreensDidSleepNotification),
                (sel!("resume:"), NSWorkspaceDidWakeNotification),
                (sel!("resume:"), NSWorkspaceScreensDidWakeNotification),
            ];
            for (selector, name) in observers {
                call![center, addObserver: self.delegate, selector: selector, name: name, object: NIL];
            }
            let center: Id = msg![cls!(NSNotificationCenter), defaultCenter];
            call![
                center,
                addObserver: self.delegate,
                selector: sel!("systemColorsChanged:"),
                name: NSSystemColorsDidChangeNotification,
                object: NIL,
            ];
        }
        self.register_login_item_once();
        self.start_timer();
    }

    fn read_temperature_unit(&self) {
        let fahrenheit: bool = unsafe {
            let unit: Id = msg![defaults(), stringForKey: nsstr!("AppleTemperatureUnit")];
            msg![unit, isEqualToString: nsstr!("Fahrenheit")]
        };
        self.fahrenheit.set(fahrenheit);
    }

    /// Start at login by default; "Launch at Login" in the menu turns it off.
    /// Only from /Applications, so a development build never registers itself.
    fn register_login_item_once(&self) {
        unsafe {
            let registered: bool = msg![defaults(), boolForKey: nsstr!("LoginItemRegistered")];
            let path: Id = msg![id![cls!(NSBundle), mainBundle], bundlePath];
            let installed: bool = msg![path, hasPrefix: nsstr!("/Applications/")];
            if registered || !installed {
                return;
            }
            call![defaults(), setBool: true, forKey: nsstr!("LoginItemRegistered")];
            let mut error: Id = NIL;
            let ok: bool = msg![app_service(), registerAndReturnError: &raw mut error];
            if !ok {
                log_error(nsstr!("Watcher: could not enable Launch at Login: %@"), error);
            }
        }
    }

    // Sampling

    fn start_timer(&self) {
        if !self.timer.is_nil() {
            return;
        }
        unsafe {
            let timer: Id = msg![
                cls!(NSTimer),
                timerWithTimeInterval: INTERVAL,
                target: self.delegate,
                selector: sel!("tick:"),
                userInfo: NIL,
                repeats: true,
            ];
            call![timer, setTolerance: 0.2f64]; // let macOS coalesce our wakeups with others
            let run_loop: Id = msg![cls!(NSRunLoop), mainRunLoop];
            call![run_loop, addTimer: timer, forMode: NSRunLoopCommonModes];
            self.timer.set(Obj::from_borrowed(timer));
        }
        self.tick();
    }

    fn stop_timer(&self) {
        if let Some(timer) = self.timer.take() {
            unsafe { call![timer, invalidate] };
        }
    }

    fn tick(&self) {
        let open = !self.panel.is_nil();
        let tab = self.tab.get();
        self.engine.borrow_mut().tick(open || tab == Tab::Sensors, open && tab == Tab::Sensors);
        self.refresh_widget();
        if open {
            self.place_popup();
            // The CPU and RAM tabs redraw once their process list arrives, a few ms later.
            if !self.refresh_processes() {
                set_needs_display(self.popup.get());
            }
        }
    }

    /// The menu bar shows the widget of the last tab hovered. Every repaint also
    /// makes AppKit re-snapshot the item for its menu bar replicas, which costs
    /// far more than sampling, so jumps and colour changes repaint right away
    /// while small wiggles are coalesced to one repaint every couple of seconds.
    fn refresh_widget(&self) {
        let next = widget_for(self.tab.get(), &self.engine.borrow(), self.fahrenheit.get());
        let change = compare_widgets(&self.widget_data.borrow(), &next);
        let now = unsafe { CFAbsoluteTimeGetCurrent() };
        if change == WidgetChange::None || (change == WidgetChange::Minor && now - self.painted_at.get() < WIGGLE_DELAY) {
            return;
        }
        let item = self.item.get();
        unsafe {
            let button: Id = msg![item, button];
            let width = widget_width(&next, &self.themes.for_appearance(msg![button, effectiveAppearance]));
            let length: f64 = msg![item, length];
            if length != width {
                call![item, setLength: width];
            }
        }
        *self.widget_data.borrow_mut() = next;
        set_needs_display(self.widget.get());
        self.painted_at.set(now);
    }

    // Popup

    fn item_clicked(&self, sender: Id) {
        unsafe {
            let event: Id = msg![ns_app(), currentEvent];
            let kind: usize = msg![event, type];
            let flags: usize = msg![event, modifierFlags];
            if kind == NS_EVENT_TYPE_RIGHT_MOUSE_DOWN || flags & NS_EVENT_MODIFIER_FLAG_CONTROL != 0 {
                self.close_popup();
                let bounds: CGRect = msg![sender, bounds];
                self.show_menu(sender, point(0.0, bounds.size.height + 6.0));
            } else if !self.panel.is_nil() {
                self.close_popup();
            } else {
                self.open_popup();
            }
        }
    }

    fn open_popup(&self) {
        self.read_temperature_unit();
        let tab = self.tab.get();
        {
            let mut engine = self.engine.borrow_mut();
            if tab == Tab::Sensors {
                engine.sensors.sample(); // the SMC is only read while visible
            } else {
                engine.sensors.sample_headline(); // for the Sensors tab's number
            }
        }
        let classes = classes();
        unsafe {
            let popup: Id = msg![classes.popup, alloc];
            let popup: Id = msg![popup, initWithFrame: rect(0.0, 0.0, POPUP_WIDTH, 100.0)];
            call![popup, setWantsLayer: true];
            *self.popup_state.borrow_mut() = PopupState {
                content: PopupContent { tab, fahrenheit: self.fahrenheit.get(), ..PopupContent::default() },
                ..PopupState::default()
            };

            // Tabs switch on touch, so open with the menu button (not a tab) right
            // under the icon: moving straight down into the popup doesn't flip
            // tabs by accident.
            let button: Id = msg![self.item.get(), button];
            let theme = self.themes.for_appearance(msg![button, effectiveAppearance]);
            let menu = render_popup(
                ptr::null_mut(),
                &self.popup_state.borrow().content,
                &self.engine.borrow(),
                PopupHover::default(),
                &theme,
            )
            .menu_button;
            let anchor = screen_rect(button);
            let window: Id = msg![button, window];
            let mut screen: Id = msg![window, screen];
            if screen.is_null() {
                screen = msg![cls!(NSScreen), mainScreen];
            }
            let screen: CGRect = msg![screen, frame];
            let x = roundf(anchor.mid_x() - menu.mid_x());
            self.popup_x.set((screen.min_x() + 6.0).max(x.min(screen.max_x() - POPUP_WIDTH - 6.0)));

            let panel: Id = msg![classes.panel, alloc];
            let panel: Id = msg![
                panel,
                initWithContentRect: rect(0.0, 0.0, POPUP_WIDTH, 100.0),
                styleMask: NS_WINDOW_STYLE_MASK_NONACTIVATING_PANEL,
                backing: NS_BACKING_STORE_BUFFERED,
                defer: true,
            ];
            call![panel, setReleasedWhenClosed: false];
            call![panel, setAnimationBehavior: NS_WINDOW_ANIMATION_BEHAVIOR_NONE]; // appear and vanish instantly
            call![panel, setDepthLimit: NS_WINDOW_DEPTH_TWENTYFOUR_BIT_RGB];
            call![panel, setOpaque: false];
            call![panel, setBackgroundColor: id![cls!(NSColor), clearColor]];
            call![panel, setHasShadow: true];
            call![panel, setLevel: NS_POP_UP_MENU_WINDOW_LEVEL];
            call![panel, setHidesOnDeactivate: false];
            call![
                panel,
                setCollectionBehavior: NS_WINDOW_COLLECTION_BEHAVIOR_CAN_JOIN_ALL_SPACES
                    | NS_WINDOW_COLLECTION_BEHAVIOR_TRANSIENT
                    | NS_WINDOW_COLLECTION_BEHAVIOR_FULL_SCREEN_AUXILIARY
                    | NS_WINDOW_COLLECTION_BEHAVIOR_IGNORES_CYCLE,
            ];
            // The native popover material (blurred, adapts to light/dark) with rounded corners.
            let material: Id = msg![cls!(NSVisualEffectView), alloc];
            let material: Id = msg![material, initWithFrame: rect(0.0, 0.0, POPUP_WIDTH, 100.0)];
            call![material, setMaterial: NS_VISUAL_EFFECT_MATERIAL_POPOVER];
            call![material, setBlendingMode: NS_VISUAL_EFFECT_BLENDING_MODE_BEHIND_WINDOW];
            call![material, setState: NS_VISUAL_EFFECT_STATE_ACTIVE];
            call![material, setMaskImage: rounded_mask()];
            let bounds: CGRect = msg![material, bounds];
            call![popup, setFrame: bounds];
            call![popup, setAutoresizingMask: NS_VIEW_WIDTH_SIZABLE | NS_VIEW_HEIGHT_SIZABLE];
            call![material, addSubview: popup];
            call![panel, setContentView: material];
            drop(Obj::from_owned(material));
            self.popup.set(Obj::from_owned(popup));
            self.panel.set(Obj::from_owned(panel));
            self.place_popup();
            call![panel, orderFrontRegardless];
            call![panel, display];
            call![panel, invalidateShadow];

            if self.click_monitor.is_nil() {
                // Clicks elsewhere close the popup. The monitor is installed once
                // and kept: AppKit leaks a Mach port every time a global monitor
                // is removed.
                let handler = Block::leaked(click_outside as *const c_void, ptr::null_mut());
                let monitor: Id = msg![
                    cls!(NSEvent),
                    addGlobalMonitorForEventsMatchingMask: NS_EVENT_MASK_LEFT_MOUSE_DOWN | NS_EVENT_MASK_RIGHT_MOUSE_DOWN,
                    handler: handler,
                ];
                self.click_monitor.set(Obj::from_borrowed(monitor));
            }
        }
        self.refresh_processes();
    }

    fn select_tab(&self, tab: Tab) {
        if self.panel.is_nil() || tab == self.tab.get() {
            return;
        }
        self.tab.set(tab);
        unsafe { call![defaults(), setInteger: tab.index() as isize, forKey: nsstr!("SelectedTab")] };
        if tab == Tab::Sensors {
            self.engine.borrow_mut().sensors.sample();
        }
        {
            let mut state = self.popup_state.borrow_mut();
            state.content.tab = tab;
            state.content.processes.clear();
        }
        self.refresh_widget();
        self.place_popup();
        set_needs_display(self.popup.get());
        self.refresh_processes();
    }

    fn place_popup(&self) {
        let panel = self.panel.get();
        if panel.is_null() {
            return;
        }
        unsafe {
            let theme = self.themes.for_appearance(msg![self.popup.get(), effectiveAppearance]);
            let height = {
                let mut state = self.popup_state.borrow_mut();
                state.layout = render_popup(ptr::null_mut(), &state.content, &self.engine.borrow(), state.hover, &theme);
                ceilf(state.layout.height)
            };
            let anchor = screen_rect(msg![self.item.get(), button]);
            let frame = rect(self.popup_x.get(), anchor.min_y() - 6.0 - height, POPUP_WIDTH, height);
            let current: CGRect = msg![panel, frame];
            if frame != current {
                call![panel, setFrame: frame, display: true];
                call![panel, invalidateShadow];
            }
        }
    }

    fn close_popup(&self) {
        let panel = self.panel.get();
        if panel.is_null() {
            return;
        }
        unsafe {
            call![panel, close]; // frees the window server's buffers; orderOut alone keeps them
            call![panel, setContentView: NIL];
        }
        self.panel.set(None);
        self.popup.set(None);
        *self.popup_state.borrow_mut() = PopupState::default();
        self.directory.borrow_mut().clear();
        // Hand the popup's freed memory back to the OS once AppKit has let go of it.
        Queue::main().run_after(2.0, || unsafe {
            malloc_zone_pressure_relief(ptr::null_mut(), 0);
        });
    }

    // Processes

    /// Samples the open tab's processes in the background and redraws the popup
    /// when they arrive. Returns false if no new sample was started.
    fn refresh_processes(&self) -> bool {
        let tab = self.tab.get();
        if self.panel.is_nil() || (tab != Tab::Cpu && tab != Tab::Ram) {
            return false;
        }
        if tab == Tab::Ram {
            self.refresh_foreign_snapshot();
        }
        if self.process_busy.get() {
            return false;
        }
        self.process_busy.set(true);

        let slots = tab.process_slots();
        let foreign = self.foreign.borrow().clone();
        self.process_queue.run(move || {
            let rows = if tab == Tab::Cpu { top_cpu_processes(slots) } else { top_memory_processes(slots, &foreign) };
            Queue::main().run(move || {
                let app = app();
                app.process_busy.set(false);
                if app.panel.is_nil() {
                    return;
                }
                if app.tab.get() == tab {
                    app.show_processes(&rows);
                } else {
                    app.refresh_processes(); // the tab changed while we were busy
                }
            });
        });
        true
    }

    /// WindowServer & co. belong to other users; only setuid `top` can see their
    /// footprint and it is expensive, so it runs at most every 15 s, in the background.
    fn refresh_foreign_snapshot(&self) {
        if self.top_busy.get() || unsafe { CFAbsoluteTimeGetCurrent() } - self.foreign_time.get() < FOREIGN_REFRESH {
            return;
        }
        self.top_busy.set(true);
        self.top_queue.run(|| {
            let snapshot = foreign_memory_snapshot(40);
            Queue::main().run(move || {
                let app = app();
                app.top_busy.set(false);
                *app.foreign.borrow_mut() = snapshot;
                app.foreign_time.set(unsafe { CFAbsoluteTimeGetCurrent() });
                if !app.panel.is_nil() && app.tab.get() == Tab::Ram {
                    app.refresh_processes();
                }
            });
        });
    }

    fn show_processes(&self, rows: &[ProcessUsage]) {
        let scale = backing_scale(self.panel.get());
        let tab = self.tab.get();
        let display: Vec<ProcessRow> = {
            let mut directory = self.directory.borrow_mut();
            rows.iter().map(|row| directory.row(row, tab, scale)).collect()
        };
        self.popup_state.borrow_mut().content.processes = display;
        set_needs_display(self.popup.get());
    }

    // Menu

    fn show_menu(&self, view: Id, at: CGPoint) {
        let _keep = unsafe { Obj::from_borrowed(view) }; // the menu may close the popup while it tracks
        unsafe {
            let menu: Id = msg![cls!(NSMenu), alloc];
            let menu = Obj::from_owned(msg![menu, initWithTitle: nsstr!("Watcher")]);
            let Some(menu) = menu else { return };
            let add = |title: Id, action: Sel, key: Id, target: Id| -> Id {
                let item: Id = msg![menu.id(), addItemWithTitle: title, action: action, keyEquivalent: key];
                call![item, setTarget: target];
                item
            };
            let login = add(nsstr!("Launch at Login"), sel!("toggleLaunchAtLogin:"), nsstr!(""), self.delegate);
            let status: isize = msg![app_service(), status];
            call![
                login,
                setState: if status == SM_APP_SERVICE_STATUS_ENABLED { NS_CONTROL_STATE_VALUE_ON } else { NS_CONTROL_STATE_VALUE_OFF },
            ];
            add(nsstr!("Open Activity Monitor"), sel!("openActivityMonitor:"), nsstr!(""), self.delegate);
            call![menu, addItem: id![cls!(NSMenuItem), separatorItem]];
            add(nsstr!("About Watcher"), sel!("showAbout:"), nsstr!(""), self.delegate);
            add(nsstr!("Quit Watcher"), sel!("terminate:"), nsstr!("q"), ns_app());
            let _: bool = msg![menu, popUpMenuPositioningItem: NIL, atLocation: at, inView: view];
        }
    }

    fn show_popup_menu(&self) {
        let menu = self.popup_state.borrow().layout.menu_button;
        self.show_menu(self.popup.get(), point(menu.min_x(), menu.max_y()));
    }

    fn toggle_launch_at_login(&self) {
        unsafe {
            let service = app_service();
            let mut error: Id = NIL;
            let status: isize = msg![service, status];
            let ok: bool = if status == SM_APP_SERVICE_STATUS_ENABLED {
                msg![service, unregisterAndReturnError: &raw mut error]
            } else {
                msg![service, registerAndReturnError: &raw mut error]
            };
            if !ok {
                log_error(nsstr!("Watcher: could not change Launch at Login: %@"), error);
            }
        }
    }

    fn open_activity_monitor(&self) {
        self.close_popup();
        unsafe {
            let workspace: Id = msg![cls!(NSWorkspace), sharedWorkspace];
            let url: Id = msg![workspace, URLForApplicationWithBundleIdentifier: nsstr!("com.apple.ActivityMonitor")];
            if !url.is_null() {
                let configuration: Id = msg![cls!(NSWorkspaceOpenConfiguration), configuration];
                call![workspace, openApplicationAtURL: url, configuration: configuration, completionHandler: NIL];
            }
        }
    }

    fn show_about(&self) {
        self.close_popup();
        unsafe {
            call![ns_app(), activate];
            call![ns_app(), orderFrontStandardAboutPanel: NIL];
        }
    }
}

/// A stretchable rounded-rect mask for NSVisualEffectView.
fn rounded_mask() -> Id {
    static HANDLER: MainThread<Cell<*mut Block>> = MainThread(Cell::new(ptr::null_mut()));
    unsafe extern "C" fn draw(_: *mut Block, r: CGRect) -> bool {
        unsafe {
            call![id![cls!(NSColor), blackColor], setFill];
            let path: Id = msg![cls!(NSBezierPath), bezierPathWithRoundedRect: r, xRadius: POPUP_RADIUS, yRadius: POPUP_RADIUS];
            call![path, fill];
        }
        true
    }
    if HANDLER.0.get().is_null() {
        HANDLER.0.set(Block::leaked(draw as *const c_void, ptr::null_mut()));
    }
    let edge = 2.0 * POPUP_RADIUS + 1.0;
    unsafe {
        let mask: Id =
            msg![cls!(NSImage), imageWithSize: size(edge, edge), flipped: false, drawingHandler: HANDLER.0.get()];
        let r = POPUP_RADIUS;
        call![mask, setCapInsets: NSEdgeInsets { top: r, left: r, bottom: r, right: r }];
        call![mask, setResizingMode: NS_IMAGE_RESIZING_MODE_STRETCH];
        mask
    }
}

unsafe extern "C" fn click_outside(_: *mut Block, _: Id) {
    app().close_popup();
}

// ---------------------------------------------------------------------------
// Classes

struct Classes {
    app: Id,
    widget: Id,
    panel: Id,
    popup: Id,
    button: Id,
    button_index: isize, // offset of WTAccessibleButton's index ivar
}

fn classes() -> &'static Classes {
    CLASSES.0.get_or_init(register_classes)
}

macro_rules! imp {
    ($f:expr) => {
        $f as *const c_void
    };
}

fn register_classes() -> Classes {
    unsafe {
        // The menu bar widget.
        let mut d = ClassDecl::new(c"WTWidgetView", cls!(NSView));
        d.method(sel!("hitTest:"), imp!(widget_hit_test), c"@@:{CGPoint=dd}");
        d.method(sel!("viewDidChangeEffectiveAppearance"), imp!(view_appearance_changed), c"v@:");
        d.method(sel!("drawRect:"), imp!(widget_draw_rect), c"v@:{CGRect={CGPoint=dd}{CGSize=dd}}");
        let widget = d.register();

        // The popup's window: never key or main, so it never steals focus.
        let mut d = ClassDecl::new(c"WTPanel", cls!(NSPanel));
        d.method(sel!("canBecomeKeyWindow"), imp!(return_no), c"B@:");
        d.method(sel!("canBecomeMainWindow"), imp!(return_no), c"B@:");
        let panel = d.register();

        // Lets VoiceOver (and UI scripts) press the custom-drawn tab and menu buttons.
        let mut d = ClassDecl::new(c"WTAccessibleButton", cls!(NSAccessibilityElement));
        d.ivar::<isize>(c"index", c"q");
        d.method(sel!("accessibilityPerformPress"), imp!(button_press), c"B@:");
        let button = d.register();

        let mut d = ClassDecl::new(c"WTPopupView", cls!(NSView));
        d.method(sel!("isFlipped"), imp!(return_yes), c"B@:");
        d.method(sel!("acceptsFirstMouse:"), imp!(return_yes_for), c"B@:@");
        d.method(sel!("viewDidChangeEffectiveAppearance"), imp!(view_appearance_changed), c"v@:");
        d.method(sel!("updateTrackingAreas"), imp!(popup_update_tracking_areas), c"v@:");
        d.method(sel!("wantsUpdateLayer"), imp!(return_yes), c"B@:");
        d.method(sel!("updateLayer"), imp!(popup_update_layer), c"v@:");
        d.method(sel!("mouseMoved:"), imp!(popup_mouse_moved), c"v@:@");
        d.method(sel!("mouseExited:"), imp!(popup_mouse_exited), c"v@:@");
        d.method(sel!("mouseDown:"), imp!(popup_mouse_down), c"v@:@");
        d.method(sel!("isAccessibilityElement"), imp!(return_yes), c"B@:");
        d.method(sel!("accessibilityRole"), imp!(popup_accessibility_role), c"@@:");
        d.method(sel!("accessibilityLabel"), imp!(popup_accessibility_label), c"@@:");
        d.method(sel!("accessibilityChildren"), imp!(popup_accessibility_children), c"@@:");
        let popup = d.register();

        let mut d = ClassDecl::new(c"WTApp", cls!(NSObject));
        d.protocol(c"NSApplicationDelegate");
        d.method(sel!("applicationWillFinishLaunching:"), imp!(app_will_finish_launching), c"v@:@");
        d.method(sel!("applicationDidFinishLaunching:"), imp!(app_did_finish_launching), c"v@:@");
        d.method(sel!("itemClicked:"), imp!(app_item_clicked), c"v@:@");
        d.method(sel!("tick:"), imp!(app_tick), c"v@:@");
        d.method(sel!("pause:"), imp!(app_pause), c"v@:@");
        d.method(sel!("resume:"), imp!(app_resume), c"v@:@");
        d.method(sel!("systemColorsChanged:"), imp!(app_system_colors_changed), c"v@:@");
        d.method(sel!("toggleLaunchAtLogin:"), imp!(app_toggle_launch_at_login), c"v@:@");
        d.method(sel!("openActivityMonitor:"), imp!(app_open_activity_monitor), c"v@:@");
        d.method(sel!("showAbout:"), imp!(app_show_about), c"v@:@");
        let app = d.register();

        Classes { app, widget, panel, popup, button, button_index: ivar_offset(button, c"index") }
    }
}

// Shared methods

unsafe extern "C" fn return_no(_: Id, _: Sel) -> bool {
    false
}

unsafe extern "C" fn return_yes(_: Id, _: Sel) -> bool {
    true
}

unsafe extern "C" fn return_yes_for(_: Id, _: Sel, _: Id) -> bool {
    true
}

unsafe extern "C" fn view_appearance_changed(this: Id, _: Sel) {
    set_needs_display(this);
}

// WTWidgetView

unsafe extern "C" fn widget_hit_test(_: Id, _: Sel, _: CGPoint) -> Id {
    NIL // clicks belong to the status bar button underneath
}

unsafe extern "C" fn widget_draw_rect(this: Id, _: Sel, _: CGRect) {
    let app = app();
    unsafe {
        let context: Id = msg![cls!(NSGraphicsContext), currentContext];
        let g: *mut CGContext = msg![context, CGContext];
        let bounds: CGRect = msg![this, bounds];
        let theme = app.themes.for_appearance(msg![this, effectiveAppearance]);
        draw_widget(g, bounds.size, &app.widget_data.borrow(), &theme);
    }
}

// WTAccessibleButton

unsafe extern "C" fn button_press(this: Id, _: Sel) -> bool {
    let app = app();
    unsafe {
        let parent: Id = msg![this, accessibilityParent];
        if parent.is_null() || parent != app.popup.get() {
            return true; // a button of a popup that has closed since
        }
        let index = *this.cast::<u8>().offset(classes().button_index).cast::<isize>();
        if index == MENU_INDEX {
            app.show_popup_menu();
        } else {
            app.select_tab(Tab::from_index(index as usize));
        }
    }
    true
}

// WTPopupView

unsafe extern "C" fn popup_update_tracking_areas(this: Id, _: Sel) {
    call_super!(this, cls!(NSView), updateTrackingAreas);
    unsafe {
        let areas: Id = msg![this, trackingAreas];
        let Some(areas) = Obj::from_owned(msg![areas, copy]) else { return };
        let count: usize = msg![areas, count];
        for i in 0..count {
            call![this, removeTrackingArea: id![areas, objectAtIndex: i]];
        }
        let options = NS_TRACKING_MOUSE_MOVED
            | NS_TRACKING_MOUSE_ENTERED_AND_EXITED
            | NS_TRACKING_ACTIVE_ALWAYS
            | NS_TRACKING_IN_VISIBLE_RECT;
        let area: Id = msg![cls!(NSTrackingArea), alloc];
        let area: Id = msg![area, initWithRect: CGRect::default(), options: options, owner: this, userInfo: NIL];
        call![this, addTrackingArea: area];
        drop(Obj::from_owned(area));
    }
}

/// The popup is drawn on the CPU into a plain image in the display's colour
/// space, which Core Animation shows as is. Drawing through drawRect: instead
/// lets Core Animation rasterise on the GPU from inside Watcher, which loads
/// Metal and keeps several megabytes of GPU buffers for the rest of the app's life.
unsafe extern "C" fn popup_update_layer(this: Id, _: Sel) {
    let app = app();
    unsafe {
        let window: Id = msg![this, window];
        let scale = backing_scale(window);
        let bounds: CGRect = msg![this, bounds];
        let size = bounds.size;
        let color_space: Id = msg![window, colorSpace];
        let window_space: *mut CGColorSpace = msg![color_space, CGColorSpace];
        let space = if window_space.is_null() { srgb() } else { CFRef::retain(window_space) };
        let context = bitmap(ceilf(size.width * scale) as usize, ceilf(size.height * scale) as usize, space.get());
        if context.is_null() {
            return;
        }
        let g = context.get();
        CGContextScaleCTM(g, scale, scale);
        CGContextTranslateCTM(g, 0.0, size.height); // y-down, like the view
        CGContextScaleCTM(g, 1.0, -1.0);
        CGContextSetShouldSmoothFonts(g, false); // as AppKit draws text on a transparent layer
        let theme = app.themes.for_appearance(msg![this, effectiveAppearance]);
        {
            let mut state = app.popup_state.borrow_mut();
            state.content.scale = scale;
            state.layout = render_popup(g, &state.content, &app.engine.borrow(), state.hover, &theme);
        }
        let image = CFRef::adopt(CGBitmapContextCreateImage(g));
        let layer: Id = msg![this, layer];
        call![layer, setContentsScale: scale];
        call![layer, setContents: image.get() as Id]; // transparent: the popover material shows through
    }
}

fn point_in(view: Id, event: Id) -> CGPoint {
    unsafe {
        let location: CGPoint = msg![event, locationInWindow];
        msg![view, convertPoint: location, fromView: NIL]
    }
}

unsafe extern "C" fn popup_mouse_moved(this: Id, _: Sel, event: Id) {
    let app = app();
    let p = point_in(this, event);
    let tab = app.popup_state.borrow().layout.tab_at(p);
    if let Some(tab) = tab {
        app.select_tab(tab); // tabs switch the instant the pointer touches them
    }
    let redraw = {
        let mut state = app.popup_state.borrow_mut();
        let was_over = state.hover.inside && state.layout.is_over_hover_area(state.hover.point);
        state.hover = PopupHover { inside: true, point: p };
        was_over || state.layout.is_over_hover_area(p)
    };
    if redraw {
        set_needs_display(this);
    }
}

unsafe extern "C" fn popup_mouse_exited(this: Id, _: Sel, _: Id) {
    let redraw = {
        let mut state = app().popup_state.borrow_mut();
        let was_over = state.hover.inside && state.layout.is_over_hover_area(state.hover.point);
        state.hover.inside = false;
        was_over
    };
    if redraw {
        set_needs_display(this);
    }
}

unsafe extern "C" fn popup_mouse_down(this: Id, _: Sel, event: Id) {
    let app = app();
    let p = point_in(this, event);
    let tab = app.popup_state.borrow().layout.tab_at(p);
    if let Some(tab) = tab {
        app.select_tab(tab);
    }
    if app.popup_state.borrow().layout.menu_button.contains(p) {
        app.show_popup_menu();
    }
}

unsafe extern "C" fn popup_accessibility_role(_: Id, _: Sel) -> Id {
    nsstr!("AXGroup")
}

unsafe extern "C" fn popup_accessibility_label(_: Id, _: Sel) -> Id {
    nsstr!("Watcher")
}

unsafe extern "C" fn popup_accessibility_children(this: Id, _: Sel) -> Id {
    let app = app();
    let classes = classes();
    unsafe {
        if app.popup_state.borrow().buttons.is_none() {
            let mut buttons = [NIL; TAB_COUNT + 1];
            for (i, slot) in buttons.iter_mut().enumerate() {
                let button: Id = msg![classes.button, new];
                let tab = i < TAB_COUNT;
                call![button, setAccessibilityRole: if tab { nsstr!("AXRadioButton") } else { nsstr!("AXButton") }];
                if tab {
                    call![button, setAccessibilityLabel: ns_string(Tab::from_index(i).name()).id()];
                } else {
                    call![button, setAccessibilityLabel: nsstr!("Menu")];
                }
                call![button, setAccessibilityParent: this];
                *button.cast::<u8>().offset(classes.button_index).cast::<isize>() = i as isize;
                *slot = button;
            }
            let array: Id = msg![cls!(NSArray), arrayWithObjects: buttons.as_ptr(), count: buttons.len()];
            for button in buttons {
                drop(Obj::from_owned(button)); // the array keeps them
            }
            app.popup_state.borrow_mut().buttons = Obj::from_borrowed(array);
        }
        if app.popup_state.borrow().layout.height == 0.0 {
            let theme = app.themes.for_appearance(msg![this, effectiveAppearance]);
            let mut state = app.popup_state.borrow_mut();
            state.layout = render_popup(ptr::null_mut(), &state.content, &app.engine.borrow(), state.hover, &theme);
        }
        let state = app.popup_state.borrow();
        let Some(array) = state.buttons.as_ref() else { return NIL };
        // AppKit reads these frames bottom-up even though the popup view is flipped.
        let bounds: CGRect = msg![this, bounds];
        let parent_space = |r: CGRect| rect(r.origin.x, bounds.size.height - r.max_y(), r.size.width, r.size.height);
        for i in 0..TAB_COUNT {
            let button: Id = msg![array, objectAtIndex: i];
            call![button, setAccessibilityFrameInParentSpace: parent_space(state.layout.tabs[i])];
            let selected: Id = msg![cls!(NSNumber), numberWithBool: state.content.tab.index() == i];
            call![button, setAccessibilityValue: selected];
        }
        let menu: Id = msg![array, objectAtIndex: TAB_COUNT];
        call![menu, setAccessibilityFrameInParentSpace: parent_space(state.layout.menu_button)];
        array.id()
    }
}

// WTApp

unsafe extern "C" fn app_will_finish_launching(_: Id, _: Sel, _: Id) {
    unsafe {
        let bundle_id: Id = msg![id![cls!(NSBundle), mainBundle], bundleIdentifier];
        if bundle_id.is_null() {
            return;
        }
        let running: Id = msg![cls!(NSRunningApplication), runningApplicationsWithBundleIdentifier: bundle_id];
        let count: usize = msg![running, count];
        if count > 1 {
            call![ns_app(), terminate: NIL]; // already running
        }
    }
}

unsafe extern "C" fn app_did_finish_launching(this: Id, _: Sel, _: Id) {
    if APP.0.set(App::new(this)).is_err() {
        return;
    }
    app().launch();
}

unsafe extern "C" fn app_item_clicked(_: Id, _: Sel, sender: Id) {
    app().item_clicked(sender);
}

unsafe extern "C" fn app_tick(_: Id, _: Sel, _: Id) {
    app().tick();
}

unsafe extern "C" fn app_pause(_: Id, _: Sel, _: Id) {
    let app = app();
    app.close_popup();
    app.stop_timer();
}

unsafe extern "C" fn app_resume(_: Id, _: Sel, _: Id) {
    app().start_timer();
}

unsafe extern "C" fn app_system_colors_changed(_: Id, _: Sel, _: Id) {
    let app = app();
    app.themes.reset();
    set_needs_display(app.widget.get());
    if !app.popup.is_nil() {
        set_needs_display(app.popup.get());
    }
}

unsafe extern "C" fn app_toggle_launch_at_login(_: Id, _: Sel, _: Id) {
    app().toggle_launch_at_login();
}

unsafe extern "C" fn app_open_activity_monitor(_: Id, _: Sel, _: Id) {
    app().open_activity_monitor();
}

unsafe extern "C" fn app_show_about(_: Id, _: Sel, _: Id) {
    app().show_about();
}

// ---------------------------------------------------------------------------

pub fn main(argc: i32, argv: *const *const c_char) -> i32 {
    unsafe {
        if argc >= 3 && strcmp(*argv.add(1), c"--snapshot".as_ptr()) == 0 {
            let seconds = if argc >= 4 { atoi(*argv.add(3)) } else { 3 };
            return snapshot::run(*argv.add(2), seconds);
        }
        let _pool = Pool::new();
        let ns_app = ns_app();
        let _: bool = msg![ns_app, setActivationPolicy: NS_APPLICATION_ACTIVATION_POLICY_ACCESSORY];
        // NSApplication holds its delegate weakly; this one lives for good.
        let delegate: Id = msg![classes().app, new];
        call![ns_app, setDelegate: delegate];
        call![ns_app, run];
    }
    0
}
