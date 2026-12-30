/* MIT License · Copyright (c) 2026 Elena Me, SiaGlobe, SiaPLC. Source: https://siaplc.ru · Part of SIA GLOBE Ecosystem. · MANIFEST-CODE-MIT */
#![windows_subsystem = "windows"]
mod app;
mod lang;
mod model;
mod ui;
mod winhttp;
mod worker;
mod zip;

use app::AppState;
use model::Manifest;
use sha2::{Digest, Sha256};
use std::sync::{Mutex, MutexGuard, OnceLock};

const MANIFEST_BYTES: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/sia.setup.manifest.json"));
static SHARED: OnceLock<Mutex<AppState>> = OnceLock::new();

pub fn shared() -> &'static Mutex<AppState> { SHARED.get().expect("state initialized before UI") }
pub fn log_line(s: &str) {
    use std::io::Write;
    let Ok(local) = std::env::var("LOCALAPPDATA") else { return; };
    let dir = std::path::PathBuf::from(local).join("SiaGlobe").join("SiaSetup");
    let _ = std::fs::create_dir_all(&dir);
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(dir.join("SiaSetup.log")) {
        let _ = writeln!(f, "{} {s}", chrono_stamp());
    }
}
fn chrono_stamp() -> String {
    let s = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    format!("[{s}]")
}

fn hex(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes { use std::fmt::Write as _; let _ = write!(&mut s, "{b:02x}"); }
    s
}

fn bundle_info(manifest: &Manifest) {
    let digest = hex(&Sha256::digest(MANIFEST_BYTES));
    println!("{{\"ok\":true,\"schema\":\"{}\",\"sha256\":\"{}\",\"programs\":{}}}", manifest.schema, digest, manifest.programs.len());
}

fn default_install_dir(_manifest: &Manifest) -> String {
    // Пользователь сам выбирает место для SiaSetup.exe; по умолчанию программы
    // ставятся рядом с ним, в отдельные подпапки с ID. Поле всегда можно изменить.
    std::env::current_exe().ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
        .unwrap_or_else(|| std::path::PathBuf::from(&_manifest.default_install_dir))
        .to_string_lossy()
        .into_owned()
}

fn fatal(text: &str) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};
    let t: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    let c: Vec<u16> = "SiaSetup".encode_utf16().chain(std::iter::once(0)).collect();
    unsafe { MessageBoxW(std::ptr::null_mut(), t.as_ptr(), c.as_ptr(), MB_OK | MB_ICONERROR); }
}

fn main() {
    let manifest = match Manifest::parse(MANIFEST_BYTES) {
        Ok(m) => m,
        Err(e) => { fatal(&format!("SiaSetup: повреждён вшитый манифест: {e}")); std::process::exit(2); }
    };
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--bundle-info") {
        bundle_info(&manifest);
        return;
    }
    if args.iter().any(|a| a == "--version") {
        println!("SiaSetup {}", env!("CARGO_PKG_VERSION"));
        return;
    }
    let dir = default_install_dir(&manifest);
    if SHARED.set(Mutex::new(AppState::new(manifest, dir))).is_err() {
        fatal("SiaSetup уже запущен");
        return;
    }
    if let Some(pos) = args.iter().position(|a| a == "--lang") {
        let l = match args.get(pos + 1).map(|s| s.to_ascii_lowercase()).as_deref() {
            Some("en") => lang::Lang::En, Some("zh") => lang::Lang::Zh, _ => lang::Lang::Ru,
        };
        shared().lock().unwrap_or_else(|e| e.into_inner()).lang = l;
    }
    if let Some(pos) = args.iter().position(|a| a == "--capture") {
        if let Some(path) = args.get(pos + 1) { ui::schedule_capture(path.clone(), 4500); }
        if let Some(dp) = args.iter().position(|a| a == "--capture-delay-ms") {
            if let Some(ms) = args.get(dp + 1).and_then(|x| x.parse::<u32>().ok()) { ui::schedule_capture(args[pos + 1].clone(), ms); }
        }
    }
    if let Some(pos) = args.iter().position(|a| a == "--ui-test") {
        if let (Some(base), Some(ids)) = (args.get(pos + 1), args.get(pos + 2)) {
            ui::set_ui_test(base.clone(), ids.split(',').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect());
        }
    }
    if args.iter().any(|a| a == "--catalog-check") {
        match worker::fetch_live() {
            Ok(map) => {
                let items: Vec<String> = map.iter().map(|(id, r)| format!("\"{id}\":\"{}\"", r.version)).collect();
                println!("{{\"ok\":true,\"programs\":{{{}}}}}", items.join(","));
            }
            Err(e) => { println!("{{\"ok\":false,\"error\":\"{}\"}}", e.replace('"', "'").replace('\n', " ")); std::process::exit(3); }
        }
        return;
    }
    if let Some(pos) = args.iter().position(|a| a == "--test-install") {
        let base = args.get(pos + 1).cloned().unwrap_or_default();
        let ids: Vec<String> = args.iter().skip(pos + 2).flat_map(|a| a.split(',')).map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect();
        if base.is_empty() || ids.is_empty() { eprintln!("usage: SiaSetup --test-install <base> <id>[,<id>...]"); std::process::exit(2); }
        let live = match worker::fetch_live() {
            Ok(v) => v,
            Err(e) => { println!("{{\"ok\":false,\"error\":\"{}\"}}", e.replace('"', "'").replace('\n', " ")); std::process::exit(3); }
        };
        let (schema, selected) = {
            let mut s = shared().lock().unwrap_or_else(|e| e.into_inner());
            s.live = live; s.catalog_loading = false;
            let progs = s.manifest.programs.iter().filter(|p| ids.iter().any(|x| x.eq_ignore_ascii_case(&p.id))).cloned().collect::<Vec<_>>();
            (s.manifest.schema.clone(), progs)
        };
        if selected.len() != ids.len() {
            println!("{{\"ok\":false,\"error\":\"не все ID найдены во вшитом манифесте\"}}"); std::process::exit(2);
        }
        match worker::headless_install(selected, &base) {
            Ok((installed, skipped)) => println!("{{\"ok\":true,\"schema\":\"{schema}\",\"installed\":{installed},\"skipped\":{skipped}}}"),
            Err(e) => { println!("{{\"ok\":false,\"error\":\"{}\"}}", e.replace('\\', "/").replace('"', "'").replace('\n', " ")); std::process::exit(5); }
        }
        return;
    }
    log_line(&format!("старт GUI {} lang={:?}", env!("CARGO_PKG_VERSION"), shared().lock().unwrap_or_else(|e| e.into_inner()).lang));
    if let Err(e) = ui::run_ui() {
        log_line(&format!("ошибка UI: {e}"));
        fatal(&format!("SiaSetup: ошибка окна: {e}"));
        std::process::exit(1);
    }
}

#[allow(dead_code)]
fn lock_state() -> MutexGuard<'static, AppState> { shared().lock().unwrap_or_else(|e| e.into_inner()) }
