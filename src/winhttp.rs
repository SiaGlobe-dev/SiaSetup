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

fn last_err(what: &str) -> String {
    let e = std::io::Error::last_os_error();
    format!("{what}: {e}")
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

fn open(url: &str) -> Result<Response, String> {
    if !url.starts_with("https://") { return Err(format!("разрешён только HTTPS: {url}")); }
    let rest = &url[8..];
    let (authority, path0) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    if authority.is_empty() || authority.contains('@') { return Err("некорректный адрес".to_string()); }
    let (host, port) = if let Some((h, p)) = authority.rsplit_once(':') {
        (h, p.parse::<u16>().map_err(|_| "некорректный порт в адресе".to_string())?)
    } else { (authority, 443u16) };
    if host.is_empty() { return Err("пустой хост в адресе".to_string()); }
    let path = if path0.is_empty() { "/".to_string() } else { path0.to_string() };
    unsafe {
        let agent = wide("SiaSetup/0.1.0 (Windows; WinHTTP)");
        let session = WinHttpOpen(agent.as_ptr(), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, std::ptr::null(), std::ptr::null(), 0);
        if session.is_null() { return Err(last_err("WinHttpOpen")); }
        WinHttpSetTimeouts(session, 15000, 15000, 30000, 60000);
        let hostw = wide(host);
        let connection = WinHttpConnect(session, hostw.as_ptr(), port, 0);
        if connection.is_null() { WinHttpCloseHandle(session); return Err(last_err("WinHttpConnect")); }
        let get = wide("GET");
        let pathw = wide(&path);
        let request = WinHttpOpenRequest(connection, get.as_ptr(), pathw.as_ptr(), std::ptr::null(), std::ptr::null(), std::ptr::null(), WINHTTP_FLAG_SECURE);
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

pub fn get_bytes(url: &str, max: usize) -> Result<Vec<u8>, String> {
    let r = open(url)?;
    let mut out = Vec::new();
    read_loop(|chunk| {
        if out.len() + chunk.len() > max { return Err(format!("ответ превысил лимит {max} байт")); }
        out.extend_from_slice(chunk);
        Ok(())
    }, &r)?;
    Ok(out)
}

/// Скачать файл, считая SHA-256 по фактически записанным байтам. Возвращает hex.
pub fn download_file(url: &str, path: &Path, expected_size: u64, progress: &mut dyn FnMut(u64, u64)) -> Result<String, String> {
    let r = open(url)?;
    let mut file = File::create(path).map_err(|e| format!("не создать временный файл {}: {e}", path.display()))?;
    let mut hasher = Sha256::new();
    let mut done: u64 = 0;
    let total = expected_size;
    progress(0, total);
    read_loop(|chunk| {
        file.write_all(chunk).map_err(|e| format!("ошибка записи {}: {e}", path.display()))?;
        hasher.update(chunk);
        done += chunk.len() as u64;
        progress(done, total);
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
