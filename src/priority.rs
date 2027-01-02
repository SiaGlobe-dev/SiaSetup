/* MIT License · Copyright (c) 2026 Elena Me, SiaGlobe, SiaPLC. Source: https://siaplc.ru · Part of SIA GLOBE Ecosystem. · MANIFEST-CODE-MIT */
//! Автоматический приоритет источника по близости сайта.
//!
//! Три коротких ICMP-запроса к `siaplc.ru`; решение принимает медиана RTT.
//! Локальный офисный сайт отвечает за миллисекунды — тогда при равных версиях
//! первым выбирается Sia Store. Если сайт далёк или не ответил, приоритет
//! остаётся у GitHub. Это влияет только на порядок источников; более новая
//! версия всё равно побеждает, а SHA-256, размер и VERSIONINFO проверяются
//! для любого выбранного источника.

use crate::app::SourcePriority;
use std::ffi::c_void;
use std::net::{Ipv4Addr, SocketAddr, ToSocketAddrs};
use std::time::Duration;
use windows_sys::Win32::Foundation::{GetLastError, INVALID_HANDLE_VALUE};
use windows_sys::Win32::NetworkManagement::IpHelper::{
    IcmpCloseHandle, IcmpCreateFile, IcmpSendEcho, ICMP_ECHO_REPLY, IP_SUCCESS,
};

pub const SITE_HOST: &str = "siaplc.ru";
/// Медиана ICMP RTT не выше этого порога считается локальным сайтом.
pub const SITE_PRIORITY_MAX_RTT_MS: u32 = 30;
const PING_ATTEMPTS: usize = 3;
const MIN_REPLIES: usize = 2;
const PING_TIMEOUT_MS: u32 = 600;

#[derive(Clone, Debug)]
pub struct PriorityProbe {
    pub priority: SourcePriority,
    pub median_rtt_ms: Option<u32>,
    pub replies: usize,
    pub attempts: usize,
    pub errors: Vec<String>,
}

fn median(mut values: Vec<u32>) -> Option<u32> {
    if values.is_empty() {
        return None;
    }
    values.sort_unstable();
    Some(values[values.len() / 2])
}

/// Решение по уже собранным RTT. Для приоритета сайта нужно минимум два
/// ответа и медиана не выше порога: одиночный случайный быстрый ответ не
/// должен переключать источник.
pub fn priority_from_rtts(rtts: &[u32]) -> (SourcePriority, Option<u32>) {
    let med = median(rtts.to_vec());
    let priority = if rtts.len() >= MIN_REPLIES && med.unwrap_or(u32::MAX) <= SITE_PRIORITY_MAX_RTT_MS {
        SourcePriority::SiteFirst
    } else {
        SourcePriority::GitHubFirst
    };
    (priority, med)
}

fn resolve_site_ipv4() -> Result<Ipv4Addr, String> {
    let addresses = (SITE_HOST, 0u16).to_socket_addrs().map_err(|e| format!("DNS {SITE_HOST}: {e}"))?;
    addresses.filter_map(|a| match a {
        SocketAddr::V4(v4) => Some(*v4.ip()),
        SocketAddr::V6(_) => None,
    }).next().ok_or_else(|| format!("у {SITE_HOST} нет IPv4-адреса"))
}

fn ping_once(handle: windows_sys::Win32::Foundation::HANDLE, address: u32) -> Result<u32, String> {
    let request = [0x53u8; 32];
    // IcmpSendEcho требует достаточно большой буфер ответа; u64 даёт выравнивание
    // под ICMP_ECHO_REPLY. 1024 байта заведомо больше структуры и 32 байт данных.
    let mut reply = [0u64; 128];
    let count = unsafe {
        IcmpSendEcho(
            handle,
            address,
            request.as_ptr() as *const c_void,
            request.len() as u16,
            std::ptr::null(),
            reply.as_mut_ptr() as *mut c_void,
            std::mem::size_of_val(&reply) as u32,
            PING_TIMEOUT_MS,
        )
    };
    if count == 0 {
        let code = unsafe { GetLastError() };
        return Err(format!("нет ответа (Win32 {code})"));
    }
    let echo = unsafe { &*(reply.as_ptr() as *const ICMP_ECHO_REPLY) };
    if echo.Status != IP_SUCCESS {
        return Err(format!("ICMP-статус {}", echo.Status));
    }
    Ok(echo.RoundTripTime)
}

/// Измерить сайт и вернуть автоматическое решение. Блокирующая функция:
/// вызывается из фоновой нити окна или из рабочей нити установки.
pub fn probe_site() -> PriorityProbe {
    let ip = match resolve_site_ipv4() {
        Ok(ip) => ip,
        Err(e) => {
            return PriorityProbe { priority: SourcePriority::GitHubFirst, median_rtt_ms: None, replies: 0, attempts: 0, errors: vec![e] };
        }
    };
    let handle = unsafe { IcmpCreateFile() };
    if handle == INVALID_HANDLE_VALUE {
        let code = unsafe { GetLastError() };
        return PriorityProbe { priority: SourcePriority::GitHubFirst, median_rtt_ms: None, replies: 0, attempts: 0, errors: vec![format!("IcmpCreateFile: Win32 {code}")] };
    }
    let address = u32::from_ne_bytes(ip.octets());
    let mut rtts = Vec::new();
    let mut errors = Vec::new();
    for attempt in 0..PING_ATTEMPTS {
        match ping_once(handle, address) {
            Ok(ms) => {
                crate::log_line(&format!("ПРИОРИТЕТ: ICMP {SITE_HOST} ({ip}) — ответ {}/{}: {ms} мс", rtts.len() + 1, attempt + 1));
                rtts.push(ms);
            }
            Err(e) => {
                crate::log_line(&format!("ПРИОРИТЕТ: ICMP {SITE_HOST} ({ip}) — попытка {}: {e}", attempt + 1));
                errors.push(e);
            }
        }
        if attempt + 1 < PING_ATTEMPTS {
            std::thread::sleep(Duration::from_millis(30));
        }
    }
    unsafe { IcmpCloseHandle(handle); }
    let (priority, median_rtt_ms) = priority_from_rtts(&rtts);
    PriorityProbe { priority, median_rtt_ms, replies: rtts.len(), attempts: PING_ATTEMPTS, errors }
}

pub fn summary(probe: &PriorityProbe) -> String {
    let name = match probe.priority { SourcePriority::GitHubFirst => "GitHub", SourcePriority::SiteFirst => "сайт" };
    let rtt = probe.median_rtt_ms.map(|v| format!("{v} мс")).unwrap_or_else(|| "—".to_string());
    let mut text = format!(
        "ПРИОРИТЕТ: {name} — сайт {SITE_HOST}: медиана RTT {rtt}, ответов {}/{}, порог локального сайта {} мс",
        probe.replies, probe.attempts, SITE_PRIORITY_MAX_RTT_MS
    );
    if !probe.errors.is_empty() { text.push_str("; ошибки: "); text.push_str(&probe.errors.join("; ")); }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fast_local_site_switches_priority_to_site() {
        assert_eq!(priority_from_rtts(&[0, 0, 0]).0, SourcePriority::SiteFirst);
        assert_eq!(priority_from_rtts(&[0, 1, 0]).0, SourcePriority::SiteFirst);
        assert_eq!(priority_from_rtts(&[0, 0, 90]).0, SourcePriority::SiteFirst);
        assert_eq!(priority_from_rtts(&[0, 0, 0]).1, Some(0));
    }

    #[test]
    fn remote_or_unreliable_site_keeps_github() {
        assert_eq!(priority_from_rtts(&[70, 65, 75]).0, SourcePriority::GitHubFirst);
        assert_eq!(priority_from_rtts(&[0, 80, 90]).0, SourcePriority::GitHubFirst);
        assert_eq!(priority_from_rtts(&[0]).0, SourcePriority::GitHubFirst);
        assert_eq!(priority_from_rtts(&[]).0, SourcePriority::GitHubFirst);
        assert_eq!(priority_from_rtts(&[40, 40, 40]).0, SourcePriority::GitHubFirst);
        assert_eq!(priority_from_rtts(&[30, 30, 30]).0, SourcePriority::SiteFirst);
    }

    #[test]
    #[ignore = "использует реальный ICMP до siaplc.ru"]
    fn live_site_probe_smoke() {
        let probe = probe_site();
        println!("{}", summary(&probe));
        assert!(probe.replies >= MIN_REPLIES, "{probe:?}");
    }
}
