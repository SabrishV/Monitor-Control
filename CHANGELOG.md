# Changelog

All notable changes to Sab's Monitor Control, newest first.

## [0.5.1] - 2026-12-27

### Added

- MIT license.

### Fixed

- **Long names no longer run under the panel's buttons.** A long monitor or device name (for
  example "Showing My Work Laptop 2024 (HDMI 2)") ran underneath the gear and power buttons at the
  top of the panel. Text that doesn't fit now ends in "…", and hovering it shows the full text.
  The busy spinner now takes the icon's place instead of using up room next to the name.
- **Monitor and devices page: every row lines up, including DisplayPort devices.** The input picker
  used to grow to fit "DisplayPort 1", which pushed that row's remove button out past the edge of
  the panel. The picker now shows the short name ("DP 1"), like the device buttons do, and the
  name box takes the rest of the row, so longer names fit too.

## [0.5.0] - 2026-12-12

### Added

- **Monitor and devices page.** A gear button in the panel header opens it, with the monitor on
  top and the devices below:
  - **Rename the monitor.** Your name (for example "Desk Acer") replaces "VG270 X1" in the panel
    header, the tray tooltip and both menus. Leave it blank to use the monitor's own name.
  - **Rename each device**, and **pick which monitor input it's plugged into**.
  - **Add a device** (one per free input, for example a console on DisplayPort) or **remove one**
    (at least one always stays).
  - The input list comes from the monitor itself: it reports DisplayPort 1, HDMI 1 and HDMI 2 on
    the VG270 X1. It's read the first time you open the page, which takes a second or two.
  - Changes save as you type to `sabs-monitor-control.conf` next to the app. Each laptop keeps its
    own list.
  - Esc or the back arrow returns to the controls.
- The tray menus follow your edits: Ubuntu's straight away, Windows' the next time it opens.
- Up to three device buttons per row. With three, the text is a little smaller and DisplayPort
  shows as "DP 1". Every button in a row is as tall as the tallest, so a long name that wraps
  doesn't leave the row uneven. Hovering a device button shows its full name and port.
- `--probe` lists the monitor's inputs and shows your name for the monitor.
- `SABS_MC_PAGE=devices` opens the panel straight on the new page, for testing.

### Changed

- New config lines: `monitor = …` and `inputN = name, code`. Older `name, port label, code` lines
  still load; the port label is now worked out from the code.

## [0.4.1] - 2026-12-12

### Fixed

- **The current picture mode is highlighted again.** The User / HDR switch only showed its blue fill
  while the pointer was over it, so you couldn't tell which mode was on. The current mode now
  keeps its fill.
- Labels on the User / HDR switch and on the input buttons are centered. They were left-aligned.

## [0.4.0] - 2026-12-12

### Added

- **HDR mode switch.** A User / HDR switch under the panel's header, and an "HDR mode" checkbox in
  the Windows and Ubuntu menus. It switches the Acer's own picture mode (Acer setting E2: User is
  `0x00`, HDR is `0x0B`), and also shows the mode when you change it with the monitor's buttons.
- **Brightness is locked in HDR.** HDR runs the backlight at full, and any brightness change makes
  the monitor drop back to User. While HDR is on, the brightness slider is greyed out (hovering
  says why), the brightness presets in both menus are greyed out, and scrolling on the Ubuntu
  top-bar icon does nothing. Speaker volume still works and keeps you in HDR.
- Switching back to User brings back your own brightness.
- If the monitor is in another picture mode (picked with its buttons), neither User nor HDR is
  highlighted and the panel says so.
- `--mode user|hdr` command-line option. `--probe` now shows the picture mode.

## [0.3.0] - 2026-12-12

### Fixed

- **Fewer writes to the monitor.** Brightness and speaker volume are written at most 4 times a
  second, whether you drag a slider, scroll on the tray icon or pick a preset, and the final value
  is always written. A 2-second burst of 40 brightness steps used to send 40 writes; it now sends 8.
  The monitor saves these settings to a memory chip that allows a limited number of writes, so this
  reduces wear.
- **Scrolling over a panel slider moves one step per wheel notch.** Each notch changes the value by
  5%, the same as scrolling on the Ubuntu top-bar icon. Before, one notch could move it several
  steps.
- **Sliders no longer jump back briefly after you let go** while the last value is still being
  sent.
- **Ubuntu: monitor reads no longer get mixed-up answers.** The app now leaves the 50 ms pause
  DDC/CI requires between requests. Before, back-to-back reads could get the answer to an earlier
  question and needed retries; 150 reads in a row now succeed first time.
- **Ubuntu: launching from the app grid can't get stuck.** A program that connected to the app's
  private launch socket without sending anything could block later launches. Each caller now gets
  1 second.
- **Ubuntu: the top-bar icon is drawn once** instead of at six sizes on every update. Together with
  the fewer writes, the 40-step burst above went from 0.29 s to 0.04 s of CPU.

### Added

- `SABS_MC_DEBUG=1` environment variable: prints monitor writes and failed reads to the terminal.

## [0.2.0] - 2026-12-10

Released as several builds that were all labelled 0.2.0.

### Added

- **New name: Sab's Monitor Control**, in the window title, tray tooltip, panel footer (with the
  version) and file names (`sabs-monitor-control`, `sabs-monitor-control.exe`). On Windows the
  `.exe` has its own icon and version details, with Sab as the publisher, shown in Explorer, Task
  Manager and Startup apps.
- **Dual icon:** a dark tile with a white monitor whose screen is split blue and amber, one half
  per laptop. Used in the Windows tray and `.exe`, the panel, and in colour in Ubuntu's top bar.
- **Monitor speakers:** a volume slider and mute button for the Acer's own speakers. The laptops'
  system volume isn't touched.
- **Screen off and on:** a power button in the panel and "Turn screen off/on" in the menus. The
  screen turns off and wakes again over DDC/CI.
- **Start at login** checkbox, off by default. Ubuntu uses a login entry, Windows a Startup entry.
  Both follow the binary if you move it.
- **Windows right-click menu with every option:** monitor name, Open controls, inputs with a check
  on the current one, brightness presets, Mute monitor speakers, Turn screen off/on, and Quit.
  It's always dark, whatever the Windows theme.
- **Ubuntu menu:** Mute monitor speakers and Turn screen off/on.
- **Ubuntu app-grid entry** with the Dual icon, so the dock shows it for the panel window too.
  Opening the app again while it's running shows its panel.
- Command-line options `--volume`, `--mute`, `--screen`, `--start-at-login`, `--open`,
  `--install`, `--uninstall` and `--version`.

### Changed

- The config file is now `sabs-monitor-control.conf`.
- Menus re-read the monitor before showing values: on Ubuntu when the menu opens, on Windows when
  the pointer moves onto the tray icon. Changes made from the other laptop show up.

### Fixed

- Ubuntu: the panel's title bar had a maximize button and looked out of place. It now uses
  Ubuntu's own title bar, with only minimize and close.
- Ubuntu: the bottom of the panel was cut off. It now resizes to fit its content.
- Ubuntu: a minimized panel comes back when you open it from the menu.
- Windows: the right-click menu didn't show which input was current.

## [0.1.0] - 2026-12-10

First version.

### Added

- Tray app for Windows 11 (notification-area icon with a flyout panel above it) and Ubuntu
  (top-bar icon with a menu and a panel window).
- Brightness slider, and buttons to switch the Acer between HDMI 1 (G15) and HDMI 2 (Latitude).
- Talks to the monitor directly over DDC/CI: the Monitor Configuration API on Windows, the I2C bus
  on Ubuntu. ddcutil isn't needed at run time.
- Ubuntu top-bar menu with inputs and brightness presets. Scrolling over the icon changes
  brightness, and a double-click opens the panel.
- Retries through the 1 to 3 seconds the monitor ignores commands after an input switch.
- Command-line options `--probe`, `--brightness` and `--input`.
- A config file next to the binary to rename the input buttons or change their codes.
- Only one copy runs at a time.
