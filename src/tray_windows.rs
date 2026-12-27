//! Windows 11: a notification-area (tray) icon. Left click opens a flyout above
//! the icon; right click shows a dark menu with the same options as Ubuntu's
//! top-bar menu, with checkmarks for the current input, brightness and mute.

use crate::config::{Config, Input, SharedConfig};
use crate::ddc::{Cmd, Conn, MODE_HDR, MODE_USER, Status, Worker};
use crate::ui::{self, Anchor, AppMsg, CtxSlot, Exit};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::cell::RefCell;
use std::ptr::{null, null_mut};
use std::sync::Mutex;
use std::sync::mpsc::{self, TryRecvError};
use std::time::{Duration, Instant};
use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};

use windows_sys::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError, HWND, RECT};
use windows_sys::Win32::Graphics::Dwm::{
    DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmSetWindowAttribute,
};
use windows_sys::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole};
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetMessageW, GetWindowRect, HWND_TOPMOST, MSG, SPI_GETWORKAREA, SWP_NOSIZE,
    SetForegroundWindow, SetWindowPos, SystemParametersInfoW, TranslateMessage,
};

const BRIGHTNESS_STEPS: [u16; 5] = [10, 25, 50, 75, 100];

/// Lets `--probe` etc. print to the terminal they were started from
/// (the exe is a GUI app, so it has no console of its own).
pub fn attach_console() {
    // SAFETY: no preconditions.
    unsafe { AttachConsole(ATTACH_PARENT_PROCESS) };
}

fn single_instance() -> bool {
    let name: Vec<u16> = "Local\\SabsMonitorControlTray\0".encode_utf16().collect();
    // SAFETY: valid null-terminated name; the handle is kept for the life of the process.
    unsafe {
        let handle = CreateMutexW(null(), 0, name.as_ptr());
        !handle.is_null() && GetLastError() != ERROR_ALREADY_EXISTS
    }
}

/// Makes this app's popup menus dark regardless of the Windows theme.
///
/// Uses uxtheme's SetPreferredAppMode (ordinal 135, mode 2 = ForceDark) and
/// FlushMenuThemes (ordinal 136). They're undocumented but have been stable since
/// Windows 10 1903 and are what other apps use for dark tray menus. If they're
/// missing, menus simply stay light.
fn force_dark_menus() {
    type SetPreferredAppMode = unsafe extern "system" fn(i32) -> i32;
    type FlushMenuThemes = unsafe extern "system" fn();
    let name: Vec<u16> = "uxtheme.dll\0".encode_utf16().collect();
    // SAFETY: looking up functions by ordinal in a system DLL; each is only called
    // if found, with the signature it has had since Windows 10 1903.
    unsafe {
        let lib = LoadLibraryW(name.as_ptr());
        if lib.is_null() {
            return;
        }
        if let Some(f) = GetProcAddress(lib, 135usize as *const u8) {
            std::mem::transmute::<_, SetPreferredAppMode>(f)(2);
        }
        if let Some(f) = GetProcAddress(lib, 136usize as *const u8) {
            std::mem::transmute::<_, FlushMenuThemes>(f)();
        }
    }
}

/// What a menu entry does when clicked. Each entry's menu id is `Action::id`,
/// so entries added later (new devices) need no lookup table.
#[derive(Clone, Copy)]
enum Action {
    Open,
    Quit,
    Input(u16),
    /// Brightness preset, in percent.
    Brightness(u16),
    ToggleHdr,
    ToggleMute,
    TogglePower,
}

impl Action {
    fn id(self) -> String {
        match self {
            Action::Open => "open".into(),
            Action::Quit => "quit".into(),
            Action::Input(code) => format!("input:{code}"),
            Action::Brightness(pct) => format!("brightness:{pct}"),
            Action::ToggleHdr => "hdr".into(),
            Action::ToggleMute => "mute".into(),
            Action::TogglePower => "screen".into(),
        }
    }

    fn from_id(id: &str) -> Option<Self> {
        Some(match id {
            "open" => Action::Open,
            "quit" => Action::Quit,
            "hdr" => Action::ToggleHdr,
            "mute" => Action::ToggleMute,
            "screen" => Action::TogglePower,
            _ => {
                if let Some(code) = id.strip_prefix("input:") {
                    Action::Input(code.parse().ok()?)
                } else {
                    Action::Brightness(id.strip_prefix("brightness:")?.parse().ok()?)
                }
            }
        })
    }
}

/// Where the device entries start: after the header, Open controls and a separator.
const DEVICES_AT: usize = 3;

/// The right-click menu's entries, kept on the UI thread so their labels and
/// checkmarks can be brought up to date right before the menu opens.
struct TrayMenu {
    menu: Menu,
    header: MenuItem,
    inputs: Vec<(CheckMenuItem, u16)>,
    /// The device list the entries above were made from.
    built_from: Vec<Input>,
    brightness: Submenu,
    steps: Vec<(CheckMenuItem, u16)>,
    hdr: CheckMenuItem,
    mute: CheckMenuItem,
    screen: MenuItem,
}

thread_local! {
    static MENU: RefCell<Option<(TrayMenu, Worker, SharedConfig)>> = const { RefCell::new(None) };
}

fn device_item(input: &Input) -> CheckMenuItem {
    let text = format!("{}  ({})", input.label(), input.port());
    CheckMenuItem::with_id(Action::Input(input.code).id(), text, true, false, None)
}

impl TrayMenu {
    fn build(cfg: &Config) -> Self {
        let menu = Menu::new();
        let header = MenuItem::new("Looking for monitor…", false, None);
        let open = MenuItem::with_id(Action::Open.id(), "Open controls", true, None);
        let inputs: Vec<(CheckMenuItem, u16)> = cfg.inputs.iter().map(|i| (device_item(i), i.code)).collect();

        let brightness = Submenu::new("Brightness", true);
        let steps: Vec<(CheckMenuItem, u16)> = BRIGHTNESS_STEPS
            .iter()
            .map(|&p| {
                let item = CheckMenuItem::with_id(Action::Brightness(p).id(), format!("{p}%"), true, false, None);
                let _ = brightness.append(&item);
                (item, p)
            })
            .collect();

        let hdr = CheckMenuItem::with_id(Action::ToggleHdr.id(), "HDR mode", true, false, None);
        let mute = CheckMenuItem::with_id(Action::ToggleMute.id(), "Mute monitor speakers", true, false, None);
        let screen = MenuItem::with_id(Action::TogglePower.id(), "Turn screen off", true, None);
        let quit = MenuItem::with_id(Action::Quit.id(), "Quit", true, None);

        let _ = menu.append(&header);
        let _ = menu.append(&open);
        let _ = menu.append(&PredefinedMenuItem::separator());
        for (item, _) in &inputs {
            let _ = menu.append(item);
        }
        let _ = menu.append(&PredefinedMenuItem::separator());
        let _ = menu.append(&brightness);
        let _ = menu.append(&hdr);
        let _ = menu.append(&mute);
        let _ = menu.append(&screen);
        let _ = menu.append(&PredefinedMenuItem::separator());
        let _ = menu.append(&quit);

        Self { menu, header, inputs, built_from: cfg.inputs.clone(), brightness, steps, hdr, mute, screen }
    }

    fn sync(&mut self, st: &Status, cfg: &Config) {
        // Devices were added, removed or renamed on the Devices page: rebuild their entries.
        if cfg.inputs != self.built_from {
            for (item, _) in self.inputs.drain(..) {
                let _ = self.menu.remove(&item);
            }
            for (i, input) in cfg.inputs.iter().enumerate() {
                let item = device_item(input);
                let _ = self.menu.insert(&item, DEVICES_AT + i);
                self.inputs.push((item, input.code));
            }
            self.built_from = cfg.inputs.clone();
        }

        let connected = st.conn == Conn::Connected;
        let usable = st.screen_usable();
        self.header.set_text(match st.conn {
            Conn::Connected => cfg.monitor_label(&st.name),
            Conn::NotFound => "Monitor not found".into(),
            Conn::Searching => "Looking for monitor…".into(),
        });
        for (item, code) in &self.inputs {
            item.set_enabled(usable);
            item.set_checked(connected && st.input == Some(*code));
        }
        let pct = Status::percent(st.brightness, st.brightness_max);
        self.brightness.set_text(match pct {
            Some(p) if st.is_hdr() => format!("Brightness  {p}% (HDR)"),
            Some(p) => format!("Brightness  {p}%"),
            None => "Brightness".into(),
        });
        // Locked in HDR: a brightness change would switch the monitor back to User.
        self.brightness.set_enabled(usable && !st.brightness_locked());
        // The monitor doesn't report a picture mode: leave the item greyed out.
        self.hdr.set_enabled(usable && st.mode.is_some());
        self.hdr.set_checked(st.is_hdr());
        for (item, step) in &self.steps {
            item.set_checked(pct == Some(*step));
        }
        self.mute.set_enabled(usable && st.muted.is_some());
        self.mute.set_checked(st.muted == Some(true));
        self.screen.set_enabled(connected);
        self.screen.set_text(if st.power_on == Some(false) { "Turn screen on" } else { "Turn screen off" });
    }
}

pub fn run(cfg: SharedConfig, open_now: bool) {
    if !single_instance() {
        return;
    }
    // Physical pixels everywhere, so the tray rectangle and work area agree.
    // SAFETY: no preconditions; fails harmlessly if already set.
    unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    force_dark_menus();

    let slot: CtxSlot = Default::default();
    let worker = Worker::spawn({
        let slot = slot.clone();
        move |_| ui::request_repaint(&slot)
    });
    let (tx, rx) = mpsc::channel();
    if open_now {
        let _ = tx.send(AppMsg::Open(None));
    }

    let tray_menu = {
        let c = cfg.read().map(|c| c.clone()).unwrap_or_default();
        let mut m = TrayMenu::build(&c);
        m.sync(&worker.status(), &c);
        m
    };
    let menu = tray_menu.menu.clone();
    MENU.with(|m| *m.borrow_mut() = Some((tray_menu, worker.clone(), cfg.clone())));

    let icon = Icon::from_rgba(crate::icon::rgba(32), 32, 32).expect("tray icon");
    let _tray = TrayIconBuilder::new()
        .with_icon(icon)
        .with_tooltip(crate::APP_NAME)
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(false)
        .build()
        .expect("create tray icon");

    TrayIconEvent::set_event_handler(Some({
        let tx = tx.clone();
        let slot = slot.clone();
        let worker = worker.clone();
        let last_refresh: Mutex<Option<Instant>> = Mutex::new(None);
        move |event| match event {
            TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, rect, .. } => {
                let anchor = Anchor {
                    x: rect.position.x,
                    y: rect.position.y,
                    w: rect.size.width as f64,
                    h: rect.size.height as f64,
                };
                let _ = tx.send(AppMsg::Open(Some(anchor)));
                ui::request_repaint(&slot);
            }
            // Runs on this (the UI) thread just before the menu opens.
            TrayIconEvent::Click { button: MouseButton::Right, button_state: MouseButtonState::Up, .. } => {
                MENU.with(|m| {
                    if let Some((menu, worker, cfg)) = &mut *m.borrow_mut() {
                        if let Ok(c) = cfg.read() {
                            menu.sync(&worker.status(), &c);
                        }
                    }
                });
            }
            // Pointer moved onto the icon: re-read the monitor so a menu opened a
            // moment later shows changes made from the other laptop.
            TrayIconEvent::Enter { .. } => {
                if let Ok(mut last) = last_refresh.lock() {
                    if last.is_none_or(|t| t.elapsed() > Duration::from_secs(3)) {
                        *last = Some(Instant::now());
                        worker.send(Cmd::Refresh);
                    }
                }
            }
            _ => {}
        }
    }));

    MenuEvent::set_event_handler(Some({
        let tx = tx.clone();
        let slot = slot.clone();
        let worker = worker.clone();
        std::sync::Arc::new(move |event: MenuEvent| {
            let Some(action) = Action::from_id(&event.id.0) else { return };
            let st = worker.status();
            match action {
                Action::Open => {
                    let _ = tx.send(AppMsg::Open(None));
                }
                Action::Quit => {
                    let _ = tx.send(AppMsg::Quit);
                }
                Action::Input(code) => worker.send(Cmd::SetInput(code)),
                Action::Brightness(pct) => {
                    let max = st.brightness_max.max(1) as u32;
                    worker.send(Cmd::SetBrightness((pct as u32 * max / 100) as u16));
                }
                Action::ToggleHdr => {
                    worker.send(Cmd::SetMode(if st.is_hdr() { MODE_USER } else { MODE_HDR }))
                }
                Action::ToggleMute => worker.send(Cmd::SetMuted(st.muted != Some(true))),
                Action::TogglePower => worker.send(Cmd::SetPower(st.power_on == Some(false))),
            }
            ui::request_repaint(&slot);
        })
    }));

    let mut closed_by_blur_at: Option<Instant> = None;
    loop {
        match rx.try_recv() {
            Ok(AppMsg::Open(anchor)) => {
                // Clicking the tray icon while the flyout is open first takes focus away
                // (closing it), then delivers the click: treat that as "toggle closed".
                if closed_by_blur_at.take().is_some_and(|t| t.elapsed() < Duration::from_millis(400)) {
                    continue;
                }
                // The menu catches up with Devices-page edits the next time it opens.
                match ui::open_panel(&cfg, &worker, &rx, &slot, anchor, &|| {}) {
                    Exit::Quit => break,
                    Exit::ClosedByBlur => closed_by_blur_at = Some(Instant::now()),
                    Exit::Closed => {}
                }
            }
            Ok(AppMsg::Quit) | Err(TryRecvError::Disconnected) => break,
            Err(TryRecvError::Empty) => {
                // Nothing to do: wait for the next window message (tray clicks arrive this way).
                let mut msg = MSG::default();
                // SAFETY: standard message pump on this thread.
                unsafe {
                    if GetMessageW(&mut msg, null_mut(), 0, 0) <= 0 {
                        break;
                    }
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
        }
    }
    MENU.with(|m| *m.borrow_mut() = None);
}

/// Places the borderless panel just above the tray icon, like Windows' own flyouts.
pub struct Flyout {
    hwnd: HWND,
    anchor: Option<Anchor>,
    placed_size: (i32, i32),
    focus_tries: u8,
}

impl Flyout {
    pub fn new(cc: &eframe::CreationContext<'_>, anchor: Option<Anchor>) -> Self {
        let hwnd = match cc.window_handle().map(|h| h.as_raw()) {
            Ok(RawWindowHandle::Win32(h)) => h.hwnd.get() as HWND,
            _ => null_mut(),
        };
        if !hwnd.is_null() {
            let pref = DWMWCP_ROUND;
            // SAFETY: valid HWND; attribute value is a 4-byte enum.
            unsafe {
                DwmSetWindowAttribute(
                    hwnd,
                    DWMWA_WINDOW_CORNER_PREFERENCE as u32,
                    &pref as *const _ as *const core::ffi::c_void,
                    std::mem::size_of_val(&pref) as u32,
                );
            }
        }
        Self { hwnd, anchor, placed_size: (0, 0), focus_tries: 0 }
    }

    pub fn place(&mut self, _frame: &eframe::Frame) {
        if self.hwnd.is_null() {
            return;
        }
        // SAFETY: valid HWND owned by this thread; out-pointers to locals.
        unsafe {
            let mut win = RECT::default();
            let mut work = RECT::default();
            if GetWindowRect(self.hwnd, &mut win) == 0
                || SystemParametersInfoW(SPI_GETWORKAREA, 0, &mut work as *mut RECT as *mut _, 0) == 0
            {
                return;
            }
            let size = (win.right - win.left, win.bottom - win.top);
            if size != self.placed_size {
                let (w, h) = size;
                let margin = 12;
                let (center_x, taskbar_on_top) = match self.anchor {
                    Some(a) => ((a.x + a.w / 2.0) as i32, (a.y as i32) < work.top),
                    None => (work.right - margin - w / 2, false),
                };
                let x = (center_x - w / 2).clamp(work.left + margin, (work.right - w - margin).max(work.left));
                let y = if taskbar_on_top { work.top + margin } else { work.bottom - h - margin };
                SetWindowPos(self.hwnd, HWND_TOPMOST, x, y, 0, 0, SWP_NOSIZE);
                self.placed_size = size;
            }
            if self.focus_tries < 3 {
                SetForegroundWindow(self.hwnd);
                self.focus_tries += 1;
            }
        }
    }
}
