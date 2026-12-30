/* MIT License · Copyright (c) 2026 Elena Me, SiaGlobe, SiaPLC. Source: https://siaplc.ru · Part of SIA GLOBE Ecosystem. · MANIFEST-CODE-MIT */
//! Остановка и возврат программ/служб, которые держат обновляемые exe.
//!
//! Повторяет проверенный подход SiaUpdater: службу ── через sc.exe stop/start
//! с ожиданием состояния, обычную программу ── завершить по имени образа
//! вместе с дочерними процессами. После замены файлов возвращаем ровно то,
//! что работало до обновления; не запускаем то, что было остановлено заранее.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
use windows_sys::Win32::Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, OpenProcess, OpenProcessToken, TerminateProcess, PROCESS_TERMINATE,
};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const DETACHED_PROCESS: u32 = 0x0000_0008;

#[derive(Clone, Debug)]
struct ServiceInfo {
    name: String,
    exe: String,
}

/// Есть ли у текущего процесса повышенный токен администратора.
pub fn is_elevated() -> bool {
    let mut token: HANDLE = std::ptr::null_mut();
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) } == 0 {
        return false;
    }
    let mut elevation = TOKEN_ELEVATION { TokenIsElevated: 0 };
    let mut length = 0u32;
    let ok = unsafe {
        GetTokenInformation(
            token,
            TokenElevation,
            &mut elevation as *mut _ as *mut core::ffi::c_void,
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut length,
        )
    };
    unsafe { CloseHandle(token) };
    ok != 0 && elevation.TokenIsElevated != 0
}

fn snapshot_processes() -> Vec<(u32, u32, String)> {
    let mut result = Vec::new();
    let snap = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if snap.is_null() || snap == (-1isize as HANDLE) {
        return result;
    }
    let mut entry: PROCESSENTRY32W = unsafe { std::mem::zeroed() };
    entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
    let mut ok = unsafe { Process32FirstW(snap, &mut entry) };
    while ok != 0 {
        let end = entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(entry.szExeFile.len());
        let name = String::from_utf16_lossy(&entry.szExeFile[..end]);
        result.push((entry.th32ProcessID, entry.th32ParentProcessID, name));
        ok = unsafe { Process32NextW(snap, &mut entry) };
    }
    unsafe { CloseHandle(snap) };
    result
}

/// PID процессов программы (и её дочерних процессов), кроме дерева самого SiaSetup.
fn target_pids(processes: &[(u32, u32, String)], exe_name: &str) -> Vec<u32> {
    let current = std::process::id();
    let mut parents = HashMap::new();
    for (pid, parent, name) in processes {
        parents.insert(*pid, *parent);
        let _ = name;
    }
    let mut protected = HashSet::new();
    let mut cursor = current;
    while cursor != 0 && protected.insert(cursor) {
        cursor = *parents.get(&cursor).unwrap_or(&0);
    }
    let mut targets: HashSet<u32> = processes
        .iter()
        .filter(|(pid, _, name)| !protected.contains(pid) && name.eq_ignore_ascii_case(exe_name))
        .map(|(pid, _, _)| *pid)
        .collect();
    // SiaUpdater завершал и дочерние процессы цели: они тоже могут держать файлы.
    loop {
        let before = targets.len();
        for (pid, parent, _) in processes {
            if !protected.contains(pid) && targets.contains(parent) {
                targets.insert(*pid);
            }
        }
        if targets.len() == before {
            break;
        }
    }
    targets.into_iter().collect()
}

fn running_program_pids(exe_path: &Path) -> Vec<u32> {
    let Some(name) = exe_path.file_name().and_then(|s| s.to_str()) else { return Vec::new() };
    target_pids(&snapshot_processes(), name)
}

fn kill_program(exe_path: &Path) -> Result<u32, String> {
    let first = running_program_pids(exe_path);
    if first.is_empty() {
        return Ok(0);
    }
    let mut accepted = 0u32;
    for pid in &first {
        let handle = unsafe { OpenProcess(PROCESS_TERMINATE, 0, *pid) };
        if handle.is_null() {
            continue;
        }
        let ok = unsafe { TerminateProcess(handle, 1) };
        unsafe { CloseHandle(handle) };
        if ok != 0 {
            accepted += 1;
        }
    }
    let until = Instant::now() + Duration::from_secs(10);
    loop {
        let left = running_program_pids(exe_path);
        if left.is_empty() {
            crate::log_line(&format!("ОСТАНОВКА: {} — закрыто процессов: {accepted}", exe_path.display()));
            return Ok(accepted);
        }
        if Instant::now() >= until {
            return Err(format!(
                "не удалось закрыть {} (остались PID: {}). Возможно, программа запущена с более высокими правами — закройте её вручную или запустите SiaSetup от имени администратора",
                exe_path.display(), left.iter().map(|p| p.to_string()).collect::<Vec<_>>().join(", ")
            ));
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

fn image_path_exe(raw: &str) -> String {
    let mut t = raw.trim();
    if let Some(after) = t.strip_prefix('"') {
        t = after.find('"').map(|i| &after[..i]).unwrap_or(after);
    } else if let Some(i) = t.to_ascii_lowercase().find(".exe") {
        t = &t[..i + 4];
    }
    t.trim().strip_prefix(r"\??\").unwrap_or(t.trim()).to_string()
}

fn same_path(a: &str, b: &str) -> bool {
    let pa = fs::canonicalize(a).ok();
    let pb = fs::canonicalize(b).ok();
    if let (Some(x), Some(y)) = (pa, pb) {
        return x.to_string_lossy().eq_ignore_ascii_case(&y.to_string_lossy());
    }
    a.trim().eq_ignore_ascii_case(b.trim())
}

fn installed_services() -> &'static Vec<ServiceInfo> {
    static SERVICES: OnceLock<Vec<ServiceInfo>> = OnceLock::new();
    SERVICES.get_or_init(|| {
        let mut result = Vec::new();
        let script = "[Console]::OutputEncoding=[System.Text.Encoding]::UTF8; $ErrorActionPreference='Stop'; Get-CimInstance Win32_Service | Select-Object Name,PathName | ConvertTo-Json -Compress";
        match Command::new("powershell.exe")
            .args(["-NoLogo", "-NoProfile", "-NonInteractive", "-Command", script])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
        {
            Ok(out) => {
                let text = String::from_utf8_lossy(&out.stdout);
                if let Ok(value) = serde_json::from_str::<serde_json::Value>(text.trim().trim_start_matches('\u{feff}')) {
                    let items: Vec<&serde_json::Value> = match &value {
                        serde_json::Value::Array(a) => a.iter().collect(),
                        serde_json::Value::Object(_) => vec![&value],
                        _ => Vec::new(),
                    };
                    for item in items {
                        let name = item.get("Name").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
                        let raw = item.get("PathName").and_then(|v| v.as_str()).unwrap_or("");
                        if !name.is_empty() && !raw.is_empty() {
                            result.push(ServiceInfo { name, exe: image_path_exe(raw) });
                        }
                    }
                } else {
                    crate::log_line("СЛУЖБЫ: не разобрать список Win32_Service");
                }
            }
            Err(e) => crate::log_line(&format!("СЛУЖБЫ: не получить список Win32_Service: {e}")),
        }
        crate::log_line(&format!("СЛУЖБЫ: найдено служб Windows: {}", result.len()));
        result
    })
}

fn service_for_exe(exe_path: &Path) -> Option<String> {
    let wanted = exe_path.to_string_lossy();
    if let Some(s) = installed_services().iter().find(|s| same_path(&s.exe, &wanted)) {
        return Some(s.name.clone());
    }
    // Запасной точный путь: имя службы совпадает с именем exe без расширения.
    // Сверяем BINARY_PATH_NAME из SCM, а не только имя файла: одноимённая
    // копия в другой папке не должна останавливать чужую службу.
    let stem = exe_path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
    if !stem.is_empty() {
        if let Ok((0, output, _)) = sc_run(&["qc", stem]) {
            if let Some(line) = output.lines().find(|l| l.to_ascii_uppercase().contains("BINARY_PATH_NAME")) {
                if let Some((_, value)) = line.split_once(':') {
                    if same_path(&image_path_exe(value), &wanted) {
                        return Some(stem.to_string());
                    }
                }
            }
        }
    }
    None
}

fn sc_run(args: &[&str]) -> Result<(i32, String, String), String> {
    let out = Command::new("sc.exe")
        .args(args)
        .stdin(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("sc.exe не запустился: {e}"))?;
    Ok((
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).to_string(),
        String::from_utf8_lossy(&out.stderr).to_string(),
    ))
}

fn service_query_upper(name: &str) -> String {
    sc_run(&["query", name])
        .map(|(_, out, _)| out.to_ascii_uppercase())
        .unwrap_or_default()
}

fn service_running(name: &str) -> bool {
    service_query_upper(name).contains("RUNNING")
}

fn service_stopped(name: &str) -> bool {
    service_query_upper(name).contains("STOPPED")
}

fn service_active(name: &str) -> bool {
    let state = service_query_upper(name);
    state.contains("RUNNING") || state.contains("PENDING")
}

fn stop_service(name: &str) -> Result<(), String> {
    let result = sc_run(&["stop", name])?;
    crate::log_line(&format!("ОСТАНОВКА: служба {name} — sc stop код {}", result.0));
    let until = Instant::now() + Duration::from_secs(20);
    loop {
        if service_stopped(name) {
            crate::log_line(&format!("ОСТАНОВКА: служба {name} остановлена"));
            return Ok(());
        }
        if Instant::now() >= until {
            return Err(format!("служба {name} не остановилась за 20 секунд (sc stop код {}). Возможно, требуются права администратора", result.0));
        }
        std::thread::sleep(Duration::from_millis(500));
    }
}

fn start_service(name: &str) -> Result<(), String> {
    let result = sc_run(&["start", name])?;
    crate::log_line(&format!("ПЕРЕЗАПУСК: служба {name} — sc start код {}", result.0));
    // 1056 — уже работает; 1058 — не смогла запуститься штатно.
    if result.0 != 0 && result.0 != 1056 {
        return Err(format!("не удалось запустить службу {name}: sc start код {}", result.0));
    }
    let until = Instant::now() + Duration::from_secs(25);
    loop {
        if service_running(name) {
            crate::log_line(&format!("ПЕРЕЗАПУСК: служба {name} работает"));
            return Ok(());
        }
        if Instant::now() >= until {
            return Err(format!("служба {name} не перешла в состояние RUNNING за 25 секунд"));
        }
        std::thread::sleep(Duration::from_millis(500));
    }
}

fn launch_program(exe_path: &Path) -> Result<(), String> {
    let dir = exe_path.parent().ok_or_else(|| format!("нет папки для {}", exe_path.display()))?;
    crate::log_line(&format!("ПЕРЕЗАПУСК: запускаю программу \"{}\"", exe_path.display()));
    let mut command = Command::new(exe_path);
    command.current_dir(dir).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    command.creation_flags(DETACHED_PROCESS);
    command.spawn().map_err(|e| format!("не удалось снова запустить {}: {e}", exe_path.display()))?;
    let until = Instant::now() + Duration::from_secs(25);
    loop {
        if !running_program_pids(exe_path).is_empty() {
            crate::log_line(&format!("ПЕРЕЗАПУСК: программа {} снова работает", exe_path.display()));
            return Ok(());
        }
        if Instant::now() >= until {
            return Err(format!("после запуска процесс {} не появился за 25 секунд", exe_path.display()));
        }
        std::thread::sleep(Duration::from_millis(250));
    }
}

/// Каталог (или ближайший существующий родитель) доступен этому процессу на запись.
pub fn directory_writable(target_dir: &Path) -> bool {
    let mut probe_dir = target_dir.to_path_buf();
    while !probe_dir.exists() {
        match probe_dir.parent() {
            Some(parent) if parent != probe_dir => probe_dir = parent.to_path_buf(),
            _ => return false,
        }
    }
    if !probe_dir.is_dir() {
        return false;
    }
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let probe = probe_dir.join(format!(".siasetup-write-check-{}-{stamp}", std::process::id()));
    match fs::OpenOptions::new().write(true).create_new(true).open(&probe) {
        Ok(file) => {
            drop(file);
            let _ = fs::remove_file(&probe);
            true
        }
        Err(e) if matches!(e.kind(), io::ErrorKind::PermissionDenied) => false,
        Err(e) if e.raw_os_error() == Some(5) => false,
        Err(_) => false,
    }
}

/// Нужны ли права администратора для выбранного exe (служба или защищённая папка).
pub fn needs_elevation(exe_path: &Path, target_dir: &Path) -> Option<String> {
    if let Some(service) = service_for_exe(exe_path) {
        return Some(format!("программа обслуживается службой Windows {service}"));
    }
    if !directory_writable(target_dir) {
        return Some(format!("текущему пользователю недоступна запись в {}", target_dir.display()));
    }
    None
}

/// Состояние цели до обновления и её последующего возврата.
pub struct TargetControl {
    exe: PathBuf,
    service: Option<String>,
    service_was_running: bool,
    program_was_running: bool,
    finished: bool,
}

impl TargetControl {
    pub fn stop(exe_path: &Path) -> Result<Self, String> {
        let service = service_for_exe(exe_path);
        let mut service_was_running = false;
        if let Some(name) = &service {
            service_was_running = service_active(name);
            crate::log_line(&format!(
                "ОСТАНОВКА: {} обслуживается службой {name}; состояние до обновления: {}",
                exe_path.display(), if service_was_running { "RUNNING" } else { "остановлена" }
            ));
            if service_was_running {
                if let Err(e) = stop_service(name) {
                    return Err(e);
                }
            }
        }
        let pids = running_program_pids(exe_path);
        let program_was_running = !pids.is_empty();
        if program_was_running {
            crate::log_line(&format!(
                "ОСТАНОВКА: {} — найдено процессов: {}, PID {}; завершаю перед заменой файлов",
                exe_path.display(), pids.len(), pids.iter().map(|p| p.to_string()).collect::<Vec<_>>().join(", ")
            ));
            if let Err(e) = kill_program(exe_path) {
                if service_was_running {
                    if let Some(name) = &service {
                        if let Err(restart_error) = start_service(name) {
                            crate::log_line(&format!("ОСТАНОВКА: не удалось вернуть службу {name} после ошибки закрытия процессов: {restart_error}"));
                        }
                    }
                }
                return Err(e);
            }
        }
        Ok(Self {
            exe: exe_path.to_path_buf(),
            service,
            service_was_running,
            program_was_running,
            finished: false,
        })
    }

    /// Работала ли цель до обновления. Если нет, restart ничего не запускает.
    pub fn was_running(&self) -> bool {
        self.service_was_running || self.program_was_running
    }

    /// Вернуть цели в исходное рабочее состояние. Ошибки перезапуска возвращаются,
    /// а не проглатываются молча: служба не должна остаться остановленной.
    pub fn restart(&mut self) -> Vec<String> {
        if self.finished {
            return Vec::new();
        }
        self.finished = true;
        let mut errors = Vec::new();
        if self.service_was_running {
            if let Some(name) = &self.service {
                if let Err(e) = start_service(name) {
                    errors.push(e);
                }
            }
        }
        if self.program_was_running && !self.service_was_running {
            if let Err(e) = launch_program(&self.exe) {
                errors.push(e);
            }
        }
        errors
    }
}

impl Drop for TargetControl {
    /// Последний предохранитель: даже неожиданный ранний выход после остановки
    /// не должен оставить службу или ранее работавшую программу закрытой.
    fn drop(&mut self) {
        if !self.finished {
            let errors = self.restart();
            if !errors.is_empty() {
                crate::log_line(&format!("ПЕРЕЗАПУСК: предохранитель не смог вернуть {}: {}", self.exe.display(), errors.join("; ")));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Живой тест без службы и без изменения рабочих файлов: копируем заранее
    /// собранный безобидный процессор-долгожитель во временную папку под
    /// уникальным именем, запускаем, останавливаем TargetControl, проверяем
    /// отсутствие PID и возвращаем процесс штатным restart с новым PID.
    #[test]
    fn stops_and_restarts_running_program_only_when_it_was_running() {
        let probe = std::env::var("SIASETUP_PROBE_EXE").expect("SIASETUP_PROBE_EXE не задан");
        let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("SiaSetup-runtime-test-{}-{stamp}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let target = dir.join("SiaSetupRuntimeProbe.exe");
        fs::copy(&probe, &target).unwrap();
        let mut first = Command::new(&target).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null())
            .creation_flags(DETACHED_PROCESS).spawn().unwrap();
        let until = Instant::now() + Duration::from_secs(8);
        while running_program_pids(&target).is_empty() && Instant::now() < until { std::thread::sleep(Duration::from_millis(100)); }
        let old_pids = running_program_pids(&target);
        assert!(!old_pids.is_empty(), "тестовый процесс не запустился");
        let mut control = TargetControl::stop(&target).expect("остановить тестовый процесс");
        let _ = first.wait();
        assert!(control.service.is_none(), "временный exe не должен приниматься за службу");
        assert!(control.program_was_running);
        assert!(running_program_pids(&target).is_empty(), "PID остались после остановки");
        let errors = control.restart();
        assert!(errors.is_empty(), "перезапуск: {errors:?}");
        let new_pids = running_program_pids(&target);
        assert!(!new_pids.is_empty(), "PID не появились после перезапуска");
        assert!(new_pids.iter().all(|p| !old_pids.contains(p)), "вернулся прежний PID вместо нового процесса");
        let mut cleanup = TargetControl::stop(&target).expect("остановить тестовый процесс после проверки");
        let errors = cleanup.restart();
        assert!(errors.is_empty(), "возврат после проверки: {errors:?}");
        let leftover = running_program_pids(&target);
        for pid in leftover {
            let handle = unsafe { OpenProcess(PROCESS_TERMINATE, 0, pid) };
            if !handle.is_null() { unsafe { TerminateProcess(handle, 0); CloseHandle(handle); } }
        }
        std::thread::sleep(Duration::from_millis(300));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn stopped_program_is_not_started_by_restart() {
        let probe = std::env::var("SIASETUP_PROBE_EXE").expect("SIASETUP_PROBE_EXE не задан");
        let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("SiaSetup-runtime-idle-{}-{stamp}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let target = dir.join("SiaSetupRuntimeIdleProbe.exe");
        fs::copy(&probe, &target).unwrap();
        let mut control = TargetControl::stop(&target).expect("подготовить неработающий тестовый exe");
        assert!(!control.program_was_running);
        let errors = control.restart();
        assert!(errors.is_empty(), "не должно быть ошибок запуска: {errors:?}");
        assert!(running_program_pids(&target).is_empty(), "ранее не запущенную программу нельзя запускать");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn finds_real_service_by_exact_image_path_when_fixture_is_enabled() {
        let Ok(path) = std::env::var("SIASETUP_SERVICE_PROBE_EXE") else { return; };
        let service = service_for_exe(Path::new(&path)).expect("настоящая служба по точному пути exe");
        assert_eq!(service, "SiaDeskService");
        let impostor = Path::new(&path).parent().unwrap().join("other-copy").join("SiaDeskService.exe");
        assert_eq!(service_for_exe(&impostor), None, "одноимённая копия по другому пути не должна считаться службой");
    }

    struct ScGuard(String);
    impl Drop for ScGuard {
        fn drop(&mut self) {
            let _ = Command::new("sc.exe").args(["stop", &self.0]).output();
            let _ = Command::new("sc.exe").args(["delete", &self.0]).output();
        }
    }
    fn sc(args: &[&str]) -> String {
        let out = Command::new("sc.exe").args(args).output().expect("sc.exe");
        let text = format!("код {}: {} {}", out.status.code().unwrap_or(-1), String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        if !out.status.success() && out.status.code() != Some(1056) { panic!("sc {}: {text}", args.join(" ")); }
        text
    }

    /// Только на изолированной временной службе: настоящие Sia-службы не
    /// затрагиваются. Проверяет sc stop → ожидание STOPPED → sc start → RUNNING.
    #[test]
    fn stops_and_restarts_real_temporary_service_when_fixture_is_enabled() {
        let (Ok(exe), Ok(name)) = (std::env::var("SIASETUP_SERVICE_TEST_EXE"), std::env::var("SIASETUP_SERVICE_TEST_NAME")) else { return; };
        assert!(is_elevated(), "для временной службы нужен повышенный токен");
        let _ = Command::new("sc.exe").args(["delete", &name]).output();
        let bin = format!("\"{exe}\" --service");
        sc(&["create", &name, "binPath=", &bin, "type=", "own", "start=", "demand"]);
        let _guard = ScGuard(name.clone());
        let started = Command::new("sc.exe").args(["start", &name]).output().expect("sc start");
        assert!(started.status.success(), "временная служба не стартовала: {}", String::from_utf8_lossy(&started.stdout));
        let until = Instant::now() + Duration::from_secs(12);
        while !service_running(&name) && Instant::now() < until { std::thread::sleep(Duration::from_millis(200)); }
        assert!(service_running(&name), "временная служба не перешла в RUNNING");
        let mut control = TargetControl::stop(Path::new(&exe)).expect("остановить временную службу");
        assert_eq!(control.service.as_deref(), Some(name.as_str()));
        assert!(control.service_was_running);
        assert!(!service_running(&name) && service_stopped(&name), "служба должна быть STOPPED");
        let errors = control.restart();
        assert!(errors.is_empty(), "перезапуск временной службы: {errors:?}");
        assert!(service_running(&name), "служба не вернулась в RUNNING");
        // Для очистки останавливаем штатно, но запрещаем Drop снова поднимать её.
        let mut stopped = TargetControl::stop(Path::new(&exe)).expect("финально остановить временную службу");
        assert!(!service_running(&name));
        stopped.finished = true;
    }
}
