/* MIT License · Copyright (c) 2026 Elena Me, SiaGlobe, SiaPLC. Source: https://siaplc.ru · Part of SIA GLOBE Ecosystem. · MANIFEST-CODE-MIT */
use crate::app::*;
use crate::model::{Dependency, LiveRelease, ProgramCard};
use crate::{winhttp, zip};
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::{c_void, OsStr};
use std::fs;
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::MutexGuard;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_CANCELLED, HWND, WAIT_TIMEOUT};
use windows_sys::Win32::Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW, VS_FIXEDFILEINFO};
use windows_sys::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject};
use windows_sys::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_NOCLOSEPROCESS, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW};
use windows_sys::Win32::UI::WindowsAndMessaging::{PostMessageW, SW_HIDE};

fn lock() -> MutexGuard<'static, AppState> { crate::shared().lock().unwrap_or_else(|e| e.into_inner()) }

fn wide(s: &str) -> Vec<u16> { OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect() }

fn post(hwnd: isize, msg: u32) {
    unsafe { PostMessageW(hwnd as HWND, msg, 0, 0); }
}

fn signal_progress(hwnd: isize, f: impl FnOnce(&mut ProgressState)) {
    {
        let mut s = lock();
        f(&mut s.progress);
    }
    post(hwnd, WM_APP_PROGRESS);
}

pub fn start_catalog(hwnd: isize) {
    std::thread::spawn(move || {
        let result = fetch_live();
        {
            let mut s = lock();
            s.catalog_loading = false;
            match result {
                Ok(map) => {
                    crate::log_line(&format!("КАТАЛОГ: готово, актуальных версий: {}", map.len()));
                    s.live = map; s.catalog_error = None;
                }
                Err(e) => { crate::log_line(&format!("КАТАЛОГ: ОШИБКА — {e}")); s.live.clear(); s.catalog_error = Some(e); }
            }
        }
        post(hwnd, WM_APP_CATALOG);
    });
}

pub fn fetch_live() -> Result<BTreeMap<String, LiveRelease>, String> {
    let (url, wanted, schema) = {
        let s = lock();
        (s.manifest.store.catalog_url.clone(), s.manifest.programs.iter().map(|p| p.id.clone()).collect::<Vec<_>>(), s.manifest.store.schema_version)
    };
    crate::log_line(&format!("КАТАЛОГ: GET {url} (WinHTTP, HTTPS, лимит 2 МБ)"));
    let bytes = winhttp::get_bytes(&url, 2 * 1024 * 1024).map_err(|e| { crate::log_line(&format!("КАТАЛОГ: ошибка GET {url}: {e}")); e })?;
    crate::log_line(&format!("КАТАЛОГ: получено {} байт от {url}", bytes.len()));
    let v: serde_json::Value = serde_json::from_slice(&bytes).map_err(|e| format!("живой programs.json не разобран: {e}"))?;
    let got_schema = v.get("schema_version").and_then(|x| x.as_u64()).unwrap_or(0) as u32;
    if got_schema != schema { return Err(format!("programs.json: schema_version {got_schema}, ожидалась {schema}")); }
    let arr = v.get("programs").and_then(|x| x.as_array()).ok_or("в programs.json нет массива programs")?;
    let mut out = BTreeMap::new();
    for id in wanted {
        let e = arr.iter().find(|x| x.get("id").and_then(|v| v.as_str()).map(|s| s.eq_ignore_ascii_case(&id)).unwrap_or(false))
            .ok_or_else(|| format!("в живом каталоге нет программы {id}"))?;
        let channel = e.get("channel").and_then(|x| x.as_str()).unwrap_or("");
        let downloadable = e.get("downloadable").and_then(|x| x.as_bool()).unwrap_or(false);
        if channel != "release" || !downloadable { return Err(format!("{id}: в Store нет доступного release")); }
        let version = e.get("version").and_then(|x| x.as_str()).unwrap_or("").trim().to_string();
        let url = e.get("url").and_then(|x| x.as_str()).unwrap_or("").trim().to_string();
        let sha256 = e.get("sha256").and_then(|x| x.as_str()).unwrap_or("").trim().to_ascii_lowercase();
        let size = e.get("size").and_then(|x| x.as_u64()).unwrap_or(0);
        if version.is_empty() || !url.starts_with("https://siaplc.ru/") || sha256.len() != 64 || size == 0 {
            return Err(format!("{id}: неполные или недостоверные данные релиза в programs.json"));
        }
        crate::log_line(&format!("КАТАЛОГ: {id} -> версия {version}, {} байт, SHA-256 {sha256}, URL {url}, release={downloadable}", size));
        out.insert(id, LiveRelease { version, url, sha256, size });
    }
    Ok(out)
}

fn dep_label(d: &Dependency) -> String {
    if d.kind == "webview2" { format!("WebView2 Runtime {}", d.version) }
    else { format!(".NET Desktop Runtime {}", d.version) }
}

fn has_dotnet(major: u32) -> bool {
    let mut roots: Vec<PathBuf> = Vec::new();
    for key in ["DOTNET_ROOT", "ProgramFiles", "ProgramW6432"] {
        if let Ok(r) = std::env::var(key) { if !r.trim().is_empty() { roots.push(PathBuf::from(r).join("dotnet")); } }
    }
    roots.push(PathBuf::from(r"C:\Program Files\dotnet"));
    let prefix = format!("{major}.");
    for r in roots {
        let shared = r.join("shared").join("Microsoft.WindowsDesktop.App");
        if let Ok(rd) = fs::read_dir(&shared) {
            for e in rd.flatten() {
                if e.file_name().to_string_lossy().starts_with(&prefix) && e.path().is_dir() { return true; }
            }
        }
    }
    false
}

fn has_webview2() -> bool {
    let mut roots = vec![PathBuf::from(r"C:\Program Files (x86)\Microsoft\EdgeWebView\Application")];
    if let Ok(local) = std::env::var("LOCALAPPDATA") { roots.push(PathBuf::from(local).join("Microsoft/EdgeWebView/Application")); }
    for r in roots {
        if let Ok(rd) = fs::read_dir(&r) {
            for e in rd.flatten() {
                if e.path().join("msedgewebview2.exe").is_file() { return true; }
            }
        }
    }
    false
}

fn dep_installed(d: &Dependency) -> bool {
    match d.kind.as_str() {
        "dotnet-desktop" => has_dotnet(d.major.unwrap_or(0)),
        "webview2" => has_webview2(),
        _ => false,
    }
}

fn wait_dep_installed(d: &Dependency) -> bool {
    for _ in 0..20 { if dep_installed(d) { return true; } std::thread::sleep(Duration::from_millis(300)); }
    false
}

fn parse_version(s: &str) -> Vec<u64> { s.trim().trim_start_matches(['v', 'V']).split('.').map(|p| p.parse::<u64>().unwrap_or(0)).collect() }

fn version_cmp(a: &str, b: &str) -> i32 {
    let (mut x, mut y) = (parse_version(a), parse_version(b));
    while x.last() == Some(&0) { x.pop(); }
    while y.last() == Some(&0) { y.pop(); }
    if x == y { return 0; }
    x.partial_cmp(&y).map(|o| if o.is_lt() { -1 } else { 1 }).unwrap_or(0)
}

fn version_eq(a: &str, b: &str) -> bool { version_cmp(a, b) == 0 }

fn file_version(path: &Path) -> Option<String> {
    let w = wide(path.as_os_str().to_string_lossy().as_ref());
    unsafe {
        let mut dummy: u32 = 0;
        let size = GetFileVersionInfoSizeW(w.as_ptr(), &mut dummy);
        if size == 0 { return None; }
        let mut buf = vec![0u8; size as usize];
        if GetFileVersionInfoW(w.as_ptr(), 0, size, buf.as_mut_ptr() as *mut c_void) == 0 { return None; }
        let root = wide("\\");
        let mut ptr: *mut c_void = std::ptr::null_mut();
        let mut len: u32 = 0;
        if VerQueryValueW(buf.as_ptr() as *const c_void, root.as_ptr(), &mut ptr, &mut len) == 0 || ptr.is_null() { return None; }
        let info = &*(ptr as *const VS_FIXEDFILEINFO);
        let v = [
            (info.dwFileVersionMS >> 16) & 0xffff,
            info.dwFileVersionMS & 0xffff,
            (info.dwFileVersionLS >> 16) & 0xffff,
            info.dwFileVersionLS & 0xffff,
        ];
        Some(format!("{}.{}.{}.{}", v[0], v[1], v[2], v[3]))
    }
}

fn just_installed_label(version: &str) -> bool { !version.is_empty() && version != "0.0.0.0" }

fn quote_win_arg(s: &str) -> String {
    if !s.is_empty() && !s.contains([' ', '\t', '"']) { s.to_string() }
    else { format!("\"{}\"", s.replace('"', "\\\"")) }
}

fn run_elevated(path: &Path, args: &[String]) -> Result<u32, String> {
    let verb = wide("runas");
    let file = wide(path.as_os_str().to_string_lossy().as_ref());
    let params_s = args.iter().map(|a| quote_win_arg(a)).collect::<Vec<_>>().join(" ");
    let params = wide(&params_s);
    let mut info: SHELLEXECUTEINFOW = unsafe { std::mem::zeroed() };
    info.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
    info.fMask = SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC;
    info.lpVerb = verb.as_ptr();
    info.lpFile = file.as_ptr();
    info.lpParameters = if params_s.is_empty() { std::ptr::null() } else { params.as_ptr() };
    info.nShow = SW_HIDE;
    crate::log_line(&format!("ЗАПУСК ПРОЦЕССА: ShellExecuteEx verb=runas, файл=\"{}\", аргументы=\"{}\"", path.display(), args.join(" ")));
    let ok = unsafe { ShellExecuteExW(&mut info) };
    if ok == 0 {
        let code = unsafe { GetLastError() };
        crate::log_line(&format!("ЗАПУСК ПРОЦЕССА: ShellExecuteEx не удался, GetLastError={code}"));
        if code == ERROR_CANCELLED { return Err("запрос прав администратора отклонён".to_string()); }
        return Err(format!("не запустить {}: {}", path.display(), io::Error::from_raw_os_error(code as i32)));
    }
    if info.hProcess.is_null() { return Err("установщик не вернул процесс для ожидания".to_string()); }
    crate::log_line(&format!("ПРОЦЕСС: запущен PID {} для {}", winpid_of(&info), path.display()));
    let wait = unsafe { WaitForSingleObject(info.hProcess, 20 * 60 * 1000) };
    if wait == WAIT_TIMEOUT {
        unsafe { CloseHandle(info.hProcess); }
        return Err(format!("установщик {} не завершился за 20 минут", path.display()));
    }
    let mut code: u32 = 0;
    let got = unsafe { GetExitCodeProcess(info.hProcess, &mut code) };
    unsafe { CloseHandle(info.hProcess); }
    if got == 0 { return Err("не получен код завершения установщика".to_string()); }
    crate::log_line(&format!("ПРОЦЕСС: {} завершился, exit code {code}, wait={wait}", path.display()));
    Ok(code)
}

fn winpid_of(info: &SHELLEXECUTEINFOW) -> u32 {
    unsafe { windows_sys::Win32::System::Threading::GetProcessId(info.hProcess) }
}

fn file_name_safe(name: &str) -> bool {
    !name.is_empty() && name != "." && name != ".." && !name.contains(['/', '\\', ':', '\0'])
}

fn retry_busy(mut f: impl FnMut() -> io::Result<()>) -> io::Result<()> {
    let mut attempt = 0;
    loop {
        match f() {
            Ok(()) => return Ok(()),
            Err(e) if matches!(e.raw_os_error(), Some(32) | Some(33)) && attempt < 7 => {
                attempt += 1;
                std::thread::sleep(Duration::from_millis(350));
            }
            Err(e) => return Err(e),
        }
    }
}

fn copy_tree(from: &Path, to: &Path) -> Result<(), String> {
    fs::create_dir_all(to).map_err(|e| format!("не создать папку {}: {e}", to.display()))?;
    let mut entries: Vec<_> = fs::read_dir(from).map_err(|e| format!("не прочитать {}: {e}", from.display()))?
        .filter_map(|x| x.ok()).collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let p = e.path();
        let dst = to.join(e.file_name());
        if p.is_dir() { copy_tree(&p, &dst)?; }
        else {
            let tmp = to.join(format!(".{}.siasetup-new-{}", e.file_name().to_string_lossy(), std::process::id()));
            retry_busy(|| fs::copy(&p, &tmp).map(|_| ())).map_err(|err| {
                let _ = fs::remove_file(&tmp);
                format!("файл занят или недоступен: {} ({err}). Закройте программу и повторите установку.", dst.display())
            })?;
            retry_busy(|| fs::rename(&tmp, &dst)).map_err(|err| {
                let _ = fs::remove_file(&tmp);
                format!("не заменить файл {} ({err}). Возможно, программа запущена — закройте её и повторите.", dst.display())
            })?;
            crate::log_line(&format!("ФАЙЛ: скопирован {} -> {}", p.display(), dst.display()));
        }
    }
    Ok(())
}

enum Work { Dep(Dependency), Program(ProgramCard, LiveRelease) }

pub fn start_install(hwnd: isize, selected: Vec<ProgramCard>, base: String) {
    std::thread::spawn(move || {
        let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        let tmp = std::env::temp_dir().join(format!("SiaSetup-{}-{stamp}", std::process::id()));
        crate::log_line(&format!("=== УСТАНОВКА: нажато «Установить», выбрано {}, база=\"{}\", temp=\"{}\" ===", selected.len(), base, tmp.display()));
        crate::log_line(&format!("УСТАНОВКА: выбор — {}", selected.iter().map(|p| p.id.as_str()).collect::<Vec<_>>().join(", ")));
        {
            let mut s = lock();
            s.installing = true;
            s.outcome = Outcome::None;
            s.progress = ProgressState { active: true, step: 0, total: 0, item: String::new(), op: Op::CheckingDeps,
                                         bytes_done: 0, bytes_total: 0, percent: None, fraction: 0.0 };
        }
        post(hwnd, WM_APP_PROGRESS);
        let result = install_inner(hwnd, selected, &base, &tmp);
        let _ = fs::remove_dir_all(&tmp);
        {
            let mut s = lock();
            s.installing = false;
            s.progress.active = false;
            match result {
                Ok((installed, skipped)) => {
                    crate::log_line(&format!("=== УСТАНОВКА: УСПЕХ, установлено {installed}, пропущено {skipped} ==="));
                    s.progress.step = s.progress.total;
                    s.progress.fraction = 1.0;
                    s.progress.percent = Some(100);
                    s.progress.op = Op::Done;
                    s.outcome = Outcome::Success { installed, skipped };
                }
                Err(e) => { crate::log_line(&format!("=== УСТАНОВКА: ОШИБКА — {e} ===")); s.outcome = Outcome::Error(e); }
            }
        }
        post(hwnd, WM_APP_FINISHED);
    });
}

/// Тот же install_inner без окна: используется CLI-самопроверкой и приёмочными тестами.
pub fn headless_install(selected: Vec<ProgramCard>, base: &str) -> Result<(u32, u32), String> {
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let tmp = std::env::temp_dir().join(format!("SiaSetup-test-{}-{stamp}", std::process::id()));
    let r = install_inner(0, selected, base, &tmp);
    let _ = fs::remove_dir_all(&tmp);
    r
}

fn install_inner(hwnd: isize, selected: Vec<ProgramCard>, base: &str, tmp: &Path) -> Result<(u32, u32), String> {
    let base = PathBuf::from(base.trim());
    if !base.is_absolute() { return Err("папка установки должна быть полным путём".to_string()); }
    fs::create_dir_all(&base).map_err(|e| format!("не создать папку установки {}: {e}", base.display()))?;
    fs::create_dir_all(tmp).map_err(|e| format!("не создать временную папку {}: {e}", tmp.display()))?;
    let (manifest, live_map) = { let s = lock(); (s.manifest.clone(), s.live.clone()) };
    crate::log_line(&format!("УСТАНОВКА: база=\"{}\", temp=\"{}\"", base.display(), tmp.display()));
    if live_map.is_empty() { return Err("живой каталог Sia Store не загружен".to_string()); }

    let mut needed = BTreeSet::new();
    for c in &selected { for d in &c.deps { needed.insert(d.clone()); } }
    let mut work: Vec<Work> = Vec::new();
    for (token, dep) in &manifest.dependencies {
        if !needed.contains(token) { continue; }
        let present = dep_installed(dep);
        crate::log_line(&format!("ЗАВИСИМОСТЬ: {} («{}») — {}", dep.id, token, if present { "уже установлена, шаг не нужен" } else { "отсутствует, будет установлена" }));
        if !present { work.push(Work::Dep(dep.clone())); }
    }
    let mut skipped = 0u32;
    for c in &selected {
        let live = live_map.get(&c.id).ok_or_else(|| format!("нет актуального релиза для {}", c.id))?.clone();
        let exe = base.join(&c.id).join(format!("{}.exe", c.id));
        if let Some(v) = file_version(&exe) {
            crate::log_line(&format!("ПРОВЕРКА: {} — установлено \"{v}\", актуально \"{}\"", c.id, live.version));
            if just_installed_label(&v) && version_cmp(&v, &live.version) >= 0 {
                crate::log_line(&format!("ПРОПУСК: {} уже актуален ({v} >= {}), файлы не меняются", c.id, live.version));
                skipped += 1; continue;
            }
        }
        work.push(Work::Program(c.clone(), live));
    }
    let total = work.len() as u32;
    let plan_text = work.iter().enumerate().map(|(i,w)| match w {
        Work::Dep(d) => format!("{}. установить {} {}", i + 1, d.id, d.version),
        Work::Program(c,l) => format!("{}. скачать и установить {} {} -> {}", i + 1, c.id, l.version, base.join(&c.id).display()),
    }).collect::<Vec<_>>().join("; ");
    crate::log_line(&format!("ПЛАН: шагов {total}; {plan_text}"));
    if total == 0 {
        signal_progress(hwnd, |p| { p.step = 0; p.total = 0; p.fraction = 1.0; p.op = Op::Done; p.percent = Some(100); });
        return Ok((0, skipped));
    }
    signal_progress(hwnd, |p| { p.step = 0; p.total = total; p.op = Op::CheckingDeps; p.fraction = 0.0; });
    let mut installed = 0u32;

    for (i, step) in work.iter().enumerate() {
        let step_no = i as u32 + 1;
        match step {
            Work::Dep(dep) => {
                crate::log_line(&format!("ШАГ {step_no}/{total}: ЗАВИСИМОСТЬ {} {}", dep.id, dep.version));
                signal_progress(hwnd, |p| {
                    p.step = step_no; p.total = total; p.item = dep_label(dep); p.op = Op::DownloadingDep;
                    p.bytes_done = 0; p.bytes_total = dep.size; p.percent = Some(0); p.fraction = 0.0;
                });
                if !file_name_safe(&dep.filename) { return Err(format!("недопустимое имя установщика {}", dep.filename)); }
                let file = tmp.join(&dep.filename);
                crate::log_line(&format!("СКАЧИВАНИЕ ЗАВИСИМОСТИ: GET {} -> \"{}\"; ожидается {} байт; SHA-256 {}", dep.url, file.display(), dep.size, dep.sha256));
                let mut last_pct = 101u32;
                let mut last_tick = Instant::now() - Duration::from_secs(1);
                let mut last_log_bucket = 999u32;
                let hash = winhttp::download_file(&dep.url, &file, dep.size, &mut |done, totalb| {
                    let pct = if dep.size > 0 { (done.saturating_mul(100) / dep.size).min(100) as u32 } else { 0 };
                    let now = Instant::now();
                    if pct == last_pct && now.duration_since(last_tick) < Duration::from_millis(200) { return; }
                    last_pct = pct; last_tick = now;
                    let bucket = pct / 10;
                    if bucket != last_log_bucket { last_log_bucket = bucket; crate::log_line(&format!("ЗАГРУЗКА {}: {pct}% — {done} из {totalb} байт ({} / {} МБ)", dep.id, done as f64 / 1048576.0, totalb as f64 / 1048576.0)); }
                    let frac = if totalb > 0 { done as f64 / totalb as f64 * 0.7 } else { 0.0 };
                    signal_progress(hwnd, |p| { p.op = Op::DownloadingDep; p.bytes_done = done; p.bytes_total = dep.size; p.percent = Some(pct); p.fraction = frac; });
                })?;
                crate::log_line(&format!("СКАЧИВАНИЕ ЗАВИСИМОСТИ: получено {} байт, SHA-256 {}", fs::metadata(&file).map(|m| m.len()).unwrap_or(0), hash));
                if !hash.eq_ignore_ascii_case(&dep.sha256) {
                    crate::log_line(&format!("ПРОВЕРКА SHA-256: ОШИБКА для {}; установщик удаляется", dep_label(dep)));
                    let _ = fs::remove_file(&file);
                    return Err(format!("{}: SHA-256 скачанного установщика не совпал с манифестом", dep_label(dep)));
                }
                crate::log_line(&format!("ПРОВЕРКА SHA-256: OK для {} — {}", dep_label(dep), dep.sha256));
                signal_progress(hwnd, |p| { p.op = Op::InstallingDep; p.percent = None; p.fraction = 0.7; });
                let mut install_args = dep.install_args.clone();
                let mut ms_log: Option<PathBuf> = None;
                if dep.kind == "dotnet-desktop" {
                    let lp = crate::log_dir().join(format!("{}-{}-install.log", dep.id, step_no));
                    install_args.push("/log".to_string());
                    install_args.push(lp.to_string_lossy().into_owned());
                    ms_log = Some(lp);
                }
                let code = match run_elevated(&file, &install_args) {
                    Ok(c) => c,
                    Err(e) => { let _ = fs::remove_file(&file); return Err(format!("{}: {e}", dep_label(dep))); }
                };
                if let Some(lp) = &ms_log {
                    if let Ok(meta) = fs::metadata(lp) { crate::log_line(&format!("ЖУРНАЛ УСТАНОВЩИКА: {} — {} байт (сохранён рядом с SiaSetup.log)", lp.display(), meta.len())); }
                }
                let _ = fs::remove_file(&file);
                if ![0u32, 1641, 3010].contains(&code) {
                    return Err(format!("{}: установщик завершился с кодом {code}", dep_label(dep)));
                }
                if !wait_dep_installed(dep) {
                    return Err(format!("{}: установка не подтвердилась после завершения установщика", dep_label(dep)));
                }
                crate::log_line(&format!("ЗАВИСИМОСТЬ: {} подтверждена после установки", dep.id));
                signal_progress(hwnd, |p| { p.fraction = 1.0; p.percent = Some(100); });
            }
            Work::Program(card, live) => {
                let target = base.join(&card.id);
                let zip_path = tmp.join(format!("{}.zip", card.id));
                let stage = tmp.join(format!("stage-{}", card.id));
                let _ = fs::remove_file(&zip_path);
                let _ = fs::remove_dir_all(&stage);
                signal_progress(hwnd, |p| {
                    p.step = step_no; p.total = total; p.item = card.id.clone(); p.op = Op::DownloadingProgram;
                    p.bytes_done = 0; p.bytes_total = live.size; p.percent = Some(0); p.fraction = 0.0;
                });
                crate::log_line(&format!("ШАГ {step_no}/{total}: ПРОГРАММА {} {}", card.id, live.version));
                crate::log_line(&format!("СКАЧИВАНИЕ ПРОГРАММЫ: GET {} -> \"{}\"; ожидается {} байт; SHA-256 {}; цель \"{}\"", live.url, zip_path.display(), live.size, live.sha256, target.display()));
                let mut last_pct = 101u32;
                let mut last_tick = Instant::now() - Duration::from_secs(1);
                let mut last_log_bucket = 999u32;
                let hash = winhttp::download_file(&live.url, &zip_path, live.size, &mut |done, totalb| {
                    let pct = if live.size > 0 { (done.saturating_mul(100) / live.size).min(100) as u32 } else { 0 };
                    let now = Instant::now();
                    if pct == last_pct && now.duration_since(last_tick) < Duration::from_millis(200) { return; }
                    last_pct = pct; last_tick = now;
                    let bucket = pct / 10;
                    if bucket != last_log_bucket { last_log_bucket = bucket; crate::log_line(&format!("ЗАГРУЗКА {}: {pct}% — {done} из {totalb} байт ({} / {} МБ)", card.id, done as f64 / 1048576.0, totalb as f64 / 1048576.0)); }
                    let frac = if totalb > 0 { done as f64 / totalb as f64 * 0.75 } else { 0.0 };
                    signal_progress(hwnd, |p| { p.op = Op::DownloadingProgram; p.bytes_done = done; p.bytes_total = live.size; p.percent = Some(pct); p.fraction = frac; });
                });
                let hash = match hash { Ok(h) => h, Err(e) => { let _ = fs::remove_file(&zip_path); return Err(format!("{}: {e}", card.id)); } };
                crate::log_line(&format!("СКАЧИВАНИЕ ПРОГРАММЫ: {} получено {} байт, SHA-256 {}", card.id, fs::metadata(&zip_path).map(|m| m.len()).unwrap_or(0), hash));
                if !hash.eq_ignore_ascii_case(&live.sha256) {
                    crate::log_line(&format!("ПРОВЕРКА SHA-256: ОШИБКА для {}, временный ZIP удаляется", card.id));
                    let _ = fs::remove_file(&zip_path);
                    return Err(format!("{}: SHA-256 архива не совпал с живым каталогом — распаковка отменена", card.id));
                }
                crate::log_line(&format!("ПРОВЕРКА SHA-256: OK для {} — {}", card.id, live.sha256));
                signal_progress(hwnd, |p| { p.op = Op::Verifying; p.percent = None; p.fraction = 0.75; });
                crate::log_line(&format!("РАСПАКОВКА: {} -> \"{}\"", zip_path.display(), stage.display()));
                let mut last_extract_pct = 101u32;
                let extract_res = zip::extract_zip(&zip_path, &card.id, &stage, &mut |done, totalb| {
                    let pct = if totalb > 0 { (done.saturating_mul(100) / totalb).min(100) as u32 } else { 100 };
                    if pct == last_extract_pct { return; }
                    last_extract_pct = pct;
                    let frac = 0.75 + if totalb > 0 { done as f64 / totalb as f64 * 0.2 } else { 0.2 };
                    signal_progress(hwnd, |p| { p.op = Op::Extracting; p.percent = Some(pct); p.fraction = frac; p.bytes_done = live.size; p.bytes_total = live.size; });
                });
                match extract_res {
                    Err(e) => { crate::log_line(&format!("РАСПАКОВКА: ОШИБКА {} — {e}", card.id)); let _ = fs::remove_file(&zip_path); let _ = fs::remove_dir_all(&stage); return Err(format!("{}: распаковка остановлена: {e}", card.id)); }
                    Ok(count) => crate::log_line(&format!("РАСПАКОВКА: {} — успешно, файлов {count}", card.id)),
                }
                let _ = fs::remove_file(&zip_path);
                let staged_exe = stage.join(format!("{}.exe", card.id));
                let staged_ver = match file_version(&staged_exe) {
                    Some(v) if just_installed_label(&v) => v,
                    _ => { let _ = fs::remove_dir_all(&stage); return Err(format!("{}: в архиве нет читаемого {}.exe", card.id, card.id)); }
                };
                if !version_eq(&staged_ver, &live.version) {
                    let _ = fs::remove_dir_all(&stage);
                    return Err(format!("{}: версия в архиве {staged_ver}, в каталоге {}", card.id, live.version));
                }
                crate::log_line(&format!("ВЕРСИЯ В АРХИВЕ: {} — {staged_ver} совпадает с каталогом {}", card.id, live.version));
                signal_progress(hwnd, |p| { p.op = Op::Copying; p.percent = None; p.fraction = 0.96; });
                crate::log_line(&format!("УСТАНОВКА ФАЙЛОВ: {} -> \"{}\"", stage.display(), target.display()));
                let copy_res = copy_tree(&stage, &target);
                let _ = fs::remove_dir_all(&stage);
                if let Err(e) = copy_res { return Err(format!("{}: {e}", card.id)); }
                let after = file_version(&target.join(format!("{}.exe", card.id))).unwrap_or_default();
                if !version_eq(&after, &live.version) {
                    return Err(format!("{}: после установки версия '{after}', ожидалась '{}'", card.id, live.version));
                }
                crate::log_line(&format!("УСТАНОВЛЕНО: {} версия {after}; цель \"{}\"", card.id, target.display()));
                signal_progress(hwnd, |p| { p.fraction = 1.0; p.percent = Some(100); });
                installed += 1;
            }
        }
    }
    crate::log_line(&format!("УСТАНОВКА: цикл завершён, установлено {installed}, пропущено {skipped}"));
    Ok((installed, skipped))
}
