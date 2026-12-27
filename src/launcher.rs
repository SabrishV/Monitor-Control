//! Ubuntu app launcher entry: puts Sab's Monitor Control in the app grid and
//! lets the dock show the Dual icon for its window.
//!
//! - ~/.local/share/applications/sabs-monitor-control.desktop
//! - ~/.local/share/icons/hicolor/scalable/apps/sabs-monitor-control.svg
//!
//! The app is portable, so every start rewrites the entry if the binary moved.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// Passed by the launcher: start the tray app and open the panel right away.
pub const OPEN_FLAG: &str = "--open";

fn data_home() -> Option<PathBuf> {
    std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| Path::new(&h).join(".local/share")))
}

fn entry_path() -> Option<PathBuf> {
    Some(data_home()?.join("applications").join(format!("{}.desktop", crate::APP_ID)))
}

pub fn icon_path() -> Option<PathBuf> {
    Some(data_home()?.join("icons/hicolor/scalable/apps").join(format!("{}.svg", crate::APP_ID)))
}

/// An `Exec=` value: the binary path quoted per the desktop-entry spec, plus a flag.
pub fn exec_line(exe: &Path, flag: &str) -> String {
    let mut quoted = String::from("\"");
    for c in exe.to_string_lossy().chars() {
        if matches!(c, '\\' | '"' | '`' | '$') {
            quoted.push('\\');
        }
        quoted.push(c);
    }
    quoted.push('"');
    format!("{quoted} {flag}")
}

fn entry_text(exe: &Path, icon: &Path) -> String {
    format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Name={name}\n\
         GenericName=Monitor Control\n\
         Comment=Brightness, speakers, screen power and input switching for your external monitor\n\
         Exec={exec}\n\
         Icon={icon}\n\
         Terminal=false\n\
         Categories=Settings;HardwareSettings;\n\
         Keywords=monitor;display;brightness;volume;hdmi;input;ddc;acer;\n\
         StartupWMClass={id}\n\
         StartupNotify=false\n",
        name = crate::APP_NAME,
        exec = exec_line(exe, OPEN_FLAG),
        icon = icon.display(),
        id = crate::APP_ID,
    )
}

/// Writes (or updates) the icon and the launcher entry. Returns the entry's path.
pub fn install() -> io::Result<PathBuf> {
    let exe = std::env::current_exe()?;
    let (entry, icon) = entry_path().zip(icon_path()).ok_or_else(|| io::Error::other("no home folder"))?;

    let svg = crate::icon::svg();
    if fs::read_to_string(&icon).ok().as_deref() != Some(svg.as_str()) {
        fs::create_dir_all(icon.parent().unwrap())?;
        fs::write(&icon, svg)?;
    }
    let text = entry_text(&exe, &icon);
    if fs::read_to_string(&entry).ok().as_deref() != Some(text.as_str()) {
        fs::create_dir_all(entry.parent().unwrap())?;
        fs::write(&entry, text)?;
    }
    Ok(entry)
}

/// Removes the launcher entry and icon (the login entry is handled by autostart).
pub fn uninstall() -> io::Result<()> {
    for path in [entry_path(), icon_path()].into_iter().flatten() {
        match fs::remove_file(&path) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
    }
    Ok(())
}
