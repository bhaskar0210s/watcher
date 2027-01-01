//! `Watcher --snapshot <dir> [seconds]`: samples for a few seconds, then renders
//! every popup and the menu bar strip to PNGs and prints the raw readings.
//! Used for the README screenshots and for checking numbers from a terminal.
//! The process lists only ever show macOS system processes, so the images never
//! reveal which apps the person taking them uses.

use alloc::string::String;
use alloc::vec::Vec;
use core::ffi::{CStr, c_char};
use core::ptr;

use super::platform::{ProcessDirectory, Themes};
use crate::sampler::engine::Engine;
use crate::sampler::processes::{ProcessUsage, foreign_memory_snapshot, top_cpu_processes};
use crate::sys::cg::*;
use crate::sys::objc::*;
use crate::sys::os::*;
use crate::ui::format::*;
use crate::ui::popup::*;
use crate::ui::theme::Theme;
use crate::ui::widgets::{WidgetData, draw_widget, widget_width};

const SCALE: f64 = 2.0;

/// Writes text to stdout.
pub fn print(text: &str) {
    let mut bytes = text.as_bytes();
    while !bytes.is_empty() {
        let n = unsafe { write(1, bytes.as_ptr().cast(), bytes.len()) };
        if n <= 0 {
            break;
        }
        bytes = &bytes[n as usize..];
    }
}

fn make_bitmap(points: CGSize) -> CFRef<CGContext> {
    let space = srgb();
    bitmap((points.width * SCALE) as usize, (points.height * SCALE) as usize, space.get())
}

fn write_png(context: &CFRef<CGContext>, path: &str) {
    unsafe {
        let image = CFRef::adopt(CGBitmapContextCreateImage(context.get()));
        let ns_path = ns_string(path);
        let url: Id = msg![cls!(NSURL), fileURLWithPath: ns_path.id()];
        let destination =
            CFRef::adopt(CGImageDestinationCreateWithURL(url.cast(), cfstr!("public.png"), 1, ptr::null()));
        if image.is_null() || destination.is_null() {
            return;
        }
        CGImageDestinationAddImage(destination.get(), image.get(), ptr::null());
        if CGImageDestinationFinalize(destination.get()) {
            let mut line = String::from("wrote ");
            line.push_str(path);
            line.push('\n');
            print(&line);
        }
    }
}

/// All four looks the menu bar item can take (it follows the last tab hovered).
fn render_menu_bar(e: &Engine, t: &Theme, path: &str) {
    let (gap, pad, height) = (18.0, 12.0, 24.0);
    let widgets: Vec<WidgetData> = Tab::ALL.iter().map(|&tab| widget_for(tab, e, false)).collect();
    let width = widgets.iter().fold(2.0 * pad - gap, |w, widget| w + widget_width(widget, t) + gap);
    let g = make_bitmap(size(width, height));
    unsafe {
        CGContextScaleCTM(g.get(), SCALE, SCALE);
        let gray = if t.dark { 0.13 } else { 0.93 };
        let bar = CFRef::adopt(CGColorCreateSRGB(gray, gray, gray, 1.0));
        CGContextSetFillColorWithColor(g.get(), bar.get());
        CGContextFillRect(g.get(), rect(0.0, 0.0, width, height));
        let mut x = pad;
        for widget in &widgets {
            let ww = widget_width(widget, t);
            CGContextSaveGState(g.get());
            CGContextTranslateCTM(g.get(), x, 0.0);
            draw_widget(g.get(), size(ww, height), widget, t);
            CGContextRestoreGState(g.get());
            x += ww + gap;
        }
    }
    write_png(&g, path);
}

/// Processes we may not inspect belong to other users: macOS's own services.
fn system_only(rows: Vec<ProcessUsage>, count: usize) -> Vec<ProcessUsage> {
    rows.into_iter().filter(|row| row.pid > 0 && footprint(row.pid).is_none()).take(count).collect()
}

fn print_readings(e: &Engine) {
    let mut s = String::new();
    let cpu = e.cpu.usage();
    s.push_str("CPU   ");
    s.push_str(&format_percent(cpu.total));
    s.push_str("  cores:");
    for (i, &core) in cpu.cores.iter().enumerate() {
        s.push(' ');
        s.push_str(if e.cpu.efficiency_cores().get(i).copied().unwrap_or(false) { "E" } else { "P" });
        s.push_str(&format_percent(core));
    }
    let m = e.memory.usage();
    let parts = [
        ("\nRAM   used ", m.used),
        (" of ", m.total),
        (" (app ", m.app),
        (", wired ", m.wired),
        (", compressed ", m.compressed),
        ("), free ", m.free),
        (", swap ", m.swap),
    ];
    for (label, bytes) in parts {
        s.push_str(label);
        s.push_str(&format_bytes(bytes));
    }
    let g = e.gpu.usage();
    s.push_str("\nGPU   ");
    s.push_str(&format_percent(g.utilization));
    s.push_str(" (render ");
    s.push_str(&format_percent(g.renderer));
    s.push_str(", tiler ");
    s.push_str(&format_percent(g.tiler));
    s.push_str(")\n");
    let r = e.sensors.readings();
    for fan in &r.fans {
        s.push_str("Fan   ");
        s.push_str(&fan.name);
        s.push_str(": ");
        s.push_str(&format_rpm(fan.rpm));
        s.push_str(" (");
        push_int(&mut s, fan.percent() as i64);
        s.push_str("%, max ");
        s.push_str(&fixed(fan.max_rpm, 0));
        s.push_str(")\n");
    }
    let temperatures =
        [("Temp  CPU ", r.cpu), ("  GPU ", r.gpu), ("  Memory ", r.memory), ("  Battery ", r.battery), ("  Airflow ", r.airflow)];
    for (label, celsius) in temperatures {
        s.push_str(label);
        s.push_str(&fixed(celsius, 1));
    }
    s.push_str(" (hottest, C)\n");
    for (label, watts) in [("Power in ", r.power_in), ("  system ", r.system_total)] {
        s.push_str(label);
        s.push_str(&format_watts(watts));
    }
    s.push('\n');
    for port in &r.ports {
        s.push_str("Port  ");
        s.push_str(&port.name);
        s.push_str(": ");
        s.push_str(&if port.watts.is_nan() { String::from("no sensor") } else { format_watts(port.watts) });
        s.push_str(", ");
        s.push_str(&if port.mbps.is_nan() { String::from("no link") } else { format_speed(port.mbps) });
        s.push('\n');
    }
    print(&s);
}

pub fn run(directory: *const c_char, seconds: i32) -> i32 {
    let _pool = Pool::new();
    let out = String::from(unsafe { CStr::from_ptr(directory) }.to_str().unwrap_or("."));
    unsafe {
        let _: Id = msg![cls!(NSApplication), sharedApplication];
        let manager: Id = msg![cls!(NSFileManager), defaultManager];
        let path = ns_string(&out);
        let _: bool = msg![
            manager,
            createDirectoryAtPath: path.id(),
            withIntermediateDirectories: true,
            attributes: NIL,
            error: ptr::null_mut::<Id>(),
        ];
    }

    let mut engine = Engine::new();
    for i in 0..seconds.max(2) {
        if i > 0 {
            unsafe { usleep(1_000_000) };
        }
        engine.tick(true, true);
    }
    #[cfg(not(feature = "demo"))]
    let (cpu_top, memory_top) = (
        system_only(top_cpu_processes(200), Tab::Cpu.process_slots()),
        system_only(foreign_memory_snapshot(400), Tab::Ram.process_slots()),
    );
    #[cfg(feature = "demo")]
    let (cpu_top, memory_top) = demo::fill(&mut engine);
    print_readings(&engine);

    let mut directory_cache = ProcessDirectory::new();
    let themes = Themes::new();
    for dark in [true, false] {
        let t = themes.get(dark);
        let mode = if dark { "dark" } else { "light" };
        for tab in Tab::ALL {
            let mut content = PopupContent { tab, scale: SCALE, ..PopupContent::default() };
            if tab.process_slots() > 0 {
                for p in if tab == Tab::Cpu { &cpu_top } else { &memory_top } {
                    content.processes.push(directory_cache.row(p, tab, SCALE));
                }
            }
            let height = ceilf(render_popup(ptr::null_mut(), &content, &engine, PopupHover::default(), &t).height);
            let sz = size(POPUP_WIDTH, height);
            let g = make_bitmap(sz);
            unsafe {
                CGContextTranslateCTM(g.get(), 0.0, sz.height * SCALE);
                CGContextScaleCTM(g.get(), SCALE, -SCALE);
            }
            draw_popup_background(g.get(), sz, &t);
            render_popup(g.get(), &content, &engine, PopupHover::default(), &t);
            let mut path = out.clone();
            for part in ["/popup-", ["cpu", "ram", "gpu", "temp"][tab.index()], "-", mode, ".png"] {
                path.push_str(part);
            }
            write_png(&g, &path);
        }
        let mut path = out.clone();
        for part in ["/menubar-", mode, ".png"] {
            path.push_str(part);
        }
        render_menu_bar(&engine, &t, &path);
    }
    0
}

/// Fixed readings, for comparing two builds' renders pixel for pixel.
#[cfg(feature = "demo")]
mod demo {
    use alloc::string::String;
    use alloc::vec::Vec;

    use crate::sampler::engine::Engine;
    use crate::sampler::gpu::GpuUsage;
    use crate::sampler::history::UsageHistory;
    use crate::sampler::memory::MemoryUsage;
    use crate::sampler::ports::Port;
    use crate::sampler::processes::ProcessUsage;
    use crate::sampler::sensors::Fan;

    const GB: f64 = 1073741824.0;
    const MB: f64 = 1048576.0;

    fn rows(items: &[(&str, f64)]) -> Vec<ProcessUsage> {
        items.iter().map(|&(name, value)| ProcessUsage { pid: 1, name: String::from(name), value }).collect()
    }

    pub fn fill(e: &mut Engine) -> (Vec<ProcessUsage>, Vec<ProcessUsage>) {
        e.cpu.set_demo(
            0.37,
            &[0.08, 0.15, 0.92, 0.40, 0.66, 0.31, 0.05, 0.50, 0.71, 0.22],
            &[true, true, false, false, false, false, false, false, false, false],
        );
        e.memory.set_demo(MemoryUsage {
            total: 16.0 * GB,
            used: 11.25 * GB,
            app: 7.0 * GB,
            wired: 2.5 * GB,
            compressed: 1.75 * GB,
            free: 4.75 * GB,
            swap: 1.5 * GB,
        });
        e.gpu.set_demo(GpuUsage { utilization: 0.12, renderer: 0.10, tiler: 0.04, available: true }, "Apple M1 Pro", 16);
        let s = e.sensors.readings_mut();
        s.cpu = 61.4;
        s.gpu = 48.2;
        s.memory = 45.0;
        s.battery = 31.0;
        s.airflow = 38.5;
        s.power_in = f64::NAN;
        s.system_total = 12.34;
        s.ports = Vec::from([
            Port::demo("Thunderbolt left top", 0.0, f64::NAN),
            Port::demo("Thunderbolt left bottom", 4.62, 480.0),
            Port::demo("Thunderbolt right", 2.5, 10_000.0),
            Port::demo("HDMI", f64::NAN, 17_820.0),
        ]);
        s.fans = Vec::from([
            Fan { name: String::from("Left fan"), rpm: 2301.0, max_rpm: 6000.0 },
            Fan { name: String::from("Right fan"), rpm: 2410.0, max_rpm: 6550.0 },
        ]);
        e.cpu_history = UsageHistory::new();
        e.memory_history = UsageHistory::new();
        e.gpu_history = UsageHistory::new();
        for i in 0..180usize {
            e.cpu_history.push((((i * 37) % 100) as f64 / 100.0 * 0.6 + 0.1) as f32);
            e.memory_history.push((0.6 + ((i * 13) % 20) as f64 / 100.0) as f32);
            e.gpu_history.push((((i * 7) % 30) as f64 / 100.0) as f32);
        }
        let cpu = rows(&[("WindowServer", 12.5), ("kernel_task", 8.25), ("mds_stores", 4.1), ("coreaudiod", 1.6), ("launchd", 0.3)]);
        let memory = rows(&[
            ("WindowServer", 1.2 * GB),
            ("kernel_task", 900.0 * MB),
            ("mds_stores", 512.0 * MB),
            ("coreaudiod", 64.0 * MB),
            ("launchd", 32.0 * MB),
            ("logd", 24.0 * MB),
            ("syslogd", 8.0 * MB),
            ("notifyd", 4.0 * MB),
        ]);
        (cpu, memory)
    }
}
