//! A single thread owns the monitor connection. The UI and tray send it
//! commands and read back a shared `Status`.

use super::{
    Display, MODE_HDR, POWER_OFF, POWER_ON, VCP_BRIGHTNESS, VCP_INPUT_SOURCE, VCP_MUTE,
    VCP_PICTURE_MODE, VCP_POWER, VCP_VOLUME, detect,
};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug)]
pub enum Cmd {
    /// Re-detect the monitor and read all values.
    Refresh,
    SetBrightness(u16),
    /// Add to brightness (scroll wheel on the Ubuntu top-bar icon).
    #[cfg_attr(windows, allow(dead_code))]
    NudgeBrightness(i16),
    SetInput(u16),
    SetVolume(u16),
    SetMuted(bool),
    /// Turn the monitor's screen on (true) or off (false).
    SetPower(bool),
    /// Switch the picture mode (`MODE_USER` or `MODE_HDR`).
    SetMode(u16),
    /// Read which inputs the monitor has (once; for the Devices page).
    LoadInputChoices,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Conn {
    #[default]
    Searching,
    Connected,
    NotFound,
}

#[derive(Clone, Debug, Default)]
pub struct Status {
    pub conn: Conn,
    pub name: String,
    pub brightness: Option<u16>,
    pub brightness_max: u16,
    pub input: Option<u16>,
    pub volume: Option<u16>,
    pub volume_max: u16,
    pub muted: Option<bool>,
    pub power_on: Option<bool>,
    /// Picture mode code, if the monitor reports one (see `VCP_PICTURE_MODE`).
    pub mode: Option<u16>,
    /// The monitor's own input codes, once `LoadInputChoices` has read them.
    pub input_choices: Option<Vec<u16>>,
    pub busy: bool,
    pub error: Option<String>,
}

impl Status {
    pub fn percent(value: Option<u16>, max: u16) -> Option<u16> {
        value.map(|v| (v as u32 * 100 / max.max(1) as u32) as u16)
    }

    pub fn is_hdr(&self) -> bool {
        self.mode == Some(MODE_HDR)
    }

    /// In HDR the backlight is fixed at full, and changing brightness would
    /// throw the monitor out of HDR, so brightness controls are locked.
    pub fn brightness_locked(&self) -> bool {
        self.is_hdr()
    }

    /// Controls other than the power button only make sense while the screen is on.
    pub fn screen_usable(&self) -> bool {
        self.conn == Conn::Connected && self.power_on != Some(false)
    }
}

/// Brightness and volume are written at most this often. The monitor saves
/// these settings to its own memory chip, which allows a limited number of
/// writes, so a slider drag shouldn't send dozens of them. The final value is
/// always written.
const LEVEL_WRITE_INTERVAL: Duration = Duration::from_millis(250);

#[derive(Clone)]
pub struct Worker {
    tx: Sender<Cmd>,
    status: Arc<Mutex<Status>>,
    /// Commands sent but not yet applied; `Status::busy` is "this is above zero".
    pending: Arc<AtomicUsize>,
}

type Listener = Box<dyn Fn(&Status) + Send>;

impl Worker {
    /// `on_change` runs on the worker thread after every status change.
    pub fn spawn(on_change: impl Fn(&Status) + Send + 'static) -> Self {
        let (tx, rx) = mpsc::channel();
        let status = Arc::new(Mutex::new(Status {
            brightness_max: 100,
            volume_max: 100,
            ..Default::default()
        }));
        let pending = Arc::new(AtomicUsize::new(0));
        let (shared, shared_pending) = (status.clone(), pending.clone());
        let listener: Listener = Box::new(on_change);
        thread::Builder::new()
            .name("ddc-worker".into())
            .spawn(move || run(rx, shared, shared_pending, listener))
            .expect("spawn ddc worker");
        let worker = Self { tx, status, pending };
        worker.send(Cmd::Refresh);
        worker
    }

    pub fn send(&self, cmd: Cmd) {
        self.pending.fetch_add(1, Ordering::SeqCst);
        if self.tx.send(cmd).is_err() {
            self.pending.fetch_sub(1, Ordering::SeqCst);
        }
    }

    pub fn status(&self) -> Status {
        let mut s = self.status.lock().map(|s| s.clone()).unwrap_or_default();
        s.busy = self.pending.load(Ordering::SeqCst) > 0;
        s
    }
}

fn debug_enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("SABS_MC_DEBUG").is_some())
}

macro_rules! debug {
    ($($arg:tt)*) => {
        if debug_enabled() {
            eprintln!($($arg)*);
        }
    };
}

/// Everything queued at once, merged so only the latest value of each setting is written.
#[derive(Default)]
struct Batch {
    refresh: bool,
    brightness: Option<u16>,
    nudge: i32,
    input: Option<u16>,
    volume: Option<u16>,
    muted: Option<bool>,
    power: Option<bool>,
    mode: Option<u16>,
    load_choices: bool,
}

impl Batch {
    fn is_level(cmd: &Cmd) -> bool {
        matches!(cmd, Cmd::SetBrightness(_) | Cmd::NudgeBrightness(_) | Cmd::SetVolume(_))
    }

    fn add(&mut self, cmd: Cmd) {
        match cmd {
            Cmd::Refresh => self.refresh = true,
            Cmd::SetBrightness(v) => {
                self.brightness = Some(v);
                self.nudge = 0;
            }
            Cmd::NudgeBrightness(d) => self.nudge += d as i32,
            Cmd::SetInput(code) => self.input = Some(code),
            Cmd::SetVolume(v) => self.volume = Some(v),
            Cmd::SetMuted(m) => self.muted = Some(m),
            Cmd::SetPower(p) => self.power = Some(p),
            Cmd::SetMode(m) => self.mode = Some(m),
            Cmd::LoadInputChoices => self.load_choices = true,
        }
    }
}

fn run(rx: Receiver<Cmd>, status: Arc<Mutex<Status>>, pending: Arc<AtomicUsize>, on_change: Listener) {
    let mut display: Option<Display> = None;
    let mut last_level_write: Option<Instant> = None;

    while let Ok(first) = rx.recv() {
        // Too soon after the last brightness/volume write: wait out the rest of
        // the interval. Whatever arrives meanwhile is merged below, so only the
        // latest value gets written.
        if Batch::is_level(&first) {
            if let Some(wait) = last_level_write.and_then(|t| LEVEL_WRITE_INTERVAL.checked_sub(t.elapsed())) {
                thread::sleep(wait);
            }
        }
        let mut batch = Batch::default();
        let mut count = 0;
        for cmd in std::iter::once(first).chain(rx.try_iter()) {
            batch.add(cmd);
            count += 1;
        }

        let mut snapshot = status.lock().map(|s| s.clone()).unwrap_or_default();
        snapshot.error = None;

        if batch.refresh || display.is_none() {
            display = connect(&mut snapshot);
        }

        if let Some(d) = display.as_mut() {
            if let Err(e) = apply(d, &mut snapshot, &batch) {
                // The monitor may have been unplugged or switched off: try once more from scratch.
                eprintln!("ddc: command failed ({e}); reconnecting");
                display = connect(&mut snapshot);
                if let Some(d) = display.as_mut() {
                    if let Err(e) = apply(d, &mut snapshot, &batch) {
                        snapshot.error = Some(e.to_string());
                    }
                }
            }
        }

        if batch.load_choices && snapshot.input_choices.is_none() {
            if let Some(d) = display.as_mut() {
                let codes = d.input_codes();
                debug!("ddc: monitor inputs {codes:02x?}");
                // An empty list means it couldn't be read; the page then offers common ports.
                snapshot.input_choices = Some(codes);
            }
        }

        if batch.brightness.is_some() || batch.nudge != 0 || batch.volume.is_some() {
            last_level_write = Some(Instant::now());
        }
        if let Ok(mut s) = status.lock() {
            *s = snapshot.clone();
        }
        // Only now count these commands as done, so the panel keeps showing the
        // value being dragged instead of briefly snapping back to an older one.
        let left = pending.fetch_sub(count, Ordering::SeqCst).saturating_sub(count);
        snapshot.busy = left > 0;
        on_change(&snapshot);
    }
}

fn connect(snapshot: &mut Status) -> Option<Display> {
    // Right after an input switch the monitor ignores DDC/CI for 1-3 seconds
    // while it locks onto the new signal, so keep trying for a while.
    let mut found = Vec::new();
    for attempt in 0..8 {
        found = detect();
        if !found.is_empty() {
            break;
        }
        if attempt == 0 {
            snapshot.conn = Conn::Searching;
        }
        thread::sleep(Duration::from_millis(600));
    }
    if found.is_empty() {
        *snapshot = Status { conn: Conn::NotFound, brightness_max: 100, volume_max: 100, ..Default::default() };
        return None;
    }
    let mut d = found.remove(0);
    eprintln!("ddc: using {} at {}", d.name, d.location);
    snapshot.conn = Conn::Connected;
    snapshot.name = d.name.clone();
    match d.get_vcp(VCP_BRIGHTNESS) {
        Ok(v) => {
            snapshot.brightness = Some(v.current);
            snapshot.brightness_max = v.max.max(1);
        }
        Err(e) => snapshot.error = Some(format!("brightness: {e}")),
    }
    // Some monitors put flags in the high byte of these; the value is the low byte.
    match d.get_vcp(VCP_INPUT_SOURCE) {
        Ok(v) => snapshot.input = Some(v.current & 0xFF),
        Err(e) => eprintln!("ddc: reading input failed: {e}"),
    }
    match d.get_vcp(VCP_VOLUME) {
        Ok(v) => {
            snapshot.volume = Some(v.current);
            snapshot.volume_max = v.max.max(1);
        }
        Err(e) => eprintln!("ddc: reading volume failed: {e}"),
    }
    match d.get_vcp(VCP_MUTE) {
        Ok(v) => snapshot.muted = Some(v.current & 0xFF == 1),
        Err(e) => eprintln!("ddc: reading mute failed: {e}"),
    }
    match d.get_vcp(VCP_POWER) {
        Ok(v) => snapshot.power_on = Some(v.current & 0xFF == POWER_ON),
        Err(e) => eprintln!("ddc: reading power failed: {e}"),
    }
    match d.get_vcp(VCP_PICTURE_MODE) {
        Ok(v) => snapshot.mode = Some(v.current & 0xFF),
        // Not every monitor has this Acer setting; the mode controls then stay hidden.
        Err(e) => debug!("ddc: reading picture mode failed: {e}"),
    }
    Some(d)
}

fn apply(d: &mut Display, snapshot: &mut Status, batch: &Batch) -> std::io::Result<()> {
    // Turn on first so the other settings land on a running monitor; turn off last.
    if batch.power == Some(true) {
        d.set_vcp(VCP_POWER, POWER_ON)?;
        snapshot.power_on = Some(true);
    }

    if let Some(mode) = batch.mode.filter(|m| snapshot.mode != Some(*m)) {
        debug!("ddc: write picture mode {mode:#04x}");
        d.set_vcp(VCP_PICTURE_MODE, mode)?;
        snapshot.mode = Some(mode);
        // The mode brings its own brightness (full in HDR, your saved level in
        // User). Give the monitor a moment, then read what it settled on.
        thread::sleep(Duration::from_millis(1500));
        if let Ok(v) = d.get_vcp(VCP_BRIGHTNESS) {
            snapshot.brightness = Some(v.current);
        }
    }

    let max = snapshot.brightness_max.max(1);
    let target = match (batch.brightness, batch.nudge) {
        (Some(v), _) => Some(v.min(max)),
        (None, 0) => None,
        (None, n) => {
            let current = snapshot.brightness.unwrap_or(max / 2) as i32;
            Some((current + n).clamp(0, max as i32) as u16)
        }
    };
    let target = target.filter(|_| {
        let locked = snapshot.brightness_locked();
        if locked {
            debug!("ddc: brightness change ignored in HDR (it would switch the monitor to User)");
        }
        !locked
    });
    if let Some(v) = target {
        debug!("ddc: write brightness {v}");
        d.set_vcp(VCP_BRIGHTNESS, v)?;
        snapshot.brightness = Some(v);
    }
    if let Some(v) = batch.volume {
        let v = v.min(snapshot.volume_max.max(1));
        debug!("ddc: write volume {v}");
        d.set_vcp(VCP_VOLUME, v)?;
        snapshot.volume = Some(v);
    }
    if let Some(m) = batch.muted {
        d.set_vcp(VCP_MUTE, if m { 1 } else { 2 })?;
        snapshot.muted = Some(m);
    }
    if let Some(code) = batch.input {
        d.set_vcp(VCP_INPUT_SOURCE, code)?;
        snapshot.input = Some(code);
    }

    if batch.power == Some(false) {
        d.set_vcp(VCP_POWER, POWER_OFF)?;
        snapshot.power_on = Some(false);
    }
    Ok(())
}
