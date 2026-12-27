//! For Windows builds: embed the app icon, version details ("Sab's Monitor Control",
//! shown in Explorer, Task Manager and Startup apps) and an application manifest.

use std::fs;
use std::path::Path;
use std::process::Command;

#[allow(dead_code)]
mod icon {
    include!("src/icon.rs");
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src/icon.rs");
    println!("cargo:rerun-if-changed=Cargo.toml");

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("gnu") {
        println!("cargo:warning=Windows resources are only embedded for the -gnu target");
        return;
    }

    let out = std::env::var("OUT_DIR").unwrap();
    let out = Path::new(&out);
    let version = std::env::var("CARGO_PKG_VERSION").unwrap();
    let mut parts: Vec<u16> = version.split('.').filter_map(|p| p.parse().ok()).collect();
    parts.resize(4, 0);
    let commas = parts.iter().map(u16::to_string).collect::<Vec<_>>().join(",");
    let dotted = parts.iter().map(u16::to_string).collect::<Vec<_>>().join(".");

    fs::write(out.join("app.ico"), ico(&[16, 20, 24, 32, 40, 48, 64, 128, 256])).unwrap();
    fs::write(out.join("app.manifest"), MANIFEST.replace("{VERSION}", &dotted)).unwrap();
    let rc = RC
        .replace("{COMMAS}", &commas)
        .replace("{VERSION}", &version)
        .replace("{YEAR}", "2026");
    fs::write(out.join("app.rc"), rc).unwrap();

    let windres = std::env::var("WINDRES").unwrap_or_else(|_| {
        if cfg!(windows) { "windres".into() } else { "x86_64-w64-mingw32-windres".into() }
    });
    let obj = out.join("app-resources.o");
    let status = Command::new(&windres)
        .current_dir(out)
        .args(["--input-format=rc", "-O", "coff", "-i", "app.rc", "-o"])
        .arg(&obj)
        .status()
        .unwrap_or_else(|e| panic!("could not run {windres}: {e}"));
    assert!(status.success(), "{windres} failed");
    println!("cargo:rustc-link-arg-bins={}", obj.display());
}

/// A multi-size .ico with 32-bit BMP entries.
fn ico(sizes: &[u32]) -> Vec<u8> {
    let images: Vec<Vec<u8>> = sizes.iter().map(|&s| bmp_entry(s)).collect();
    let mut out = Vec::new();
    out.extend(0u16.to_le_bytes());
    out.extend(1u16.to_le_bytes());
    out.extend((sizes.len() as u16).to_le_bytes());
    let mut offset = 6 + 16 * sizes.len() as u32;
    for (&s, img) in sizes.iter().zip(&images) {
        let dim = if s >= 256 { 0 } else { s as u8 };
        out.extend([dim, dim, 0, 0]);
        out.extend(1u16.to_le_bytes());
        out.extend(32u16.to_le_bytes());
        out.extend((img.len() as u32).to_le_bytes());
        out.extend(offset.to_le_bytes());
        offset += img.len() as u32;
    }
    for img in images {
        out.extend(img);
    }
    out
}

fn bmp_entry(size: u32) -> Vec<u8> {
    let rgba = icon::rgba(size);
    let mut out = Vec::new();
    // BITMAPINFOHEADER; height is doubled to cover the AND mask.
    out.extend(40u32.to_le_bytes());
    out.extend((size as i32).to_le_bytes());
    out.extend((size as i32 * 2).to_le_bytes());
    out.extend(1u16.to_le_bytes());
    out.extend(32u16.to_le_bytes());
    out.extend([0u8; 24]);
    for y in (0..size).rev() {
        for x in 0..size {
            let i = ((y * size + x) * 4) as usize;
            out.extend([rgba[i + 2], rgba[i + 1], rgba[i], rgba[i + 3]]);
        }
    }
    let mask_row = size.div_ceil(32) * 4;
    out.extend(vec![0u8; (mask_row * size) as usize]);
    out
}

const RC: &str = r#"#pragma code_page(65001)
1 ICON "app.ico"
1 24 "app.manifest"
1 VERSIONINFO
FILEVERSION {COMMAS}
PRODUCTVERSION {COMMAS}
FILEFLAGSMASK 0x3fL
FILEFLAGS 0x0L
FILEOS 0x40004L
FILETYPE 0x1L
FILESUBTYPE 0x0L
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904b0"
    BEGIN
      VALUE "CompanyName", "Sab"
      VALUE "FileDescription", "Sab's Monitor Control"
      VALUE "FileVersion", "{VERSION}"
      VALUE "InternalName", "sabs-monitor-control"
      VALUE "LegalCopyright", "Copyright (C) {YEAR} Sab"
      VALUE "OriginalFilename", "sabs-monitor-control.exe"
      VALUE "ProductName", "Sab's Monitor Control"
      VALUE "ProductVersion", "{VERSION}"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"#;

const MANIFEST: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <assemblyIdentity type="win32" name="Sab.MonitorControl" version="{VERSION}"/>
  <description>Sab's Monitor Control</description>
  <dependency>
    <dependentAssembly>
      <assemblyIdentity type="win32" name="Microsoft.Windows.Common-Controls" version="6.0.0.0"
        processorArchitecture="*" publicKeyToken="6595b64144ccf1df" language="*"/>
    </dependentAssembly>
  </dependency>
  <application xmlns="urn:schemas-microsoft-com:asm.v3">
    <windowsSettings>
      <dpiAware xmlns="http://schemas.microsoft.com/SMI/2005/WindowsSettings">true/pm</dpiAware>
      <dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness>
    </windowsSettings>
  </application>
  <compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1">
    <application>
      <supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"/>
    </application>
  </compatibility>
</assembly>
"#;
