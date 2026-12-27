#![cfg_attr(windows, windows_subsystem = "windows")]

//! Sab's Monitor Control: a tray app for an external monitor's brightness,
//! speakers, power and input source over DDC/CI. Run with no arguments for the
//! tray app, or use the command-line options below (handy for keyboard shortcuts).

mod autostart;
mod config;
mod ddc;
mod icon;
mod ui;

#[cfg(target_os = "linux")]
mod launcher;
#[cfg(target_os = "linux")]
mod tray_linux;
#[cfg(windows)]
mod tray_windows;

use config::{Config, SharedConfig};
use std::sync::{Arc, RwLock};

pub const APP_NAME: &str = "Sab's Monitor Control";
pub const APP_ID: &str = "sabs-monitor-control";
pub const AUTHOR: &str = "Sab";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

const USAGE: &str = "\
Sab's Monitor Control: brightness, speakers, power and inputs for an external monitor (DDC/CI)

Usage:
  sabs-monitor-control                  Start the tray app
  sabs-monitor-control --probe          Show the monitor's current settings
  sabs-monitor-control --brightness N   Set brightness to N (0-100), or +N / -N to change it
  sabs-monitor-control --volume N       Set the monitor's speaker volume, or +N / -N
  sabs-monitor-control --mute on|off    Mute or unmute the monitor's speakers
  sabs-monitor-control --screen on|off  Turn the monitor's screen on or off
  sabs-monitor-control --mode user|hdr  Switch the monitor's picture mode (Acer)
  sabs-monitor-control --input X        Switch input: 1, 2, a name (G15) or a code (0x11)
  sabs-monitor-control --start-at-login on|off   Start the tray app when you log in
  sabs-monitor-control --open           Start the tray app and open the panel
  sabs-monitor-control --install        Ubuntu: add the app to the app grid
  sabs-monitor-control --uninstall      Ubuntu: remove it from the app grid and from login
";

/// Flags that start the tray app rather than run a one-off command.
const OPEN_FLAG: &str = "--open";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cfg = Config::load();
    #[cfg_attr(windows, allow(unused_variables))] // Windows needs no special login handling
    let at_login = args.iter().any(|a| a == autostart::FLAG);
    let open_now = args.iter().any(|a| a == OPEN_FLAG);
    let tray_mode = args.iter().all(|a| a == autostart::FLAG || a == OPEN_FLAG);

    if !tray_mode {
        #[cfg(windows)]
        tray_windows::attach_console();
        std::process::exit(cli(&cfg, &args));
    }

    autostart::refresh_path();
    let cfg: SharedConfig = Arc::new(RwLock::new(cfg));
    #[cfg(target_os = "linux")]
    tray_linux::run(cfg, at_login, open_now);
    #[cfg(windows)]
    tray_windows::run(cfg, open_now);
}

fn cli(cfg: &Config, args: &[String]) -> i32 {
    let arg = |i: usize| args.get(i).map(String::as_str);
    match arg(0) {
        Some("--probe") => probe(cfg),
        Some("--brightness") => match arg(1) {
            Some(v) => set_level(ddc::VCP_BRIGHTNESS, "brightness", v),
            None => usage_error("--brightness needs a value"),
        },
        Some("--volume") => match arg(1) {
            Some(v) => set_level(ddc::VCP_VOLUME, "speaker volume", v),
            None => usage_error("--volume needs a value"),
        },
        Some("--mute") => match on_off(arg(1)) {
            Some(mute) => set_raw(ddc::VCP_MUTE, if mute { 1 } else { 2 }, if mute { "speakers muted" } else { "speakers unmuted" }),
            None => usage_error("--mute needs on or off"),
        },
        Some("--screen") => match on_off(arg(1)) {
            Some(on) => set_raw(
                ddc::VCP_POWER,
                if on { ddc::POWER_ON } else { ddc::POWER_OFF },
                if on { "screen on" } else { "screen off" },
            ),
            None => usage_error("--screen needs on or off"),
        },
        Some("--mode") => match arg(1) {
            Some("user") => set_raw(ddc::VCP_PICTURE_MODE, ddc::MODE_USER, "User mode"),
            Some("hdr") => set_raw(ddc::VCP_PICTURE_MODE, ddc::MODE_HDR, "HDR mode"),
            _ => usage_error("--mode needs user or hdr"),
        },
        Some("--input") => match arg(1).and_then(|v| cfg.resolve_input(v)) {
            Some(code) => set_raw(ddc::VCP_INPUT_SOURCE, code, &format!("input {code:#04x}")),
            None => usage_error("--input needs 1, 2, a name from the config or a code like 0x11"),
        },
        Some("--start-at-login") => match on_off(arg(1)) {
            Some(on) => match autostart::set_enabled(on) {
                Ok(()) => {
                    println!("Start at login: {}", if on { "on" } else { "off" });
                    0
                }
                Err(e) => {
                    eprintln!("Couldn't change the login setting: {e}");
                    1
                }
            },
            None => {
                println!("Start at login: {}", if autostart::is_enabled() { "on" } else { "off" });
                0
            }
        },
        #[cfg(target_os = "linux")]
        Some("--install") => match launcher::install() {
            Ok(path) => {
                println!("Added {APP_NAME} to the app grid ({}).", path.display());
                0
            }
            Err(e) => {
                eprintln!("Couldn't add the app entry: {e}");
                1
            }
        },
        #[cfg(target_os = "linux")]
        Some("--uninstall") => match launcher::uninstall().and_then(|()| autostart::set_enabled(false)) {
            Ok(()) => {
                println!("Removed {APP_NAME} from the app grid and from login.");
                0
            }
            Err(e) => {
                eprintln!("Couldn't remove the app entry: {e}");
                1
            }
        },
        Some("-V" | "--version") => {
            println!("{APP_NAME} {VERSION} by {AUTHOR}");
            0
        }
        Some("-h" | "--help") => {
            print!("{USAGE}");
            0
        }
        Some(other) => usage_error(&format!("unknown option {other:?}")),
        None => 0,
    }
}

fn on_off(v: Option<&str>) -> Option<bool> {
    match v? {
        "on" | "1" | "true" | "yes" => Some(true),
        "off" | "0" | "false" | "no" => Some(false),
        _ => None,
    }
}

fn usage_error(msg: &str) -> i32 {
    eprintln!("{msg}\n\n{USAGE}");
    2
}

/// Retry briefly: the monitor sometimes ignores DDC/CI for a moment,
/// especially right after an input switch.
fn detect_with_retry() -> Vec<ddc::Display> {
    let mut displays = ddc::detect();
    for _ in 0..5 {
        if !displays.is_empty() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(600));
        displays = ddc::detect();
    }
    displays
}

fn with_monitor(f: impl FnOnce(&mut ddc::Display) -> std::io::Result<()>) -> i32 {
    let mut displays = detect_with_retry();
    let Some(d) = displays.first_mut() else {
        eprintln!("No monitor answered over DDC/CI.");
        return 1;
    };
    match f(d) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("{}: {e}", d.name);
            1
        }
    }
}

fn set_raw(code: u8, value: u16, what: &str) -> i32 {
    with_monitor(|d| {
        d.set_vcp(code, value)?;
        println!("{}: {what}", d.name);
        Ok(())
    })
}

/// Absolute ("70") or relative ("+10" / "-10") change of a 0..max setting.
fn set_level(code: u8, what: &str, value: &str) -> i32 {
    let relative = value.starts_with('+') || value.starts_with('-');
    let Ok(n) = value.parse::<i32>() else {
        return usage_error("expected a number like 60, +10 or -10");
    };
    with_monitor(|d| {
        let now = d.get_vcp(code)?;
        let target = if relative { now.current as i32 + n } else { n };
        let target = target.clamp(0, now.max as i32) as u16;
        d.set_vcp(code, target)?;
        println!("{} {what}: {} -> {target}", d.name, now.current);
        Ok(())
    })
}

fn probe(cfg: &Config) -> i32 {
    let displays = detect_with_retry();
    if displays.is_empty() {
        println!("No monitor answered over DDC/CI.");
        return 1;
    }
    for mut d in displays {
        let label = cfg.monitor_label(&d.name);
        if label == d.name {
            println!("{}  [{}]", d.name, d.location);
        } else {
            println!("{label} ({})  [{}]", d.name, d.location);
        }
        // Read first: the closure below holds on to the monitor.
        let inputs: Vec<String> = d.input_codes().into_iter().map(config::port_name).collect();
        let mut show = |label: &str, code: u8, fmt: &dyn Fn(ddc::VcpValue) -> String| match d.get_vcp(code) {
            Ok(v) => println!("  {label:<11} {}", fmt(v)),
            Err(e) => println!("  {label:<11} error ({e})"),
        };
        show("screen:", ddc::VCP_POWER, &|v| {
            if v.current & 0xFF == ddc::POWER_ON { "on".into() } else { format!("off ({:#04x})", v.current & 0xFF) }
        });
        show("mode:", ddc::VCP_PICTURE_MODE, &|v| match v.current & 0xFF {
            c if c == ddc::MODE_USER => "User".into(),
            c if c == ddc::MODE_HDR => "HDR".into(),
            c => format!("other ({c:#04x})"),
        });
        show("brightness:", ddc::VCP_BRIGHTNESS, &|v| format!("{} of {}", v.current, v.max));
        show("volume:", ddc::VCP_VOLUME, &|v| format!("{} of {}", v.current, v.max));
        show("speakers:", ddc::VCP_MUTE, &|v| if v.current & 0xFF == 1 { "muted".into() } else { "on".into() });
        if !inputs.is_empty() {
            println!("  {:<11} {}", "has inputs:", inputs.join(", "));
        }
        show("input:", ddc::VCP_INPUT_SOURCE, &|v| {
            let code = v.current & 0xFF;
            let name = cfg
                .inputs
                .iter()
                .find(|i| i.code == code)
                .map(|i| format!(" = {} ({})", i.label(), i.port()))
                .unwrap_or_default();
            format!("{code:#04x}{name}")
        });
    }
    0
}
