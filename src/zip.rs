/* MIT License · Copyright (c) 2026 Elena Me, SiaGlobe, SiaPLC. Source: https://siaplc.ru · Part of SIA GLOBE Ecosystem. · MANIFEST-CODE-MIT */
use crc32fast::Hasher;
use flate2::read::DeflateDecoder;
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

#[derive(Clone)]
struct Entry {
    rel: PathBuf,
    method: u16,
    crc: u32,
    comp_size: u64,
    uncomp_size: u64,
    local_offset: u64,
}

fn u16le(b: &[u8], o: usize) -> u16 { u16::from_le_bytes([b[o], b[o + 1]]) }
fn u32le(b: &[u8], o: usize) -> u32 { u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]]) }

/// Минимальный ZIP-ридер для доверенных релизных архивов Sia Store.
/// Никаких абсолютных путей, .., симлинков, шифрования, ZIP64 и неизвестных методов.
pub fn extract_zip(zip: &Path, root_id: &str, dest: &Path, progress: &mut dyn FnMut(u64, u64)) -> Result<usize, String> {
    let mut f = File::open(zip).map_err(|e| format!("не открыть архив {}: {e}", zip.display()))?;
    let len = f.metadata().map_err(|e| e.to_string())?.len();
    if len < 22 { return Err("архив слишком мал".to_string()); }
    let tail_len = len.min(65557) as usize;
    f.seek(SeekFrom::Start(len - tail_len as u64)).map_err(|e| e.to_string())?;
    let mut tail = vec![0u8; tail_len];
    f.read_exact(&mut tail).map_err(|e| e.to_string())?;
    let eocd = (0..tail_len.saturating_sub(3)).rev()
        .find(|&i| tail[i] == 0x50 && tail[i + 1] == 0x4b && tail[i + 2] == 0x05 && tail[i + 3] == 0x06)
        .ok_or("в архиве не найден конец центрального каталога")?;
    let total = u16le(&tail, eocd + 10) as u64;
    let cd_size = u32le(&tail, eocd + 12) as u64;
    let cd_off = u32le(&tail, eocd + 16) as u64;
    if total == 0xffff || cd_size == 0xffff_ffff || cd_off == 0xffff_ffff { return Err("ZIP64 не поддерживается".to_string()); }
    if total == 0 || total > 100_000 { return Err("недопустимое число записей ZIP".to_string()); }
    f.seek(SeekFrom::Start(cd_off)).map_err(|e| e.to_string())?;
    let mut entries: Vec<Entry> = Vec::new();
    let mut pos = cd_off;
    let end_cd = cd_off.checked_add(cd_size).ok_or("ошибка центрального каталога")?;
    if end_cd > len { return Err("центральный каталог выходит за архив".to_string()); }
    for _ in 0..total {
        if pos + 46 > end_cd { return Err("обрезанный центральный каталог".to_string()); }
        let mut h = [0u8; 46];
        f.read_exact(&mut h).map_err(|e| e.to_string())?;
        if u32le(&h, 0) != 0x0201_4b50 { return Err("плохая подпись центрального каталога".to_string()); }
        let flags = u16le(&h, 8);
        let method = u16le(&h, 10);
        let crc = u32le(&h, 16);
        let comp = u32le(&h, 20) as u64;
        let uncomp = u32le(&h, 24) as u64;
        let nl = u16le(&h, 28) as usize;
        let el = u16le(&h, 30) as usize;
        let cl = u16le(&h, 32) as usize;
        let ext = u32le(&h, 38);
        let local = u32le(&h, 42) as u64;
        if flags & 1 != 0 { return Err("зашифрованные записи ZIP запрещены".to_string()); }
        if comp == 0xffff_ffff || uncomp == 0xffff_ffff || local == 0xffff_ffff { return Err("ZIP64 не поддерживается".to_string()); }
        let mut name_raw = vec![0u8; nl];
        f.read_exact(&mut name_raw).map_err(|e| e.to_string())?;
        if el + cl > 0 { f.seek(SeekFrom::Current((el + cl) as i64)).map_err(|e| e.to_string())?; }
        pos += 46 + nl as u64 + el as u64 + cl as u64;
        let name = String::from_utf8_lossy(&name_raw).replace('\\', "/");
        let is_dir = name.ends_with('/');
        if (ext >> 16) & 0xF000 == 0xA000 { return Err(format!("символическая ссылка в ZIP запрещена: {name}")); }
        if name.starts_with('/') || name.contains(':') || name.contains('\0') { return Err(format!("недопустимое имя в ZIP: {name}")); }
        let parts: Vec<&str> = name.split('/').filter(|s| !s.is_empty() && *s != ".").collect();
        if parts.iter().any(|s| *s == "..") { return Err(format!("выход за папку в ZIP: {name}")); }
        if parts.is_empty() { continue; }
        if !parts[0].eq_ignore_ascii_case(root_id) { return Err(format!("архив должен начинаться папкой {root_id}, встретилось {name}")); }
        if parts.len() == 1 { continue; }
        let rel: PathBuf = parts[1..].iter().collect();
        if is_dir { continue; }
        if method != 0 && method != 8 { return Err(format!("метод сжатия {method} не поддерживается ({name})")); }
        entries.push(Entry { rel, method, crc, comp_size: comp, uncomp_size: uncomp, local_offset: local });
    }

    fs::create_dir_all(dest).map_err(|e| format!("не создать папку распаковки {}: {e}", dest.display()))?;
    let total_bytes: u64 = entries.iter().map(|e| e.uncomp_size).sum();
    progress(0, total_bytes);
    let mut done: u64 = 0;
    for e in &entries {
        let out_path = dest.join(&e.rel);
        if let Some(parent) = out_path.parent() { fs::create_dir_all(parent).map_err(|e| format!("не создать {}: {e}", parent.display()))?; }
        f.seek(SeekFrom::Start(e.local_offset)).map_err(|e| e.to_string())?;
        let mut lh = [0u8; 30];
        f.read_exact(&mut lh).map_err(|e| e.to_string())?;
        if u32le(&lh, 0) != 0x0403_4b50 { return Err("плохой локальный заголовок ZIP".to_string()); }
        let nl = u16le(&lh, 26) as u64;
        let el = u16le(&lh, 28) as u64;
        let data_off = e.local_offset.checked_add(30 + nl + el).ok_or("смещение данных ZIP")?;
        if data_off + e.comp_size > len { return Err("запись ZIP выходит за файл".to_string()); }
        f.seek(SeekFrom::Start(data_off)).map_err(|e| e.to_string())?;
        let mut limited = (&mut f).take(e.comp_size);
        let mut out = File::create(&out_path).map_err(|e| format!("не создать файл {}: {e}", out_path.display()))?;
        let mut crc = Hasher::new();
        let mut written: u64 = 0;
        {
            let mut sink = |buf: &mut [u8]| -> Result<(), String> {
                if written + buf.len() as u64 > e.uncomp_size { return Err(format!("файл в ZIP больше заявленного: {}", e.rel.display())); }
                out.write_all(buf).map_err(|e| format!("ошибка записи {}: {e}", out_path.display()))?;
                crc.update(buf);
                written += buf.len() as u64;
                done += buf.len() as u64;
                progress(done, total_bytes);
                Ok(())
            };
            let mut buf = vec![0u8; 65536];
            if e.method == 8 {
                let mut dec = DeflateDecoder::new(limited);
                loop {
                    let rel_display = e.rel.display().to_string();
                    let n = dec.read(&mut buf).map_err(|err| format!("Deflate {rel_display}: {err}"))?;
                    if n == 0 { break; }
                    sink(&mut buf[..n])?;
                }
            } else {
                loop {
                    let n = limited.read(&mut buf).map_err(|e| e.to_string())?;
                    if n == 0 { break; }
                    sink(&mut buf[..n])?;
                }
            }
        }
        out.flush().map_err(|e| e.to_string())?;
        if written != e.uncomp_size { return Err(format!("распакованный размер {} не равен заявленному {} ({})", written, e.uncomp_size, e.rel.display())); }
        if crc.finalize() != e.crc { return Err(format!("CRC-32 не совпал: {}", e.rel.display())); }
    }
    Ok(entries.len())
}
