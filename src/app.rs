/* MIT License · Copyright (c) 2026 Elena Me, SiaGlobe, SiaPLC. Source: https://siaplc.ru · Part of SIA GLOBE Ecosystem. · MANIFEST-CODE-MIT */
use crate::lang::Lang;
use crate::model::{LiveRelease, Manifest};
use std::collections::BTreeMap;

pub const WM_APP_CATALOG: u32 = windows_sys::Win32::UI::WindowsAndMessaging::WM_APP + 1;
pub const WM_APP_PROGRESS: u32 = windows_sys::Win32::UI::WindowsAndMessaging::WM_APP + 2;
pub const WM_APP_FINISHED: u32 = windows_sys::Win32::UI::WindowsAndMessaging::WM_APP + 3;

#[derive(Clone)]
pub enum Op {
    CheckingDeps,
    DownloadingDep,
    InstallingDep,
    DownloadingProgram,
    Verifying,
    Extracting,
    Copying,
    Done,
}

#[derive(Clone)]
pub struct ProgressState {
    pub active: bool,
    pub step: u32,
    pub total: u32,
    pub item: String,
    pub op: Op,
    pub bytes_done: u64,
    pub bytes_total: u64,
    pub percent: Option<u32>,
    pub fraction: f64,
}

impl Default for ProgressState {
    fn default() -> Self {
        Self { active: false, step: 0, total: 0, item: String::new(), op: Op::CheckingDeps,
               bytes_done: 0, bytes_total: 0, percent: None, fraction: 0.0 }
    }
}

#[derive(Clone)]
pub enum Outcome {
    None,
    Success { installed: u32, skipped: u32 },
    Error(String),
}

pub struct AppState {
    pub manifest: Manifest,
    pub default_dir: String,
    pub lang: Lang,
    pub live: BTreeMap<String, LiveRelease>,
    pub checked: Vec<bool>,
    pub catalog_loading: bool,
    pub catalog_error: Option<String>,
    pub installing: bool,
    pub progress: ProgressState,
    pub outcome: Outcome,
}

impl AppState {
    pub fn new(manifest: Manifest, default_dir: String) -> Self {
        let checked = manifest.programs.iter().map(|p| p.recommended).collect();
        Self { manifest, default_dir, checked, lang: Lang::Ru, live: BTreeMap::new(), catalog_loading: true,
               catalog_error: None, installing: false, progress: ProgressState::default(), outcome: Outcome::None }
    }

    pub fn overall_percent(&self) -> u32 {
        let p = &self.progress;
        if p.total == 0 { return 0; }
        (((p.step.saturating_sub(1) as f64 + p.fraction.clamp(0.0, 1.0)) / p.total as f64) * 100.0).clamp(0.0, 100.0).round() as u32
    }
}
