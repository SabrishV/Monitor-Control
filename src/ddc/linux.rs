//! DDC/CI over /dev/i2c-N (the I2C bus that runs inside the HDMI/DP cable).
//!
//! Needs read/write access to the bus. Installing Ubuntu's `ddcutil` package
//! adds a udev rule that grants this to the logged-in user.

use super::{Display, VcpValue};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::fd::AsRawFd;
use std::path::Path;
use std::thread::sleep;
use std::sync::Mutex;
use std::time::{Duration, Instant};

const I2C_SLAVE: libc::Ioctl = 0x0703;
const DDC_ADDR: libc::c_int = 0x37;
/// Host address used in checksums for packets we send (0x6E = 0x37 << 1).
const DEST_ADDR: u8 = 0x6E;
/// Virtual host address used in checksums for replies.
const REPLY_ADDR: u8 = 0x50;

/// DDC/CI asks for a pause after each reply or write before the next request;
/// without it the monitor can answer an earlier question instead.
const GAP: Duration = Duration::from_millis(50);

/// The next request may not start before this moment. Shared by every
/// connection so a reconnect right after a command still waits.
static READY_AT: Mutex<Option<Instant>> = Mutex::new(None);

fn mark_busy() {
    if let Ok(mut t) = READY_AT.lock() {
        *t = Some(Instant::now() + GAP);
    }
}

fn wait_until_ready() {
    let ready = READY_AT.lock().ok().and_then(|t| *t);
    if let Some(wait) = ready.and_then(|t| t.checked_duration_since(Instant::now())) {
        sleep(wait);
    }
}

pub struct Handle {
    file: File,
}

impl Handle {
    fn open(dev: &Path) -> io::Result<Self> {
        let file = OpenOptions::new().read(true).write(true).open(dev)?;
        // SAFETY: plain ioctl on an fd we own; I2C_SLAVE takes the address by value.
        if unsafe { libc::ioctl(file.as_raw_fd(), I2C_SLAVE, DDC_ADDR) } < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self { file })
    }

    pub fn get_vcp(&mut self, code: u8) -> io::Result<VcpValue> {
        let mut last_err = io::Error::other("no reply");
        for attempt in 0..5u64 {
            if attempt > 0 {
                // Back off a little more each time, like ddcutil does.
                sleep(Duration::from_millis(50 * attempt));
            }
            match self.try_get_vcp(code) {
                Ok(v) => return Ok(v),
                Err(e) => {
                    if std::env::var_os("SABS_MC_DEBUG").is_some() {
                        eprintln!("ddc: read {code:#04x} attempt {} failed: {e}", attempt + 1);
                    }
                    last_err = e;
                }
            }
        }
        Err(last_err)
    }

    fn try_get_vcp(&mut self, code: u8) -> io::Result<VcpValue> {
        let mut req = [0x51, 0x82, 0x01, code, 0];
        req[4] = checksum(DEST_ADDR, &req[..4]);
        wait_until_ready();
        let sent = self.file.write_all(&req);
        mark_busy();
        sent?;
        // The monitor needs ~40 ms before the reply is ready.
        sleep(Duration::from_millis(45));

        let mut reply = [0u8; 11];
        let read = self.file.read_exact(&mut reply);
        mark_busy();
        read?;

        let len = (reply[1] & 0x7F) as usize;
        if reply[1] & 0x80 == 0 {
            return Err(io::Error::other("malformed reply"));
        }
        if len == 0 {
            return Err(io::Error::other("monitor busy (null reply)"));
        }
        if len != 8 || reply[2] != 0x02 || reply[4] != code {
            return Err(io::Error::other(format!("unexpected reply {reply:02x?}")));
        }
        if checksum(REPLY_ADDR, &reply[..10]) != reply[10] {
            return Err(io::Error::other("bad checksum"));
        }
        if reply[3] != 0 {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                format!("VCP {code:#04x} not supported"),
            ));
        }
        Ok(VcpValue {
            max: u16::from_be_bytes([reply[6], reply[7]]),
            current: u16::from_be_bytes([reply[8], reply[9]]),
        })
    }

    /// The monitor's capability string, e.g. `(prot(monitor)…vcp(… 60(0F 11 12) …)…)`.
    /// It comes in pieces of up to 32 bytes; an empty piece marks the end.
    pub fn capabilities(&mut self) -> io::Result<String> {
        let mut data = Vec::new();
        while data.len() < 4096 {
            let offset = data.len() as u16;
            let mut piece = Err(io::Error::other("no reply"));
            for attempt in 0..5u64 {
                if attempt > 0 {
                    sleep(Duration::from_millis(50 * attempt));
                }
                piece = self.try_capabilities_piece(offset);
                if piece.is_ok() {
                    break;
                }
            }
            let piece = piece?;
            if piece.is_empty() {
                break;
            }
            data.extend(piece);
        }
        while data.last() == Some(&0) {
            data.pop();
        }
        Ok(String::from_utf8_lossy(&data).into_owned())
    }

    fn try_capabilities_piece(&mut self, offset: u16) -> io::Result<Vec<u8>> {
        let [hi, lo] = offset.to_be_bytes();
        let mut req = [0x51, 0x83, 0xF3, hi, lo, 0];
        req[5] = checksum(DEST_ADDR, &req[..5]);
        wait_until_ready();
        let sent = self.file.write_all(&req);
        mark_busy();
        sent?;
        sleep(Duration::from_millis(50));

        // Source, length, 0xE3, offset (2), up to 32 data bytes, checksum.
        let mut reply = [0u8; 38];
        let read = self.file.read_exact(&mut reply);
        mark_busy();
        read?;

        let len = (reply[1] & 0x7F) as usize;
        if reply[1] & 0x80 == 0 || len < 3 || len > 35 || reply[2] != 0xE3 {
            return Err(io::Error::other("malformed capabilities reply"));
        }
        if u16::from_be_bytes([reply[3], reply[4]]) != offset {
            return Err(io::Error::other("capabilities reply for the wrong offset"));
        }
        if checksum(REPLY_ADDR, &reply[..2 + len]) != reply[2 + len] {
            return Err(io::Error::other("bad checksum"));
        }
        Ok(reply[5..2 + len].to_vec())
    }

    pub fn set_vcp(&mut self, code: u8, value: u16) -> io::Result<()> {
        let [hi, lo] = value.to_be_bytes();
        let mut req = [0x51, 0x84, 0x03, code, hi, lo, 0];
        req[6] = checksum(DEST_ADDR, &req[..6]);
        wait_until_ready();
        let mut result = self.file.write_all(&req);
        if result.is_err() {
            sleep(Duration::from_millis(60));
            result = self.file.write_all(&req);
        }
        mark_busy();
        result
    }
}

fn checksum(start: u8, bytes: &[u8]) -> u8 {
    bytes.iter().fold(start, |acc, b| acc ^ b)
}

pub fn detect() -> Vec<Display> {
    let mut found = Vec::new();
    let Ok(entries) = fs::read_dir("/sys/class/drm") else { return found };
    let mut connectors: Vec<_> = entries.flatten().map(|e| e.path()).collect();
    connectors.sort();

    for conn in connectors {
        let Some(name) = conn.file_name().and_then(|n| n.to_str()).map(str::to_owned) else {
            continue;
        };
        // Connectors look like card1-HDMI-A-1; skip the cards themselves and laptop panels.
        let Some((_, connector)) = name.split_once('-') else { continue };
        if ["eDP", "LVDS", "DSI"].iter().any(|p| connector.starts_with(p)) {
            continue;
        }
        if fs::read_to_string(conn.join("status")).map(|s| s.trim() != "connected").unwrap_or(true) {
            continue;
        }
        let Ok(ddc) = fs::read_link(conn.join("ddc")) else { continue };
        let Some(bus) = ddc.file_name().and_then(|n| n.to_str()) else { continue };
        let dev = Path::new("/dev").join(bus);

        let mut handle = match Handle::open(&dev) {
            Ok(h) => h,
            Err(e) => {
                eprintln!("ddc: cannot open {} ({connector}): {e}", dev.display());
                continue;
            }
        };
        match handle.get_vcp(super::VCP_BRIGHTNESS) {
            Ok(_) => {
                let model = fs::read(conn.join("edid")).ok().and_then(|e| edid_name(&e));
                found.push(Display {
                    name: model.unwrap_or_else(|| connector.to_owned()),
                    location: format!("{} ({connector})", dev.display()),
                    handle,
                });
            }
            Err(e) => eprintln!("ddc: {connector} on {} did not answer: {e}", dev.display()),
        }
    }
    found
}

/// The monitor name from the EDID "display product name" descriptor.
fn edid_name(edid: &[u8]) -> Option<String> {
    if edid.len() < 128 {
        return None;
    }
    (0..4).find_map(|i| {
        let d = &edid[54 + 18 * i..72 + 18 * i];
        (d[0] == 0 && d[1] == 0 && d[3] == 0xFC).then(|| {
            let raw = &d[5..18];
            let end = raw.iter().position(|&b| b == b'\n').unwrap_or(raw.len());
            String::from_utf8_lossy(&raw[..end]).trim().to_owned()
        })
    })
}
