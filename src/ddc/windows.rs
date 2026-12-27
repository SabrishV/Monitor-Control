//! DDC/CI through the Windows Monitor Configuration API (dxva2).

use super::{Display, VcpValue};
use std::collections::HashMap;
use std::io;
use std::mem::size_of;
use std::ptr::{null, null_mut};

use windows_sys::Win32::Devices::Display::{
    DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME, DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
    DISPLAYCONFIG_MODE_INFO, DISPLAYCONFIG_PATH_INFO, DISPLAYCONFIG_SOURCE_DEVICE_NAME,
    CapabilitiesRequestAndCapabilitiesReply, DISPLAYCONFIG_TARGET_DEVICE_NAME, DestroyPhysicalMonitors,
    DisplayConfigGetDeviceInfo, GetCapabilitiesStringLength,
    GetDisplayConfigBufferSizes, GetNumberOfPhysicalMonitorsFromHMONITOR,
    GetPhysicalMonitorsFromHMONITOR, GetVCPFeatureAndVCPFeatureReply, PHYSICAL_MONITOR,
    QDC_ONLY_ACTIVE_PATHS, QueryDisplayConfig, SetVCPFeature,
};
use windows_sys::Win32::Foundation::{LPARAM, RECT};
use windows_sys::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO, MONITORINFOEXW,
};
use windows_sys::core::BOOL;

pub struct Handle {
    monitor: PHYSICAL_MONITOR,
}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: the handle came from GetPhysicalMonitorsFromHMONITOR and is released once.
        unsafe { DestroyPhysicalMonitors(1, &self.monitor) };
    }
}

impl Handle {
    pub fn get_vcp(&mut self, code: u8) -> io::Result<VcpValue> {
        let mut last_err = io::Error::other("no reply");
        for attempt in 0..3 {
            if attempt > 0 {
                std::thread::sleep(std::time::Duration::from_millis(60));
            }
            let (mut current, mut max) = (0u32, 0u32);
            // SAFETY: valid physical monitor handle and out-pointers to locals.
            let ok = unsafe {
                GetVCPFeatureAndVCPFeatureReply(
                    self.monitor.hPhysicalMonitor,
                    code,
                    null_mut(),
                    &mut current,
                    &mut max,
                )
            };
            if ok != 0 {
                return Ok(VcpValue { current: current as u16, max: max as u16 });
            }
            last_err = io::Error::last_os_error();
        }
        Err(last_err)
    }

    /// The monitor's capability string, e.g. `(prot(monitor)…vcp(… 60(0F 11 12) …)…)`.
    pub fn capabilities(&mut self) -> io::Result<String> {
        let mut len = 0u32;
        // SAFETY: valid physical monitor handle; the buffer is sized from the reported length.
        unsafe {
            if GetCapabilitiesStringLength(self.monitor.hPhysicalMonitor, &mut len) == 0 || len == 0 {
                return Err(io::Error::last_os_error());
            }
            let mut buf = vec![0u8; len as usize];
            if CapabilitiesRequestAndCapabilitiesReply(self.monitor.hPhysicalMonitor, buf.as_mut_ptr(), len) == 0 {
                return Err(io::Error::last_os_error());
            }
            while buf.last() == Some(&0) {
                buf.pop();
            }
            Ok(String::from_utf8_lossy(&buf).into_owned())
        }
    }

    pub fn set_vcp(&mut self, code: u8, value: u16) -> io::Result<()> {
        // SAFETY: valid physical monitor handle.
        let ok = unsafe { SetVCPFeature(self.monitor.hPhysicalMonitor, code, value as u32) };
        std::thread::sleep(std::time::Duration::from_millis(50));
        if ok != 0 { Ok(()) } else { Err(io::Error::last_os_error()) }
    }
}

unsafe extern "system" fn collect_monitor(
    hmon: HMONITOR,
    _hdc: HDC,
    _rect: *mut RECT,
    data: LPARAM,
) -> BOOL {
    // SAFETY: `data` is the &mut Vec passed to EnumDisplayMonitors below.
    let list = unsafe { &mut *(data as *mut Vec<HMONITOR>) };
    list.push(hmon);
    1
}

fn wide_to_string(w: &[u16]) -> String {
    let end = w.iter().position(|&c| c == 0).unwrap_or(w.len());
    String::from_utf16_lossy(&w[..end])
}

/// Map GDI device names (\\.\DISPLAY1) to monitor names from the EDID ("VG270 X1").
fn friendly_names() -> HashMap<String, String> {
    let mut names = HashMap::new();
    let (mut n_paths, mut n_modes) = (0u32, 0u32);
    // SAFETY: out-pointers to locals; buffers sized from GetDisplayConfigBufferSizes.
    unsafe {
        if GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut n_paths, &mut n_modes) != 0 {
            return names;
        }
        let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); n_paths as usize];
        let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); n_modes as usize];
        if QueryDisplayConfig(
            QDC_ONLY_ACTIVE_PATHS,
            &mut n_paths,
            paths.as_mut_ptr(),
            &mut n_modes,
            modes.as_mut_ptr(),
            null_mut(),
        ) != 0
        {
            return names;
        }
        for path in &paths[..n_paths as usize] {
            let mut source = DISPLAYCONFIG_SOURCE_DEVICE_NAME::default();
            source.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME;
            source.header.size = size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32;
            source.header.adapterId = path.sourceInfo.adapterId;
            source.header.id = path.sourceInfo.id;

            let mut target = DISPLAYCONFIG_TARGET_DEVICE_NAME::default();
            target.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME;
            target.header.size = size_of::<DISPLAYCONFIG_TARGET_DEVICE_NAME>() as u32;
            target.header.adapterId = path.targetInfo.adapterId;
            target.header.id = path.targetInfo.id;

            if DisplayConfigGetDeviceInfo(&mut source.header) == 0
                && DisplayConfigGetDeviceInfo(&mut target.header) == 0
            {
                let name = wide_to_string(&target.monitorFriendlyDeviceName);
                if !name.is_empty() {
                    names.insert(wide_to_string(&source.viewGdiDeviceName), name);
                }
            }
        }
    }
    names
}

pub fn detect() -> Vec<Display> {
    let mut hmons: Vec<HMONITOR> = Vec::new();
    // SAFETY: callback only pushes into the Vec we pass by pointer.
    unsafe {
        EnumDisplayMonitors(
            null_mut(),
            null(),
            Some(collect_monitor),
            &mut hmons as *mut Vec<HMONITOR> as LPARAM,
        );
    }
    let names = friendly_names();
    let mut found = Vec::new();

    for hmon in hmons {
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        // SAFETY: MONITORINFOEXW starts with MONITORINFO and cbSize says which one it is.
        let device = unsafe {
            if GetMonitorInfoW(hmon, &mut info as *mut MONITORINFOEXW as *mut MONITORINFO) != 0 {
                wide_to_string(&info.szDevice)
            } else {
                String::new()
            }
        };

        let mut count = 0u32;
        // SAFETY: valid HMONITOR from EnumDisplayMonitors; buffer sized from the count.
        let physicals = unsafe {
            if GetNumberOfPhysicalMonitorsFromHMONITOR(hmon, &mut count) == 0 || count == 0 {
                continue;
            }
            let mut list = vec![PHYSICAL_MONITOR::default(); count as usize];
            if GetPhysicalMonitorsFromHMONITOR(hmon, count, list.as_mut_ptr()) == 0 {
                continue;
            }
            list
        };

        for monitor in physicals {
            // PHYSICAL_MONITOR is packed, so copy the field out before borrowing it.
            let raw_description = monitor.szPhysicalMonitorDescription;
            let description = wide_to_string(&raw_description);
            let mut handle = Handle { monitor };
            match handle.get_vcp(super::VCP_BRIGHTNESS) {
                Ok(_) => {
                    let name = names
                        .get(&device)
                        .cloned()
                        .filter(|n| !n.is_empty())
                        .unwrap_or_else(|| {
                            if description.is_empty() { "External monitor".into() } else { description }
                        });
                    found.push(Display { name, location: device.clone(), handle });
                }
                // Laptop panels land here; dropping the handle releases it.
                Err(e) => eprintln!("ddc: {device} did not answer: {e}"),
            }
        }
    }
    found
}
