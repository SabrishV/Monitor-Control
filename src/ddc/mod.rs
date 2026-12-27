//! DDC/CI access to external monitors, plus a worker thread that owns the
//! connection so the UI never blocks on the (slow) I2C bus.

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
use linux as platform;

#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows as platform;

mod worker;
#[cfg_attr(windows, allow(unused_imports))]
pub use worker::{Cmd, Conn, Status, Worker};

use std::io;

pub const VCP_BRIGHTNESS: u8 = 0x10;
pub const VCP_INPUT_SOURCE: u8 = 0x60;
/// Volume of the monitor's own speakers (not the laptop's system volume).
pub const VCP_VOLUME: u8 = 0x62;
/// Low byte: 1 = mute the monitor's speakers, 2 = unmute.
pub const VCP_MUTE: u8 = 0x8D;
/// 1 = on, 4 = off (DDC/CI keeps working, so 1 turns it back on).
pub const VCP_POWER: u8 = 0xD6;
pub const POWER_ON: u16 = 0x01;
pub const POWER_OFF: u16 = 0x04;
/// Acer-specific picture mode (vendor code E2), mapped on the VG270 X1:
/// 0x00 = User, 0x0B = HDR. Any brightness change while in HDR makes the
/// monitor drop back to User, so the app doesn't send one in HDR.
pub const VCP_PICTURE_MODE: u8 = 0xE2;
pub const MODE_USER: u16 = 0x00;
pub const MODE_HDR: u16 = 0x0B;

#[derive(Clone, Copy, Debug)]
pub struct VcpValue {
    pub current: u16,
    pub max: u16,
}

/// One external monitor that answers DDC/CI.
pub struct Display {
    pub name: String,
    /// Where it was found: an I2C bus on Linux, a GDI device on Windows.
    pub location: String,
    handle: platform::Handle,
}

impl Display {
    pub fn get_vcp(&mut self, code: u8) -> io::Result<VcpValue> {
        self.handle.get_vcp(code)
    }

    pub fn set_vcp(&mut self, code: u8, value: u16) -> io::Result<()> {
        self.handle.set_vcp(code, value)
    }

    /// The input codes the monitor says it has (VCP 0x60's list in its
    /// capability string). Takes a second or two; empty if it can't be read.
    pub fn input_codes(&mut self) -> Vec<u16> {
        match self.handle.capabilities() {
            Ok(caps) => parse_input_codes(&caps),
            Err(e) => {
                eprintln!("ddc: reading capabilities failed: {e}");
                Vec::new()
            }
        }
    }
}

/// Pulls the input list out of a capability string: the values listed after
/// `60` at the top level of its `vcp(...)` section, e.g. `60(0F 11 12)`.
pub fn parse_input_codes(caps: &str) -> Vec<u16> {
    let caps = caps.to_ascii_lowercase();
    let Some(start) = caps.find("vcp(") else { return Vec::new() };
    let vcp = &caps[start + 4..];
    let bytes = vcp.as_bytes();
    let mut depth = 0usize;
    for i in 0..bytes.len() {
        let starts_token = i == 0 || matches!(bytes[i - 1], b' ' | b'(' | b')');
        if depth == 0 && starts_token && vcp[i..].starts_with("60(") {
            let list = &vcp[i + 3..];
            let end = list.find(')').unwrap_or(list.len());
            return list[..end]
                .split_whitespace()
                .filter_map(|t| u16::from_str_radix(t, 16).ok())
                .collect();
        }
        match bytes[i] {
            b'(' => depth += 1,
            b')' if depth == 0 => break,
            b')' => depth -= 1,
            _ => {}
        }
    }
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::parse_input_codes;

    #[test]
    fn finds_inputs_in_capabilities() {
        let caps = "(prot(monitor)type(LCD)model(XV270 X1)cmds(01 02 03 07 0C E3 F3)vcp(04 10 12 14(05 06 08 0B) 16 18 1A 59 5A 5B 5C 5D 5E 60(0F 11 12) 62 6C 6E 70 8D 9B 9C 9D 9E 9F A0 D6 E0(00 04 05) E1(00 01 02) E2(00 01 02 03 05 06 07 0B 20 21 22) E3 E4 E5 E7(00 01 02) E8(00 01 02 03 04))mswhql(1)asset_eep(40)mccs_ver(2.2))";
        assert_eq!(parse_input_codes(caps), vec![0x0F, 0x11, 0x12]);
    }

    #[test]
    fn ignores_values_that_only_look_like_60() {
        assert_eq!(parse_input_codes("vcp(14(60 61) 10)"), Vec::<u16>::new());
        assert_eq!(parse_input_codes("no vcp section"), Vec::<u16>::new());
    }
}

/// Every connected external monitor that responds to a brightness read.
/// Laptop panels never speak DDC/CI, so they are skipped automatically.
pub fn detect() -> Vec<Display> {
    platform::detect()
}
