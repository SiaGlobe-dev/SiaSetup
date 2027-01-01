/* MIT License · Copyright (c) 2026 Elena Me, SiaGlobe, SiaPLC. Source: https://siaplc.ru · Part of SIA GLOBE Ecosystem. · MANIFEST-CODE-MIT */
use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=Cargo.toml");
    println!("cargo:rerun-if-env-changed=CARGO_PKG_VERSION");
    println!("cargo:rerun-if-changed=assets/SiaSetup.ico");
    println!("cargo:rerun-if-changed=assets/sia-globe-logo.png");
    println!("cargo:rerun-if-env-changed=SIASETUP_MANIFEST_PATH");
    println!("cargo:rerun-if-env-changed=SIA_BUILD_DATE");
    let manifest_src = env::var("SIASETUP_MANIFEST_PATH").expect(
        "SIASETUP_MANIFEST_PATH не задан: SiaSetup собирается только через SiaPublish с секцией setup_bundle",
    );
    println!("cargo:rerun-if-changed={manifest_src}");
    let out = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
    let manifest_dst = out.join("sia.setup.manifest.json");
    fs::copy(&manifest_src, &manifest_dst).unwrap_or_else(|e| {
        panic!("не скопировать манифест комплекта {manifest_src} → {}: {e}", manifest_dst.display())
    });

    let version = env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| "0.1.0".to_string());
    let mut nums = version.split('.').filter_map(|x| x.parse::<u32>().ok());
    let (a, b, c) = (nums.next().unwrap_or(0), nums.next().unwrap_or(0), nums.next().unwrap_or(0));
    let build_date = env::var("SIA_BUILD_DATE").unwrap_or_default();
    let app_manifest = out.join("sia_setup_app.manifest");
    fs::write(&app_manifest, r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <assemblyIdentity type="win32" name="SiaGlobe.SiaSetup" version="1.0.0.0" processorArchitecture="amd64"/>
  <description>SiaSetup — автономный установщик программ SiaGlobe</description>
  <dependency>
    <dependentAssembly>
      <assemblyIdentity type="win32" name="Microsoft.Windows.Common-Controls" version="6.0.0.0" processorArchitecture="*" publicKeyToken="6595b64144ccf1df" language="*"/>
    </dependentAssembly>
  </dependency>
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3">
    <security><requestedPrivileges><requestedExecutionLevel level="requireAdministrator" uiAccess="false"/></requestedPrivileges></security>
  </trustInfo>
  <application xmlns="urn:schemas-microsoft-com:asm.v3">
    <windowsSettings>
      <dpiAware xmlns="http://schemas.microsoft.com/SMI/2005/WindowsSettings">true/pm</dpiAware>
      <dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness>
      <longPathAware xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">true</longPathAware>
    </windowsSettings>
  </application>
  <compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1">
    <application><supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"/></application>
  </compatibility>
</assembly>
"#).expect("write app manifest");

    let icon = PathBuf::from("assets").join("SiaSetup.ico");
    let icon_line = if icon.is_file() {
        format!("1 ICON \"{}\"\n", icon.to_string_lossy().replace('\\', "/"))
    } else { String::new() };
    let rc = format!(r#"#include <winver.h>
1 24 "{}"
{}
1 VERSIONINFO
FILEVERSION {a},{b},{c},0
PRODUCTVERSION {a},{b},{c},0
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
      VALUE "CompanyName", "SiaGlobe"
      VALUE "ProductName", "SiaSetup"
      VALUE "FileDescription", "SiaSetup - standalone installer for SiaGlobe programs"
      VALUE "FileVersion", "{version}"
      VALUE "ProductVersion", "{version}"
      VALUE "OriginalFilename", "SiaSetup.exe"
      VALUE "LegalCopyright", "Copyright (c) 2026 Elena Me, SiaGlobe"
      VALUE "Comments", "Build {build_date}; native Rust/Win32; MIT License; https://siaplc.ru"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"#, app_manifest.to_string_lossy().replace('\\', "/"), icon_line);
    let rc_path = out.join("SiaSetup.rc");
    let res_path = out.join("SiaSetup.res.o");
    fs::write(&rc_path, rc).expect("write rc");
    let windres = env::var("WINDRES").unwrap_or_else(|_| "windres".to_string());
    let status = Command::new(&windres)
        .args(["-i", rc_path.to_str().unwrap(), "-O", "coff", "-o", res_path.to_str().unwrap()])
        .status().unwrap_or_else(|e| panic!("не запустить {windres}: {e}. Нужен w64devkit/bin в PATH"));
    assert!(status.success(), "windres завершился с ошибкой");
    println!("cargo:rustc-link-arg-bins={}", res_path.display());
}
