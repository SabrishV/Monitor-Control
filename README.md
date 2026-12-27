# Sab's Monitor Control

By Sab. A small tray app for an external monitor's **brightness**, **speakers**, **screen power**,
**picture mode (User / HDR)** and **input source**, over DDC/CI (the control channel inside the HDMI/DisplayPort cable).
It's one portable binary per OS. See [CHANGELOG.md](CHANGELOG.md) for what changed in each version.

Built for this setup:

| Acer VG270 X1 input | Laptop                   | DDC/CI code |
| ------------------- | ------------------------ | ----------- |
| HDMI 1              | Dell G15 (Windows 11)    | `0x11`      |
| HDMI 2              | Dell Latitude (Ubuntu)   | `0x12`      |

## Using it

**Windows 11:** run `sabs-monitor-control.exe`. The Dual icon appears in the tray (it may be
hidden under the `^` overflow arrow; drag it onto the taskbar to keep it visible).

- Left click opens the panel above the icon. Click anywhere else, or press Esc, to close it.
- Right click opens a dark menu: the monitor's name, Open controls, inputs (current one checked),
  brightness presets, Mute monitor speakers, Turn screen off/on, and Quit.

**Ubuntu:** open **Sab's Monitor Control** from the app grid, or run `./sabs-monitor-control`.
The first start adds the app to the app grid (and keeps that entry pointing at the binary if you
move it). The Dual icon appears in the top bar.

- Click opens the menu: inputs, brightness presets, mute, screen off/on, Open controls, Quit.
- Double-click (or middle click) opens the panel directly.
- Scrolling over the icon changes brightness in 5% steps.
- Opening the app again from the app grid while it's running shows its panel.

The panel has the screen power button, a User / HDR switch (brightness is locked in HDR, since
changing it would drop the monitor back to User), brightness and speaker sliders, a mute button, one button
per device (the one on screen is highlighted), and a Start at login checkbox. Scrolling over a
slider moves it 5% per wheel notch.

The gear button opens **Monitor and devices**: rename the monitor, rename each device, pick which
monitor input it's plugged into, and add or remove devices. The input list comes from the monitor
itself. Changes save straight away; Esc or the back arrow returns to the controls.

## Command line (for keyboard shortcuts)

```
sabs-monitor-control --probe              # show the monitor's current settings
sabs-monitor-control --brightness 70      # set brightness (or +10 / -10)
sabs-monitor-control --volume 40          # monitor speaker volume (or +10 / -10)
sabs-monitor-control --mute on            # mute the monitor's speakers (off to unmute)
sabs-monitor-control --screen off         # turn the screen off (on to wake it)
sabs-monitor-control --mode hdr           # Acer picture mode: hdr or user
sabs-monitor-control --input 1            # switch to HDMI 1 (G15); 2 = Latitude
sabs-monitor-control --start-at-login on  # start with your login (off to stop)
sabs-monitor-control --open               # start the tray app and open the panel
sabs-monitor-control --install            # Ubuntu: add to the app grid
sabs-monitor-control --uninstall          # Ubuntu: remove from the app grid and from login
```

## Where names are saved

The Monitor and devices page saves `sabs-monitor-control.conf` next to the binary, so each laptop
keeps its own list. You can also edit it by hand:

```
monitor = Desk Acer              # optional; blank uses the monitor's own name
# name, DDC/CI input code (0x11 = HDMI 1, 0x12 = HDMI 2, 0x0f = DisplayPort 1)
input1 = G15, 0x11
input2 = Latitude, 0x12
```

Older files with `name, port label, code` lines still load.

## Requirements

- **DDC/CI must be on** in the monitor's on-screen menu.
- **Ubuntu:** your user needs access to the monitor's I2C bus. Installing the `ddcutil` package
  sets that up (`sudo apt install ddcutil`, then log out and back in once). The top-bar icon
  needs the "Ubuntu AppIndicators" extension, which is on by default.
- **Windows:** nothing extra.

## Known behaviour

- Right after an input switch, the monitor ignores commands for 1 to 3 seconds while it locks
  onto the new signal. The app retries through this, so the panel may show a spinner briefly.
- Brightness and volume are written to the monitor at most 4 times a second (the final value is
  always written), to go easy on the memory chip where the monitor saves its settings.
- Set `SABS_MC_DEBUG=1` to print monitor writes and failed reads to the terminal, and
  `SABS_MC_PAGE=devices` to open the panel straight on the Monitor and devices page.

## Building

```
cargo build --release                                   # Linux binary
cargo build --release --target x86_64-pc-windows-gnu    # Windows .exe (needs mingw-w64)
```
