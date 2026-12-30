/* MIT License · Copyright (c) 2026 Elena Me, SiaGlobe, SiaPLC. Source: https://siaplc.ru · Part of SIA GLOBE Ecosystem. · MANIFEST-CODE-MIT */
use sha2::{Digest, Sha256};
use std::ffi::c_void;
use std::fs::File;
use std::io::{Read, Write};
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use windows_sys::Win32::Networking::WinHttp::*;

fn wide(s: &str) -> Vec<u16> {
    std::ffi::OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
}

/// Человекочитаемая расшифровка кодов WinHTTP/Windows для журнала и окна.
pub fn describe_code(code: u32) -> &'static str {
    match code {
        12002 => "истекло время ожидания WinHTTP",
        12007 => "не удалось разрешить имя сервера (DNS)",
        12029 => "не удалось подключиться к серверу",
        12030 => "соединение с сервером прервано",
        12031 => "сервер сбросил соединение",
        12037 => "срок действия сертификата сервера недействителен",
        12038 => "имя сервера не совпадает с сертификатом",
        12044 => "сервер требует клиентский сертификат",
        12045 => "недействительный удостоверяющий центр сертификата",
        12057 => "не удалось проверить отзыв сертификата",
        12175 => "ошибка защищённого соединения TLS (сертификат или согласование протокола)",
        12179 => "сертификат сервера выдан не для этой цели",
        12005 => "некорректный URL",
        12006 => "неподдерживаемая схема URL",
        12150 => "заголовок HTTP не найден",
        12152 => "сервер вернул недопустимый ответ HTTP",
        12156 => "не удалось перенаправить запрос",
        _ => "системная ошибка Windows/WinHTTP",
    }
}

fn last_err(what: &str) -> String {
    let code = unsafe { windows_sys::Win32::Foundation::GetLastError() };
    error_text(what, code)
}

fn error_text(what: &str, code: u32) -> String {
    format!("{what}: WinHTTP/Windows {code} — {}", describe_code(code))
}

fn offline_variant(url: &str) -> Option<String> {
    if let Some(rest) = url.strip_prefix("https://siaplc.ru/") { return Some(format!("http://siaplc.ru/{rest}")); }
    if let Some(rest) = url.strip_prefix("https://store.siaplc.ru/") { return Some(format!("http://store.siaplc.ru/{rest}")); }
    None
}

/// Последний сетевой резерв: тот же официальный URL, но
/// напрямую по IPv4. Сервер при Host=IP отдаёт файл без редиректа на HTTPS.
/// Это только HTTP после TLS-сбоя; SHA-256 архива всё равно обязателен.
fn official_http_ip_variants(url: &str) -> Vec<String> {
    use std::net::{SocketAddr, ToSocketAddrs};
    let Some(rest) = url.strip_prefix("https://") else { return Vec::new(); };
    let (authority, path0) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    let host = match authority.rsplit_once(':') {
        Some((h, p)) if p == "443" => h,
        Some(_) => return Vec::new(),
        None => authority,
    };
    if !host.eq_ignore_ascii_case("siaplc.ru") && !host.eq_ignore_ascii_case("store.siaplc.ru") { return Vec::new(); }
    let path = if path0.is_empty() { "/" } else { path0 };
    let mut out = Vec::new();
    if let Ok(addrs) = (host, 80u16).to_socket_addrs() {
        for addr in addrs {
            if let SocketAddr::V4(v4) = addr {
                let candidate = format!("http://{}{}", v4.ip(), path);
                if !out.contains(&candidate) { out.push(candidate); }
            }
        }
    }
    out
}

fn looks_like_tls_failure(message: &str) -> bool {
    ["12037", "12038", "12044", "12045", "12057", "12175", "12179"].iter().any(|c| message.contains(&format!(" {c} ")))
}

struct Response {
    session: *mut c_void,
    connection: *mut c_void,
    request: *mut c_void,
}
impl Drop for Response {
    fn drop(&mut self) {
        unsafe {
            if !self.request.is_null() { WinHttpCloseHandle(self.request); }
            if !self.connection.is_null() { WinHttpCloseHandle(self.connection); }
            if !self.session.is_null() { WinHttpCloseHandle(self.session); }
        }
    }
}

fn open(url: &str, allow_official_http_fallback: bool) -> Result<Response, String> {
    let secure = url.starts_with("https://");
    if !secure {
        if !url.starts_with("http://") { return Err("некорректная схема адреса".to_string()); }
        let official_name = offline_variant(&format!("https://{}", &url[7..])).as_deref() == Some(url);
        let official_ip = url[7..].split('/').next().and_then(|a| a.parse::<std::net::Ipv4Addr>().ok()).is_some();
        if !allow_official_http_fallback || !(official_name || official_ip) {
            return Err(format!("запрещён небезопасный адрес (HTTP разрешён только как резерв официального siaplc.ru): {url}"));
        }
    }
    let rest = if secure { &url[8..] } else { &url[7..] };
    let (authority, path0) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    if authority.is_empty() || authority.contains('@') { return Err("некорректный адрес".to_string()); }
    let (host, port) = if let Some((h, p)) = authority.rsplit_once(':') {
        (h, p.parse::<u16>().map_err(|_| "некорректный порт в адресе".to_string())?)
    } else { (authority, if secure { 443u16 } else { 80u16 }) };
    if host.is_empty() { return Err("пустой хост в адресе".to_string()); }
    let path = if path0.is_empty() { "/".to_string() } else { path0.to_string() };
    unsafe {
        let agent = wide("SiaSetup/0.1.0 (Windows; WinHTTP)");
        let session = WinHttpOpen(agent.as_ptr(), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, std::ptr::null(), std::ptr::null(), 0);
        if session.is_null() { return Err(last_err("WinHttpOpen")); }
        // Короткие ожидания: остановленный/зависший сервер не должен держать
        // установщик минуту; активная медленная загрузка продлевает receive-таймаут.
        WinHttpSetTimeouts(session, 10000, 10000, 15000, 15000);
        let mut protocols: u32 = WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_2 | WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_3;
        if WinHttpSetOption(session, WINHTTP_OPTION_SECURE_PROTOCOLS, &protocols as *const u32 as *const c_void, std::mem::size_of::<u32>() as u32) == 0 {
            let c1 = windows_sys::Win32::Foundation::GetLastError();
            crate::download_log_line(&format!("WinHTTP: TLS 1.2|1.3 не принят системой ({c1} — {}); пробую TLS 1.2", describe_code(c1)));
            protocols = WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_2;
            if WinHttpSetOption(session, WINHTTP_OPTION_SECURE_PROTOCOLS, &protocols as *const u32 as *const c_void, std::mem::size_of::<u32>() as u32) == 0 {
                let c2 = windows_sys::Win32::Foundation::GetLastError();
                WinHttpCloseHandle(session);
                return Err(error_text("WinHttpSetOption(WINHTTP_OPTION_SECURE_PROTOCOLS) TLS 1.2", c2));
            }
        }
        if secure {
            crate::download_log_line(&format!("WinHTTP: https://{authority}{path0} · TLS 1.2|1.3 · системный корневой магазин · SNI={host}"));
        } else {
            crate::download_log_line(&format!("WinHTTP: HTTP-резерв http://{authority}{path0} · без TLS · Host={host} · SHA-256 обязателен"));
        }
        let hostw = wide(host);
        let connection = WinHttpConnect(session, hostw.as_ptr(), port, 0);
        if connection.is_null() { WinHttpCloseHandle(session); return Err(last_err("WinHttpConnect")); }
        let get = wide("GET");
        let pathw = wide(&path);
        let request = WinHttpOpenRequest(connection, get.as_ptr(), pathw.as_ptr(), std::ptr::null(), std::ptr::null(), std::ptr::null(), if secure { WINHTTP_FLAG_SECURE } else { 0 });
        if request.is_null() {
            WinHttpCloseHandle(connection); WinHttpCloseHandle(session);
            return Err(last_err("WinHttpOpenRequest"));
        }
        let r = Response { session, connection, request };
        if WinHttpSendRequest(r.request, std::ptr::null(), 0, std::ptr::null(), 0, 0, 0) == 0 { return Err(last_err("WinHttpSendRequest")); }
        if WinHttpReceiveResponse(r.request, std::ptr::null_mut()) == 0 { return Err(last_err("WinHttpReceiveResponse")); }
        let mut status: u32 = 0;
        let mut len = std::mem::size_of::<u32>() as u32;
        if WinHttpQueryHeaders(r.request, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER, std::ptr::null(), &mut status as *mut u32 as *mut c_void, &mut len, std::ptr::null_mut()) == 0 {
            return Err(last_err("WinHttpQueryHeaders(HTTP status)"));
        }
        if !(200..300).contains(&status) {
            return Err(format!("HTTP {status} для {url}"));
        }
        Ok(r)
    }
}

fn read_loop(mut read_chunk: impl FnMut(&[u8]) -> Result<(), String>, r: &Response) -> Result<(), String> {
    let mut buffer = vec![0u8; 65536];
    loop {
        let mut got: u32 = 0;
        let ok = unsafe { WinHttpReadData(r.request, buffer.as_mut_ptr() as *mut c_void, buffer.len() as u32, &mut got) };
        if ok == 0 { return Err(last_err("WinHttpReadData")); }
        if got == 0 { break; }
        read_chunk(&buffer[..got as usize])?;
    }
    Ok(())
}

fn hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes { use std::fmt::Write as _; let _ = write!(&mut out, "{b:02x}"); }
    out
}

/// HTTPS — основной путь. Только при сбое TLS и только для официального siaplc.ru
/// разрешён резервный HTTP-запрос; целостность архивов после него всё равно
/// проверяется по SHA-256 из вшитого манифеста или живого Store-каталога.
fn open_with_fallback(url: &str) -> Result<Response, String> {
    match open(url, false) {
        Ok(r) => Ok(r),
        Err(primary) => {
            if looks_like_tls_failure(&primary) {
                if let Some(http) = offline_variant(url) {
                    crate::download_log_line(&format!("WinHTTP: основной HTTPS не установлен ({primary}); пробую официальный резерв {http}"));
                    match open(&http, true) {
                        Ok(r) => return Ok(r),
                        Err(name_error) => {
                            let mut all_errors = format!("{primary}; резерв {http}: {name_error}");
                            // HTTP по имени может ответить 301 на HTTPS, и автоматический
                            // редирект снова упирается в тот же TLS-сбой. Официальный IPv4
                            // с Host=IP отдаёт тот же файл напрямую.
                            for ip_url in official_http_ip_variants(url) {
                                crate::download_log_line(&format!("WinHTTP: HTTP-резерв по имени не сработал ({name_error}); пробую официальный IPv4 {ip_url}"));
                                match open(&ip_url, true) {
                                    Ok(r) => return Ok(r),
                                    Err(ip_error) => all_errors.push_str(&format!("; IPv4-резерв {ip_url}: {ip_error}")),
                                }
                            }
                            return Err(all_errors);
                        }
                    }
                }
            }
            Err(primary)
        }
    }
}

pub fn get_bytes(url: &str, max: usize) -> Result<Vec<u8>, String> {
    let r = open_with_fallback(url)?;
    let mut out = Vec::new();
    read_loop(|chunk| {
        if out.len() + chunk.len() > max { return Err(format!("ответ превысил лимит {max} байт")); }
        out.extend_from_slice(chunk);
        Ok(())
    }, &r)?;
    Ok(out)
}

/// Размер ответа по HTTPS из Content-Length (для GitHub-ассета без API).
/// Тело не читается: WinHTTP получает только заголовки и соединение закрывается.
pub fn content_length(url: &str) -> Result<u64, String> {
    let r = open(url, false)?;
    let mut length: u64 = 0;
    let mut len = std::mem::size_of::<u64>() as u32;
    let ok = unsafe {
        WinHttpQueryHeaders(r.request, WINHTTP_QUERY_CONTENT_LENGTH | WINHTTP_QUERY_FLAG_NUMBER, std::ptr::null(),
                            &mut length as *mut u64 as *mut c_void, &mut len, std::ptr::null_mut())
    };
    if ok == 0 { return Err(last_err("WinHttpQueryHeaders(Content-Length)")); }
    Ok(length)
}

/// Скачать файл, считая SHA-256 по фактически записанным байтам. Возвращает hex.
pub fn download_file(url: &str, path: &Path, expected_size: u64, progress: &mut dyn FnMut(u64, u64) -> Result<(), String>) -> Result<String, String> {
    let r = open_with_fallback(url)?;
    let mut file = File::create(path).map_err(|e| format!("не создать временный файл {}: {e}", path.display()))?;
    let mut hasher = Sha256::new();
    let mut done: u64 = 0;
    let total = expected_size;
    progress(0, total)?;
    read_loop(|chunk| {
        file.write_all(chunk).map_err(|e| format!("ошибка записи {}: {e}", path.display()))?;
        hasher.update(chunk);
        done += chunk.len() as u64;
        progress(done, total)?;
        Ok(())
    }, &r)?;
    file.flush().map_err(|e| format!("сброс на диск {}: {e}", path.display()))?;
    if done != expected_size { return Err(format!("размер скачанного файла {done} не равен ожидаемому {expected_size}")); }
    Ok(hex(&hasher.finalize()))
}

#[allow(dead_code)]
pub fn sha256_file(path: &Path) -> Result<String, String> {
    let mut f = File::open(path).map_err(|e| e.to_string())?;
    let mut h = Sha256::new();
    let mut buf = [0u8; 65536];
    loop { let n = f.read(&mut buf).map_err(|e| e.to_string())?; if n == 0 { break; } h.update(&buf[..n]); }
    Ok(hex(&h.finalize()))
}
