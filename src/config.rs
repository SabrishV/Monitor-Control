//! The devices plugged into the monitor: a name for each and the monitor input
//! it's connected to.
//!
//! Defaults match the current setup (HDMI 1 = G15, HDMI 2 = Latitude). The
//! Devices page in the panel edits them and saves `sabs-monitor-control.conf`
//! next to the executable, so each laptop keeps its own list:
//!
//! ```text
//! monitor = My Acer           # optional; blank uses the monitor's own name
//! # name, DDC/CI input code (VCP 0x60)
//! input1 = G15, 0x11
//! input2 = Latitude, 0x12
//! ```
//!
//! The older `name, port label, code` lines are still read; the port label is
//! now worked out from the code.

use std::io;
use std::path::PathBuf;
use std::sync::{Arc, RwLock};

/// Shared between the tray and the panel; the Devices page edits it in place.
pub type SharedConfig = Arc<RwLock<Config>>;

/// Names are short labels on a button; commas would break the file format.
pub const MAX_NAME_LEN: usize = 24;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Input {
    /// Big label on the button, e.g. "G15".
    pub name: String,
    /// Value written to VCP 0x60 (Input Source).
    pub code: u16,
}

impl Input {
    /// Small label under the name, e.g. "HDMI 1".
    pub fn port(&self) -> String {
        port_name(self.code)
    }

    /// The name to show; a blank name falls back to the port.
    pub fn label(&self) -> String {
        let name = self.name.trim();
        if name.is_empty() { self.port() } else { name.to_owned() }
    }
}

/// Friendly name for a standard MCCS input code.
pub fn port_name(code: u16) -> String {
    match code {
        0x01 => "VGA 1".into(),
        0x02 => "VGA 2".into(),
        0x03 => "DVI 1".into(),
        0x04 => "DVI 2".into(),
        0x0F => "DisplayPort 1".into(),
        0x10 => "DisplayPort 2".into(),
        0x11 => "HDMI 1".into(),
        0x12 => "HDMI 2".into(),
        0x13 => "HDMI 3".into(),
        0x1B => "USB-C".into(),
        other => format!("Input {other:#04x}"),
    }
}

/// A shorter port name for the small label on a device button ("DP 1").
pub fn port_short(code: u16) -> String {
    match code {
        0x0F => "DP 1".into(),
        0x10 => "DP 2".into(),
        other => port_name(other),
    }
}

/// Inputs offered when the monitor's own list can't be read.
pub const COMMON_INPUTS: [u16; 4] = [0x11, 0x12, 0x0F, 0x10];

/// Keeps names to one short line with no commas.
pub fn clean_name(name: &str) -> String {
    name.chars().filter(|c| *c != ',' && !c.is_control()).take(MAX_NAME_LEN).collect()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Config {
    /// Your name for the monitor; empty means use the one it reports (e.g. "VG270 X1").
    pub monitor_name: String,
    pub inputs: Vec<Input>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            monitor_name: String::new(),
            inputs: vec![
                Input { name: "G15".into(), code: 0x11 },
                Input { name: "Latitude".into(), code: 0x12 },
            ],
        }
    }
}

impl Config {
    pub fn path() -> Option<PathBuf> {
        let exe = std::env::current_exe().ok()?;
        Some(exe.with_file_name("sabs-monitor-control.conf"))
    }

    pub fn load() -> Self {
        Self::path()
            .and_then(|path| std::fs::read_to_string(path).ok())
            .map(|text| Self::parse(&text))
            .unwrap_or_default()
    }

    fn parse(text: &str) -> Self {
        let mut cfg = Self::default();
        let mut inputs: Vec<(usize, Input)> = Vec::new();
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some((key, value)) = line.split_once('=') else { continue };
            let key = key.trim();
            if key == "monitor" {
                cfg.monitor_name = clean_name(value.trim());
                continue;
            }
            let Some(index) = key.strip_prefix("input").and_then(|n| n.parse::<usize>().ok()) else {
                eprintln!("config: ignoring unknown key {key:?}");
                continue;
            };
            let parts: Vec<&str> = value.split(',').map(str::trim).collect();
            // "name, code", or the older "name, port label, code".
            let (name, code) = match parts.as_slice() {
                [name, code] | [name, _, code] => (*name, *code),
                _ => {
                    eprintln!("config: {key} needs 'name, code'");
                    continue;
                }
            };
            let Some(code) = parse_code(code) else {
                eprintln!("config: {key} has an invalid code {code:?}");
                continue;
            };
            inputs.push((index, Input { name: clean_name(name), code }));
        }
        if !inputs.is_empty() {
            inputs.sort_by_key(|(i, _)| *i);
            cfg.inputs = inputs.into_iter().map(|(_, input)| input).collect();
        }
        cfg
    }

    pub fn save(&self) -> io::Result<()> {
        let path = Self::path().ok_or_else(|| io::Error::other("can't find the app's folder"))?;
        std::fs::write(path, self.to_text())
    }

    fn to_text(&self) -> String {
        let mut text = String::from(
            "# Sab's Monitor Control devices: name, DDC/CI input code (VCP 0x60).\n\
             # Edited from the panel's Devices page.\n",
        );
        let monitor = clean_name(self.monitor_name.trim());
        if !monitor.is_empty() {
            text += &format!("monitor = {monitor}\n");
        }
        for (i, input) in self.inputs.iter().enumerate() {
            text += &format!("input{} = {}, {:#04x}\n", i + 1, clean_name(&input.name), input.code);
        }
        text
    }

    /// The monitor's name to show: yours if set, otherwise the one it reports.
    pub fn monitor_label(&self, detected: &str) -> String {
        let name = self.monitor_name.trim();
        if name.is_empty() { detected.to_owned() } else { name.to_owned() }
    }

    /// Find an input by "1"/"2" (button number), by name, or by a raw code like "0x11" / "17".
    pub fn resolve_input(&self, arg: &str) -> Option<u16> {
        if let Ok(n) = arg.parse::<usize>() {
            if (1..=self.inputs.len()).contains(&n) {
                return Some(self.inputs[n - 1].code);
            }
        }
        if let Some(input) = self.inputs.iter().find(|i| i.label().eq_ignore_ascii_case(arg)) {
            return Some(input.code);
        }
        parse_code(arg)
    }
}

fn parse_code(s: &str) -> Option<u16> {
    let s = s.trim();
    match s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        Some(hex) => u16::from_str_radix(hex, 16).ok(),
        None => s.parse().ok(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saves_and_reads_back() {
        let cfg = Config {
            monitor_name: "Desk Acer".into(),
            inputs: vec![
                Input { name: "Gaming rig".into(), code: 0x11 },
                Input { name: "Work laptop".into(), code: 0x12 },
                Input { name: String::new(), code: 0x0F },
            ],
        };
        assert_eq!(Config::parse(&cfg.to_text()), cfg);
    }

    #[test]
    fn reads_the_older_three_part_lines() {
        let cfg = Config::parse("input1 = G15, HDMI 1, 0x11\ninput2 = Latitude, HDMI 2, 0x12\n");
        assert_eq!(cfg, Config::default());
    }

    #[test]
    fn blank_names_fall_back() {
        let cfg = Config::parse("input1 = , 0x0f\n");
        assert_eq!(cfg.inputs[0].label(), "DisplayPort 1");
        assert_eq!(cfg.monitor_label("VG270 X1"), "VG270 X1");
        assert_eq!(clean_name("a,b\nc"), "abc");
    }
}
