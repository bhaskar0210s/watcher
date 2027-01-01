<p align="center"><img src="docs/icon.png" width="128" alt="Watcher"></p>

<h1 align="center">Watcher</h1>

<p align="center"><b>A quiet, native system monitor for your Mac's menu bar.</b><br>
CPU, memory, GPU and temperatures in one menu bar item: 180 KB on disk, about 17 MB of RAM, almost no CPU.</p>

<p align="center">
  <img src="docs/popup-cpu-dark.png" width="230" alt="CPU tab">
  <img src="docs/popup-ram-dark.png" width="230" alt="RAM tab">
  <img src="docs/popup-gpu-dark.png" width="230" alt="GPU tab">
  <img src="docs/popup-temp-dark.png" width="230" alt="Temp tab">
</p>

## Why

Most menu bar monitors are bigger than the problems they watch for. Watcher is a native app, written in Rust,
that does the essentials well, looks at home on macOS, and stays out of the way:

|                                  | Watcher         | A typical Swift monitor (Stats 3.0.17) |
| -------------------------------- | --------------- | -------------------------------------- |
| App size on disk                 | **180 KB**      | 18 MB                                  |
| Memory, idle (Activity Monitor)  | **≈ 17 MB**     | 168–172 MB                             |
| CPU, idle (% of one core)        | **≈ 0.5 %**     | ≈ 4 %                                  |

<sub>Measured on an Apple Silicon MacBook Pro: Watcher on macOS 27.2, Stats on macOS 27.0. macOS 27.2 starts every
menu bar app higher than 27.0 did; an empty one already takes ≈ 15 MB, so Watcher's own share is about 2 MB. It
stays at 19–20 MB while its popup is open and after it closes, and uses ≈ 1.7 % CPU while you keep switching tabs.
The release download is a 91 KB zip.</sub>

Watcher is **free and open source** under the MIT License. There are no accounts, no telemetry and no ads,
and it never connects to the internet.

## What you get

**One menu bar item** that shows a number you can read at a glance, next to a small graphic:

<p align="center"><img src="docs/menubar-dark.png" height="36" alt="Menu bar"></p>

live per-core bars with the total CPU load, memory in use, GPU load, or the hottest CPU temperature. It shows
whichever tab you looked at last.

**One popup** with four tabs. Point at a tab and it switches instantly: no clicks, no animations. Every tab
shows its headline number, so you rarely need to switch at all.

- **CPU**: three minutes of history, every core's load (performance and efficiency cores labelled), top 5
  processes.
- **RAM**: history, memory in use with app / wired / compressed / free, swap, top 8 processes by real memory
  footprint (the same number Activity Monitor shows).
- **GPU**: history, the GPU's name and core count, renderer and tiler load.
- **Temp**: the hottest CPU, GPU, memory, battery and airflow sensor; fan speeds; power coming in from the
  charger, total system draw, and power going out of each Thunderbolt port. Plug in a phone, a drive, a dock or
  a display and a Speed card shows how fast each port's link runs, in Mbps or Gbps, HDMI included. It goes away
  when you unplug.

The look is deliberately quiet: the native popover material, neutral greys, SF Pro with fixed-width digits,
your system accent colour on the history charts and nothing else. Red appears only when something needs
attention (90 % load or 90 °C). Light and dark mode are both supported, and temperatures follow your °C / °F
setting.

## Install

Watcher runs on Apple Silicon Macs (M1 to M5) with macOS 26 or later. Install it with Homebrew:

```sh
brew install bhaskar0210s/tap/watcher
```

Use the full name: `brew install watcher` on its own installs an unrelated command-line tool. After a Homebrew
install, open Watcher once from Applications or Spotlight; macOS opens it without any warning.

**Or download it:** grab `Watcher.zip` from the [latest release](../../releases/latest), unzip it and move
`Watcher.app` to Applications. The app is not notarized by Apple, so the first time you open it macOS will
ask you to confirm: open it once, then choose **Open Anyway** in System Settings → Privacy & Security.

**Or build it yourself** with the Xcode command line tools (`xcode-select --install`) and Rust
(`brew install rust`):

```sh
git clone https://github.com/bhaskar0210s/watcher.git
cd watcher
make install    # builds Watcher.app, copies it to /Applications and starts it
```

The first launch from `/Applications` adds Watcher to your login items. Right-click the menu bar item (or use
the ••• button in the popup) for Launch at Login, Activity Monitor, About and Quit.

## How it stays this small

- **Native all the way down.** Watcher is written in Rust without its standard library. About 1,200 lines of
  hand-written bindings reach the kernel directly (`host_processor_info` for per-core ticks, `host_statistics64`
  for memory, the GPU driver's `PerformanceStatistics` in the IORegistry, and the AppleSMC user client for fans,
  temperatures and power) and talk to AppKit through the Objective-C runtime. Everything is drawn with
  CoreGraphics and CoreText. No third-party crates, no web views. It is built for macOS 26 and later only, with
  whole-program optimisation, no unwinding and stripped symbols.
- **Only what's on screen is measured.** Temperatures, fans and power are read only while the Temp tab is
  open (or its number is in the menu bar); processes only while the CPU or RAM tab is open.
- **Cheap process lists.** CPU uses `ps`. Memory reads your own processes straight from `libproc`, and asks
  `top` (the only way an app without admin rights can see WindowServer and other system processes) at most
  every 15 seconds.
- **Lazy repaints.** The menu bar repaints at once for real jumps and coalesces small wiggles to one repaint
  every two seconds; each repaint costs more than all the sampling, because macOS re-snapshots status items.
- **A disposable popup.** It sits on the system's own popover material. Its contents are drawn on the CPU into
  a plain image in the display's colour space, which Core Animation shows as is: letting AppKit draw it would
  make Core Animation render on the GPU from inside Watcher, which loads Metal and holds on to ≈ 6 MB for good.
  The window is destroyed as soon as it closes.

## Tested for leaks

- A 30-minute soak (five minutes idle, then 52 rounds of open popup → every tab → close): `leaks` finds nothing
  from Watcher, and memory stays flat at 19–20 MB.
- An earlier soak test caught one AppKit quirk (removing a global event monitor leaks a Mach port), so Watcher
  installs its click-outside monitor once.

## Where the numbers come from

- **CPU**: user + system + nice ticks per core between two samples. Core types come from the device tree.
- **RAM**: used = active + inactive + speculative + wired + compressed − purgeable − external, the same
  accounting Activity Monitor uses; process memory is the physical footprint.
- **GPU**: `Device Utilization %`, `Renderer Utilization %` and `Tiler Utilization %` from the GPU driver.
- **Temperatures**: SMC sensor keys for each Apple Silicon generation; "hottest" is the maximum of a group's
  valid sensors.
- **Fans**: `F<n>Ac` (current) against `F<n>Mx` (maximum) RPM.
- **Power**: `PDTR` (DC in), `PSTR` (system total), `D<n>JV` × `D<n>JI` (volts × amps out of USB-C port n).
- **Speed**: the speed each link agreed on, which is the most it can carry, not what it is carrying right now.
  USB and DisplayPort links state theirs in the IORegistry (`IOPortTransportState…`), Thunderbolt in `Link
  Bandwidth`. HDMI's is worked out from the picture: the display mode's pixel clock × 30 bits, the way HDMI
  sends 8-bit colour. 4K at 60 Hz comes to 17.8 Gbps.

## Development

```sh
make              # build/Watcher.app
make test         # unit tests
make run          # build and start it from build/
make snapshot     # sample a few seconds, print raw readings, render every tab into docs/
make icon         # redraw resources/Watcher.icns
```

Screenshots made with `make snapshot` only ever list macOS system processes, never your own apps. Pushing a
tag such as `v2.0.1` builds the app on GitHub and publishes it as a release.

`src/sampler` holds the samplers, `src/ui` the drawing, `src/app` the AppKit shell, and `src/sys` the bindings
to macOS.

## Credits

The SMC sensor key tables come from [Stats](https://github.com/exelban/stats) by Serhiy Mytrovtsiy (MIT
License, see [THIRD-PARTY-NOTICES](THIRD-PARTY-NOTICES)). Watcher is an independent app with its own design
and code.

## License

[MIT](LICENSE)
