//! Ubuntu/GNOME: an AppIndicator (StatusNotifierItem) in the top bar.
//!
//! On GNOME's AppIndicator extension a single click opens the menu and a
//! double-click (or middle click) opens the panel directly. Scrolling over the
//! icon changes brightness.
//!
//! Only one copy runs at a time. Launching it again (for example from the app
//! grid) asks the running copy to open its panel, over a small socket in the
//! user's private runtime folder.

use crate::config::{Input, SharedConfig};
use crate::ddc::{Cmd, Conn, MODE_HDR, MODE_USER, Status, Worker};
use crate::ui::{self, AppMsg, CtxSlot, Exit};
use ksni::blocking::TrayMethods;
use ksni::menu::{CheckmarkItem, RadioGroup, RadioItem, StandardItem, SubMenu};
use ksni::{Icon, MenuItem, ToolTip};
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

const BRIGHTNESS_STEPS: [u16; 5] = [10, 25, 50, 75, 100];

struct Tray {
    tx: Sender<AppMsg>,
    worker: Worker,
    cfg: SharedConfig,
    status: Status,
    slot: CtxSlot,
    last_refresh: Option<Instant>,
    /// The icon at every size, drawn once: the top bar asks for it on every update.
    icons: Vec<Icon>,
}

impl Tray {
    fn send(&self, msg: AppMsg) {
        let _ = self.tx.send(msg);
        ui::request_repaint(&self.slot);
    }

    fn devices(&self) -> Vec<Input> {
        self.cfg.read().map(|c| c.inputs.clone()).unwrap_or_default()
    }

    fn monitor_name(&self) -> String {
        self.cfg.read().map(|c| c.monitor_label(&self.status.name)).unwrap_or_else(|_| self.status.name.clone())
    }

    fn connected(&self) -> bool {
        self.status.conn == Conn::Connected
    }

    fn percent(&self) -> Option<u16> {
        Status::percent(self.status.brightness, self.status.brightness_max)
    }
}

impl ksni::Tray for Tray {
    fn id(&self) -> String {
        crate::APP_ID.into()
    }

    fn title(&self) -> String {
        crate::APP_NAME.into()
    }

    // No icon_name: the top bar then uses the app's own colored icon below,
    // at whichever size fits the panel and screen scale best.
    fn icon_pixmap(&self) -> Vec<Icon> {
        self.icons.clone()
    }

    fn tool_tip(&self) -> ToolTip {
        let description = match self.status.conn {
            Conn::Connected if self.status.power_on == Some(false) => {
                format!("{} · screen off", self.monitor_name())
            }
            Conn::Connected => {
                let input = self
                    .status
                    .input
                    .and_then(|c| self.devices().into_iter().find(|i| i.code == c))
                    .map(|i| format!(" · {}", i.label()))
                    .unwrap_or_default();
                let pct = self.percent().map(|p| format!(" · {p}%")).unwrap_or_default();
                format!("{}{pct}{input}", self.monitor_name())
            }
            Conn::NotFound => "Monitor not found".into(),
            Conn::Searching => "Looking for monitor…".into(),
        };
        ToolTip { title: crate::APP_NAME.into(), description, ..Default::default() }
    }

    fn menu_about_to_show(&mut self) {
        // Re-read the monitor so the menu reflects changes made from the other
        // laptop or the monitor's own buttons; the menu updates in place.
        if self.last_refresh.is_none_or(|t| t.elapsed() > Duration::from_secs(3)) {
            self.last_refresh = Some(Instant::now());
            self.worker.send(Cmd::Refresh);
        }
    }

    fn activate(&mut self, _x: i32, _y: i32) {
        self.send(AppMsg::Open(None));
    }

    fn secondary_activate(&mut self, _x: i32, _y: i32) {
        self.send(AppMsg::Open(None));
    }

    fn scroll(&mut self, delta: i32, orientation: ksni::Orientation) {
        // GNOME sends negative deltas for scrolling up.
        // Ignored in HDR: a brightness change would switch the monitor back to User.
        if orientation == ksni::Orientation::Vertical
            && delta != 0
            && self.connected()
            && !self.status.brightness_locked()
        {
            self.worker.send(Cmd::NudgeBrightness(if delta < 0 { 5 } else { -5 }));
        }
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        let connected = self.connected();
        let usable = self.status.screen_usable();
        let screen_off = self.status.power_on == Some(false);
        let hdr = self.status.is_hdr();
        let devices = self.devices();
        let selected_input = self
            .status
            .input
            .and_then(|c| devices.iter().position(|i| i.code == c))
            .unwrap_or(usize::MAX);
        let pct = self.percent();
        let selected_step = pct
            .and_then(|p| BRIGHTNESS_STEPS.iter().position(|&s| s == p))
            .unwrap_or(usize::MAX);

        let header = match self.status.conn {
            Conn::Connected => self.monitor_name(),
            Conn::NotFound => "Monitor not found".into(),
            Conn::Searching => "Looking for monitor…".into(),
        };

        vec![
            StandardItem { label: header, enabled: false, ..Default::default() }.into(),
            StandardItem {
                label: "Open controls…".into(),
                icon_name: "preferences-desktop-display-symbolic".into(),
                activate: Box::new(|t: &mut Self| t.send(AppMsg::Open(None))),
                ..Default::default()
            }
            .into(),
            MenuItem::Separator,
            RadioGroup {
                selected: selected_input,
                select: Box::new(|t: &mut Self, i| {
                    if let Some(input) = t.devices().get(i) {
                        t.worker.send(Cmd::SetInput(input.code));
                    }
                }),
                options: devices
                    .iter()
                    .map(|i| RadioItem {
                        label: format!("{}  ({})", i.label(), i.port()),
                        enabled: usable,
                        ..Default::default()
                    })
                    .collect(),
            }
            .into(),
            MenuItem::Separator,
            SubMenu {
                label: match pct {
                    Some(p) if hdr => format!("Brightness  {p}% (HDR)"),
                    Some(p) => format!("Brightness  {p}%"),
                    None => "Brightness".into(),
                },
                enabled: usable && !hdr,
                submenu: vec![
                    RadioGroup {
                        selected: selected_step,
                        select: Box::new(|t: &mut Self, i| {
                            let max = t.status.brightness_max.max(1) as u32;
                            let v = (BRIGHTNESS_STEPS[i] as u32 * max / 100) as u16;
                            t.worker.send(Cmd::SetBrightness(v));
                        }),
                        options: BRIGHTNESS_STEPS
                            .iter()
                            .map(|s| RadioItem { label: format!("{s}%"), ..Default::default() })
                            .collect(),
                    }
                    .into(),
                ],
                ..Default::default()
            }
            .into(),
            CheckmarkItem {
                label: "HDR mode".into(),
                visible: self.status.mode.is_some(),
                enabled: usable,
                checked: hdr,
                activate: Box::new(move |t: &mut Self| {
                    t.worker.send(Cmd::SetMode(if hdr { MODE_USER } else { MODE_HDR }));
                }),
                ..Default::default()
            }
            .into(),
            CheckmarkItem {
                label: "Mute monitor speakers".into(),
                enabled: usable && self.status.muted.is_some(),
                checked: self.status.muted == Some(true),
                activate: Box::new(|t: &mut Self| {
                    let mute = t.status.muted != Some(true);
                    t.worker.send(Cmd::SetMuted(mute));
                }),
                ..Default::default()
            }
            .into(),
            StandardItem {
                label: if screen_off { "Turn screen on".into() } else { "Turn screen off".into() },
                icon_name: "system-shutdown-symbolic".into(),
                enabled: connected,
                activate: Box::new(move |t: &mut Self| t.worker.send(Cmd::SetPower(screen_off))),
                ..Default::default()
            }
            .into(),
            MenuItem::Separator,
            StandardItem {
                label: "Quit".into(),
                icon_name: "application-exit-symbolic".into(),
                activate: Box::new(|t: &mut Self| t.send(AppMsg::Quit)),
                ..Default::default()
            }
            .into(),
        ]
    }
}

/// A file in the user's private runtime folder.
fn runtime_file(name: &str) -> PathBuf {
    let dir = std::env::var_os("XDG_RUNTIME_DIR").unwrap_or_else(|| "/tmp".into());
    PathBuf::from(dir).join(format!("{}.{name}", crate::APP_ID))
}

/// Keeps a second copy from adding a second icon. Returns the lock file to hold.
fn single_instance() -> Option<File> {
    let file = File::create(runtime_file("lock")).ok()?;
    // SAFETY: flock on an fd we own.
    let locked = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0;
    locked.then_some(file)
}

/// Asks an already-running copy to show its panel. Returns false if none answered.
fn ask_running_copy_to_open() -> bool {
    UnixStream::connect(runtime_file("sock")).and_then(|mut s| s.write_all(b"open\n")).is_ok()
}

/// Lets later launches reach this copy (see `ask_running_copy_to_open`).
fn listen_for_launches(tx: Sender<AppMsg>, slot: CtxSlot) {
    let path = runtime_file("sock");
    // We hold the single-instance lock, so any old socket file is stale.
    let _ = std::fs::remove_file(&path);
    let listener = match UnixListener::bind(&path) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("launch socket: {e}");
            return;
        }
    };
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            // A caller that connects but never sends must not block later launches:
            // give each one a second, and read at most a short line.
            let _ = stream.set_read_timeout(Some(Duration::from_secs(1)));
            let mut line = String::new();
            let read = BufReader::new(stream.take(64)).read_line(&mut line);
            if read.is_ok() && line.trim() == "open" {
                let _ = tx.send(AppMsg::Open(None));
                ui::request_repaint(&slot);
            }
        }
    });
}

pub fn run(cfg: SharedConfig, at_login: bool, open_now: bool) {
    let Some(_lock) = single_instance() else {
        if !at_login && ask_running_copy_to_open() {
            return;
        }
        eprintln!("{} is already running (look for its icon in the top bar).", crate::APP_NAME);
        return;
    };

    // Keep the app-grid entry and dock icon in place (and pointing at this binary).
    if let Err(e) = crate::launcher::install() {
        eprintln!("launcher: could not add the app entry: {e}");
    }

    let slot: CtxSlot = Default::default();
    let handle: Arc<OnceLock<ksni::blocking::Handle<Tray>>> = Default::default();
    let worker = Worker::spawn({
        let slot = slot.clone();
        let handle = handle.clone();
        move |status| {
            ui::request_repaint(&slot);
            if let Some(h) = handle.get() {
                let status = status.clone();
                h.update(move |t| t.status = status);
            }
        }
    });

    let (tx, rx) = mpsc::channel();
    listen_for_launches(tx.clone(), slot.clone());
    if open_now {
        let _ = tx.send(AppMsg::Open(None));
    }
    let tray = Tray { tx, worker: worker.clone(), cfg: cfg.clone(), status: worker.status(),
        slot: slot.clone(),
        last_refresh: None,
        icons: [16, 22, 24, 32, 48, 64]
            .into_iter()
            .map(|s| Icon { width: s as i32, height: s as i32, data: crate::icon::argb(s) })
            .collect(),
    };
    // At login the top bar may not be ready yet: wait for it instead of giving up.
    match tray.assume_sni_available(at_login).spawn() {
        Ok(h) => {
            h.update(|t| t.status = t.worker.status());
            let _ = handle.set(h);
            eprintln!("tray: icon added to the top bar");
        }
        Err(e) if at_login => {
            eprintln!("tray: could not add a top-bar icon ({e})");
            return;
        }
        Err(e) => {
            // No AppIndicator support (extension off?): fall back to a plain window.
            eprintln!("tray: could not add a top-bar icon ({e}); opening the window instead");
            ui::open_panel(&cfg, &worker, &rx, &slot, None, &|| {});
            return;
        }
    }

    while let Ok(msg) = rx.recv() {
        match msg {
            AppMsg::Open(anchor) => {
                eprintln!("panel: open");
                // After a Devices-page edit, ask the top bar to fetch the menu again.
                let refresh_menu = || {
                    if let Some(h) = handle.get() {
                        h.update(|_| {});
                    }
                };
                if ui::open_panel(&cfg, &worker, &rx, &slot, anchor, &refresh_menu) == Exit::Quit {
                    break;
                }
                eprintln!("panel: closed");
            }
            AppMsg::Quit => break,
        }
    }
    if let Some(h) = handle.get() {
        h.shutdown().wait();
    }
}
