//! "Start at login" preference.
//!
//! The login entry itself is the setting, so there's no separate settings file:
//! - Ubuntu: ~/.config/autostart/sabs-monitor-control.desktop
//! - Windows: a value under HKCU\Software\Microsoft\Windows\CurrentVersion\Run
//!
//! The app is portable, so on every start the entry is pointed at wherever the
//! binary currently lives.

use std::io;

/// Passed by the login entry so the app knows the desktop may still be starting up.
pub const FLAG: &str = "--autostart";

pub fn is_enabled() -> bool {
    imp::read().is_some()
}

pub fn set_enabled(on: bool) -> io::Result<()> {
    if on { imp::write(&std::env::current_exe()?) } else { imp::remove() }
}

/// If the entry exists but points at an old location, point it at this binary.
pub fn refresh_path() {
    let Ok(exe) = std::env::current_exe() else { return };
    if let Some(current) = imp::read() {
        if !current.contains(&*exe.to_string_lossy()) {
            if let Err(e) = imp::write(&exe) {
                eprintln!("autostart: could not update the login entry: {e}");
            }
        }
    }
}

#[cfg(target_os = "linux")]
mod imp {
    use std::fs;
    use std::io;
    use std::path::{Path, PathBuf};

    fn entry_path() -> Option<PathBuf> {
        let config = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| Path::new(&h).join(".config")))?;
        Some(config.join("autostart").join("sabs-monitor-control.desktop"))
    }

    /// The Exec= line, if the entry exists.
    pub fn read() -> Option<String> {
        let text = fs::read_to_string(entry_path()?).ok()?;
        text.lines().find_map(|l| l.strip_prefix("Exec=")).map(str::to_owned)
    }

    pub fn write(exe: &Path) -> io::Result<()> {
        let path = entry_path().ok_or_else(|| io::Error::other("no home folder"))?;
        fs::create_dir_all(path.parent().unwrap())?;
        let icon = crate::launcher::icon_path()
            .filter(|p| p.exists())
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| "video-display".into());
        let entry = format!(
            "[Desktop Entry]\n\
             Type=Application\n\
             Name={name}\n\
             Comment=Brightness, speakers and input switching for the external monitor\n\
             Exec={exec}\n\
             Icon={icon}\n\
             Terminal=false\n\
             X-GNOME-Autostart-enabled=true\n",
            name = crate::APP_NAME,
            exec = crate::launcher::exec_line(exe, super::FLAG),
        );
        fs::write(path, entry)
    }

    pub fn remove() -> io::Result<()> {
        match entry_path().map(fs::remove_file) {
            Some(Err(e)) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }
}

#[cfg(windows)]
mod imp {
    use std::io;
    use std::path::Path;
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE, REG_SZ,
        RRF_RT_REG_SZ, RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegGetValueW, RegSetValueExW,
    };

    const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
    const VALUE_NAME: &str = "Sab's Monitor Control";

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(Some(0)).collect()
    }

    fn check(code: u32) -> io::Result<()> {
        if code == 0 { Ok(()) } else { Err(io::Error::from_raw_os_error(code as i32)) }
    }

    fn open_run_key(access: u32) -> io::Result<HKEY> {
        let mut key: HKEY = null_mut();
        // SAFETY: valid null-terminated strings and out-pointer.
        check(unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                wide(RUN_KEY).as_ptr(),
                0,
                null(),
                REG_OPTION_NON_VOLATILE,
                access,
                null(),
                &mut key,
                null_mut(),
            )
        })?;
        Ok(key)
    }

    pub fn read() -> Option<String> {
        let mut buf = vec![0u16; 1024];
        let mut bytes = (buf.len() * 2) as u32;
        // SAFETY: buffer and size describe the same allocation.
        let code = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                wide(RUN_KEY).as_ptr(),
                wide(VALUE_NAME).as_ptr(),
                RRF_RT_REG_SZ,
                null_mut(),
                buf.as_mut_ptr().cast(),
                &mut bytes,
            )
        };
        if code != 0 {
            return None;
        }
        let len = (bytes as usize / 2).saturating_sub(1);
        Some(String::from_utf16_lossy(&buf[..len]))
    }

    pub fn write(exe: &Path) -> io::Result<()> {
        let command = format!("\"{}\" {}", exe.display(), super::FLAG);
        let data = wide(&command);
        let key = open_run_key(KEY_SET_VALUE | KEY_QUERY_VALUE)?;
        // SAFETY: open key; data is a null-terminated UTF-16 string of the given byte length.
        let result = check(unsafe {
            RegSetValueExW(
                key,
                wide(VALUE_NAME).as_ptr(),
                0,
                REG_SZ,
                data.as_ptr().cast(),
                (data.len() * 2) as u32,
            )
        });
        unsafe { RegCloseKey(key) };
        result
    }

    pub fn remove() -> io::Result<()> {
        let key = open_run_key(KEY_SET_VALUE)?;
        // SAFETY: open key and a valid value name.
        let code = unsafe { RegDeleteValueW(key, wide(VALUE_NAME).as_ptr()) };
        unsafe { RegCloseKey(key) };
        // 2 = ERROR_FILE_NOT_FOUND: already off.
        if code == 0 || code == 2 { Ok(()) } else { check(code) }
    }
}
