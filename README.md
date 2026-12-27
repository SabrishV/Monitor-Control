<div align="center">

<img src="docs/images/icon.svg" width="96" alt="Sab's Monitor Control icon">

# Sab's Monitor Control

**Brightness, speakers, screen power, HDR and input switching for your external monitor, right from the tray.**

One monitor, all your computers, no more fumbling with the buttons under the bezel.

[![Latest release](https://img.shields.io/github/v/release/SabrishV/Monitor-Control?label=release&color=2563eb)](https://github.com/SabrishV/Monitor-Control/releases/latest)
[![Downloads](https://img.shields.io/github/downloads/SabrishV/Monitor-Control/total?color=2563eb)](https://github.com/SabrishV/Monitor-Control/releases)
![Platforms](https://img.shields.io/badge/platforms-Windows%2011%20%7C%20Ubuntu-378add)
![Built with Rust](https://img.shields.io/badge/built%20with-Rust-ef9f27?logo=rust&logoColor=white)
[![License: MIT](https://img.shields.io/badge/license-MIT-2c2c2a)](LICENSE)

[Download](#download) · [Features](#features) · [Using it](#using-it) · [Command line](#command-line) · [How it works](#how-it-works) · [FAQ](#faq) · [Building](#building-from-source)

<br>

<img src="docs/images/panel.png" width="360" alt="The control panel: picture mode, brightness, speakers and input buttons">
&nbsp;&nbsp;
<img src="docs/images/devices.png" width="360" alt="The Monitor and devices page: rename the monitor and each device, and pick its input">

</div>

## Why

Three computers share one monitor: a gaming laptop on HDMI 1, a work laptop on HDMI 2 and a desktop
on DisplayPort. Switching between them, turning the brightness down at night or muting the
monitor's speakers all meant reaching for a tiny joystick behind the screen and digging through its
menus.

Sab's Monitor Control puts all of that one click away, on every computer. It talks to the monitor
over **DDC/CI**, the control channel that already runs inside your HDMI or DisplayPort cable, so
there's nothing extra to plug in.

## Features

| Feature | What it does |
| --- | --- |
| 🔆 **Brightness** | A slider in the panel, presets in the tray menu, and scroll-to-adjust on the Ubuntu top-bar icon (5% per notch). |
| 🔀 **Input switching** | One button per computer, on HDMI or DisplayPort. The one on screen is highlighted. |
| 🔊 **Monitor speakers** | Volume and mute for the monitor's own speakers. Your computer's system volume isn't touched. |
| 🌗 **User / HDR mode** | Switch the monitor's picture mode. Brightness is locked in HDR, because changing it would drop the monitor back to User. |
| ⏻ **Screen off / on** | Turn the screen off and wake it again, without touching the power button. |
| 🏷️ **Monitor and devices** | Name the monitor and each computer, pick which input each one is plugged into, and add or remove devices. The list of inputs comes from the monitor itself. |
| 🚀 **Start at login** | Optional, off by default. Follows the app if you move it. |
| ⌨️ **Command line** | Every control is also a command, ready to bind to a keyboard shortcut. |
| 🪶 **Lightweight** | One portable file per OS. No background polling: it only talks to the monitor when you open the panel or menu, and sits at 0% CPU otherwise. |
| 🛡️ **Easy on the hardware** | Brightness and volume are written at most 4 times a second, so dragging a slider doesn't wear out the chip where the monitor saves its settings. |

## Download

Grab the latest build from the [Releases page](https://github.com/SabrishV/Monitor-Control/releases/latest).

| OS | File | Then |
| --- | --- | --- |
| **Windows 11** (64-bit) | [`sabs-monitor-control.exe`](https://github.com/SabrishV/Monitor-Control/releases/latest/download/sabs-monitor-control.exe) | Run it. The icon appears in the tray. |
| **Ubuntu** (x86-64) | [`sabs-monitor-control-linux-x86_64.tar.gz`](https://github.com/SabrishV/Monitor-Control/releases/latest/download/sabs-monitor-control-linux-x86_64.tar.gz) | `tar xzf sabs-monitor-control-linux-x86_64.tar.gz`, then `./sabs-monitor-control` |

Nothing to install. Put the file wherever you like to keep apps.

### Before the first run

- **Turn on DDC/CI** in the monitor's on-screen menu (it's often on by default).
- **Ubuntu only:** give your user access to the monitor's I2C bus. Installing `ddcutil` sets that up:

  ```bash
  sudo apt install ddcutil
  ```

  Then log out and back in once. (The app doesn't use `ddcutil` itself; it only needs the access
  rule that comes with it.)

## Using it

### Windows 11

The icon sits in the notification area. It may start hidden under the **^** arrow; drag it onto
the taskbar to keep it in sight.

- **Left click** opens the panel just above the icon. Click anywhere else, or press **Esc**, to close it.
- **Right click** opens a dark menu with the monitor's name, Open controls, your devices (the current
  one ticked), brightness presets, HDR mode, mute, screen off/on and Quit.

### Ubuntu

Open **Sab's Monitor Control** from the app grid, or run `./sabs-monitor-control`. The first run adds
the app to the app grid, and the icon appears in the top bar.

- **Click** opens the menu: your devices, brightness presets, HDR mode, mute, screen off/on, Open controls and Quit.
- **Double-click** (or middle-click) opens the panel directly.
- **Scroll** over the icon to change brightness in 5% steps.
- Launching the app again while it's running brings up its panel.

### The panel

From top to bottom: the screen power button, the User / HDR switch, brightness, the speaker volume
and mute button, one button per device, and **Start at login**. Scrolling over a slider moves it
5% per wheel notch.

The **gear button** opens **Monitor and devices**:

- **Rename the monitor.** Your name replaces the model name in the panel, tooltip and menus. Leave it blank to use the monitor's own name.
- **Rename each device** and **pick the input** it's plugged into.
- **Add a device** (one per free input, for example a console on DisplayPort) or **remove one**.

Changes save as you type. **Esc** or the back arrow returns to the controls.

## Command line

Every control works from a terminal too, which makes keyboard shortcuts easy: bind the commands
below in your desktop's keyboard settings.

```bash
sabs-monitor-control --probe              # show the monitor's current settings
sabs-monitor-control --brightness 70      # set brightness (or +10 / -10)
sabs-monitor-control --volume 40          # monitor speaker volume (or +10 / -10)
sabs-monitor-control --mute on            # mute the monitor's speakers (off to unmute)
sabs-monitor-control --screen off         # turn the screen off (on to wake it)
sabs-monitor-control --mode hdr           # picture mode: hdr or user
sabs-monitor-control --input 2            # switch to your second device (or a name, or a code like 0x12)
sabs-monitor-control --start-at-login on  # start with your login (off to stop)
sabs-monitor-control --open               # start the tray app and open the panel
sabs-monitor-control --install            # Ubuntu: add to the app grid
sabs-monitor-control --uninstall          # Ubuntu: remove from the app grid and from login
```

`--probe` prints something like:

```text
Sab's Monitor  [/dev/i2c-3 (HDMI-A-1)]
  screen:     on
  mode:       User
  brightness: 70 of 100
  volume:     35 of 100
  speakers:   on
  has inputs: DisplayPort 1, HDMI 1, HDMI 2
  input:      0x12 = Work laptop (HDMI 2)
```

## Configuration

The Monitor and devices page saves `sabs-monitor-control.conf` next to the app, so each computer
keeps its own names. You can also edit it by hand:

```ini
monitor = Sab's Monitor          # optional; blank uses the monitor's own name
# name, DDC/CI input code (0x11 = HDMI 1, 0x12 = HDMI 2, 0x0f = DisplayPort 1)
input1 = Gaming laptop, 0x11
input2 = Work laptop, 0x12
input3 = Desktop PC, 0x0f
```

| Environment variable | Effect |
| --- | --- |
| `SABS_MC_DEBUG=1` | Print every monitor write and any failed read to the terminal. |
| `SABS_MC_PAGE=devices` | Open the panel straight on the Monitor and devices page. |

## How it works

```mermaid
flowchart LR
    A["💻 Gaming laptop<br>Windows 11"] -- HDMI 1 --> M["🖥️ Sab's Monitor"]
    B["💻 Work laptop<br>Ubuntu"] -- HDMI 2 --> M
    C["⌨️ Desktop PC<br>Windows 11"] -- DisplayPort --> M
```

The same cable that carries the picture also carries DDC/CI. Each computer runs its own copy of
the app, and any of them can control the monitor at any time, even while the monitor is showing
another one.

Commands travel over DDC/CI as standard MCCS settings ("VCP codes"):

| Setting | VCP code | Values |
| --- | --- | --- |
| Brightness | `0x10` | 0 to 100 |
| Input source | `0x60` | `0x0F` DisplayPort 1, `0x11` HDMI 1, `0x12` HDMI 2 |
| Speaker volume | `0x62` | 0 to 100 |
| Speaker mute | `0x8D` | 1 muted, 2 on |
| Screen power | `0xD6` | 1 on, 4 off |
| Picture mode (Acer) | `0xE2` | `0x00` User, `0x0B` HDR |

- **Ubuntu** talks to the monitor directly through the I2C bus (`/dev/i2c-N`), leaving the 50 ms
  pause DDC/CI requires between messages.
- **Windows** uses the built-in Monitor Configuration API (`dxva2`).
- A single worker thread owns the connection, so the interface never waits on the (slow) monitor.
  Right after an input switch the monitor ignores commands for 1 to 3 seconds; the app retries
  through it.

## FAQ

<details>
<summary><b>Will it work with my monitor?</b></summary>

Brightness, volume, mute, screen power and input switching are standard DDC/CI settings that most
monitors support. The User / HDR switch uses an Acer-specific setting. The app has been tested on
an **Acer Nitro VG270 X1**; other monitors should work for the standard controls, but haven't
been tried. Run `sabs-monitor-control --probe` to see what yours reports.
</details>

<details>
<summary><b>It says "Monitor not found".</b></summary>

- Check that **DDC/CI is on** in the monitor's menu.
- On Ubuntu, check you've installed `ddcutil` and logged out and back in since.
- Run `sabs-monitor-control --probe` in a terminal; it says which connection didn't answer and why.
</details>

<details>
<summary><b>Can it control my laptop's own screen?</b></summary>

No. Built-in laptop screens don't speak DDC/CI, so the app skips them and only controls the
external monitor.
</details>

<details>
<summary><b>Will it wear out my monitor?</b></summary>

No. Reading settings causes no wear at all. The monitor saves brightness and volume to a small
memory chip with a limited number of writes, which is why the app writes them at most 4 times a
second, however fast you drag.
</details>

<details>
<summary><b>There's no icon in Ubuntu's top bar.</b></summary>

The top-bar icon needs the **Ubuntu AppIndicators** extension, which is on by default. If it's
turned off, the app opens its panel as a normal window instead.
</details>

## Building from source

Requires [Rust](https://rustup.rs) 1.95 or newer.

```bash
git clone https://github.com/SabrishV/Monitor-Control.git
cd Monitor-Control

# Linux: target/release/sabs-monitor-control
cargo build --release

# Windows .exe, cross-compiled (needs mingw-w64)
cargo build --release --target x86_64-pc-windows-gnu

# Unit tests
cargo test
```

The Windows build embeds the app icon, version details and manifest with `x86_64-w64-mingw32-windres`
(from the `mingw-w64` package) and the `x86_64-pc-windows-gnu` Rust target
(`rustup target add x86_64-pc-windows-gnu`).

<details>
<summary><b>Project layout</b></summary>

```text
src/
├── main.rs           entry point and command line
├── ui.rs             the panel and the Monitor and devices page (egui)
├── tray_linux.rs     Ubuntu top-bar icon and menu (StatusNotifierItem)
├── tray_windows.rs   Windows tray icon, dark menu and flyout placement
├── config.rs         device names and inputs, saved next to the app
├── autostart.rs      Start at login (Ubuntu login entry / Windows Startup)
├── launcher.rs       Ubuntu app-grid entry and icon
├── icon.rs           the app icon, drawn in code at any size
└── ddc/
    ├── mod.rs        settings and capability parsing
    ├── worker.rs     the thread that owns the monitor connection
    ├── linux.rs      DDC/CI over /dev/i2c-N
    └── windows.rs    DDC/CI through the Monitor Configuration API
build.rs              Windows icon, version info and manifest
```
</details>

## Roadmap

Being considered for future versions:

- Global keyboard shortcuts inside the app
- Profiles, such as a night mode that dims and mutes in one click

Ideas and bug reports are welcome in [Issues](https://github.com/SabrishV/Monitor-Control/issues).

## Changelog

See [CHANGELOG.md](CHANGELOG.md) for what changed in every version.

## License

[MIT](LICENSE) © Sab
