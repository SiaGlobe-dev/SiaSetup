/* MIT License · Copyright (c) 2026 Elena Me, SiaGlobe, SiaPLC. Source: https://siaplc.ru · Part of SIA GLOBE Ecosystem. · MANIFEST-CODE-MIT */
#![windows_subsystem = "windows"]
mod app;
mod lang;
mod model;
mod runtime_control;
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
static LOG_PATH: OnceLock<std::path::PathBuf> = OnceLock::new();
static DOWNLOAD_LOG_PATH: OnceLock<std::path::PathBuf> = OnceLock::new();
static LOG_WRITE_LOCK: Mutex<()> = Mutex::new(());

pub fn shared() -> &'static Mutex<AppState> { SHARED.get().expect("state initialized before UI") }

/// Имя журнала — имя действительно запущенного exe: SiaSetup.exe или именной комплект.
fn log_stem() -> String {
    std::env::current_exe().ok()
        .and_then(|p| p.file_stem().and_then(|s| s.to_str()).map(|s| s.trim().to_owned()))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "SiaSetup".to_string())
}

pub fn log_path() -> &'static std::path::Path {
    LOG_PATH.get_or_init(|| {
        // Штатный журнал — рядом с EXE. Если папка только для чтения, уходим в LocalAppData.
        let stem = log_stem();
        let file = format!("{stem}.log");
        if let Ok(exe) = std::env::current_exe() {
            if let Some(dir) = exe.parent() {
                let p = dir.join(&file);
                if std::fs::OpenOptions::new().create(true).append(true).open(&p).is_ok() { return p; }
            }
        }
        let dir = std::env::var("LOCALAPPDATA").map(|x| std::path::PathBuf::from(x).join("SiaGlobe").join(&stem))
            .unwrap_or_else(|_| std::env::temp_dir().join(&stem));
        let _ = std::fs::create_dir_all(&dir);
        dir.join(file)
    })
}

pub fn log_dir() -> std::path::PathBuf {
    log_path().parent().map(|x| x.to_path_buf()).unwrap_or_else(|| std::env::temp_dir())
}

fn local_day_key() -> String {
    unsafe {
        let mut st: windows_sys::Win32::Foundation::SYSTEMTIME = std::mem::zeroed();
        windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut st);
        format!("{:04}-{:02}-{:02}", st.wYear, st.wMonth, st.wDay)
    }
}

/// Первая строка журнала — его самая старая запись. Если она уже не за сегодня,
/// вчерашний технический журнал не дописываем, а начинаем новый файл.
fn log_starts_today(path: &std::path::Path, today: &str) -> bool {
    use std::io::Read;
    let Ok(mut f) = std::fs::File::open(path) else { return false; };
    let mut buf = [0u8; 11];
    f.read_exact(&mut buf).is_ok() && buf[0] == b'[' && &buf[1..11] == today.as_bytes()
}

/// Оба журнала SiaSetup живут только за текущий локальный календарный день.
/// Первая строка файла — его самая старая запись; новый день начинается с
/// чистого листа без архивных копий. Проверка идёт по каждому файлу отдельно:
/// основной журнал и журнал загрузок ротируются независимо.
fn write_log(path: &std::path::Path, s: &str) {
    use std::io::Write;
    let _guard = LOG_WRITE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(parent) = path.parent() { let _ = std::fs::create_dir_all(parent); }
    let mut fresh_day: Option<String> = None;
    let today = local_day_key();
    if !log_starts_today(path, &today) {
        // Тот же день после перезапуска — дописываем. Новый день (или старый
        // накопленный файл) — очищаем. Внутри процесса смена дня также ловится.
        let _ = std::fs::OpenOptions::new().create(true).write(true).truncate(true).open(path);
        fresh_day = Some(today);
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let stamp = local_stamp();
        // Первая строка нового дня — датированная шапка. Она пишется и при
        // запуске нового процесса, и при смене даты в уже работающем.
        if let Some(day) = fresh_day.as_deref() {
            let _ = writeln!(f, "[{stamp}] [pid {}] === {} log {day} ===", std::process::id(), log_stem());
        }
        for line in s.replace('\r', "").split('\n') {
            let _ = writeln!(f, "[{stamp}] [pid {}] {line}", std::process::id());
        }
        let _ = f.flush();
    }
}

/// Главный журнал работы программы. Хранит записи только текущего дня.
pub fn log_line(s: &str) { write_log(log_path(), s); }

/// Отдельный журнал загрузчика: транспорт, GitHub/Store-запросы, ссылки,
/// байты, прогресс, SHA-256, распаковка и скопированные артефакты.
pub fn download_log_path() -> &'static std::path::Path {
    DOWNLOAD_LOG_PATH.get_or_init(|| log_dir().join(format!("{}-download.log", log_stem())))
}

/// Технический журнал загрузок также существует только за текущий день:
/// при первом запуске нового дня файл начинается с чистого листа.
pub fn download_log_line(s: &str) { write_log(download_log_path(), s); }

fn local_stamp() -> String {
    unsafe {
        let mut st: windows_sys::Win32::Foundation::SYSTEMTIME = std::mem::zeroed();
        windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut st);
        format!("{:04}-{:02}-{:02} {:02}:{:02}:{:02}.{:03}", st.wYear, st.wMonth, st.wDay, st.wHour, st.wMinute, st.wSecond, st.wMilliseconds)
    }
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

fn message_box(title: &str, text: &str, flags: u32) {
    use windows_sys::Win32::UI::WindowsAndMessaging::MessageBoxW;
    let t: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    let c: Vec<u16> = title.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe { MessageBoxW(std::ptr::null_mut(), t.as_ptr(), c.as_ptr(), flags); }
}

fn fatal(text: &str) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK};
    message_box("SiaSetup", text, MB_OK | MB_ICONERROR);
}

fn refused_installer_name(file_name: &str) -> String {
    format!(
        "Установщик запущен под изменённым именем:\n{file_name}\n\n\
SiaSetup — один универсальный EXE для пяти комплектов. Свой комплект и файл для самообновления он определяет по точному имени файла. Добавленные вручную слова и окончания меняют это имя, поэтому программа остановлена: показывать список и устанавливать программы по такому файлу нельзя.\n\n\
Ничего не установлено и не изменено.\n\n\
Верните файлу исходное имя, под которым он был скачан. Штатные имена:\n\
• SiaSetup.exe\n\
• SiaSetup-Core-SiaPLC-Applications.exe\n\
• SiaSetup-System-Utilities-SiaGlobe.exe\n\
• SiaSetup-User-Utilities.exe\n\
• SiaSetup-CORE-SIADESK.exe\n\n\
Номера копий, которые добавляет браузер при повторном скачивании — « (1)», « (2)» и следующие, — допускаются: такой файл распознаётся как исходный. Любые другие суффиксы, пробелы или слова в имени недопустимы."
    )
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mut manifest = match Manifest::parse(MANIFEST_BYTES) {
        Ok(m) => m,
        Err(e) => { fatal(&format!("SiaSetup: повреждён вшитый манифест: {e}")); std::process::exit(2); }
    };
    let self_exe = std::env::current_exe().ok().and_then(|p| p.file_name().map(|s| s.to_string_lossy().into_owned())).unwrap_or_else(|| "SiaSetup.exe".to_string());
    let identity = model::installer_identity(&self_exe);
    let mut profile = identity.map(|(_, p)| p.to_string()).unwrap_or_default();
    let mut source_exe = identity.map(|(canonical, _)| canonical.to_string()).unwrap_or_default();
    let mut explicit_bundle = false;
    if let Some(pos) = args.iter().position(|a| a == "--bundle") {
        if let Some(v) = args.get(pos + 1) {
            if ["base", "plc", "sys", "user", "siadesk"].contains(&v.as_str()) {
                profile = v.clone();
                explicit_bundle = true;
            }
        }
    }
    let diagnostic = args.iter().any(|a| a == "--bundle-info" || a == "--version");
    if identity.is_none() && !explicit_bundle {
        if !diagnostic {
            // Не показываем базовый список вместо непонятно переименованного файла:
            // без штатного имени невозможно достоверно определить комплект и
            // найти этот EXE для самообновления. Объясняем это до создания окна.
            let text = refused_installer_name(&self_exe);
            log_line(&format!("=== SiaSetup {} · старт PID {} · exe {} ===", env!("CARGO_PKG_VERSION"), std::process::id(), std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_default()));
            log_line(&format!("ИМЯ УСТАНОВЩИКА: отклонено — «{self_exe}» (не штатное имя и не браузерная копия «Имя (N).exe»)"));
            log_line(&text);
            use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONWARNING, MB_OK};
            message_box("SiaSetup — имя файла изменено", &text, MB_OK | MB_ICONWARNING);
            std::process::exit(2);
        }
        profile = "base".to_string();
    }
    if source_exe.is_empty() {
        source_exe = model::canonical_installer_for_profile(&profile).to_string();
    }
    // Диагностика вшитого манифеста всегда показывает полный универсальный набор;
    // интерфейс и установка работают только с выбранным профилем комплекта.
    if !args.iter().any(|a| a == "--bundle-info") { manifest.select_bundle(&profile); }
    // Первая строка — не абстрактный SiaSetup, а реально запущенный установщик:
    // SiaSetup.exe либо именной SiaSetup-<Имя папки раздела>.exe.
    manifest.set_self_executable(&self_exe, &source_exe);
    // Штатное завершение прошлого самообновления: новый exe уже работает,
    // прежняя копия рядом больше не нужна.
    worker::cleanup_old_self();
    if args.iter().any(|a| a == "--bundle-info") {
        bundle_info(&manifest);
        return;
    }
    if args.iter().any(|a| a == "--version") {
        println!("SiaSetup {}", env!("CARGO_PKG_VERSION"));
        return;
    }
    let dir = default_install_dir(&manifest);
    let mut state = AppState::new(manifest, dir);
    state.bundle_profile = profile.clone();
    if SHARED.set(Mutex::new(state)).is_err() {
        fatal("SiaSetup уже запущен");
        return;
    }
    std::panic::set_hook(Box::new(|info| {
        let loc = info.location().map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column())).unwrap_or_else(|| "?".to_string());
        log_line(&format!("ПАНИКА: {info} @ {loc}"));
    }));
    {
        let s = shared().lock().unwrap_or_else(|e| e.into_inner());
        log_line(&format!("=== SiaSetup {} · старт PID {} · exe {} ===", env!("CARGO_PKG_VERSION"), std::process::id(), std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_default()));
        if let Some((canonical, _)) = identity {
            if !self_exe.eq_ignore_ascii_case(canonical) {
                log_line(&format!("ИМЯ УСТАНОВЩИКА: браузерная копия «{self_exe}» распознана как «{canonical}»"));
            }
        }
        let elevated = runtime_control::is_elevated();
        log_line(&format!("ПРАВА: SiaSetup PID {} запущен {} (повышенный токен: {})", std::process::id(),
            if elevated { "с правами администратора" } else { "БЕЗ повышения прав" },
            if elevated { "подтверждён" } else { "отсутствует" }));
        if !elevated {
            log_line("ПРАВА: ВНИМАНИЕ — без прав администратора замена файлов и перезапуск программ с UAC недоступны");
        }
        log_line(&format!("Манифест: schema={} bundle={} программ={} зависимостей={}", s.manifest.schema, s.manifest.bundle_id, s.manifest.programs.len(), s.manifest.dependencies.len()));
        log_line(&format!("Каталог Store: {} · папка установки по умолчанию: {}", s.manifest.store.catalog_url, s.default_dir));
    }
    download_log_line(&format!("=== SiaSetup {} · журнал загрузок · PID {} ===", env!("CARGO_PKG_VERSION"), std::process::id()));
    download_log_line(&format!("Основной журнал работы программы: {}", log_path().display()));
    if let Some(pos) = args.iter().position(|a| a == "--lang") {
        let l = match args.get(pos + 1).map(|s| s.to_ascii_lowercase()).as_deref() {
            Some("en") => lang::Lang::En, Some("zh") => lang::Lang::Zh, _ => lang::Lang::Ru,
        };
        shared().lock().unwrap_or_else(|e| e.into_inner()).lang = l;
    }
    if let Some(pos) = args.iter().position(|a| a == "--test-dpi") {
        if let Some(dpi) = args.get(pos + 1).and_then(|x| x.parse::<u32>().ok()) { ui::set_test_dpi(dpi); }
    }
    if let Some(pos) = args.iter().position(|a| a == "--resume-after-self-update") {
        if let (Some(base), Some(ids)) = (args.get(pos + 1), args.get(pos + 2)) {
            let remaining: Vec<String> = ids.split(',').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect();
            log_line(&format!("АВТОПРОДОЛЖЕНИЕ: получено от нового SiaSetup после самообновления; папка \"{}\"; программы: {}",
                base, if remaining.is_empty() { "других нет".to_string() } else { remaining.join(", ") }));
            ui::set_resume_after_self_update(base.clone(), remaining);
        }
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
            Ok(cat) => {
                let programs: serde_json::Map<String, serde_json::Value> = cat.store.iter().map(|(id, r)| (id.clone(), serde_json::json!(r.version))).collect();
                let github: serde_json::Map<String, serde_json::Value> = cat.github.iter().map(|(id, g)| {
                    let value = match g.offer() {
                        Some(o) => serde_json::json!({"ok":true,"version":o.version,"tag":o.tag,"file":o.file_name,"sha256":o.sha256,"size":o.size,"url":o.url}),
                        None => serde_json::json!({"ok":false,"error":g.problem().unwrap_or("нет предложения GitHub")}),
                    };
                    (id.clone(), value)
                }).collect();
                log_line("CLI --catalog-check: каталог прочитан");
                println!("{}", serde_json::json!({"ok":true,"programs":programs,"github":github}));
            }
            Err(e) => { println!("{{\"ok\":false,\"error\":\"{}\"}}", e.replace('"', "'").replace('\n', " ")); std::process::exit(3); }
        }
        return;
    }
    if let Some(pos) = args.iter().position(|a| a == "--elevated-install") {
        // Скрытый дочерний процесс, запущенный самим SiaSetup через UAC (runas).
        // Он выполняет тот же установщик с повышенным токеном и возвращает итог
        // родительскому окну через файл результата: stdout скрыт и не читается.
        let result_path = args.get(pos + 1).cloned().unwrap_or_default();
        let base = args.get(pos + 2).cloned().unwrap_or_default();
        let ids: Vec<String> = args.iter().skip(pos + 3).flat_map(|a| a.split(',')).map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect();
        let outcome: Result<(u32, u32), String> = (|| {
            if result_path.trim().is_empty() || base.trim().is_empty() || ids.is_empty() {
                return Err("SiaSetup: повышенный процесс запущен без пути результата, папки или списка программ".to_string());
            }
            if !runtime_control::is_elevated() {
                return Err("SiaSetup: повышенный процесс не получил права администратора; файлы и службы не изменялись".to_string());
            }
            worker::set_elevated_progress_path(worker::elevated_progress_path(&result_path));
            let catalog = worker::fetch_live().map_err(|e| format!("SiaSetup: не загрузить каталог для установки: {e}"))?;
            let selected = {
                let mut s = shared().lock().unwrap_or_else(|e| e.into_inner());
                s.live = catalog.store;
                s.github = catalog.github;
                s.catalog_loading = false;
                s.manifest.programs.iter().filter(|p| ids.iter().any(|x| x.eq_ignore_ascii_case(&p.id))).cloned().collect::<Vec<_>>()
            };
            if selected.len() != ids.len() {
                return Err("SiaSetup: не все выбранные программы найдены во вшитом манифесте".to_string());
            }
            log_line(&format!("ПРАВА: дочерний процесс PID {} подтвердил повышенный токен; начинаю установку: {}", std::process::id(), ids.join(", ")));
            worker::controlled_headless_install(selected, &base)
        })();
        let payload = match &outcome {
            Ok((installed, skipped)) => serde_json::json!({"ok":true,"installed":installed,"skipped":skipped,"ids":ids,"error":""}),
            Err(e) => serde_json::json!({"ok":false,"installed":0,"skipped":0,"ids":[],"error":e}),
        };
        let encoded = serde_json::to_string(&payload).unwrap_or_else(|e| format!("{{\"ok\":false,\"error\":\"{e}\"}}"));
        if !result_path.trim().is_empty() {
            if let Err(e) = std::fs::write(&result_path, &encoded) {
                log_line(&format!("ПРАВА: не записать итог повышенной установки в \"{result_path}\": {e}"));
            }
        }
        match outcome {
            Ok((installed, skipped)) => {
                log_line(&format!("ПРАВА: дочерний процесс PID {} завершил установку: установлено {installed}, пропущено {skipped}", std::process::id()));
                // stdout/stderr скрытого процесса могут быть закрыты: результат
                // уже в файле, печать в консоль здесь привела бы к panic.
                std::process::exit(0);
            }
            Err(e) => {
                log_line(&format!("ПРАВА: дочерний процесс PID {} — ОШИБКА: {e}", std::process::id()));
                std::process::exit(5);
            }
        }
    }
    if let Some(pos) = args.iter().position(|a| a == "--test-install") {
        let base = args.get(pos + 1).cloned().unwrap_or_default();
        let ids: Vec<String> = args.iter().skip(pos + 2).flat_map(|a| a.split(',')).map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect();
        if base.is_empty() || ids.is_empty() { eprintln!("usage: SiaSetup --test-install <base> <id>[,<id>...]"); std::process::exit(2); }
        let catalog = match worker::fetch_live() {
            Ok(v) => v,
            Err(e) => { println!("{{\"ok\":false,\"error\":\"{}\"}}", e.replace('"', "'").replace('\n', " ")); std::process::exit(3); }
        };
        let (schema, selected) = {
            let mut s = shared().lock().unwrap_or_else(|e| e.into_inner());
            s.live = catalog.store; s.github = catalog.github; s.catalog_loading = false;
            let progs = s.manifest.programs.iter().filter(|p| ids.iter().any(|x| x.eq_ignore_ascii_case(&p.id))).cloned().collect::<Vec<_>>();
            (s.manifest.schema.clone(), progs)
        };
        if selected.len() != ids.len() {
            println!("{{\"ok\":false,\"error\":\"не все ID найдены во вшитом манифесте\"}}"); std::process::exit(2);
        }
        match worker::headless_install(selected, &base) {
            Ok((installed, skipped)) => { log_line(&format!("CLI --test-install завершён: installed={installed} skipped={skipped}")); println!("{{\"ok\":true,\"schema\":\"{schema}\",\"installed\":{installed},\"skipped\":{skipped}}}") },
            Err(e) => { log_line(&format!("CLI --test-install ошибка: {e}")); println!("{{\"ok\":false,\"error\":\"{}\"}}", e.replace('\\', "/").replace('"', "'").replace('\n', " ")); std::process::exit(5); }
        }
        return;
    }
    log_line(&format!("старт GUI {} lang={:?}", env!("CARGO_PKG_VERSION"), shared().lock().unwrap_or_else(|e| e.into_inner()).lang));
    if let Err(e) = ui::run_ui() {
        log_line(&format!("ошибка UI: {e}"));
        fatal(&format!("SiaSetup: ошибка окна: {e}"));
        std::process::exit(1);
    }
    log_line("=== SiaSetup · выход ===");
}

#[allow(dead_code)]
fn lock_state() -> MutexGuard<'static, AppState> { shared().lock().unwrap_or_else(|e| e.into_inner()) }
