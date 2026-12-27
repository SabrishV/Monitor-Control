//! The control panel: screen power, picture mode, brightness, monitor speakers,
//! inputs and the Start at login preference, plus a Devices page for naming the
//! devices and picking which monitor input each one uses.

use crate::config::{COMMON_INPUTS, Input, MAX_NAME_LEN, SharedConfig, clean_name, port_name, port_short};
use crate::ddc::{Cmd, Conn, MODE_HDR, MODE_USER, Status, Worker};
use crate::{APP_ID, APP_NAME, VERSION, autostart};
use eframe::egui::{
    self, Align, Color32, CornerRadius, FontId, Layout, MouseWheelUnit, Painter, Pos2, Rect,
    RichText, Sense, Shape, Stroke, StrokeKind, TextFormat, TextStyle, Vec2, pos2, text::LayoutJob,
    vec2,
};
use std::cell::Cell;
use std::f32::consts::PI;
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex};

pub const WIDTH: f32 = 320.0;
const ACCENT: Color32 = Color32::from_rgb(37, 99, 235);

/// Messages from the tray to the main thread.
#[derive(Clone, Copy, Debug)]
pub enum AppMsg {
    /// Show the panel. On Windows this carries the tray icon's screen rectangle.
    Open(Option<Anchor>),
    Quit,
}

/// Tray icon rectangle in physical pixels, used to place the flyout above it.
#[derive(Clone, Copy, Debug, Default)]
#[allow(dead_code)] // only the Windows flyout reads it
pub struct Anchor {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Exit {
    Closed,
    /// Closed because the user clicked somewhere else (Windows flyout behaviour).
    ClosedByBlur,
    Quit,
}

/// Lets other threads wake the panel when the monitor status changes.
pub type CtxSlot = Arc<Mutex<Option<egui::Context>>>;

pub fn request_repaint(slot: &CtxSlot) {
    if let Ok(guard) = slot.lock() {
        if let Some(ctx) = guard.as_ref() {
            ctx.request_repaint();
        }
    }
}

/// Opens the panel and blocks until it is closed. `on_devices_changed` runs
/// after the Devices page saves, so the tray menu can follow.
pub fn open_panel(
    cfg: &SharedConfig,
    worker: &Worker,
    rx: &Receiver<AppMsg>,
    slot: &CtxSlot,
    anchor: Option<Anchor>,
    on_devices_changed: &dyn Fn(),
) -> Exit {
    let exit = Cell::new(Exit::Closed);
    let icon = egui::IconData { rgba: crate::icon::rgba(64), width: 64, height: 64 };

    let mut viewport = egui::ViewportBuilder::default()
        .with_title(APP_NAME)
        .with_app_id(APP_ID)
        .with_inner_size([WIDTH, 430.0])
        .with_resizable(false)
        .with_maximize_button(false)
        .with_icon(Arc::new(icon));
    if cfg!(windows) {
        viewport = viewport
            .with_decorations(false)
            .with_always_on_top()
            .with_taskbar(false)
            .with_active(true);
    }
    #[allow(unused_mut)]
    let mut options = eframe::NativeOptions { viewport, centered: !cfg!(windows), ..Default::default() };

    // On Ubuntu, open the panel through XWayland when it's available. GNOME then
    // draws its native title bar (only minimize + close for a fixed-size window)
    // and honours the window resizing itself to fit its content. The event loop
    // is created once and reused, so this only matters the first time.
    #[cfg(target_os = "linux")]
    if std::env::var_os("DISPLAY").is_some() {
        use winit::platform::x11::EventLoopBuilderExtX11;
        options.event_loop_builder = Some(Box::new(|builder| {
            builder.with_x11();
        }));
    }

    let result = eframe::run_native(
        APP_ID,
        options,
        Box::new(|cc| {
            setup_style(&cc.egui_ctx);
            if let Ok(mut s) = slot.lock() {
                *s = Some(cc.egui_ctx.clone());
            }
            worker.send(Cmd::Refresh);
            Ok(Box::new(Panel::new(cc, cfg, worker.clone(), rx, &exit, anchor, on_devices_changed)))
        }),
    );
    if let Ok(mut s) = slot.lock() {
        *s = None;
    }
    if let Err(e) = result {
        eprintln!("panel: {e}");
    }
    exit.get()
}

fn setup_style(ctx: &egui::Context) {
    ctx.all_styles_mut(|style| {
        style.spacing.item_spacing = vec2(8.0, 8.0);
        style.spacing.button_padding = vec2(10.0, 8.0);
        style.spacing.slider_rail_height = 6.0;
        style.spacing.interact_size.y = 22.0;
        style.text_styles.insert(TextStyle::Body, FontId::proportional(14.0));
        style.text_styles.insert(TextStyle::Button, FontId::proportional(14.0));
        style.text_styles.insert(TextStyle::Small, FontId::proportional(11.5));
        let v = &mut style.visuals;
        v.selection.bg_fill = ACCENT;
        v.selection.stroke = Stroke::new(1.0, Color32::WHITE);
        v.slider_trailing_fill = true;
        for w in [
            &mut v.widgets.noninteractive,
            &mut v.widgets.inactive,
            &mut v.widgets.hovered,
            &mut v.widgets.active,
            &mut v.widgets.open,
        ] {
            w.corner_radius = CornerRadius::same(8);
        }
    });
}

/// Percent per mouse-wheel notch over a slider (same as the Ubuntu top-bar icon).
const SCROLL_STEP_PERCENT: f32 = 5.0;
/// egui reports wheel notches in lines; a "point" delta of this size is about one notch.
const POINTS_PER_NOTCH: f32 = 40.0;

/// A 0..max slider that remembers what it last sent to the monitor.
#[derive(Default)]
struct Level {
    value: f32,
    last_sent: Option<u16>,
    /// Partial wheel notches (touchpads scroll in small steps).
    scroll: f32,
}

impl Level {
    /// Follow the monitor's value unless the user is busy changing it.
    fn sync(&mut self, actual: Option<u16>, st: &Status, dragging: bool) {
        if !dragging && !st.busy {
            if let Some(v) = actual {
                self.value = v as f32;
            }
        }
    }

    /// Draws the slider in the remaining width; returns a value to send, if any.
    /// `disabled_tip` explains, on hover, why a disabled slider can't move.
    fn slider(&mut self, ui: &mut egui::Ui, max: f32, enabled: bool, disabled_tip: Option<&str>) -> Option<u16> {
        ui.spacing_mut().slider_width = ui.available_width();
        let slider = egui::Slider::new(&mut self.value, 0.0..=max).show_value(false).step_by(1.0);
        let mut response = ui.add_enabled(enabled, slider);
        if let Some(tip) = disabled_tip {
            response = response.on_disabled_hover_text(tip);
        }
        let mut changed = response.changed();
        if enabled && response.hovered() {
            // Count real wheel notches from the raw events. (egui's smoothed scroll
            // value spreads one notch over several frames, which used to move the
            // slider several steps per notch.)
            self.scroll += ui.input(|i| {
                i.events
                    .iter()
                    .filter_map(|e| match e {
                        egui::Event::MouseWheel { unit, delta, .. } => Some(match unit {
                            MouseWheelUnit::Line => delta.y,
                            MouseWheelUnit::Page => delta.y * 3.0,
                            MouseWheelUnit::Point => delta.y / POINTS_PER_NOTCH,
                        }),
                        _ => None,
                    })
                    .sum::<f32>()
            });
            let notches = self.scroll.trunc();
            if notches != 0.0 {
                self.scroll -= notches;
                let step = max * SCROLL_STEP_PERCENT / 100.0;
                self.value = (self.value + notches * step).round().clamp(0.0, max);
                changed = true;
            }
        } else {
            self.scroll = 0.0;
        }
        let v = self.value.round() as u16;
        (changed && self.last_sent != Some(v)).then(|| {
            self.last_sent = Some(v);
            v
        })
    }

    fn percent(&self, max: f32) -> f32 {
        (self.value / max * 100.0).round()
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum View {
    Controls,
    Devices,
}

struct Panel<'a> {
    cfg: &'a SharedConfig,
    on_devices_changed: &'a dyn Fn(),
    view: View,
    /// The Devices page's working copies; saved on every change.
    draft: Vec<Input>,
    draft_monitor: String,
    asked_for_inputs: bool,
    worker: Worker,
    rx: &'a Receiver<AppMsg>,
    exit: &'a Cell<Exit>,
    icon: egui::TextureHandle,
    brightness: Level,
    volume: Level,
    start_at_login: bool,
    notice: Option<String>,
    was_focused: bool,
    #[cfg(windows)]
    flyout: crate::tray_windows::Flyout,
}

impl<'a> Panel<'a> {
    fn new(
        cc: &eframe::CreationContext<'_>,
        cfg: &'a SharedConfig,
        worker: Worker,
        rx: &'a Receiver<AppMsg>,
        exit: &'a Cell<Exit>,
        anchor: Option<Anchor>,
        on_devices_changed: &'a dyn Fn(),
    ) -> Self {
        let image = egui::ColorImage::from_rgba_unmultiplied([64, 64], &crate::icon::rgba(64));
        let icon = cc.egui_ctx.load_texture("app-icon", image, egui::TextureOptions::LINEAR);
        let st = worker.status();
        #[cfg(not(windows))]
        let _ = anchor;
        // Debugging aid: SABS_MC_PAGE=devices opens straight on the Devices page.
        let start_on_devices = std::env::var("SABS_MC_PAGE").is_ok_and(|p| p == "devices");
        let mut panel = Self {
            cfg,
            on_devices_changed,
            view: View::Controls,
            draft: Vec::new(),
            draft_monitor: String::new(),
            asked_for_inputs: false,
            worker,
            rx,
            exit,
            icon,
            brightness: Level { value: st.brightness.unwrap_or(0) as f32, ..Default::default() },
            volume: Level { value: st.volume.unwrap_or(0) as f32, ..Default::default() },
            start_at_login: autostart::is_enabled(),
            notice: None,
            was_focused: false,
            #[cfg(windows)]
            flyout: crate::tray_windows::Flyout::new(cc, anchor),
        };
        if start_on_devices {
            panel.open_devices(&st);
        }
        panel
    }

    fn devices(&self) -> Vec<Input> {
        self.cfg.read().map(|c| c.inputs.clone()).unwrap_or_default()
    }

    /// Your name for the monitor if set, otherwise the one it reports.
    fn monitor_name(&self, st: &Status) -> String {
        self.cfg.read().map(|c| c.monitor_label(&st.name)).unwrap_or_else(|_| st.name.clone())
    }

    fn close(&self, ctx: &egui::Context, why: Exit) {
        self.exit.set(why);
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }

    fn header(&mut self, ui: &mut egui::Ui, st: &Status) {
        ui.horizontal(|ui| {
            // The app icon, swapped for a spinner while the monitor is being read or
            // written. (In its own slot, so it doesn't take room from the name.)
            let icon_size = vec2(32.0, 32.0);
            if st.busy || st.conn == Conn::Searching {
                ui.add_sized(icon_size, egui::Spinner::new().size(18.0));
            } else {
                ui.add(egui::Image::new((self.icon.id(), icon_size)));
            }
            // Keep room on the right for the buttons, so a long name never runs
            // underneath them.
            let gap = ui.spacing().item_spacing.x;
            let buttons = match st.conn {
                Conn::Connected => 2.0 * (32.0 + gap), // power and gear
                Conn::NotFound => {
                    let font = TextStyle::Button.resolve(ui.style());
                    let retry = ui.fonts_mut(|f| f.layout_no_wrap("Retry".into(), font, Color32::PLACEHOLDER));
                    32.0 + gap + retry.size().x + 2.0 * ui.spacing().button_padding.x + gap
                }
                Conn::Searching => 32.0 + gap, // gear
            };
            let text_width = (ui.available_width() - buttons).max(40.0);
            ui.vertical(|ui| {
                ui.set_max_width(text_width);
                ui.spacing_mut().item_spacing.y = 2.0;
                let (title, subtitle) = match st.conn {
                    Conn::Searching => ("Looking for monitor…".to_owned(), String::new()),
                    Conn::NotFound => {
                        ("Monitor not found".to_owned(), "Is it on and is DDC/CI enabled?".to_owned())
                    }
                    Conn::Connected if st.power_on == Some(false) => {
                        (self.monitor_name(st), "Screen is off".to_owned())
                    }
                    Conn::Connected => {
                        let showing = st
                            .input
                            .and_then(|c| self.devices().into_iter().find(|i| i.code == c))
                            .map(|i| format!("Showing {} ({})", i.label(), i.port()))
                            .unwrap_or_else(|| "Connected".to_owned());
                        (self.monitor_name(st), showing)
                    }
                };
                // Too long to fit: cut short with "…" (hovering shows the full text).
                ui.add(egui::Label::new(RichText::new(title).strong().size(16.0)).truncate());
                if !subtitle.is_empty() {
                    ui.add(egui::Label::new(RichText::new(subtitle).small().weak()).truncate());
                }
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if st.conn == Conn::Connected {
                    let off = st.power_on == Some(false);
                    let tip = if off { "Turn the screen back on" } else { "Turn the screen off" };
                    let response = icon_button(ui, vec2(32.0, 32.0), off, paint_power).on_hover_text(tip);
                    if response.clicked() {
                        self.worker.send(Cmd::SetPower(off));
                    }
                }
                let on_devices = self.view == View::Devices;
                let tip = if on_devices { "Back to the controls" } else { "Devices" };
                if icon_button(ui, vec2(32.0, 32.0), on_devices, paint_gear).on_hover_text(tip).clicked() {
                    if on_devices {
                        self.view = View::Controls;
                    } else {
                        self.open_devices(st);
                    }
                }
                if st.conn == Conn::NotFound && ui.button("Retry").clicked() {
                    self.worker.send(Cmd::Refresh);
                }
            });
        });
    }

    /// The User / HDR switch. Hidden on monitors that don't report a picture mode.
    fn mode_row(&mut self, ui: &mut egui::Ui, st: &Status, usable: bool) {
        let Some(mode) = st.mode else { return };
        let options = [
            (MODE_USER, "User", "Your own picture settings"),
            (MODE_HDR, "HDR", "Full brightness and boosted contrast. Brightness is locked while it's on."),
        ];
        egui::Frame::new()
            .fill(ui.visuals().widgets.inactive.weak_bg_fill)
            .corner_radius(CornerRadius::same(10))
            .inner_margin(3)
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.x = 3.0;
                ui.columns(options.len(), |cols| {
                    for (col, (code, label, tip)) in cols.iter_mut().zip(options) {
                        let selected = mode == code;
                        // Unselected halves stay flat (framed only on hover); the selected
                        // one keeps its accent fill. Spacers on both sides centre the label.
                        let button = egui::Button::new((egui::Atom::grow(), label, egui::Atom::grow()))
                            .selected(selected)
                            .frame_when_inactive(selected)
                            .min_size(vec2(col.available_width(), 26.0));
                        if col.add_enabled(usable, button).on_hover_text(tip).clicked() && !selected {
                            self.worker.send(Cmd::SetMode(code));
                        }
                    }
                });
            });
        if mode != MODE_USER && mode != MODE_HDR {
            ui.label(RichText::new("The monitor is in another picture mode").small().weak());
        }
        ui.add_space(4.0);
    }

    fn brightness_row(&mut self, ui: &mut egui::Ui, st: &Status, usable: bool) {
        let max = st.brightness_max.max(1) as f32;
        let locked = st.brightness_locked();
        ui.horizontal(|ui| {
            ui.label("Brightness");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(RichText::new(format!("{}%", self.brightness.percent(max))).strong());
            });
        });
        let tip = locked.then_some("Locked at full brightness in HDR. Switch to User to change it.");
        if let Some(v) = self.brightness.slider(ui, max, usable && !locked, tip) {
            self.worker.send(Cmd::SetBrightness(v));
        }
    }

    fn speakers_row(&mut self, ui: &mut egui::Ui, st: &Status, usable: bool) {
        let max = st.volume_max.max(1) as f32;
        let muted = st.muted == Some(true);
        ui.horizontal(|ui| {
            ui.label("Speakers");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let text = if muted { "Muted".to_owned() } else { format!("{}%", self.volume.percent(max)) };
                ui.label(RichText::new(text).strong());
            });
        });
        ui.horizontal(|ui| {
            let tip = if muted { "Unmute the monitor's speakers" } else { "Mute the monitor's speakers" };
            let response = ui
                .add_enabled_ui(usable && st.muted.is_some(), |ui| {
                    icon_button(ui, vec2(34.0, 26.0), muted, |p, r, c| paint_speaker(p, r, c, muted))
                })
                .inner
                .on_hover_text(tip);
            if response.clicked() {
                self.worker.send(Cmd::SetMuted(!muted));
            }
            if let Some(v) = self.volume.slider(ui, max, usable && st.volume.is_some(), None) {
                self.worker.send(Cmd::SetVolume(v));
                if muted {
                    self.worker.send(Cmd::SetMuted(false));
                }
            }
        });
    }

    fn inputs_row(&mut self, ui: &mut egui::Ui, st: &Status, usable: bool) {
        ui.label("Input");
        let devices = self.devices();
        // Up to three buttons per row.
        for row in devices.chunks(3) {
            // Three to a row leaves less room: slightly smaller text and padding.
            let three = row.len() >= 3;
            let (name_size, port_size, pad_x) = if three { (13.5, 10.5, 5.0) } else { (15.0, 11.5, 10.0) };
            let gap = ui.spacing().item_spacing.x;
            let col_width = (ui.available_width() - gap * (row.len() as f32 - 1.0)) / row.len() as f32;
            let jobs: Vec<LayoutJob> = row
                .iter()
                .map(|input| {
                    let mut job = LayoutJob::default();
                    job.halign = Align::Center;
                    job.wrap.max_width = col_width - 2.0 * pad_x;
                    let fmt = |size: f32| TextFormat {
                        font_id: FontId::proportional(size),
                        color: Color32::PLACEHOLDER,
                        ..Default::default()
                    };
                    job.append(&format!("{}\n", input.label()), 0.0, fmt(name_size));
                    job.append(&port_short(input.code), 0.0, fmt(port_size));
                    job
                })
                .collect();
            // Every button in the row gets the height of the tallest label, so a long
            // name that wraps doesn't leave the row uneven.
            let tallest = jobs
                .iter()
                .map(|job| ui.ctx().fonts_mut(|f| f.layout_job(job.clone())).size().y)
                .fold(0.0f32, f32::max);
            let height = (tallest + 16.0).max(52.0);
            ui.columns(row.len(), |cols| {
                for ((col, input), job) in cols.iter_mut().zip(row).zip(jobs) {
                    col.spacing_mut().button_padding.x = pad_x;
                    let selected = st.conn == Conn::Connected && st.input == Some(input.code);
                    let button = egui::Button::new((egui::Atom::grow(), job, egui::Atom::grow()))
                        .selected(selected)
                        .min_size(vec2(col.available_width(), height));
                    let tip = format!("{} on {}", input.label(), input.port());
                    if col.add_enabled(usable, button).on_hover_text(tip).clicked() && !selected {
                        self.worker.send(Cmd::SetInput(input.code));
                    }
                }
            });
        }
    }

    fn open_devices(&mut self, st: &Status) {
        self.draft = self.devices();
        self.draft_monitor = self.cfg.read().map(|c| c.monitor_name.clone()).unwrap_or_default();
        self.view = View::Devices;
        if std::env::var_os("SABS_MC_DEBUG").is_some() {
            eprintln!("panel: devices page (conn {:?}, inputs {:?})", st.conn, st.input_choices);
        }
    }

    fn save_devices(&mut self) {
        let result = match self.cfg.write() {
            Ok(mut cfg) => {
                cfg.monitor_name = self.draft_monitor.clone();
                cfg.inputs = self.draft.clone();
                cfg.save()
            }
            Err(_) => Err(std::io::Error::other("settings are locked")),
        };
        self.notice = result.err().map(|e| format!("Couldn't save devices: {e}"));
        (self.on_devices_changed)();
    }

    /// Name each device and pick the monitor input it's plugged into.
    fn devices_page(&mut self, ui: &mut egui::Ui, st: &Status) {
        let back = egui::Button::new(RichText::new("‹  Monitor and devices").strong().size(15.0)).frame(false);
        if ui.add(back).on_hover_text("Back to the controls").clicked() {
            self.view = View::Controls;
        }
        ui.label(RichText::new("Names and inputs are saved on this computer only.").small().weak());
        ui.add_space(6.0);

        let mut changed = false;

        // The monitor itself, on top.
        ui.label(RichText::new("Monitor").strong());
        ui.horizontal(|ui| {
            // Blank means "use the name the monitor reports", shown as the hint.
            let hint = if st.name.is_empty() { "Monitor".to_owned() } else { st.name.clone() };
            let field = egui::TextEdit::singleline(&mut self.draft_monitor)
                .hint_text(hint)
                .char_limit(MAX_NAME_LEN)
                .desired_width(ui.available_width());
            if ui.add(field).on_hover_text("Leave blank to use the monitor's own name").changed() {
                self.draft_monitor = clean_name(&self.draft_monitor);
                changed = true;
            }
        });
        ui.add_space(8.0);

        // The devices plugged into it, below.
        ui.label(RichText::new("Devices").strong());

        // Ask for the monitor's input list once it's connected. (Asking only when the
        // page opened missed it if the monitor was still connecting.)
        if st.input_choices.is_none() && st.conn == Conn::Connected && !self.asked_for_inputs {
            self.asked_for_inputs = true;
            self.worker.send(Cmd::LoadInputChoices);
        }

        // The monitor's own inputs once read; common ones until then (or if it can't say).
        let choices: Vec<u16> = match &st.input_choices {
            Some(codes) if !codes.is_empty() => codes.clone(),
            _ => COMMON_INPUTS.to_vec(),
        };
        let mut remove = None;
        let count = self.draft.len();
        // Fixed widths for the input picker and the remove button, so every row
        // lines up; the name field gets the rest.
        const PORT_WIDTH: f32 = 100.0;
        const REMOVE_SIZE: f32 = 26.0;
        for (i, device) in self.draft.iter_mut().enumerate() {
            ui.horizontal(|ui| {
                let gap = ui.spacing().item_spacing.x;
                let name_width = ui.available_width() - PORT_WIDTH - REMOVE_SIZE - 2.0 * gap;
                let name = egui::TextEdit::singleline(&mut device.name)
                    .hint_text(port_name(device.code))
                    .char_limit(MAX_NAME_LEN)
                    .desired_width(name_width);
                if ui.add(name).changed() {
                    device.name = clean_name(&device.name);
                    changed = true;
                }
                let mut options = choices.clone();
                if !options.contains(&device.code) {
                    options.push(device.code);
                }
                // The short name ("DP 1") keeps the picker the same width on every
                // row; the list itself shows the full names.
                egui::ComboBox::from_id_salt(("device-input", i))
                    .width(PORT_WIDTH)
                    .selected_text(port_short(device.code))
                    .show_ui(ui, |ui| {
                        for code in options {
                            changed |= ui.selectable_value(&mut device.code, code, port_name(code)).changed();
                        }
                    });
                let response = ui
                    .add_enabled_ui(count > 1, |ui| {
                        icon_button(ui, Vec2::splat(REMOVE_SIZE), false, paint_cross)
                    })
                    .inner
                    .on_hover_text("Remove this device")
                    .on_disabled_hover_text("Keep at least one device");
                if response.clicked() {
                    remove = Some(i);
                }
            });
        }
        if let Some(i) = remove {
            self.draft.remove(i);
            changed = true;
        }

        let used: Vec<u16> = self.draft.iter().map(|d| d.code).collect();
        if used.iter().enumerate().any(|(i, c)| used[..i].contains(c)) {
            ui.label(
                RichText::new("Two devices use the same input.").small().color(ui.visuals().warn_fg_color),
            );
        }
        ui.add_space(2.0);
        let unused = choices.iter().copied().find(|c| !used.contains(c));
        let add = ui
            .add_enabled(unused.is_some(), egui::Button::new("+  Add device"))
            .on_disabled_hover_text("Every input on the monitor already has a device");
        if add.clicked() {
            if let Some(code) = unused {
                self.draft.push(Input { name: String::new(), code });
                changed = true;
            }
        }
        if st.input_choices.is_none() && st.conn == Conn::Connected {
            ui.horizontal(|ui| {
                ui.add(egui::Spinner::new().size(12.0));
                ui.label(RichText::new("Reading the monitor's inputs…").small().weak());
            });
        }
        if changed {
            self.save_devices();
        }
    }

    fn footer(&mut self, ui: &mut egui::Ui, st: &Status) {
        if let Some(msg) = st.error.as_ref().or(self.notice.as_ref()) {
            ui.label(RichText::new(msg).small().color(ui.visuals().warn_fg_color));
        }
        ui.separator();
        let mut on = self.start_at_login;
        if ui.checkbox(&mut on, "Start at login").changed() {
            match autostart::set_enabled(on) {
                Ok(()) => {
                    self.start_at_login = on;
                    self.notice = None;
                }
                Err(e) => self.notice = Some(format!("Couldn't change the login setting: {e}")),
            }
        }
        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("{APP_NAME} · v{VERSION}")).small().weak());
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let quit = egui::Button::new(RichText::new("Quit").small()).frame(false);
                if ui.add(quit).on_hover_text("Close the tray app").clicked() {
                    self.close(ui.ctx(), Exit::Quit);
                }
            });
        });
    }
}

impl eframe::App for Panel<'_> {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        while let Ok(msg) = self.rx.try_recv() {
            match msg {
                // Tray clicked while open: a flyout toggles closed, a window comes to the front.
                AppMsg::Open(_) if cfg!(windows) => self.close(ctx, Exit::Closed),
                AppMsg::Open(_) => {
                    // It may be minimized: restore it, then bring it to the front.
                    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                }
                AppMsg::Quit => self.close(ctx, Exit::Quit),
            }
        }
        if cfg!(windows) {
            match ctx.input(|i| i.viewport().focused) {
                Some(true) => self.was_focused = true,
                Some(false) if self.was_focused => self.close(ctx, Exit::ClosedByBlur),
                _ => {}
            }
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            // Esc leaves the Devices page first, then closes the panel.
            if self.view == View::Devices {
                self.view = View::Controls;
            } else {
                self.close(ctx, Exit::Closed);
            }
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let st = self.worker.status();
        let usable = st.screen_usable();
        let dragging = ui.ctx().dragged_id().is_some();
        self.brightness.sync(st.brightness, &st, dragging);
        self.volume.sync(st.volume, &st, dragging);

        let frame = egui::Frame::new()
            .fill(ui.visuals().panel_fill)
            .stroke(if cfg!(windows) { ui.visuals().window_stroke } else { Stroke::NONE })
            .inner_margin(18)
            .show(ui, |ui| {
                ui.set_width(WIDTH - 36.0);
                self.header(ui, &st);
                ui.add_space(12.0);
                match self.view {
                    View::Controls => {
                        self.mode_row(ui, &st, usable);
                        self.brightness_row(ui, &st, usable);
                        ui.add_space(8.0);
                        self.speakers_row(ui, &st, usable);
                        ui.add_space(12.0);
                        self.inputs_row(ui, &st, usable);
                    }
                    View::Devices => self.devices_page(ui, &st),
                }
                ui.add_space(6.0);
                self.footer(ui, &st);
            });

        // Shrink or grow the window to fit the content exactly.
        let wanted = frame.response.rect.height().ceil();
        let current = ui.ctx().input(|i| i.viewport().inner_rect.map(|r| r.height()));
        if let Some(current) = current {
            if (current - wanted).abs() > 1.0 {
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::InnerSize(vec2(WIDTH, wanted)));
            }
        }

        #[cfg(windows)]
        self.flyout.place(_frame);
    }
}

/// A square-ish button with a painted icon; `selected` gives it the accent fill.
fn icon_button(
    ui: &mut egui::Ui,
    size: Vec2,
    selected: bool,
    paint: impl FnOnce(&Painter, Rect, Color32),
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    if ui.is_rect_visible(rect) {
        let visuals = ui.style().interact_selectable(&response, selected);
        ui.painter().rect(rect, CornerRadius::same(8), visuals.weak_bg_fill, visuals.bg_stroke, StrokeKind::Inside);
        let inner = Rect::from_center_size(rect.center(), Vec2::splat(size.y.min(size.x) * 0.56));
        paint(ui.painter(), inner, visuals.fg_stroke.color);
    }
    response
}

fn arc(painter: &Painter, center: Pos2, radius: f32, from: f32, to: f32, stroke: Stroke) {
    let steps = 16;
    let points = (0..=steps)
        .map(|i| {
            let t = from + (to - from) * i as f32 / steps as f32;
            center + vec2(t.cos(), t.sin()) * radius
        })
        .collect();
    painter.add(Shape::line(points, stroke));
}

fn paint_gear(painter: &Painter, r: Rect, color: Color32) {
    let c = r.center();
    let radius = r.width().min(r.height()) * 0.5;
    painter.circle_stroke(c, radius * 0.6, Stroke::new(1.8, color));
    painter.circle_stroke(c, radius * 0.2, Stroke::new(1.6, color));
    for k in 0..8 {
        let a = k as f32 * PI / 4.0;
        let dir = vec2(a.cos(), a.sin());
        painter.line_segment([c + dir * radius * 0.6, c + dir * radius * 0.98], Stroke::new(2.6, color));
    }
}

fn paint_cross(painter: &Painter, r: Rect, color: Color32) {
    let r = r.shrink(r.width() * 0.18);
    let stroke = Stroke::new(1.6, color);
    painter.line_segment([r.left_top(), r.right_bottom()], stroke);
    painter.line_segment([r.left_bottom(), r.right_top()], stroke);
}

fn paint_power(painter: &Painter, r: Rect, color: Color32) {
    let stroke = Stroke::new(1.8, color);
    let c = r.center();
    let radius = r.width().min(r.height()) * 0.46;
    // Ring with a gap at the top (angles grow clockwise because y points down).
    arc(painter, c, radius, -PI / 2.0 + 0.62, 3.0 * PI / 2.0 - 0.62, stroke);
    painter.line_segment([c - vec2(0.0, radius * 1.12), c - vec2(0.0, radius * 0.12)], stroke);
}

fn paint_speaker(painter: &Painter, r: Rect, color: Color32, muted: bool) {
    let (l, cy, w, h) = (r.left(), r.center().y, r.width(), r.height());
    let body = vec![
        pos2(l, cy - 0.17 * h),
        pos2(l + 0.24 * w, cy - 0.17 * h),
        pos2(l + 0.52 * w, cy - 0.42 * h),
        pos2(l + 0.52 * w, cy + 0.42 * h),
        pos2(l + 0.24 * w, cy + 0.17 * h),
        pos2(l, cy + 0.17 * h),
    ];
    painter.add(Shape::convex_polygon(body, color, Stroke::NONE));
    let stroke = Stroke::new(1.6, color);
    if muted {
        let (x0, x1, y0, y1) = (l + 0.68 * w, l + 1.0 * w, cy - 0.16 * h, cy + 0.16 * h);
        painter.line_segment([pos2(x0, y0), pos2(x1, y1)], stroke);
        painter.line_segment([pos2(x0, y1), pos2(x1, y0)], stroke);
    } else {
        for radius in [0.24 * w, 0.44 * w] {
            arc(painter, pos2(l + 0.56 * w, cy), radius, -0.85, 0.85, stroke);
        }
    }
}
