/* MIT License · Copyright (c) 2026 Elena Me, SiaGlobe, SiaPLC. Source: https://siaplc.ru · Part of SIA GLOBE Ecosystem. · MANIFEST-CODE-MIT */
use crate::app::*;
use crate::model::{Dependency, GitHubLookup, GitHubOffer, LiveRelease, ProgramCard};
use crate::{winhttp, zip};
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::{c_void, OsStr};
use std::fs;
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_CANCELLED, HWND, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows_sys::Win32::Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW, VS_FIXEDFILEINFO};
use windows_sys::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject};
use windows_sys::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_NOCLOSEPROCESS, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW};
use windows_sys::Win32::UI::WindowsAndMessaging::{PostMessageW, SW_HIDE};

fn lock() -> MutexGuard<'static, AppState> { crate::shared().lock().unwrap_or_else(|e| e.into_inner()) }

const CANCEL_ERR: &str = "Установка остановлена пользователем";
fn cancel_requested() -> bool { lock().cancel_requested }
fn cancel_error<T>() -> Result<T, String> { Err(CANCEL_ERR.to_string()) }

fn wide(s: &str) -> Vec<u16> { OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect() }

fn post(hwnd: isize, msg: u32) {
    unsafe { PostMessageW(hwnd as HWND, msg, 0, 0); }
}

/// Файл, через который скрытый повышенный SiaSetup передаёт свой прогресс
/// родительскому окну. Путь задаётся только в дочернем elevated-процессе.
static PROGRESS_RELAY_PATH: OnceLock<PathBuf> = OnceLock::new();
static PROGRESS_RELAY_LAST: Mutex<Option<Instant>> = Mutex::new(None);

fn progress_op_code(op: &Op) -> u64 {
    match op {
        Op::CheckingDeps => 0, Op::DownloadingDep => 1, Op::InstallingDep => 2,
        Op::DownloadingProgram => 3, Op::Verifying => 4, Op::Extracting => 5,
        Op::Copying => 6, Op::Done => 7,
    }
}

fn progress_op_from_code(code: u64) -> Op {
    match code {
        1 => Op::DownloadingDep, 2 => Op::InstallingDep, 3 => Op::DownloadingProgram,
        4 => Op::Verifying, 5 => Op::Extracting, 6 => Op::Copying, 7 => Op::Done,
        _ => Op::CheckingDeps,
    }
}

pub fn elevated_progress_path(result_path: &str) -> PathBuf {
    PathBuf::from(format!("{result_path}.progress"))
}

pub fn set_elevated_progress_path(path: PathBuf) {
    let _ = PROGRESS_RELAY_PATH.set(path);
}

/// Атомарный снимок прогресса для родителя. Файл обновляется не чаще 10 раз
/// в секунду, чтобы быстрый WinHTTP-поток не создавал лишнюю дисковую нагрузку.
fn progress_relay_value(progress: &ProgressState) -> serde_json::Value {
    serde_json::json!({
        "active": progress.active,
        "step": progress.step,
        "total": progress.total,
        "item": progress.item,
        "op": progress_op_code(&progress.op),
        "bytes_done": progress.bytes_done,
        "bytes_total": progress.bytes_total,
        "source": progress.source,
        "url": progress.url,
        "percent": progress.percent,
        "fraction": progress.fraction,
        "speed_bps": progress.speed_bps
    })
}

fn write_progress_relay(progress: &ProgressState) {
    let Some(path) = PROGRESS_RELAY_PATH.get() else { return; };
    {
        let Ok(mut last) = PROGRESS_RELAY_LAST.lock() else { return; };
        if last.map(|t| t.elapsed() < Duration::from_millis(100)).unwrap_or(false) { return; }
        *last = Some(Instant::now());
    }
    let value = progress_relay_value(progress);
    let Ok(bytes) = serde_json::to_vec(&value) else { return; };
    let tmp = PathBuf::from(format!("{}.writing-{}", path.display(), std::process::id()));
    if fs::write(&tmp, &bytes).is_ok() {
        if fs::rename(&tmp, path).is_err() {
            // На Windows rename не всегда заменяет существующий файл.
            let _ = fs::remove_file(path);
            let _ = fs::rename(&tmp, path);
        }
    }
    let _ = fs::remove_file(&tmp);
}

fn signal_progress(hwnd: isize, f: impl FnOnce(&mut ProgressState)) {
    let relay = {
        let mut s = lock();
        f(&mut s.progress);
        if PROGRESS_RELAY_PATH.get().is_some() { Some(s.progress.clone()) } else { None }
    };
    if let Some(progress) = relay { write_progress_relay(&progress); }
    post(hwnd, WM_APP_PROGRESS);
}

fn progress_from_relay(value: &serde_json::Value) -> Option<ProgressState> {
    let op = progress_op_from_code(value.get("op")?.as_u64()?);
    let percent = value.get("percent").and_then(|v| v.as_u64()).map(|v| v.min(100) as u32);
    let mut p = ProgressState::default();
    p.active = true;
    p.step = value.get("step").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
    p.total = value.get("total").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
    p.item = value.get("item").and_then(|v| v.as_str()).unwrap_or("").to_string();
    p.op = op;
    p.bytes_done = value.get("bytes_done").and_then(|v| v.as_u64()).unwrap_or(0);
    p.bytes_total = value.get("bytes_total").and_then(|v| v.as_u64()).unwrap_or(0);
    p.source = value.get("source").and_then(|v| v.as_str()).unwrap_or("").to_string();
    p.url = value.get("url").and_then(|v| v.as_str()).unwrap_or("").to_string();
    p.percent = percent;
    p.fraction = value.get("fraction").and_then(|v| v.as_f64()).unwrap_or(0.0).clamp(0.0, 1.0);
    p.speed_bps = value.get("speed_bps").and_then(|v| v.as_u64()).unwrap_or(0);
    Some(p)
}

/// Родитель читает последний полный снимок и обновляет собственный ProgressState.
fn apply_relay_progress(hwnd: isize, path: &Path) {
    let Ok(text) = fs::read_to_string(path) else { return; };
    let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) else { return; };
    let Some(mut incoming) = progress_from_relay(&value) else { return; };
    {
        let mut s = lock();
        if !s.installing { return; }
        incoming.active = s.progress.active;
        s.progress = incoming;
    }
    post(hwnd, WM_APP_PROGRESS);
}

pub struct LiveCatalog {
    pub store: BTreeMap<String, LiveRelease>,
    pub github: BTreeMap<String, GitHubLookup>,
}

static PRIORITY_PROBE_RUNNING: AtomicBool = AtomicBool::new(false);

/// Применить результат ICMP-замера к состоянию и обновить тихую подпись в окне.
fn apply_priority_probe(probe: &crate::priority::PriorityProbe, hwnd: isize) {
    {
        let mut s = lock();
        s.source_priority = probe.priority;
        s.priority_checked = true;
        s.site_ping_ms = probe.median_rtt_ms;
    }
    crate::log_line(&crate::priority::summary(probe));
    if hwnd != 0 { post(hwnd, WM_APP_PROGRESS); }
}

/// Фоновая автопроверка близости сайта. Не блокирует окно и повторный запуск,
/// пока предыдущий замер ещё идёт, не плодит лишние нити.
pub fn start_priority_probe(hwnd: isize) {
    if PRIORITY_PROBE_RUNNING.swap(true, Ordering::SeqCst) { return; }
    std::thread::spawn(move || {
        let probe = crate::priority::probe_site();
        apply_priority_probe(&probe, hwnd);
        PRIORITY_PROBE_RUNNING.store(false, Ordering::SeqCst);
    });
}

pub fn start_catalog(hwnd: isize) {
    let total = { let s = lock(); s.manifest.programs.len() as u32 };
    if total > 0 {
        let mut s = lock();
        s.catalog_done = 0;
        s.catalog_total = total;
        s.progress = ProgressState { active: true, step: 1, total: 1, fraction: 0.0, percent: Some(0), item: "Проверка каталога GitHub".to_string(), op: Op::CheckingDeps, ..Default::default() };
        drop(s);
        post(hwnd, WM_APP_PROGRESS);
    }
    std::thread::spawn(move || {
        let mut last_done = 0u32;
        let mut segment_started = Instant::now();
        let result = fetch_live_with_progress(|done, total| {
            let now = Instant::now();
            if done != last_done { last_done = done; segment_started = now; }
            let virtual_progress;
            {
                let mut s = lock();
                s.catalog_done = done;
                s.catalog_total = total;
                // Реальные завершённые проверки задают нижнюю границу. Внутри
                // ожидания следующей полоса плавно движется по времени, но
                // не выдаёт себя за готовую: последние 8% сегмента — только
                // после фактического ответа GitHub.
                virtual_progress = if total == 0 { 0.0 }
                    else if done >= total { 1.0 }
                    else {
                        let base = done as f64 / total as f64;
                        let cap = 1.0 / total as f64;
                        let elapsed = now.duration_since(segment_started).as_secs_f64();
                        (base + cap * 0.92 * (elapsed / (elapsed + 0.35))).clamp(0.0, 1.0)
                    };
                s.progress.active = true;
                s.progress.step = 1;
                s.progress.total = 1;
                s.progress.fraction = virtual_progress;
                s.progress.percent = Some((virtual_progress * 100.0).round() as u32);
                s.progress.item = "Проверка каталога GitHub".to_string();
                s.progress.op = Op::CheckingDeps;
            }
            post(hwnd, WM_APP_PROGRESS);
        });
        {
            let mut s = lock();
            s.catalog_loading = false;
            s.catalog_done = 0;
            s.catalog_total = 0;
            s.progress = ProgressState::default();
            match result {
                Ok(cat) => {
                    crate::log_line(&format!("КАТАЛОГ: готово, актуальных версий: {}; GitHub-проверок: {}", cat.store.len(), cat.github.len()));
                    s.live = cat.store; s.github = cat.github; s.catalog_error = None;
                }
                Err(e) => { crate::log_line(&format!("КАТАЛОГ: ОШИБКА — {e}")); s.live.clear(); s.github.clear(); s.catalog_error = Some(e); }
            }
        }
        post(hwnd, WM_APP_CATALOG);
    });
}

pub fn fetch_live() -> Result<LiveCatalog, String> {
    fetch_live_with_progress(|_, _| {})
}

fn fetch_live_with_progress<F: FnMut(u32, u32)>(mut on_github_progress: F) -> Result<LiveCatalog, String> {
    let (url, wanted, schema, self_exe) = {
        let s = lock();
        // В Store/GitHub установщик лежит под штатным именем. Запущенная
        // браузерная копия «… (1).exe» ищет тот же файл, но ставит и
        // обновляет фактически запущенный файл (target_rel).
        let self_exe = s.manifest.programs.iter().find(|p| p.id == "SiaSetup").map(|p| p.source_exe_name()).unwrap_or_else(|| "SiaSetup.exe".to_string());
        (s.manifest.store.catalog_url.clone(), s.manifest.programs.iter().map(|p| p.id.clone()).collect::<Vec<_>>(), s.manifest.store.schema_version, self_exe)
    };
    crate::download_log_line(&format!("КАТАЛОГ: GET {url} (WinHTTP, HTTPS, лимит 2 МБ)"));
    let bytes = winhttp::get_bytes(&url, 2 * 1024 * 1024).map_err(|e| { crate::download_log_line(&format!("КАТАЛОГ: ошибка GET {url}: {e}")); e })?;
    crate::download_log_line(&format!("КАТАЛОГ: получено {} байт от {url}", bytes.len()));
    let v: serde_json::Value = serde_json::from_slice(&bytes).map_err(|e| format!("живой programs.json не разобран: {e}"))?;
    let got_schema = v.get("schema_version").and_then(|x| x.as_u64()).unwrap_or(0) as u32;
    if got_schema != schema { return Err(format!("programs.json: schema_version {got_schema}, ожидалась {schema}")); }
    let arr = v.get("programs").and_then(|x| x.as_array()).ok_or("в programs.json нет массива programs")?;
    let mut out = BTreeMap::new();
    for id in wanted.iter().cloned() {
        let e = arr.iter().find(|x| x.get("id").and_then(|v| v.as_str()).map(|s| s.eq_ignore_ascii_case(&id)).unwrap_or(false))
            .ok_or_else(|| format!("в живом каталоге нет программы {id}"))?;
        let channel = e.get("channel").and_then(|x| x.as_str()).unwrap_or("");
        let downloadable = e.get("downloadable").and_then(|x| x.as_bool()).unwrap_or(false);
        if channel != "release" || !downloadable { return Err(format!("{id}: в Store нет доступного release")); }
        let version = e.get("version").and_then(|x| x.as_str()).unwrap_or("").trim().to_string();
        let mut url = e.get("url").and_then(|x| x.as_str()).unwrap_or("").trim().to_string();
        let mut sha256 = e.get("sha256").and_then(|x| x.as_str()).unwrap_or("").trim().to_ascii_lowercase();
        let mut size = e.get("size").and_then(|x| x.as_u64()).unwrap_or(0);
        // Для строки самоустановки берём именно файл запущенного именного установщика.
        // Адрес корневой записи указывает на базовый SiaSetup.exe и для именного не подходит.
        if id == "SiaSetup" {
            let found = e.get("files").and_then(|x| x.as_array()).and_then(|a| a.iter().find(|f| {
                f.get("name").and_then(|v| v.as_str()).map(|n| n.eq_ignore_ascii_case(&self_exe)).unwrap_or(false)
            }));
            if let Some(f) = found {
                url = f.get("url").and_then(|x| x.as_str()).unwrap_or("").trim().to_string();
                sha256 = f.get("sha256").and_then(|x| x.as_str()).unwrap_or("").trim().to_ascii_lowercase();
                size = f.get("size").and_then(|x| x.as_u64()).unwrap_or(0);
            } else if !self_exe.eq_ignore_ascii_case("SiaSetup.exe") {
                return Err(format!("{id}: в Store нет прямого exe запущенного установщика {self_exe}"));
            }
        }
        if version.is_empty() || !url.starts_with("https://siaplc.ru/") || sha256.len() != 64 || size == 0 {
            return Err(format!("{id}: неполные или недостоверные данные релиза в programs.json"));
        }
        crate::download_log_line(&format!("КАТАЛОГ: {id} -> версия {version}, {} байт, SHA-256 {sha256}, URL {url}, release={downloadable}", size));
        out.insert(id, LiveRelease { version, url, sha256, size });
    }
    // GitHub проверяется первым источником-кандидатом для каждой программы.
    // Ошибка GitHub не блокирует установку: она подробно пишется в журнал,
    // после чего ниже установщик выбирает резервный Sia Store.
    let total_github = wanted.len() as u32;
    let mut github = std::thread::scope(|scope| {
        let mut jobs = Vec::new();
        for id in wanted.iter().cloned() {
            let job_id = id.clone();
            let preferred_self = if job_id == "SiaSetup" { Some(self_exe.clone()) } else { None };
            jobs.push((id, scope.spawn(move || check_github_release(&job_id, preferred_self.as_deref()))));
        }
        let mut map = BTreeMap::new();
        on_github_progress(0, total_github);
        // Ждём именно завершившиеся потоки, чтобы полоса росла по факту
        // готовности каждой GitHub-проверки, а не только в конце всего пакета.
        let mut pending = jobs;
        let mut done = 0u32;
        while !pending.is_empty() {
            let mut still = Vec::new();
            let mut finished_any = false;
            for (id, handle) in pending {
                if handle.is_finished() {
                    let lookup = handle.join().unwrap_or_else(|_| GitHubLookup::Unavailable("внутренняя ошибка потока проверки GitHub".to_string()));
                    map.insert(id, lookup);
                    done += 1;
                    finished_any = true;
                    on_github_progress(done, total_github);
                } else {
                    still.push((id, handle));
                }
            }
            pending = still;
            if !pending.is_empty() {
                if !finished_any { std::thread::sleep(Duration::from_millis(40)); }
                on_github_progress(done, total_github);
            }
        }
        map
    });
    // Резерв GitHub без API не делает лишний медленный запрос Content-Length,
    // если версия, имя файла и SHA-256 совпали со Store: это тот же проверенный файл.
    // Для SiaSetup старая GitHub-версия не может быть выбрана, если Store новее.
    let mut needs_size: Vec<(String, String)> = Vec::new();
    for (id, lookup) in github.iter_mut() {
        let GitHubLookup::Offer(o) = lookup else { continue; };
        if o.size != 0 { continue; }
        let store_name = out.get(id).and_then(|s| s.url.rsplit('/').next()).unwrap_or("");
        if let Some(store) = out.get(id) {
            if version_cmp(&o.version, &store.version) == 0
                && o.file_name.eq_ignore_ascii_case(store_name)
                && o.sha256.eq_ignore_ascii_case(&store.sha256) {
                o.size = store.size;
                crate::download_log_line(&format!("GITHUB: {id} — размер {} байт взят из Store: версия {}, имя файла и SHA-256 совпали", o.size, o.version));
                continue;
            }
        }
        if id == "SiaSetup" && version_cmp(&o.version, env!("CARGO_PKG_VERSION")) <= 0 { continue; }
        needs_size.push((id.clone(), o.url.clone()));
    }
    for (id, url) in needs_size {
        match winhttp::content_length(&url) {
            Ok(sz) if sz > 0 => { if let Some(GitHubLookup::Offer(o)) = github.get_mut(&id) { o.size = sz; } }
            Ok(_) => { github.insert(id.clone(), GitHubLookup::Unavailable(format!("GitHub вернул нулевой размер файла: {url}"))); }
            Err(e) => { github.insert(id.clone(), GitHubLookup::Unavailable(format!("Content-Length файла без API: {e}"))); }
        }
    }
    Ok(LiveCatalog { store: out, github })
}

/// Взять из уже полученного programs.json только карточку SiaSetup.
/// Отдельный путь нужен автообновлению: оно не ждёт GitHub и не тянет
/// каталог выбранного пользователем комплекта.
fn self_release_from_site_catalog(v: &serde_json::Value, schema: u32, self_exe: &str) -> Result<LiveRelease, String> {
    let got_schema = v.get("schema_version").and_then(|x| x.as_u64()).unwrap_or(0) as u32;
    if got_schema != schema { return Err(format!("programs.json: schema_version {got_schema}, ожидалась {schema}")); }
    let arr = v.get("programs").and_then(|x| x.as_array()).ok_or("в programs.json нет массива programs")?;
    let e = arr.iter().find(|x| x.get("id").and_then(|v| v.as_str()).map(|s| s.eq_ignore_ascii_case("SiaSetup")).unwrap_or(false))
        .ok_or("в живом каталоге нет программы SiaSetup")?;
    let channel = e.get("channel").and_then(|x| x.as_str()).unwrap_or("");
    let downloadable = e.get("downloadable").and_then(|x| x.as_bool()).unwrap_or(false);
    if channel != "release" || !downloadable { return Err("SiaSetup: в Store нет доступного release".to_string()); }
    let version = e.get("version").and_then(|x| x.as_str()).unwrap_or("").trim().to_string();
    let mut url = e.get("url").and_then(|x| x.as_str()).unwrap_or("").trim().to_string();
    let mut sha256 = e.get("sha256").and_then(|x| x.as_str()).unwrap_or("").trim().to_ascii_lowercase();
    let mut size = e.get("size").and_then(|x| x.as_u64()).unwrap_or(0);
    if let Some(f) = e.get("files").and_then(|x| x.as_array()).and_then(|a| a.iter().find(|f| {
        f.get("name").and_then(|v| v.as_str()).map(|n| n.eq_ignore_ascii_case(self_exe)).unwrap_or(false)
    })) {
        url = f.get("url").and_then(|x| x.as_str()).unwrap_or("").trim().to_string();
        sha256 = f.get("sha256").and_then(|x| x.as_str()).unwrap_or("").trim().to_ascii_lowercase();
        size = f.get("size").and_then(|x| x.as_u64()).unwrap_or(0);
    }
    if version.is_empty() || !url.starts_with("https://siaplc.ru/") || sha256.len() != 64 || !sha256.bytes().all(|b| b.is_ascii_hexdigit()) || size == 0 {
        return Err("SiaSetup: неполные или недостоверные данные релиза на сайте Sia Store".to_string());
    }
    Ok(LiveRelease { version, url, sha256, size })
}

/// Первый и единственный запрос автообновления — к сайту Sia Store.
/// GitHub для проверки самого установщика не опрашивается: сайт быстрее.
fn fetch_self_release_from_site() -> Result<LiveRelease, String> {
    let (url, schema, self_exe) = {
        let s = lock();
        let self_exe = s.full_manifest.programs.iter().find(|p| p.id == "SiaSetup").map(|p| p.source_exe_name()).unwrap_or_else(|| "SiaSetup.exe".to_string());
        (s.full_manifest.store.catalog_url.clone(), s.full_manifest.store.schema_version, self_exe)
    };
    let started = Instant::now();
    crate::log_line(&format!("АВТООБНОВЛЕНИЕ: первый запрос — сайт Sia Store, GET {url}"));
    crate::download_log_line(&format!("АВТООБНОВЛЕНИЕ: GET {url} (только сайт, GitHub не опрашивается)"));
    let bytes = winhttp::get_bytes(&url, 2 * 1024 * 1024).map_err(|e| format!("сайт Sia Store: {e}"))?;
    let v: serde_json::Value = serde_json::from_slice(&bytes).map_err(|e| format!("живой programs.json не разобран: {e}"))?;
    let live = self_release_from_site_catalog(&v, schema, &self_exe)?;
    crate::log_line(&format!("АВТООБНОВЛЕНИЕ: сайт ответил за {} мс — SiaSetup {}, {} байт, SHA-256 {}", started.elapsed().as_millis(), live.version, live.size, live.sha256));
    crate::download_log_line(&format!("АВТООБНОВЛЕНИЕ: сайт — SiaSetup {} по URL {}, SHA-256 {}, размер {}", live.version, live.url, live.sha256, live.size));
    Ok(live)
}

/// Обязательная самопроверка до создания окна. Если сайт предлагает версию
/// новее запущенной, проверенный exe сразу заменяет текущий, запускается новая
/// версия, а старый процесс завершает запуск. Ошибка сети или загрузки не
/// блокирует работу: текущая версия продолжает запуск и пишет причину в журнал.
pub fn auto_self_update_on_startup() -> Result<bool, String> {
    let current_version = env!("CARGO_PKG_VERSION");
    crate::log_line(&format!("АВТООБНОВЛЕНИЕ: старт проверки SiaSetup {current_version}; приоритет — сайт Sia Store"));
    let live = fetch_self_release_from_site()?;
    if version_cmp(&live.version, current_version) <= 0 {
        crate::log_line(&format!("АВТООБНОВЛЕНИЕ: установленная версия {current_version} актуальна, новая не требуется"));
        return Ok(false);
    }
    crate::log_line(&format!("АВТООБНОВЛЕНИЕ: на сайте {} новее установленной {} — начинаю первоочередное обновление себя", live.version, current_version));
    let card = {
        let s = lock();
        s.full_manifest.programs.iter().find(|p| p.id == "SiaSetup").cloned()
    }.ok_or_else(|| "во вшитом манифесте нет карточки SiaSetup".to_string())?;
    let current = std::env::current_exe().map_err(|e| format!("не определить путь запущенного SiaSetup: {e}"))?;
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let tmp = std::env::temp_dir().join(format!("SiaSetup-autoupdate-{}-{stamp}", std::process::id()));
    fs::create_dir_all(&tmp).map_err(|e| format!("не создать временную папку автообновления {}: {e}", tmp.display()))?;
    let launched = (|| -> Result<u32, String> {
        let target = current.clone();
        let staged_exe_name = card.target_rel();
        let download_path = tmp.join(&staged_exe_name);
        let stage = tmp.join("stage-SiaSetup");
        let staged_ver = prepare_program_archive(0, 1, 1, &card, &live, ReleaseSource::Store, &download_path, &stage, &target)?;
        crate::log_line(&format!("АВТООБНОВЛЕНИЕ: EXE ПОДТВЕРЖДЁН — {staged_ver}, сайт Sia Store, VERSIONINFO и SHA-256 совпали"));
        let staged_exe = stage.join(&staged_exe_name);
        let replaced = install_self_binary(&staged_exe, &target, &live)?;
        let _ = fs::remove_dir_all(&stage);
        if !replaced { return Err("SiaSetup скачан и проверен, но целью был не запущенный exe — автообновление не выполнено".to_string()); }
        let after = live.version.clone();
        if !version_eq(&after, &live.version) { return Err(format!("после автообновления версия '{after}', ожидалась '{}'", live.version)); }
        lock().self_in_place_updated = true;
        crate::log_line(&format!("АВТООБНОВЛЕНИЕ: SiaSetup обновлён {current_version} -> {after}; цель \"{}\"", target.display()));
        launch_after_auto_update(&target).map_err(|e| format!("новая версия {after} записана, но автоматически запустить её не удалось: {e}"))
    })();
    let _ = fs::remove_dir_all(&tmp);
    match launched {
        Ok(pid) => {
            crate::log_line(&format!("АВТООБНОВЛЕНИЕ: новая версия {} запущена, PID {pid}; старый процесс PID {} завершает запуск без окна", live.version, std::process::id()));
            Ok(true)
        }
        Err(e) => {
            let mut s = lock();
            s.self_in_place_updated = false;
            s.progress = ProgressState::default();
            Err(e)
        }
    }
}

fn checksum_for(sums: &str, file_name: &str) -> Option<String> {
    for raw in sums.lines() {
        let line = raw.trim();
        if line.is_empty() { continue; }
        let mut parts = line.splitn(2, |c: char| c == ' ' || c == '\t').filter(|p| !p.is_empty());
        let Some(sha) = parts.next() else { continue; };
        let Some(name) = parts.next() else { continue; };
        let name = name.trim().trim_start_matches('*');
        if !name.eq_ignore_ascii_case(file_name) { continue; }
        let sha = sha.trim().to_ascii_lowercase();
        if sha.len() == 64 && sha.bytes().all(|b| b.is_ascii_hexdigit()) { return Some(sha); }
    }
    None
}

fn checksum_entries(sums: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for raw in sums.lines() {
        let line = raw.trim();
        if line.is_empty() { continue; }
        let mut parts = line.splitn(2, |c: char| c == ' ' || c == '\t').filter(|p| !p.is_empty());
        let Some(sha) = parts.next() else { continue; };
        let Some(name) = parts.next() else { continue; };
        let name = name.trim().trim_start_matches('*').to_string();
        let sha = sha.trim().to_ascii_lowercase();
        if sha.len() == 64 && sha.bytes().all(|b| b.is_ascii_hexdigit()) { out.push((sha, name)); }
    }
    out
}

fn parse_github_api_release(id: &str, repo: &str, bytes: &[u8], preferred_self: Option<&str>) -> Result<GitHubOffer, String> {
    let root: serde_json::Value = serde_json::from_slice(&bytes).map_err(|e| format!("ответ GitHub Releases не разобран: {e}"))?;
    if root.get("draft").and_then(|x| x.as_bool()).unwrap_or(false) || root.get("prerelease").and_then(|x| x.as_bool()).unwrap_or(false) {
        return Err("GitHub вернул черновик или prerelease вместо стабильного релиза".to_string());
    }
    let tag = root.get("tag_name").and_then(|x| x.as_str()).unwrap_or("").trim().to_string();
    let version = tag.trim_start_matches(['v', 'V']).to_string();
    if tag.is_empty() || version.is_empty() || !version.chars().next().map(|c| c.is_ascii_digit()).unwrap_or(false) {
        return Err(format!("у последнего релиза GitHub нет корректного тега версии: \"{tag}\""));
    }
    let page_url = root.get("html_url").and_then(|x| x.as_str()).unwrap_or("").to_string();
    let assets = root.get("assets").and_then(|x| x.as_array()).ok_or("у релиза GitHub нет assets")?;
    let want_exe = id == "SiaSetup";
    let expected_self = preferred_self.filter(|s| !s.is_empty()).unwrap_or("SiaSetup.exe");
    let zip = assets.iter().find(|a| a.get("name").and_then(|x| x.as_str()).map(|n| {
        let low = n.to_ascii_lowercase();
        if want_exe { low == expected_self.to_ascii_lowercase() } else { low.ends_with(".zip") }
    }).unwrap_or(false))
        .ok_or_else(|| if want_exe { format!("в последнем релизе GitHub нет {expected_self}") } else { "в последнем релизе GitHub нет ZIP-архива".to_string() })?;
    let file_name = zip.get("name").and_then(|x| x.as_str()).unwrap_or("").trim().to_string();
    let url = zip.get("browser_download_url").and_then(|x| x.as_str()).unwrap_or("").trim().to_string();
    let size = zip.get("size").and_then(|x| x.as_u64()).unwrap_or(0);
    if file_name.is_empty() || !url.starts_with("https://github.com/") || size == 0 {
        return Err(format!("у файла GitHub некорректные имя, размер или ссылка: \"{file_name}\""));
    }
    let sums_asset = assets.iter().find(|a| a.get("name").and_then(|x| x.as_str()).map(|n| n.eq_ignore_ascii_case("SHA256SUMS.txt")).unwrap_or(false))
        .ok_or("в релизе GitHub нет SHA256SUMS.txt")?;
    let sums_url = sums_asset.get("browser_download_url").and_then(|x| x.as_str()).unwrap_or("").trim().to_string();
    if !sums_url.starts_with("https://github.com/") { return Err("у SHA256SUMS.txt GitHub нет корректной HTTPS-ссылки".to_string()); }
    crate::download_log_line(&format!("GITHUB: {id} — GET {sums_url}"));
    let sums_bytes = winhttp::get_bytes(&sums_url, 2 * 1024 * 1024).map_err(|e| format!("GET SHA256SUMS.txt: {e}"))?;
    let sums_text = String::from_utf8_lossy(&sums_bytes);
    let sha256 = checksum_for(&sums_text, &file_name).ok_or_else(|| format!("в SHA256SUMS.txt GitHub не найден SHA-256 для {file_name}"))?;
    Ok(GitHubOffer { repo: repo.to_string(), tag, version, file_name, url, sha256, size, page_url })
}

/// Если анонимный GitHub API упёрся в лимит (HTTP 403) или недоступен, читаем
/// SHA256SUMS.txt стабильной ссылки последнего релиза. Для SiaSetup берём
/// SiaSetup.exe и версию из комментария, для остальных — ZIP и версию из имени.
/// API-токен и учётные данные не нужны.
fn resolve_github_without_api(id: &str, repo: &str, preferred_self: Option<&str>) -> Result<GitHubOffer, String> {
    let sums_url = format!("https://github.com/{repo}/releases/latest/download/SHA256SUMS.txt");
    crate::download_log_line(&format!("GITHUB: {id} — GET {sums_url} (резерв без API)"));
    let sums_bytes = winhttp::get_bytes(&sums_url, 2 * 1024 * 1024).map_err(|e| format!("GET SHA256SUMS.txt без API: {e}"))?;
    let sums_text = String::from_utf8_lossy(&sums_bytes);
    let prefix = format!("{id}-");
    let is_self = id == "SiaSetup";
    let expected_self = preferred_self.filter(|s| !s.is_empty()).unwrap_or("SiaSetup.exe");
    let (sha256, file_name) = checksum_entries(&sums_text).into_iter()
        .find(|(_, name)| if is_self { name.eq_ignore_ascii_case(expected_self) } else { name.to_ascii_lowercase().ends_with(".zip") && name.starts_with(&prefix) })
        .ok_or_else(|| format!("в SHA256SUMS.txt последнего релиза GitHub нет {}", if is_self { expected_self } else { "ZIP" }))?;
    if is_self {
        let version = sums_text.lines().find_map(|l| l.strip_prefix("# SiaSetup version ").map(str::trim))
            .filter(|v| !v.is_empty() && v.split('.').all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit())))
            .ok_or("в SHA256SUMS.txt GitHub нет строки # SiaSetup version X.Y.Z")?.to_string();
        let tag = format!("v{version}");
        let url = format!("https://github.com/{repo}/releases/latest/download/{file_name}");
        return Ok(GitHubOffer { repo: repo.to_string(), tag, version, file_name, url, sha256, size: 0, page_url: format!("https://github.com/{repo}/releases/latest") });
    }
    let rest = file_name.strip_prefix(&prefix).ok_or("имя ZIP не начинается с ID программы")?;
    let version = rest.split("-release").next().unwrap_or("").to_string();
    if version.is_empty() || version.split('.').any(|p| p.is_empty() || !p.chars().all(|c| c.is_ascii_digit())) {
        return Err(format!("не удалось определить версию GitHub из имени ZIP \"{file_name}\""));
    }
    let tag = format!("v{version}");
    let url = format!("https://github.com/{repo}/releases/latest/download/{file_name}");
    Ok(GitHubOffer { repo: repo.to_string(), tag, version, file_name, url, sha256, size: 0,
                     page_url: format!("https://github.com/{repo}/releases/latest") })
}

fn resolve_github_offer(id: &str, repo: &str, preferred_self: Option<&str>) -> Result<GitHubOffer, String> {
    let api = format!("https://api.github.com/repos/{repo}/releases/latest");
    crate::download_log_line(&format!("GITHUB: {id} — GET {api}"));
    match winhttp::get_bytes(&api, 2 * 1024 * 1024) {
        Ok(bytes) => parse_github_api_release(id, repo, &bytes, preferred_self),
        Err(api_error) => {
            crate::log_line(&format!("GITHUB: {id} — API недоступен ({api_error}); проверяю GitHub без API по SHA256SUMS.txt последнего релиза"));
            crate::download_log_line(&format!("GITHUB: {id} — API не сработал: {api_error}; перехожу на releases/latest/download/SHA256SUMS.txt"));
            match resolve_github_without_api(id, repo, preferred_self) {
                Ok(o) => {
                    let size_text = if o.size > 0 { format!("{} байт", o.size) } else { "размер уточняется по Store".to_string() };
                    crate::download_log_line(&format!("GITHUB: {id} — GitHub без API подтвердил версию {}: файл \"{}\", {}, SHA-256 {}; URL {}", o.version, o.file_name, size_text, o.sha256, o.url));
                    Ok(o)
                }
                Err(fallback_error) => Err(format!("API: {api_error}; без API: {fallback_error}")),
            }
        }
    }
}

fn check_github_release(id: &str, preferred_self: Option<&str>) -> GitHubLookup {
    let repo = format!("SiaGlobe-dev/{id}");
    crate::log_line(&format!("GITHUB: {id} — проверяю последний релиз {repo}"));
    match resolve_github_offer(id, &repo, preferred_self) {
        Ok(o) => {
            let size_text = if o.size > 0 { format!("{} байт", o.size) } else { "размер уточняется отдельно".to_string() };
            crate::download_log_line(&format!("GITHUB: {id} — релиз {} (версия {}), файл \"{}\", {}, SHA-256 {}; URL {}; страница {}", o.tag, o.version, o.file_name, size_text, o.sha256, o.url, o.page_url));
            let checked_name = if id == "SiaSetup" { preferred_self.filter(|s| !s.is_empty()).unwrap_or("SiaSetup.exe") } else { "ZIP" };
            crate::log_line(&format!("GITHUB: {id} — версия {} (тег {}), {} и SHA-256 проверены", o.version, o.tag, checked_name));
            GitHubLookup::Offer(o)
        }
        Err(e) => {
            crate::log_line(&format!("GITHUB: {id} — ПРОБЛЕМА: {e}; GitHub не выбран, перехожу к Sia Store"));
            GitHubLookup::Unavailable(e)
        }
    }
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

pub fn dep_installed(d: &Dependency) -> bool {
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

pub fn version_cmp(a: &str, b: &str) -> i32 {
    let (mut x, mut y) = (parse_version(a), parse_version(b));
    while x.last() == Some(&0) { x.pop(); }
    while y.last() == Some(&0) { y.pop(); }
    if x == y { return 0; }
    x.partial_cmp(&y).map(|o| if o.is_lt() { -1 } else { 1 }).unwrap_or(0)
}

pub fn version_eq(a: &str, b: &str) -> bool { version_cmp(a, b) == 0 }

pub fn file_version(path: &Path) -> Option<String> {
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

/// Локально установленная версия в выбранной целевой папке: SiaSetup.exe в
/// корне, остальные — в <база>\<ID>\<ID>.exe. Читается VERSIONINFO файла.
pub fn installed_version_for(base: &Path, card: &ProgramCard) -> Option<String> {
    let rel = card.target_rel();
    if card.is_apk() {
        let folder = base.join(rel);
        if !folder.join(card.artifact_name()).is_file() { return None; }
        let marker = folder.join(format!("{}.version", card.id));
        let v = fs::read_to_string(marker).ok()?.trim().to_string();
        return just_installed_label(&v).then_some(v);
    }
    let exe = if card.id == "SiaSetup" { base.join(rel) } else { base.join(rel).join(format!("{}.exe", card.id)) };
    file_version(&exe).filter(|v| just_installed_label(v))
}

/// Короткая запись VERSIONINFO: 0.5.519.0 -> 0.5.519.
pub fn short_version(version: &str) -> String {
    let mut parts: Vec<&str> = version.trim().trim_start_matches(['v', 'V']).split('.').collect();
    while parts.len() > 1 && parts.last().map(|p| p.parse::<u64>().map(|n| n == 0).unwrap_or(false)).unwrap_or(false) { parts.pop(); }
    parts.join(".")
}

fn just_installed_label(version: &str) -> bool { !version.is_empty() && version != "0.0.0.0" }

fn quote_win_arg(s: &str) -> String {
    if s.is_empty() { return "\"\"".to_string(); }
    if !s.contains([' ', '\t', '"']) { return s.to_string(); }
    // CommandLineToArgvW: перед кавычкой ставится 2n+1 обратных слэшей,
    // перед закрывающей кавычкой — 2n. Иначе путь с пробелом и обратным
    // слэшем на конце (или в кавычках) разваливается на лишние аргументы.
    let mut out = String::from("\"");
    let mut backslashes = 0usize;
    for ch in s.chars() {
        if ch == '\\' {
            backslashes += 1;
            out.push('\\');
        } else if ch == '"' {
            out.extend(std::iter::repeat('\\').take(backslashes + 1));
            out.push('"');
            backslashes = 0;
        } else {
            out.push(ch);
            backslashes = 0;
        }
    }
    out.extend(std::iter::repeat('\\').take(backslashes));
    out.push('"');
    out
}

fn run_elevated(path: &Path, args: &[String]) -> Result<u32, String> {
    run_elevated_inner(path, args, None)
}

fn run_elevated_with_progress(path: &Path, args: &[String], hwnd: isize, relay_path: &Path) -> Result<u32, String> {
    run_elevated_inner(path, args, Some((hwnd, relay_path)))
}

fn run_elevated_inner(path: &Path, args: &[String], progress: Option<(isize, &Path)>) -> Result<u32, String> {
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
    let started = Instant::now();
    let limit = Duration::from_secs(20 * 60);
    let wait;
    loop {
        let elapsed = started.elapsed();
        if elapsed >= limit {
            unsafe { CloseHandle(info.hProcess); }
            return Err(format!("установщик {} не завершился за 20 минут", path.display()));
        }
        let slice_ms = if progress.is_some() { 100 } else { (limit - elapsed).as_millis().min(u32::MAX as u128) as u32 };
        let current = unsafe { WaitForSingleObject(info.hProcess, slice_ms.max(1)) };
        if let Some((hwnd, relay)) = progress { apply_relay_progress(hwnd, relay); }
        if current == WAIT_OBJECT_0 { wait = current; break; }
        if current == WAIT_TIMEOUT { continue; }
        if current == 0xFFFF_FFFF {
            unsafe { CloseHandle(info.hProcess); }
            return Err(format!("не дождаться завершения {} (WaitForSingleObject failed)", path.display()));
        }
    }
    if let Some((hwnd, relay)) = progress { apply_relay_progress(hwnd, relay); }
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

const FILE_RETRY_MAX: u32 = 12;

/// Повторить файловую операцию, если Windows временно не отдаёт файл
/// (5 ACCESS_DENIED, 32/33 sharing violation). Каждый повтор и его причина
/// попадают в основной журнал: по нему видно, был ли это один занятый файл,
/// сколько раз и с какой задержкой установщик пробовал его освободить.
fn retry_busy(operation: &str, mut f: impl FnMut() -> io::Result<()>) -> io::Result<()> {
    let mut retries = 0u32;
    loop {
        match f() {
            Ok(()) => {
                if retries > 0 {
                    crate::log_line(&format!("ФАЙЛ: {operation} — успешно с попытки {} после повторов", retries + 1));
                }
                return Ok(());
            }
            Err(e) if matches!(e.raw_os_error(), Some(5) | Some(32) | Some(33)) && retries < FILE_RETRY_MAX => {
                let delay = (250u64 * (retries as u64 + 1)).min(1000);
                crate::log_line(&format!(
                    "ФАЙЛ: {operation} — попытка {} из {} не удалась: {e}; повтор {retries}/{FILE_RETRY_MAX} через {delay} мс",
                    retries + 1, FILE_RETRY_MAX + 1, retries = retries + 1
                ));
                retries += 1;
                std::thread::sleep(Duration::from_millis(delay));
            }
            Err(e) => {
                crate::log_line(&format!(
                    "ФАЙЛ: {operation} — НЕ УДАЛОСЬ с попытки {} из {}: {e}; повторы прекращены",
                    retries + 1, FILE_RETRY_MAX + 1
                ));
                return Err(e);
            }
        }
    }
}

fn copy_tree(from: &Path, to: &Path) -> Result<(), String> {
    crate::log_line(&format!("ФАЙЛЫ: папка \"{}\" -> \"{}\"", from.display(), to.display()));
    fs::create_dir_all(to).map_err(|e| format!("не создать папку {}: {e}", to.display()))?;
    let mut entries: Vec<_> = fs::read_dir(from).map_err(|e| format!("не прочитать {}: {e}", from.display()))?
        .filter_map(|x| x.ok()).collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        if cancel_requested() { return cancel_error(); }
        let p = e.path();
        let dst = to.join(e.file_name());
        if p.is_dir() { copy_tree(&p, &dst)?; }
        else {
            if cancel_requested() { return cancel_error(); }
            let tmp = to.join(format!(".{}.siasetup-new-{}", e.file_name().to_string_lossy(), std::process::id()));
            let size = e.metadata().map(|m| m.len()).unwrap_or(0);
            crate::log_line(&format!("ФАЙЛ: копирую \"{}\" -> \"{}\" ({size} байт)", p.display(), dst.display()));
            retry_busy(&format!("записать временную копию \"{}\"", tmp.display()), || fs::copy(&p, &tmp).map(|_| ())).map_err(|err| {
                let _ = fs::remove_file(&tmp);
                format!("файл занят или недоступен: {} ({err}). Закройте программу и повторите установку.", dst.display())
            })?;
            retry_busy(&format!("заменить \"{}\"", dst.display()), || fs::rename(&tmp, &dst)).map_err(|err| {
                let _ = fs::remove_file(&tmp);
                format!("не заменить файл {} ({err}). Возможно, программа запущена — закройте её и повторите.", dst.display())
            })?;
            crate::log_line(&format!("ФАЙЛ: заменён \"{}\" -> \"{}\" ({size} байт) — успешно", p.display(), dst.display()));
            crate::download_log_line(&format!("ФАЙЛ: скопирован {} -> {} ({size} байт)", p.display(), dst.display()));
        }
    }
    Ok(())
}

/// Почему выбранным программам нужен повышенный токен. Обычные программы в
/// доступной пользователю папке не требуют UAC; службы и защищённые каталоги требуют.
fn selected_elevation_reason(base: &Path, selected: &[ProgramCard]) -> Option<String> {
    if crate::runtime_control::is_elevated() {
        return None;
    }
    for card in selected {
        if card.is_apk() {
            continue;
        }
        let target_dir = base.join(card.target_rel());
        if card.id == "SiaSetup" {
            // Сам SiaSetup не останавливаем: его запущенный exe подменяется
            // штатным механизмом rename. Но запись в защищённую папку всё
            // равно требует повышенного токена.
            if !crate::runtime_control::directory_writable(&target_dir) {
                return Some(format!("{}: текущему пользователю недоступна запись в {}", card.id, target_dir.display()));
            }
            continue;
        }
        let exe = target_dir.join(format!("{}.exe", card.id));
        if let Some(reason) = crate::runtime_control::needs_elevation(&exe, &target_dir) {
            return Some(format!("{}: {reason}", card.id));
        }
    }
    None
}

/// Повторный запуск SiaSetup через UAC (runas) с тем же выбором. Дочерний
/// процесс пишет итог в отдельный файл: stdout у скрытого elevated-процесса
/// нельзя надёжно прочитать. До остановки служб и замены файлов UAC-запрос
/// либо возвращает права, либо отменяется без изменений.
fn run_elevated_install(hwnd: isize, base: &Path, selected: &[ProgramCard]) -> Result<InstallReport, String> {
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let result_path = std::env::temp_dir().join(format!("SiaSetup-elevated-{}-{stamp}.json", std::process::id()));
    let progress_path = elevated_progress_path(&result_path.to_string_lossy());
    let _ = fs::remove_file(&result_path);
    let _ = fs::remove_file(&progress_path);
    let ids: Vec<String> = selected.iter().map(|c| c.id.clone()).collect();
    let bundle = lock().bundle_profile.clone();
    let exe = std::env::current_exe().map_err(|e| format!("не определить путь SiaSetup для повышения прав: {e}"))?;
    let args = vec![
        "--elevated-install".to_string(),
        result_path.to_string_lossy().into_owned(),
        base.to_string_lossy().into_owned(),
        ids.join(","),
        "--bundle".to_string(),
        bundle,
    ];
    crate::log_line(&format!(
        "ПРАВА: обычного токена недостаточно; запрашиваю UAC и перезапускаю SiaSetup с повышенными правами ДО остановки служб и замены файлов; выбор: {}",
        ids.join(", ")
    ));
    let exit = match run_elevated_with_progress(&exe, &args, hwnd, &progress_path) {
        Ok(code) => code,
        Err(e) => {
            let _ = fs::remove_file(&progress_path);
            crate::log_line(&format!("ПРАВА: повышенный процесс не выполнен: {e}"));
            return Err(format!("SiaSetup: повышение прав: {e}"));
        }
    };
    let raw = fs::read_to_string(&result_path).ok();
    let _ = fs::remove_file(&result_path);
    let _ = fs::remove_file(&progress_path);
    let Some(raw) = raw else {
        return Err(format!("SiaSetup: повышенный процесс завершился с кодом {exit}, но не передал результат установки"));
    };
    let value: serde_json::Value = serde_json::from_str(&raw)
        .map_err(|e| format!("SiaSetup: повреждён результат повышенного процесса: {e}"))?;
    let ok = value.get("ok").and_then(|v| v.as_bool()).unwrap_or(false);
    if exit != 0 || !ok {
        let error = value.get("error").and_then(|v| v.as_str()).unwrap_or("неизвестная ошибка");
        let message = if error.trim().is_empty() { format!("повышенный процесс завершился с кодом {exit}") } else { error.to_string() };
        crate::log_line(&format!("ПРАВА: повышенный процесс сообщил ошибку (код {exit}): {message}"));
        return Err(message);
    }
    let installed = value.get("installed").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
    let skipped = value.get("skipped").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
    if let Some(list) = value.get("ids").and_then(|v| v.as_array()) {
        let mut state = lock();
        for id in list.iter().filter_map(|v| v.as_str()) {
            if !state.installed_this_run.iter().any(|x| x.eq_ignore_ascii_case(id)) {
                state.installed_this_run.push(id.to_string());
            }
        }
    }
    crate::log_line(&format!("ПРАВА: повышенная установка завершена: установлено {installed}, пропущено {skipped}"));
    Ok(InstallReport { installed, skipped, relaunch: None })
}

fn old_copy_path(current: &Path) -> PathBuf {
    let mut name = current.as_os_str().to_os_string();
    name.push(".old");
    PathBuf::from(name)
}

fn path_key(path: &Path) -> String {
    fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
        .to_string_lossy().trim_start_matches("\\\\?\\").replace('/', "\\").to_lowercase()
}

/// Удалить SiaSetup.exe.old, оставшийся от прошлого самообновления.
pub fn cleanup_old_self() {
    let Ok(current) = std::env::current_exe() else { return; };
    let old = old_copy_path(&current);
    if old.is_file() {
        crate::log_line(&format!("ОЧИСТКА: удаляю прежнюю копию SiaSetup \"{}\"", old.display()));
        match fs::remove_file(&old) {
            Ok(()) => crate::log_line("ОЧИСТКА: прежняя копия удалена"),
            Err(e) => {
                // При автоматическом перезапуске новый процесс стартует, пока старый
                // ещё держит свой образ. Ждём его штатного выхода и удаляем .old в фоне.
                crate::log_line(&format!("ОЧИСТКА: \"{}\" ещё занят прежним процессом ({e}); жду его завершения и повторю", old.display()));
                std::thread::spawn(move || {
                    let mut last = e;
                    for _ in 0..60 {
                        std::thread::sleep(Duration::from_millis(200));
                        if !old.exists() { crate::log_line("ОЧИСТКА: прежняя копия уже удалена"); return; }
                        match fs::remove_file(&old) {
                            Ok(()) => { crate::log_line("ОЧИСТКА: прежняя копия удалена после завершения старого процесса"); return; }
                            Err(err) => last = err,
                        }
                    }
                    crate::log_line(&format!("ОЧИСТКА: не удалось удалить \"{}\" ({last}); повторим при следующем запуске", old.display()));
                });
            }
        }
    }
}

/// Установить проверенный staged SiaSetup.exe в <base>\SiaSetup.exe.
/// Если целью является сам запущенный файл: сначала пишем новый файл во временное
/// имя, переименовываем работающий exe в .old, затем ставим новый на его место.
/// При сбое второго переименования возвращаем .old обратно. Возвращает true,
/// если подменён именно запущенный exe (новая версия заработает после перезапуска).
fn install_self_binary(staged: &Path, target: &Path, live: &LiveRelease) -> Result<bool, String> {
    let current = std::env::current_exe().map_err(|e| format!("не определить путь запущенного SiaSetup: {e}"))?;
    let parent = target.parent().ok_or_else(|| format!("недопустимый путь SiaSetup: {}", target.display()))?;
    fs::create_dir_all(parent).map_err(|e| format!("не создать папку {}: {e}", parent.display()))?;
    let in_place = path_key(&current) == path_key(target);
    let tmp = parent.join(format!(".SiaSetup.new-{}.exe", std::process::id()));
    let _ = fs::remove_file(&tmp);
    crate::log_line(&format!("SiaSetup: подготовка новой копии \"{}\" -> \"{}\"; запущенный \"{}\"; подмена запущенного: {}", staged.display(), tmp.display(), current.display(), in_place));
    if let Err(e) = retry_busy(&format!("записать новую копию SiaSetup \"{}\"", tmp.display()), || fs::copy(staged, &tmp).map(|_| ())) {
        let _ = fs::remove_file(&tmp);
        return Err(format!("не подготовить новую копию SiaSetup.exe ({e})"));
    }
    let tmp_ver = file_version(&tmp).unwrap_or_default();
    if !just_installed_label(&tmp_ver) || !version_eq(&tmp_ver, &live.version) {
        let _ = fs::remove_file(&tmp);
        return Err(format!("новая копия SiaSetup.exe имеет версию '{tmp_ver}', ожидалась '{}'", live.version));
    }
    crate::log_line(&format!("SiaSetup: новая копия проверена — версия {tmp_ver}"));

    if in_place {
        let old = old_copy_path(&current);
        if old.exists() {
            let _ = retry_busy(&format!("удалить прежнюю копию SiaSetup \"{}\"", old.display()), || fs::remove_file(&old));
            if old.exists() {
                let _ = fs::remove_file(&tmp);
                return Err(format!("прежняя копия \"{}\" не удаляется — закройте её и повторите", old.display()));
            }
        }
        crate::log_line(&format!("САМООБНОВЛЕНИЕ: переименовываю запущенный файл \"{}\" -> \"{}\"", current.display(), old.display()));
        if let Err(e) = retry_busy(&format!("переименовать запущенный SiaSetup \"{}\" -> \"{}\"", current.display(), old.display()), || fs::rename(&current, &old)) {
            let _ = fs::remove_file(&tmp);
            return Err(format!("не удалось переименовать запущенный SiaSetup.exe в .old ({e}); файлы не изменены"));
        }
        if let Err(e) = retry_busy(&format!("поставить новую копию SiaSetup \"{}\" на место \"{}\"", tmp.display(), current.display()), || fs::rename(&tmp, &current)) {
            crate::log_line(&format!("САМООБНОВЛЕНИЕ: не удалось поставить новый exe на место ({e}) — откатываю прежнюю копию"));
            let rollback = retry_busy(&format!("откатить SiaSetup \"{}\" -> \"{}\"", old.display(), current.display()), || fs::rename(&old, &current));
            let _ = fs::remove_file(&tmp);
            match rollback {
                Ok(()) => {
                    crate::log_line("САМООБНОВЛЕНИЕ: откат выполнен — запущенный SiaSetup.exe восстановлен");
                    return Err(format!("не удалось записать новую версию SiaSetup.exe на место запущенной ({e}); выполнен откат"));
                }
                Err(re) => {
                    crate::log_line(&format!("САМООБНОВЛЕНИЕ: ОШИБКА ОТКАТА — не вернуть {}.old на место: {re}; прежняя копия сохранена: \"{}\"", current.display(), old.display()));
                    return Err(format!("не удалось записать новый SiaSetup.exe ({e}) и не удалось выполнить откат ({re}); прежняя копия сохранена рядом: {}", old.display()));
                }
            }
        }
        crate::log_line(&format!("САМООБНОВЛЕНИЕ: новая версия {} записана на место запущенного SiaSetup.exe; прежняя копия \"{}\" будет удалена при следующем запуске", live.version, old.display()));
        return Ok(true);
    }

    crate::log_line(&format!("УСТАНОВКА SiaSetup: ставлю проверенную копию \"{}\"", target.display()));
    if let Err(e) = retry_busy(&format!("записать SiaSetup в \"{}\"", target.display()), || fs::rename(&tmp, target)) {
        let _ = fs::remove_file(&tmp);
        return Err(format!("не записать SiaSetup.exe в \"{}\" ({e}); возможно, эта копия запущена — закройте её и повторите", target.display()));
    }
    let after = file_version(target).unwrap_or_default();
    if !version_eq(&after, &live.version) {
        return Err(format!("SiaSetup.exe в целевой папке имеет версию '{after}', ожидалась '{}'", live.version));
    }
    crate::log_line(&format!("УСТАНОВЛЕНО: SiaSetup версия {after}; цель \"{}\"", target.display()));
    Ok(false)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum ReleaseSource { GitHub, Store }
impl ReleaseSource {
    fn label(self) -> &'static str { match self { Self::GitHub => "GitHub", Self::Store => "Sia Store" } }
}

/// Второй источник для повтора после фактического сбоя выбранного.
type ReleaseBackup = (ReleaseSource, LiveRelease);

fn preferred_source(priority: SourcePriority) -> ReleaseSource {
    match priority { SourcePriority::GitHubFirst => ReleaseSource::GitHub, SourcePriority::SiteFirst => ReleaseSource::Store }
}

/// Выбрать релиз и источник. Приоритет решает только ничью равных версий:
/// более новая версия всегда важнее. Если выбран приоритетный источник,
/// второй сохраняется как резерв (как Store после GitHub в прежнем правиле).
fn choose_release(store: &LiveRelease, github: Option<&GitHubOffer>, priority: SourcePriority)
    -> (LiveRelease, ReleaseSource, Option<ReleaseBackup>, String)
{
    let Some(o) = github else {
        return (store.clone(), ReleaseSource::Store, None,
            format!("GitHub недоступен или не предложил релиз; беру доступный Sia Store: версия {}, SHA-256 {}", store.version, store.sha256));
    };
    let gh = o.as_release();
    let cmp = version_cmp(&o.version, &store.version);
    let preferred = preferred_source(priority);
    let (release, source, why) = if cmp > 0 {
        (gh.clone(), ReleaseSource::GitHub,
         format!("эталон max(Store, GitHub) = GitHub {} (новее Sia Store {}); тег {}, файл \"{}\", SHA-256 {} — ВЫБРАН GitHub", o.version, store.version, o.tag, o.file_name, o.sha256))
    } else if cmp < 0 {
        (store.clone(), ReleaseSource::Store,
         format!("эталон max(Store, GitHub) = Sia Store {} (новее GitHub {}); выбран Sia Store, SHA-256 {}", store.version, o.version, store.sha256))
    } else {
        let chosen = preferred_source(priority);
        let label = match chosen { ReleaseSource::GitHub => "GitHub", ReleaseSource::Store => "сайт Sia Store" };
        let release = match chosen { ReleaseSource::GitHub => gh.clone(), ReleaseSource::Store => store.clone() };
        let tag = if chosen == ReleaseSource::GitHub { format!("; тег {}, файл \"{}\"", o.tag, o.file_name) } else { String::new() };
        let sha = release.sha256.clone();
        (release, chosen,
         format!("эталон max(Store, GitHub) = {}; версии равны, автоприоритет — {label} (ICMP-замер сайта); выбран {label}{tag}; SHA-256 {}", store.version, sha))
    };
    let backup = if source == preferred {
        Some(if source == ReleaseSource::GitHub {
            (ReleaseSource::Store, store.clone())
        } else {
            (ReleaseSource::GitHub, gh.clone())
        })
    } else { None };
    (release, source, backup, why)
}

/// Выбранная программа и её возможный резервный релиз другого источника.
enum Work {
    Dep(Dependency),
    Program(ProgramCard, LiveRelease, ReleaseSource, Option<ReleaseBackup>),
}

struct RelaunchPlan {
    exe: PathBuf,
    base: String,
    remaining: Vec<String>,
    lang: crate::lang::Lang,
}

struct InstallReport {
    installed: u32,
    skipped: u32,
    relaunch: Option<RelaunchPlan>,
}

fn launch_resumed(plan: &RelaunchPlan, bundle: &str) -> Result<u32, String> {
    use std::process::{Command, Stdio};
    let lang = match plan.lang { crate::lang::Lang::Ru => "ru", crate::lang::Lang::En => "en", crate::lang::Lang::Zh => "zh" };
    let mut command = Command::new(&plan.exe);
    if let Some(parent) = plan.exe.parent() { command.current_dir(parent); }
    command.arg("--resume-after-self-update").arg(&plan.base).arg(plan.remaining.join(",")).arg("--lang").arg(lang).arg("--bundle").arg(bundle);
    command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    #[cfg(windows)] {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x00000008); // DETACHED_PROCESS
    }
    let child = command.spawn().map_err(|e| format!("не запустить {}: {e}", plan.exe.display()))?;
    Ok(child.id())
}

/// После автоматического обновления новая версия запускается с теми же
/// аргументами, что и старая (язык, явный комплект и т. п.), плюс служебный
/// маркер для журнала. Это обычный запуск, без продолжения ручной установки.
fn launch_after_auto_update(exe: &Path) -> Result<u32, String> {
    use std::process::{Command, Stdio};
    let mut command = Command::new(exe);
    if let Some(parent) = exe.parent() { command.current_dir(parent); }
    command.args(std::env::args_os().skip(1).filter(|a| a.to_string_lossy() != "--after-auto-self-update")).arg("--after-auto-self-update");
    command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    #[cfg(windows)] {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x00000008); // DETACHED_PROCESS
    }
    let child = command.spawn().map_err(|e| format!("не запустить {}: {e}", exe.display()))?;
    Ok(child.id())
}

/// Скачать поставку из одного источника и проверить размер, SHA-256 и VERSIONINFO.
/// Для обычных программ ZIP распаковывается в отдельную папку; SiaSetup.exe
/// принимается напрямую и сразу переносится в stage как готовый exe.
/// Целевая папка установки здесь ещё не меняется — поэтому после любой ошибки
/// GitHub можно безопасно повторить ту же операцию из Sia Store.
fn prepare_program_archive(
    hwnd: isize,
    step_no: u32,
    total: u32,
    card: &ProgramCard,
    live: &LiveRelease,
    source: ReleaseSource,
    zip_path: &Path,
    stage: &Path,
    target: &Path,
) -> Result<String, String> {
    let _ = fs::remove_file(zip_path);
    let _ = fs::remove_dir_all(stage);
    let self_name = if card.id == "SiaSetup" { card.target_rel() } else { String::new() };
    let prepared = (|| -> Result<String, String> {
        signal_progress(hwnd, |p| {
            p.step = step_no; p.total = total; p.item = card.id.clone(); p.op = Op::DownloadingProgram;
            p.bytes_done = 0; p.bytes_total = live.size; p.percent = Some(0); p.fraction = 0.0;
            p.source = source.label().to_string(); p.url = live.url.clone();
            p.begin_transfer(Instant::now());
        });
        crate::download_log_line(&format!("ИСТОЧНИК ЗАГРУЗКИ: {} — {}; URL {}; SHA-256 {}; размер {}", card.id, source.label(), live.url, live.sha256, live.size));
        crate::download_log_line(&format!("СКАЧИВАНИЕ ПРОГРАММЫ: GET {} -> \"{}\"; ожидается {} байт; SHA-256 {}; цель \"{}\"", live.url, zip_path.display(), live.size, live.sha256, target.display()));
        let mut last_pct = 101u32;
        let mut last_tick = Instant::now() - Duration::from_secs(1);
        let mut last_log_bucket = 999u32;
        let hash = winhttp::download_file(&live.url, zip_path, live.size, &mut |done, totalb| {
            if cancel_requested() { return cancel_error(); }
            let pct = if live.size > 0 { (done.saturating_mul(100) / live.size).min(100) as u32 } else { 0 };
            let now = Instant::now();
            if pct == last_pct && now.duration_since(last_tick) < Duration::from_millis(200) { return Ok(()); }
            last_pct = pct; last_tick = now;
            let bucket = pct / 10;
            if bucket != last_log_bucket { last_log_bucket = bucket; crate::download_log_line(&format!("ЗАГРУЗКА {}: {pct}% — {done} из {totalb} байт ({} / {} МБ)", card.id, done as f64 / 1048576.0, totalb as f64 / 1048576.0)); }
            let frac = if totalb > 0 { done as f64 / totalb as f64 * 0.75 } else { 0.0 };
            signal_progress(hwnd, |p| { p.op = Op::DownloadingProgram; p.bytes_done = done; p.bytes_total = live.size; p.percent = Some(pct); p.fraction = frac; p.sample_transfer(done, now); });
            Ok(())
        })?;
        crate::download_log_line(&format!("СКАЧИВАНИЕ ПРОГРАММЫ: {} получено {} байт из {}, SHA-256 {}", card.id, fs::metadata(zip_path).map(|m| m.len()).unwrap_or(0), source.label(), hash));
        if !hash.eq_ignore_ascii_case(&live.sha256) {
            if card.id == "SiaSetup" {
                crate::download_log_line(&format!("ПРОВЕРКА SHA-256: ОШИБКА для {} из {}, скачанный {self_name} удаляется", card.id, source.label()));
                return Err(format!("SHA-256 {self_name} не совпал с проверенным эталоном источника — установка отменена"));
            }
            crate::download_log_line(&format!("ПРОВЕРКА SHA-256: ОШИБКА для {} из {}, временный ZIP удаляется", card.id, source.label()));
            return Err("SHA-256 архива не совпал с проверенным эталоном источника — распаковка отменена".to_string());
        }
        crate::download_log_line(&format!("ПРОВЕРКА SHA-256: OK для {} из {} — {}", card.id, source.label(), live.sha256));
        if card.id == "SiaSetup" {
            // Автономный самообновляемый exe: принимаем напрямую, без ZIP и распаковки.
            let _ = fs::remove_dir_all(stage);
            fs::create_dir_all(stage).map_err(|e| format!("stage SiaSetup: {e}"))?;
            let staged_exe = stage.join(&self_name);
            if fs::rename(zip_path, &staged_exe).is_err() {
                fs::copy(zip_path, &staged_exe).map_err(|e| format!("{self_name}: {e}"))?;
                let _ = fs::remove_file(zip_path);
            }
            let v = file_version(&staged_exe).filter(|v| just_installed_label(v)).ok_or_else(|| format!("в скачанном {self_name} нет VERSIONINFO"))?;
            if !version_eq(&v, &live.version) { return Err(format!("версия {self_name} {v} не совпадает с эталоном {}", live.version)); }
            crate::download_log_line(&format!("ВЕРСИЯ В EXE: {self_name} — {v} совпадает с эталоном {}", live.version));
            return Ok(v);
        }
        signal_progress(hwnd, |p| { p.op = Op::Verifying; p.percent = None; p.fraction = 0.75; });
        crate::download_log_line(&format!("РАСПАКОВКА: {} -> \"{}\"", zip_path.display(), stage.display()));
        let mut last_extract_pct = 101u32;
        zip::extract_zip(zip_path, &card.id, stage, &mut |done, totalb| {
            let pct = if totalb > 0 { (done.saturating_mul(100) / totalb).min(100) as u32 } else { 100 };
            if pct == last_extract_pct { return; }
            last_extract_pct = pct;
            let frac = 0.75 + if totalb > 0 { done as f64 / totalb as f64 * 0.2 } else { 0.2 };
            signal_progress(hwnd, |p| { p.op = Op::Extracting; p.percent = Some(pct); p.fraction = frac; p.bytes_done = live.size; p.bytes_total = live.size; });
        }).map_err(|e| {
            crate::download_log_line(&format!("РАСПАКОВКА: ОШИБКА {} из {} — {e}", card.id, source.label()));
            format!("распаковка остановлена: {e}")
        })?;
        crate::download_log_line(&format!("РАСПАКОВКА: {} из {} — успешно", card.id, source.label()));
        let _ = fs::remove_file(zip_path);
        if cancel_requested() { return Err(CANCEL_ERR.to_string()); }
        let artifact = card.artifact_name();
        if card.is_apk() {
            let apk = stage.join(&artifact);
            let apk_size = fs::metadata(&apk).map(|m| m.len()).unwrap_or(0);
            if apk_size == 0 { return Err(format!("в архиве нет непустого {artifact}")); }
            crate::download_log_line(&format!("APK ПОДТВЕРЖДЁН: {} из {} — файл \"{artifact}\", {apk_size} байт, SHA-256 ZIP и CRC-32 совпали; версия {} по каталогу", card.id, source.label(), live.version));
            return Ok(live.version.clone());
        }
        let staged_exe = stage.join(&artifact);
        let staged_ver = match file_version(&staged_exe) {
            Some(v) if just_installed_label(&v) => v,
            _ => return Err(format!("в архиве нет читаемого {artifact}")),
        };
        if !version_eq(&staged_ver, &live.version) {
            return Err(format!("версия в архиве {staged_ver}, в каталоге {}", live.version));
        }
        crate::download_log_line(&format!("ВЕРСИЯ В АРХИВЕ: {} из {} — {staged_ver} совпадает с каталогом {}", card.id, source.label(), live.version));
        Ok(staged_ver)
    })();
    if prepared.is_err() {
        let _ = fs::remove_file(zip_path);
        let _ = fs::remove_dir_all(stage);
    }
    prepared
}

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
            s.cancel_requested = false;
            s.self_in_place_updated = false;
            s.restarting = false;
            s.installed_this_run.clear();
            s.progress = ProgressState { active: true, ..Default::default() };
        }
        post(hwnd, WM_APP_PROGRESS);
        let result = install_inner(hwnd, selected, &base, &tmp, true);
        let _ = fs::remove_dir_all(&tmp);
        {
            let mut s = lock();
            s.installing = false;
            s.progress.active = false;
            match result {
                Ok(report) => {
                    let InstallReport { installed, skipped, relaunch } = report;
                    // Поток уже держит мьютекс состояния: профиль берём из него,
                    // а launch_resumed не должен повторно вызывать lock() (дедлок).
                    let bundle = s.bundle_profile.clone();
                    let mut launched_pid = None;
                    let mut launch_error = None;
                    if let Some(plan) = relaunch {
                        let continuation = if plan.remaining.is_empty() { "других выбранных программ нет — новая версия откроет окно".to_string() }
                            else { format!("после перезапуска продолжить: {}", plan.remaining.join(", ")) };
                        crate::log_line(&format!("ПЕРЕЗАПУСК: SiaSetup установлен; запускаю новую версию \"{}\"; {}", plan.exe.display(), continuation));
                        match launch_resumed(&plan, &bundle) {
                            Ok(pid) => launched_pid = Some(pid),
                            Err(e) => launch_error = Some(e),
                        }
                    }
                    if let Some(e) = launch_error {
                        let msg = format!("SiaSetup обновлён, но автоматически перезапустить новую версию не удалось: {e}. Закройте SiaSetup и запустите его снова.");
                        crate::log_line(&format!("=== УСТАНОВКА: ОШИБКА — {msg} ==="));
                        s.outcome = Outcome::Error(msg);
                    } else {
                        crate::log_line(&format!("=== УСТАНОВКА: УСПЕХ, установлено {installed}, пропущено {skipped} ==="));
                        s.outcome = Outcome::Success { installed, skipped };
                        if let Some(pid) = launched_pid {
                            crate::log_line(&format!("ПЕРЕЗАПУСК: новая версия запущена, PID {pid}; старый процесс PID {} закрывает окно", std::process::id()));
                            s.restarting = true;
                        }
                    }
                }
                Err(e) if e == CANCEL_ERR => {
                    crate::log_line("=== УСТАНОВКА: ОСТАНОВЛЕНА ПОЛЬЗОВАТЕЛЕМ — временные загрузки удалены ===");
                    s.outcome = Outcome::Cancelled;
                }
                Err(e) => { crate::log_line(&format!("=== УСТАНОВКА: ОШИБКА — {e} ===")); s.outcome = Outcome::Error(e); }
            }
            // Завершённая операция не должна выглядеть как продолжающаяся:
            // бар возвращается в ноль, источник и ссылка скрываются из окна.
            s.progress.step = 0;
            s.progress.total = 0;
            s.progress.bytes_done = 0;
            s.progress.bytes_total = 0;
            s.progress.fraction = 0.0;
            s.progress.percent = Some(0);
            s.progress.source.clear();
            s.progress.url.clear();
        }
        post(hwnd, WM_APP_FINISHED);
    });
}

/// Тот же install_inner без окна: используется CLI-самопроверкой и приёмочными тестами.
pub fn headless_install(selected: Vec<ProgramCard>, base: &str) -> Result<(u32, u32), String> {
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let tmp = std::env::temp_dir().join(format!("SiaSetup-test-{}-{stamp}", std::process::id()));
    let r = install_inner(0, selected, base, &tmp, false).map(|r| (r.installed, r.skipped));
    let _ = fs::remove_dir_all(&tmp);
    r
}

/// Установка с той же остановкой и перезапуском, что в GUI. Используется
/// повышенным дочерним процессом SiaSetup (--elevated-install).
pub fn controlled_headless_install(selected: Vec<ProgramCard>, base: &str) -> Result<(u32, u32), String> {
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let tmp = std::env::temp_dir().join(format!("SiaSetup-elevated-work-{}-{stamp}", std::process::id()));
    {
        let mut s = lock();
        s.progress = ProgressState { active: true, ..Default::default() };
    }
    let r = install_inner(0, selected, base, &tmp, true).map(|r| (r.installed, r.skipped));
    let _ = fs::remove_dir_all(&tmp);
    r
}

fn install_inner(hwnd: isize, selected: Vec<ProgramCard>, base: &str, tmp: &Path, allow_restart: bool) -> Result<InstallReport, String> {
    let base = PathBuf::from(base.trim());
    if !base.is_absolute() { return Err("папка установки должна быть полным путём".to_string()); }
    // Перепроверяем близость сайта прямо перед установкой: приоритет должен
    // быть свежим и в обычном окне, и в повышенном дочернем процессе без окна.
    let priority_probe = crate::priority::probe_site();
    let priority = priority_probe.priority;
    apply_priority_probe(&priority_probe, hwnd);
    let (manifest, live_map, github_map) = { let s = lock(); (s.manifest.clone(), s.live.clone(), s.github.clone()) };
    crate::log_line(&format!("УСТАНОВКА: база=\"{}\", temp=\"{}\"", base.display(), tmp.display()));
    if live_map.is_empty() { return Err("живой каталог Sia Store не загружен".to_string()); }

    // GUI: если SiaSetup отмечен, сначала обновляем только его, затем запускаем
    // новую версию и передаём ей остальные выбранные программы. Зависимости и
    // программы пилотной пятёрки в старом процессе не трогаются.
    let gui_self_first = allow_restart && selected.iter().any(|c| c.id == "SiaSetup");
    let remaining_ids: Vec<String> = if gui_self_first {
        selected.iter().filter(|c| c.id != "SiaSetup").map(|c| c.id.clone()).collect()
    } else { Vec::new() };
    let effective_selected: Vec<ProgramCard> = if gui_self_first {
        selected.iter().filter(|c| c.id == "SiaSetup").cloned().collect()
    } else { selected.clone() };
    if gui_self_first {
        crate::log_line(&format!("ПЕРЕЗАПУСК: первым ставится только SiaSetup; после автоматического перезапуска новой версии продолжить: {}",
            if remaining_ids.is_empty() { "других выбранных программ нет".to_string() } else { remaining_ids.join(", ") }));
    }
    if allow_restart {
        if let Some(reason) = selected_elevation_reason(&base, &effective_selected) {
            crate::log_line(&format!("ПРАВА: требуется повышение: {reason}"));
            signal_progress(hwnd, |p| { p.item = "Проверка прав администратора и зависимостей…".to_string(); p.percent = None; p.fraction = 0.01; p.total = 0; });
            let mut report = run_elevated_install(hwnd, &base, &effective_selected)?;
            if gui_self_first && report.installed > 0 {
                let exe = selected.iter().find(|c| c.id == "SiaSetup").map(|c| base.join(c.target_rel()))
                    .ok_or_else(|| "не найден целевой путь SiaSetup.exe для перезапуска".to_string())?;
                report.relaunch = Some(RelaunchPlan { exe, base: base.to_string_lossy().into_owned(), remaining: remaining_ids, lang: lock().lang });
            }
            if hwnd != 0 { post(hwnd, WM_APP_REFRESH); }
            return Ok(report);
        }
    }
    fs::create_dir_all(&base).map_err(|e| format!("не создать папку установки {}: {e}", base.display()))?;
    fs::create_dir_all(tmp).map_err(|e| format!("не создать временную папку {}: {e}", tmp.display()))?;

    let mut needed = BTreeSet::new();
    for c in &effective_selected { for d in &c.deps { needed.insert(d.clone()); } }
    let mut work: Vec<Work> = Vec::new();
    for (token, dep) in &manifest.dependencies {
        if !needed.contains(token) { continue; }
        let present = dep_installed(dep);
        crate::log_line(&format!("ЗАВИСИМОСТЬ: {} («{}») — {}", dep.id, token, if present { "уже установлена, шаг не нужен" } else { "отсутствует, будет установлена" }));
        if present {
            crate::download_log_line(&format!("ЗАВИСИМОСТЬ: {} («{}», {}) уже установлена — скачивание и установка не требуются", dep.id, token, dep.version));
        }
        if !present { work.push(Work::Dep(dep.clone())); }
    }
    let skipped = 0u32;
    for c in &effective_selected {
        let store = live_map.get(&c.id).ok_or_else(|| format!("нет актуального релиза для {}", c.id))?.clone();
        let is_self = c.id == "SiaSetup";
        let installed = installed_version_for(&base, c);
        let gh_lookup = github_map.get(&c.id);
        let gh_offer = gh_lookup.and_then(|g| g.offer());
        let (release, source, backup, mut why) = choose_release(&store, gh_offer, priority);
        if gh_offer.is_none() {
            let why_gh = gh_lookup.and_then(|g| g.problem()).unwrap_or("проверка GitHub не дала релиза");
            why = format!("GitHub недоступен или не предложил релиз ({why_gh}); беру доступный Sia Store: версия {}, SHA-256 {}", store.version, store.sha256);
        }
        crate::log_line(&format!("ИСТОЧНИК: {} — {}", c.id, why));
        if is_self {
            let target = base.join(c.target_rel());
            let target_ver = installed.as_deref().map(short_version).unwrap_or_else(|| "нет файла".to_string());
            crate::log_line(&format!("ПРОВЕРКА: SiaSetup — запущено \"{}\", эталон Store/GitHub \"{}\" из {}, целевая копия \"{}\" версии \"{target_ver}\"", env!("CARGO_PKG_VERSION"), release.version, source.label(), target.display()));
            crate::log_line("ВЫБОР: SiaSetup отмечен пользователем — скачать, проверить SHA-256 и установить в целевую папку; при равной версии выполняется ручная переустановка");
            work.push(Work::Program(c.clone(), release, source, backup));
            continue;
        }
        if let Some(v) = &installed {
            crate::log_line(&format!("ПРОВЕРКА: {} — в целевой папке установлено \"{}\", эталон Store/GitHub \"{}\" из {}", c.id, v, release.version, source.label()));
            if version_cmp(v, &release.version) >= 0 {
                crate::log_line(&format!("ПЕРЕУСТАНОВКА: {} уже актуален/новее ({v} >= {}), но отмечен пользователем вручную — ставим заново", c.id, release.version));
            } else {
                crate::log_line(&format!("ОБНОВЛЕНИЕ: {} установлено {v}, впереди актуальной {} — будет обновлено", c.id, release.version));
            }
        } else {
            crate::log_line(&format!("УСТАНОВКА: {} в целевой папке отсутствует — будет установлено {} из {}", c.id, release.version, source.label()));
        }
        work.push(Work::Program(c.clone(), release, source, backup));
    }
    let total = work.len() as u32;
    let plan_text = work.iter().enumerate().map(|(i,w)| match w {
        Work::Dep(d) => format!("{}. установить {} {}", i + 1, d.id, d.version),
        Work::Program(c,l,s,_) => format!("{}. скачать и установить {} {} [{}] -> {}", i + 1, c.id, l.version, s.label(), base.join(c.target_rel()).display()),
    }).collect::<Vec<_>>().join("; ");
    crate::log_line(&format!("ПЛАН: шагов {total}; {plan_text}"));
    if total == 0 {
        signal_progress(hwnd, |p| { p.step = 0; p.total = 0; p.fraction = 1.0; p.op = Op::Done; p.percent = Some(100); });
        return Ok(InstallReport { installed: 0, skipped, relaunch: None });
    }
    signal_progress(hwnd, |p| { p.step = 0; p.total = total; p.op = Op::CheckingDeps; p.fraction = 0.0; });
    let mut installed = 0u32;

    for (i, step) in work.iter().enumerate() {
        let step_no = i as u32 + 1;
        if cancel_requested() { return cancel_error(); }
        match step {
            Work::Dep(dep) => {
                crate::log_line(&format!("ШАГ {step_no}/{total}: ЗАВИСИМОСТЬ {} {}", dep.id, dep.version));
                signal_progress(hwnd, |p| {
                    p.step = step_no; p.total = total; p.item = dep_label(dep); p.op = Op::DownloadingDep;
                    p.bytes_done = 0; p.bytes_total = dep.size; p.percent = Some(0); p.fraction = 0.0;
                    p.source = "Microsoft".to_string(); p.url = dep.url.clone();
                    p.begin_transfer(Instant::now());
                });
                if !file_name_safe(&dep.filename) { return Err(format!("недопустимое имя установщика {}", dep.filename)); }
                let file = tmp.join(&dep.filename);
                crate::download_log_line(&format!("СКАЧИВАНИЕ ЗАВИСИМОСТИ: GET {} -> \"{}\"; ожидается {} байт; SHA-256 {}", dep.url, file.display(), dep.size, dep.sha256));
                let mut last_pct = 101u32;
                let mut last_tick = Instant::now() - Duration::from_secs(1);
                let mut last_log_bucket = 999u32;
                let hash = winhttp::download_file(&dep.url, &file, dep.size, &mut |done, totalb| {
                    if cancel_requested() { return cancel_error(); }
                    let pct = if dep.size > 0 { (done.saturating_mul(100) / dep.size).min(100) as u32 } else { 0 };
                    let now = Instant::now();
                    if pct == last_pct && now.duration_since(last_tick) < Duration::from_millis(200) { return Ok(()); }
                    last_pct = pct; last_tick = now;
                    let bucket = pct / 10;
                    if bucket != last_log_bucket { last_log_bucket = bucket; crate::download_log_line(&format!("ЗАГРУЗКА {}: {pct}% — {done} из {totalb} байт ({} / {} МБ)", dep.id, done as f64 / 1048576.0, totalb as f64 / 1048576.0)); }
                    let frac = if totalb > 0 { done as f64 / totalb as f64 * 0.7 } else { 0.0 };
                    signal_progress(hwnd, |p| { p.op = Op::DownloadingDep; p.bytes_done = done; p.bytes_total = dep.size; p.percent = Some(pct); p.fraction = frac; p.sample_transfer(done, now); });
                    Ok(())
                })?;
                crate::download_log_line(&format!("СКАЧИВАНИЕ ЗАВИСИМОСТИ: получено {} байт, SHA-256 {}", fs::metadata(&file).map(|m| m.len()).unwrap_or(0), hash));
                if !hash.eq_ignore_ascii_case(&dep.sha256) {
                    crate::download_log_line(&format!("ПРОВЕРКА SHA-256: ОШИБКА для {}; установщик удаляется", dep_label(dep)));
                    let _ = fs::remove_file(&file);
                    return Err(format!("{}: SHA-256 скачанного установщика не совпал с манифестом", dep_label(dep)));
                }
                crate::download_log_line(&format!("ПРОВЕРКА SHA-256: OK для {} — {}", dep_label(dep), dep.sha256));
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
                    if let Ok(meta) = fs::metadata(lp) { crate::log_line(&format!("ЖУРНАЛ УСТАНОВЩИКА: {} — {} байт (сохранён рядом с основным журналом {})", lp.display(), meta.len(), crate::log_path().display())); }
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
            Work::Program(card, live, source, backup) => {
                let is_self = card.id == "SiaSetup";
                let target = base.join(card.target_rel());
                // SiaSetup скачивается сразу как exe: ни ZIP-файла, ни распаковки.
                let zip_path = if is_self { tmp.join(card.target_rel()) } else { tmp.join(format!("{}.zip", card.id)) };
                let stage = tmp.join(format!("stage-{}", card.id));
                crate::log_line(&format!("ШАГ {step_no}/{total}: ПРОГРАММА {} {}", card.id, live.version));
                // Приоритетный источник пробуется первым. Второй — только после
                // его фактического сбоя (сеть, размер, SHA-256, ZIP, VERSIONINFO)
                // и только до изменения целевой папки установки.
                let primary_source = *source;
                let mut attempts: Vec<(ReleaseSource, LiveRelease)> = vec![(primary_source, live.clone())];
                if let Some((backup_source, backup_release)) = backup.as_ref() {
                    attempts.push((*backup_source, backup_release.clone()));
                }
                let mut prepared = None;
                let mut failures: Vec<String> = Vec::new();
                for (idx, (candidate_source, candidate_release)) in attempts.iter().enumerate() {
                    match prepare_program_archive(hwnd, step_no, total, card, candidate_release, *candidate_source, &zip_path, &stage, &target) {
                        Ok(v) => { prepared = Some((*candidate_source, candidate_release.clone(), v)); break; }
                        Err(e) if e == CANCEL_ERR => return cancel_error(),
                        Err(e) => {
                            let msg = format!("{}: {e}", candidate_source.label());
                            crate::log_line(&format!("ИСТОЧНИК НЕ СРАБОТАЛ: {} — {msg}", card.id));
                            crate::download_log_line(&format!("ИСТОЧНИК НЕ СРАБОТАЛ: {} — {msg}", card.id));
                            if let Some((next_source, next_release)) = attempts.get(idx + 1) {
                                crate::log_line(&format!("РЕЗЕРВ: {} — {msg}; переключаюсь с {} на {} версии {} (SHA-256 {}); целевая папка ещё не изменялась", card.id, candidate_source.label(), next_source.label(), next_release.version, next_release.sha256));
                                crate::download_log_line(&format!("РЕЗЕРВ: {} — {msg}; следующий источник {}: URL {}, версия {}, SHA-256 {}, размер {}", card.id, next_source.label(), next_release.url, next_release.version, next_release.sha256, next_release.size));
                                signal_progress(hwnd, |p| { p.source = next_source.label().to_string(); p.url = next_release.url.clone(); p.bytes_done = 0; p.bytes_total = next_release.size; p.percent = Some(0); p.fraction = 0.0; });
                            }
                            failures.push(msg);
                        }
                    }
                }
                let Some((chosen_source, chosen_release, staged_ver)) = prepared else {
                    return Err(format!("{}: {}", card.id, failures.join("; резерв тоже не сработал — ")));
                };
                let from_fallback = chosen_source != primary_source;
                let (source, live, staged_ver) = (chosen_source, chosen_release, staged_ver);
                if from_fallback {
                    crate::log_line(&format!("ЗАГРУЗКА ИЗ РЕЗЕРВА: {} — {} не сработал, {} получен и проверен из {}; версия {}", card.id, primary_source.label(), if is_self { "exe" } else { "архив" }, source.label(), live.version));
                }
                if !is_self && card.is_apk() {
                    crate::log_line(&format!("APK ПОДТВЕРЖДЁН: {} — {staged_ver}, источник {}, файл {}, SHA-256 архива, CRC-32 и размер совпали", card.id, source.label(), card.artifact_name()));
                } else {
                    crate::log_line(&format!("{} ПОДТВЕРЖДЁН: {} — {staged_ver}, источник {}, VERSIONINFO и SHA-256 совпали", if is_self { "EXE" } else { "АРХИВ" }, card.id, source.label()));
                }
                signal_progress(hwnd, |p| { p.op = Op::Copying; p.percent = None; p.fraction = 0.96; });
                let staged_exe = if is_self { stage.join(card.target_rel()) } else { stage.join(card.artifact_name()) };
                if is_self {
                    let replaced = match install_self_binary(&staged_exe, &target, &live) {
                        Ok(v) => v,
                        Err(e) => { let _ = fs::remove_dir_all(&stage); return Err(format!("SiaSetup: {e}")); }
                    };
                    let _ = fs::remove_dir_all(&stage);
                    // Для подменённого запущенного exe Windows ещё отдаёт VERSIONINFO
                    // старого загруженного образа по тому же пути. Новый файл уже
                    // проверен до переименования (tmp_ver выше), а переименование
                    // атомарно; для отдельной копии перечитываем VERSIONINFO с диска.
                    let after = if replaced { live.version.clone() } else { file_version(&target).unwrap_or_default() };
                    if !version_eq(&after, &live.version) {
                        return Err(format!("SiaSetup: после установки версия '{after}', ожидалась '{}'", live.version));
                    }
                    if replaced { lock().self_in_place_updated = true; }
                    crate::log_line(&format!("УСТАНОВЛЕНО: SiaSetup версия {after}; цель \"{}\"; {} ", target.display(), if replaced { "подменён запущенный exe — новая версия заработает после перезапуска" } else { "рабочая копия не была целевым файлом — скопирован отдельный exe" }));
                } else {
                    crate::log_line(&format!("УСТАНОВКА ФАЙЛОВ: {} -> \"{}\"", stage.display(), target.display()));
                    let target_exe = target.join(format!("{}.exe", card.id));
                    crate::log_line(&format!("УСТАНОВКА ФАЙЛОВ: {} — проверяю процессы и службу цели \"{}\" перед заменой", card.id, target_exe.display()));
                    // Сначала останавливаем именно ту программу/службу, чей exe
                    // лежит в целевой папке. APK — обычный файл, его никто не держит.
                    let control = if card.is_apk() {
                        None
                    } else {
                        match crate::runtime_control::TargetControl::stop(&target_exe) {
                            Ok(c) => Some(c),
                            Err(e) => {
                                let _ = fs::remove_dir_all(&stage);
                                let msg = format!("{}: не удалось остановить {} перед заменой файлов: {e}", card.id, target_exe.display());
                                crate::log_line(&format!("ОСТАНОВКА: ОШИБКА — {msg}"));
                                return Err(msg);
                            }
                        }
                    };
                    let copy_res = copy_tree(&stage, &target);
                    let _ = fs::remove_dir_all(&stage);
                    if let Err(e) = copy_res {
                        // Файлы могли замениться частично. Не оставляем службу или
                        // программу остановленной: возвращаем к работе то, что есть.
                        let mut restart_note = String::new();
                        if let Some(mut c) = control {
                            let was_running = c.was_running();
                            let errs = c.restart();
                            if errs.is_empty() {
                                restart_note = if was_running { "цель возвращена в рабочее состояние".to_string() }
                                    else { "цель до обновления не работала — запуск не требуется".to_string() };
                            }
                            else {
                                restart_note = format!("не удалось вернуть цель в рабочее состояние: {}", errs.join("; "));
                                crate::log_line(&format!("ПЕРЕЗАПУСК: ОШИБКА — {}: {restart_note}", card.id));
                            }
                        }
                        let msg = if restart_note.is_empty() { format!("{}: {e}", card.id) } else { format!("{}: {e}. После сбоя замены: {restart_note}", card.id) };
                        crate::log_line(&format!("УСТАНОВКА ФАЙЛОВ: ОШИБКА — {msg}"));
                        if e == CANCEL_ERR { return cancel_error(); }
                        return Err(msg);
                    }
                    crate::log_line(&format!("УСТАНОВКА ФАЙЛОВ: {} — копирование из stage в целевую папку завершено без ошибок", card.id));
                    if card.is_apk() {
                        let apk = target.join(card.artifact_name());
                        let apk_size = fs::metadata(&apk).map(|m| m.len()).unwrap_or(0);
                        if apk_size == 0 { return Err(format!("{}: после установки нет непустого {}", card.id, card.artifact_name())); }
                        let marker = target.join(format!("{}.version", card.id));
                        fs::write(&marker, format!("{}\n", live.version)).map_err(|e| format!("{}: запись версии APK {}: {e}", card.id, marker.display()))?;
                        crate::log_line(&format!("УСТАНОВЛЕНО: {} версия {}; APK-файл {} ({apk_size} байт) скопирован в \"{}\"; установка на телефон не выполняется, файл готов для передачи и открытия на Android", card.id, live.version, card.artifact_name(), target.display()));
                    } else {
                    let after = file_version(&target.join(format!("{}.exe", card.id))).unwrap_or_default();
                    if !version_eq(&after, &live.version) {
                        let mut restart_note = String::new();
                        if let Some(mut c) = control {
                            let was_running = c.was_running();
                            let errs = c.restart();
                            if errs.is_empty() {
                                restart_note = if was_running { "цель возвращена в рабочее состояние".to_string() }
                                    else { "цель до обновления не работала — запуск не требуется".to_string() };
                            }
                            else {
                                restart_note = format!("не удалось вернуть цель в рабочее состояние: {}", errs.join("; "));
                                crate::log_line(&format!("ПЕРЕЗАПУСК: ОШИБКА — {}: {restart_note}", card.id));
                            }
                        }
                        let msg = format!("{}: после установки версия '{after}', ожидалась '{}'. {restart_note}", card.id, live.version);
                        crate::log_line(&format!("ПРОВЕРКА ВЕРСИИ: ОШИБКА — {msg}"));
                        return Err(msg);
                    }
                    if let Some(mut c) = control {
                        let was_running = c.was_running();
                        let errs = c.restart();
                        if !errs.is_empty() {
                            let msg = format!("{}: файлы обновлены до версии {after}, но вернуть программу/службу в рабочее состояние не удалось: {}. Запустите её вручную или повторите установку.", card.id, errs.join("; "));
                            crate::log_line(&format!("ПЕРЕЗАПУСК: ОШИБКА — {msg}"));
                            return Err(msg);
                        }
                        if was_running {
                            crate::log_line(&format!("ПЕРЕЗАПУСК: {} — цель возвращена в рабочее состояние после замены файлов", card.id));
                        } else {
                            crate::log_line(&format!("ПЕРЕЗАПУСК: {} — до обновления не работала, после замены файлов не запускается", card.id));
                        }
                    }
                    crate::log_line(&format!("УСТАНОВЛЕНО: {} версия {after}; цель \"{}\"", card.id, target.display()));
                    }
                }
                signal_progress(hwnd, |p| { p.fraction = 1.0; p.percent = Some(100); });
                installed += 1;
                lock().installed_this_run.push(card.id.clone());
                // UI перечитывает VERSIONINFO из целевой папки сразу после шага.
                if hwnd != 0 { post(hwnd, WM_APP_REFRESH); }
            }
        }
    }
    crate::log_line(&format!("УСТАНОВКА: цикл завершён, установлено {installed}, пропущено {skipped}"));
    let relaunch = if gui_self_first && installed > 0 {
        let exe = selected.iter().find(|c| c.id == "SiaSetup").map(|c| base.join(c.target_rel()))
            .ok_or_else(|| "не найден целевой путь SiaSetup.exe для перезапуска".to_string())?;
        Some(RelaunchPlan { exe, base: base.to_string_lossy().into_owned(), remaining: remaining_ids, lang: lock().lang })
    } else { None };
    Ok(InstallReport { installed, skipped, relaunch })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn startup_site_catalog_uses_canonical_self_file_and_strict_sha() {
        let sha = "a".repeat(64);
        let value = serde_json::json!({
            "schema_version": 1,
            "programs": [{
                "id": "SiaSetup", "channel": "release", "downloadable": true,
                "version": "9.9.9", "url": "https://siaplc.ru/programs/SiaSetup/SiaSetup.exe",
                "sha256": sha, "size": 1069568,
                "files": [{
                    "name": "SiaSetup.exe", "url": "https://siaplc.ru/programs/SiaSetup/SiaSetup.exe",
                    "sha256": sha, "size": 1069568
                }]
            }]
        });
        let live = self_release_from_site_catalog(&value, 1, "SiaSetup.exe").expect("карточка сайта");
        assert_eq!(live.version, "9.9.9");
        assert_eq!(live.size, 1069568);
        assert_eq!(live.sha256, sha);
        assert!(live.url.starts_with("https://siaplc.ru/"));
        assert!(self_release_from_site_catalog(&value, 2, "SiaSetup.exe").is_err(), "чужая схема каталога отклоняется");
        let mut broken = value.clone();
        broken["programs"][0]["files"][0]["sha256"] = serde_json::json!("не-hex");
        assert!(self_release_from_site_catalog(&broken, 1, "SiaSetup.exe").is_err(), "некорректный SHA отклоняется");
    }

    #[test]
    fn elevated_progress_roundtrip_keeps_download_fields() {
        let original = ProgressState {
            active: true, step: 2, total: 4, item: "SiaDeskClient".to_string(), op: Op::DownloadingProgram,
            bytes_done: 12_345_678, bytes_total: 48_000_000, source: "GitHub".to_string(),
            url: "https://example.test/SiaDeskClient.zip".to_string(), percent: Some(57), fraction: 0.4275,
            speed_bps: 2_500_000, ..Default::default()
        };
        let value = progress_relay_value(&original);
        let restored = progress_from_relay(&value).expect("разобрать снимок прогресса");
        assert_eq!(restored.step, original.step);
        assert_eq!(restored.total, original.total);
        assert_eq!(restored.item, original.item);
        assert_eq!(progress_op_code(&restored.op), progress_op_code(&original.op));
        assert_eq!(restored.bytes_done, original.bytes_done);
        assert_eq!(restored.bytes_total, original.bytes_total);
        assert_eq!(restored.source, original.source);
        assert_eq!(restored.url, original.url);
        assert_eq!(restored.percent, original.percent);
        assert!((restored.fraction - original.fraction).abs() < 1e-9);
        assert_eq!(restored.speed_bps, original.speed_bps);
    }

    #[test]
    fn elevated_progress_file_is_written_beside_result() {
        let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("SiaSetup-relay-test-{}-{stamp}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let result = dir.join("elevated-result.json");
        let path = elevated_progress_path(&result.to_string_lossy());
        assert_eq!(path.file_name().unwrap().to_string_lossy(), "elevated-result.json.progress");
        set_elevated_progress_path(path.clone());
        let p = ProgressState {
            active: true, step: 1, total: 2, item: "SiaDeskService".to_string(), op: Op::DownloadingProgram,
            bytes_done: 1_048_576, bytes_total: 8_388_608, source: "GitHub".to_string(),
            url: "https://example.test/service.zip".to_string(), percent: Some(12), fraction: 0.09,
            speed_bps: 1_500_000, ..Default::default()
        };
        write_progress_relay(&p);
        let text = fs::read_to_string(&path).expect("родитель должен увидеть файл прогресса");
        let restored = progress_from_relay(&serde_json::from_str(&text).unwrap()).unwrap();
        assert_eq!(restored.item, "SiaDeskService");
        assert_eq!(restored.percent, Some(12));
        assert_eq!(restored.speed_bps, 1_500_000);
        assert_eq!(progress_op_code(&restored.op), progress_op_code(&Op::DownloadingProgram));
        let _ = fs::remove_dir_all(&dir);
    }

    fn test_release(version: &str, sha: &str, size: u64) -> LiveRelease {
        LiveRelease { version: version.to_string(), url: format!("https://example.test/{version}.zip"), sha256: sha.to_string(), size }
    }

    fn test_github_offer(version: &str) -> GitHubOffer {
        GitHubOffer {
            repo: "SiaGlobe-dev/Example".to_string(), tag: format!("v{version}"), version: version.to_string(),
            file_name: "Example.zip".to_string(), url: format!("https://github.com/SiaGlobe-dev/Example/releases/download/v{version}/Example.zip"),
            sha256: "b".repeat(64), size: 4321, page_url: "https://github.com/SiaGlobe-dev/Example/releases/latest".to_string(),
        }
    }

    #[test]
    fn auto_priority_switches_equal_version_source_and_keeps_backup() {
        let store = test_release("2.0.0", &"a".repeat(64), 1000);
        let github = test_github_offer("2.0.0");
        let (release, source, backup, why) = choose_release(&store, Some(&github), SourcePriority::GitHubFirst);
        assert_eq!(release.version, "2.0.0");
        assert_eq!(source, ReleaseSource::GitHub);
        assert_eq!(backup.as_ref().map(|b| b.0), Some(ReleaseSource::Store));
        assert!(why.contains("приоритет — GitHub"));

        let (release, source, backup, why) = choose_release(&store, Some(&github), SourcePriority::SiteFirst);
        assert_eq!(release.version, "2.0.0");
        assert_eq!(source, ReleaseSource::Store);
        assert_eq!(backup.as_ref().map(|b| b.0), Some(ReleaseSource::GitHub));
        assert!(why.contains("приоритет — сайт Sia Store"));
    }

    #[test]
    fn newer_version_wins_regardless_of_auto_priority() {
        let store = test_release("2.0.0", &"a".repeat(64), 1000);
        let newer_github = test_github_offer("2.1.0");
        for priority in [SourcePriority::GitHubFirst, SourcePriority::SiteFirst] {
            let (release, source, backup, _) = choose_release(&store, Some(&newer_github), priority);
            assert_eq!(release.version, "2.1.0");
            assert_eq!(source, ReleaseSource::GitHub);
            let expected = if priority == SourcePriority::GitHubFirst { Some(ReleaseSource::Store) } else { None };
            assert_eq!(backup.as_ref().map(|b| b.0), expected);
        }

        let newer_store = test_release("2.2.0", &"a".repeat(64), 1000);
        let older_github = test_github_offer("2.1.0");
        let (release, source, backup, _) = choose_release(&newer_store, Some(&older_github), SourcePriority::GitHubFirst);
        assert_eq!(release.version, "2.2.0");
        assert_eq!(source, ReleaseSource::Store);
        assert!(backup.is_none(), "без приоритета сайта старый GitHub не становится резервом");
        let (release, source, backup, _) = choose_release(&newer_store, Some(&older_github), SourcePriority::SiteFirst);
        assert_eq!(release.version, "2.2.0");
        assert_eq!(source, ReleaseSource::Store);
        assert_eq!(backup.as_ref().map(|b| b.0), Some(ReleaseSource::GitHub));
    }

    #[test]
    fn unavailable_github_uses_site_without_backup() {
        let store = test_release("2.0.0", &"a".repeat(64), 1000);
        let (release, source, backup, _) = choose_release(&store, None, SourcePriority::GitHubFirst);
        assert_eq!(release.version, "2.0.0");
        assert_eq!(source, ReleaseSource::Store);
        assert!(backup.is_none());
    }
}
