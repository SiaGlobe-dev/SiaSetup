/* MIT License · Copyright (c) 2026 Elena Me, SiaGlobe, SiaPLC. Source: https://siaplc.ru · Part of SIA GLOBE Ecosystem. · MANIFEST-CODE-MIT */
use crate::lang::Lang;
use crate::model::{GitHubLookup, LiveRelease, Manifest, ProgramCard};
use std::collections::BTreeMap;
use std::time::Instant;

pub const WM_APP_CATALOG: u32 = windows_sys::Win32::UI::WindowsAndMessaging::WM_APP + 1;
pub const WM_APP_PROGRESS: u32 = windows_sys::Win32::UI::WindowsAndMessaging::WM_APP + 2;
pub const WM_APP_FINISHED: u32 = windows_sys::Win32::UI::WindowsAndMessaging::WM_APP + 3;
pub const WM_APP_REFRESH: u32 = windows_sys::Win32::UI::WindowsAndMessaging::WM_APP + 6;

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
    /// Источник и полная ссылка текущего шага — показываются в окне при установке.
    pub source: String,
    pub url: String,
    pub percent: Option<u32>,
    pub fraction: f64,
    /// Текущая скорость сетевой загрузки, байт/с (сглаженная по замерам).
    pub speed_bps: u64,
    pub(crate) speed_sample_at: Option<Instant>,
    pub(crate) speed_sample_bytes: u64,
}

impl Default for ProgressState {
    fn default() -> Self {
        Self { active: false, step: 0, total: 0, item: String::new(), op: Op::CheckingDeps,
               bytes_done: 0, bytes_total: 0, source: String::new(), url: String::new(), percent: None, fraction: 0.0,
               speed_bps: 0, speed_sample_at: None, speed_sample_bytes: 0 }
    }
}

impl ProgressState {
    pub fn begin_transfer(&mut self, now: Instant) {
        self.bytes_done = 0;
        self.speed_bps = 0;
        self.speed_sample_at = Some(now);
        self.speed_sample_bytes = 0;
    }

    pub fn sample_transfer(&mut self, done: u64, now: Instant) {
        let Some(prev_at) = self.speed_sample_at else {
            self.speed_sample_at = Some(now);
            self.speed_sample_bytes = done;
            return;
        };
        let dt = now.saturating_duration_since(prev_at).as_secs_f64();
        if dt < 0.12 { return; }
        let delta = done.saturating_sub(self.speed_sample_bytes);
        let instant = delta as f64 / dt;
        self.speed_bps = if self.speed_bps == 0 { instant.round() as u64 }
            else { (self.speed_bps as f64 * 0.55 + instant * 0.45).round() as u64 };
        self.speed_sample_at = Some(now);
        self.speed_sample_bytes = done;
    }

    pub fn file_percent(&self) -> u32 {
        if let Some(pc) = self.percent { return pc.min(100); }
        if self.bytes_total == 0 { return 0; }
        ((self.bytes_done.saturating_mul(100) / self.bytes_total).min(100)) as u32
    }
}

#[derive(Clone)]
pub enum Outcome {
    None,
    Success { installed: u32, skipped: u32 },
    Cancelled,
    Error(String),
}

/// Состояние SiaSetup относительно живого Store и целевой папки.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SelfState {
    UpdateAvailable { current: String, latest: String },
    InstallNeeded,
    UpToDate,
}

/// Автоматический приоритет загрузки при равных версиях источников.
/// Его выбирает ICMP-замер до сайта, а не пользовательский переключатель.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SourcePriority {
    GitHubFirst,
    SiteFirst,
}

pub struct AppState {
    /// Полный универсальный манифест. Из него при смене набора заново
    /// выбираются программы активного комплекта.
    pub full_manifest: Manifest,
    pub manifest: Manifest,
    pub bundle_profile: String,
    /// Папка установки, выбранная пользователем для каждого набора.
    pub bundle_dirs: BTreeMap<String, String>,
    pub default_dir: String,
    pub install_dir: String,
    pub lang: Lang,
    /// Решение автоматического замера сайта: GitHub или Sia Store первым.
    pub source_priority: SourcePriority,
    /// Есть ли уже результат замера (до него в окне показывается многоточие).
    pub priority_checked: bool,
    /// Медиана RTT сайта siaplc.ru в миллисекундах — для журнала и диагностики.
    pub site_ping_ms: Option<u32>,
    pub live: BTreeMap<String, LiveRelease>,
    pub github: BTreeMap<String, GitHubLookup>,
    pub checked: Vec<bool>,
    /// Версии, фактически найденные в выбранной целевой папке.
    pub installed: Vec<Option<String>>,
    /// Исходное место программы в комплекте. Вместе с ней переставляются
    /// `checked` и `installed`; когда расхождение исчезает, строки возвращаются
    /// в этот же обычный порядок.
    pub catalog_order: Vec<usize>,
    /// Программы, успешно установленные в текущем запуске (для точечного снятия галочки).
    pub installed_this_run: Vec<String>,
    pub self_status: Option<SelfState>,
    pub self_in_place_updated: bool,
    /// Старый процесс подменил exe и запустил новую версию — окно закрывается.
    pub restarting: bool,
    /// Новый процесс запущен автоматически после самообновления.
    pub resumed_after_self_update: bool,
    pub catalog_loading: bool,
    pub catalog_error: Option<String>,
    /// Сколько GitHub-проверок каталога уже завершено и сколько всего.
    pub catalog_done: u32,
    pub catalog_total: u32,
    pub installing: bool,
    pub cancel_requested: bool,
    pub progress: ProgressState,
    pub outcome: Outcome,
}

impl AppState {
    pub fn new(manifest: Manifest, default_dir: String) -> Self {
        // Пилотная пятёрка всегда включена по умолчанию. SiaSetup получает
        // умное состояние после ответа каталога и проверки целевой копии.
        let catalog_order = (0..manifest.programs.len()).collect();
        let checked = manifest.programs.iter().map(|p| p.id != "SiaSetup").collect();
        let installed = manifest.programs.iter().map(|p| crate::worker::installed_version_for(std::path::Path::new(&default_dir), p)).collect();
        let full_manifest = manifest.clone();
        Self { manifest, full_manifest, bundle_profile: "plc".to_string(), bundle_dirs: BTreeMap::new(), default_dir: default_dir.clone(), install_dir: default_dir, checked,
               installed, catalog_order,
               installed_this_run: Vec::new(),
               self_status: None, self_in_place_updated: false, restarting: false, resumed_after_self_update: false,
               lang: Lang::Ru, source_priority: SourcePriority::GitHubFirst, priority_checked: false, site_ping_ms: None,
               live: BTreeMap::new(), github: BTreeMap::new(), catalog_loading: true,
               catalog_error: None, catalog_done: 0, catalog_total: 0, installing: false, cancel_requested: false, progress: ProgressState::default(), outcome: Outcome::None }
    }

    /// Начальная настройка универсального окна: выбрать стартовый набор и
    /// запомнить стартовые папки всех наборов.
    pub fn activate_bundle(&mut self, profile: &str, dirs: BTreeMap<String, String>) {
        let profile = if profile == "base" { "plc" } else { profile };
        self.bundle_dirs = dirs;
        if profile == crate::model::BUNDLE_NONE {
            self.apply_pending_choice();
            return;
        }
        let dir = self.bundle_dirs.get(profile).cloned().unwrap_or_else(|| self.default_dir.clone());
        self.apply_bundle(profile, &dir);
    }

    /// Переключить комплекс в одном окне. Возвращает новую папку установки
    /// (пустую строку — для возврата к «Укажите комплект программ»), либо None,
    /// если идёт установка/проверка каталога или набор тот же.
    pub fn switch_bundle(&mut self, profile: &str) -> Option<String> {
        let profile = if profile == "base" { "plc" } else { profile };
        let pending = profile == crate::model::BUNDLE_NONE;
        if self.installing || self.catalog_loading || self.bundle_profile == profile
            || (!pending && !crate::model::BUNDLE_PROFILES.contains(&profile)) {
            return None;
        }
        if self.bundle_profile != crate::model::BUNDLE_NONE && !self.install_dir.trim().is_empty() {
            self.bundle_dirs.insert(self.bundle_profile.clone(), self.install_dir.clone());
        }
        if pending {
            self.apply_pending_choice();
            return Some(String::new());
        }
        let dir = self.bundle_dirs.get(profile).cloned().unwrap_or_else(|| self.default_dir.clone());
        self.apply_bundle(profile, &dir);
        Some(dir)
    }

    /// Стартовое состояние без проверки и без выбранного списка. Каталог
    /// Store/GitHub не запрашивается, пока пользователь сам не выберет набор.
    fn apply_pending_choice(&mut self) {
        let mut active = self.full_manifest.clone();
        active.select_bundle(crate::model::BUNDLE_NONE);
        self.manifest = active;
        self.bundle_profile = crate::model::BUNDLE_NONE.to_string();
        self.install_dir.clear();
        self.checked.clear();
        self.installed.clear();
        self.catalog_order.clear();
        self.live.clear();
        self.github.clear();
        self.catalog_loading = false;
        self.catalog_error = None;
        self.catalog_done = 0;
        self.catalog_total = 0;
        self.self_status = None;
        self.self_in_place_updated = false;
        self.outcome = Outcome::None;
        self.progress = ProgressState::default();
        self.installed_this_run.clear();
    }

    fn apply_bundle(&mut self, profile: &str, dir: &str) {
        let mut active = self.full_manifest.clone();
        active.select_bundle(profile);
        self.manifest = active;
        self.bundle_profile = profile.to_string();
        self.install_dir = dir.to_string();
        let programs = self.manifest.programs.clone();
        self.catalog_order = (0..programs.len()).collect();
        self.checked = programs.iter().map(|p| p.id != "SiaSetup").collect();
        self.installed = programs.iter().map(|p| crate::worker::installed_version_for(std::path::Path::new(dir), p)).collect();
        self.live.clear();
        self.github.clear();
        self.catalog_loading = true;
        self.catalog_error = None;
        self.catalog_done = 0;
        self.catalog_total = 0;
        self.self_status = None;
        self.self_in_place_updated = false;
        self.outcome = Outcome::None;
        self.progress = ProgressState::default();
        self.installed_this_run.clear();
    }

    pub fn overall_percent(&self) -> u32 {
        let p = &self.progress;
        if p.total == 0 { return 0; }
        (((p.step.saturating_sub(1) as f64 + p.fraction.clamp(0.0, 1.0)) / p.total as f64) * 100.0).clamp(0.0, 100.0).round() as u32
    }

    /// Есть ли у программы оба фактических источника с разными версиями.
    pub fn catalog_mismatch(&self, p: &ProgramCard) -> bool {
        let store = self.live.get(&p.id).map(|l| l.version.as_str());
        let github = self.github.get(&p.id).and_then(|g| g.offer()).map(|o| o.version.as_str());
        versions_differ(store, github)
    }

    /// Поднимает программы с расхождением Store/GitHub в начало списка.
    /// Строки с `?` сохраняют исходный порядок между собой, остальные — свой.
    /// Программа, её галочка, установленная версия и исходное место едут вместе.
    /// Возвращает `true`, если видимый порядок действительно изменился.
    pub fn prioritize_catalog_mismatches(&mut self) -> bool {
        let mismatched: Vec<bool> = self.manifest.programs.iter().map(|p| self.catalog_mismatch(p)).collect();
        let order = prioritize_rows(&mismatched, &self.catalog_order);
        if order.iter().enumerate().all(|(row, &old_row)| row == old_row) { return false; }
        let programs = order.iter().map(|&row| self.manifest.programs[row].clone()).collect();
        let checked = order.iter().map(|&row| self.checked[row]).collect();
        let installed = order.iter().map(|&row| self.installed[row].clone()).collect();
        let catalog_order = order.iter().map(|&row| self.catalog_order[row]).collect();
        self.manifest.programs = programs;
        self.checked = checked;
        self.installed = installed;
        self.catalog_order = catalog_order;
        true
    }
}

/// Индексы строк в порядке показа: сначала все с настоящим расхождением,
/// внутри каждой группы — по исходному месту в комплекте.
fn prioritize_rows(mismatched: &[bool], catalog_order: &[usize]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..mismatched.len()).collect();
    order.sort_by_key(|&row| (!mismatched[row], catalog_order.get(row).copied().unwrap_or(row)));
    order
}

/// Видимая версия = наибольшая из проверенных: Store и GitHub. Если GitHub
/// не старее Store и новее установленной копии, установщик выберет GitHub.
pub fn effective_version(s: &AppState, id: &str) -> Option<String> {
    let mut best = s.live.get(id).map(|l| l.version.clone());
    if let Some(o) = s.github.get(id).and_then(|g| g.offer()) {
        if best.as_deref().map(|v| crate::worker::version_cmp(&o.version, v) > 0).unwrap_or(true) {
            best = Some(o.version.clone());
        }
    }
    best
}

/// Есть ли оба проверенных источника и расходятся ли их версии.
/// Отсутствие одного из источников — не расхождение; хвостовые нули версии равнозначны.
pub fn versions_differ(store: Option<&str>, github: Option<&str>) -> bool {
    match (store, github) {
        (Some(a), Some(b)) => !crate::worker::version_eq(a, b),
        _ => false,
    }
}

pub fn self_state(s: &AppState) -> Option<SelfState> {
    let card = s.manifest.programs.iter().find(|p| p.id == "SiaSetup")?;
    let latest = effective_version(s, "SiaSetup")?;
    let target = std::path::Path::new(s.install_dir.trim()).join(card.target_rel());
    let copy_actual = crate::worker::file_version(&target)
        .map(|v| crate::worker::version_cmp(&v, &latest) >= 0).unwrap_or(false);
    let current = env!("CARGO_PKG_VERSION").to_string();
    if copy_actual { Some(SelfState::UpToDate) }
    else if crate::worker::version_cmp(&latest, &current) > 0 { Some(SelfState::UpdateAvailable { current, latest }) }
    else { Some(SelfState::InstallNeeded) }
}

#[cfg(test)]
mod tests {
    use super::{versions_differ, AppState};
    use crate::model::{GitHubLookup, GitHubOffer, LiveRelease, Manifest, ProgramCard, Snapshot, StoreInfo, BUNDLE_NONE};
    use std::collections::BTreeMap;

    fn card(id: &str) -> ProgramCard {
        ProgramCard {
            id: id.to_string(), name: id.to_string(), summary: String::new(), stack: format!("{id}-stack"),
            maturity: "stable".to_string(), deps: Vec::new(), recommended: false, self_exe: None, self_source_exe: None,
            artifact: None, runtime: None, target_rel: None,
            snapshot: Snapshot { version: "1.0".to_string(), url: String::new(), sha256: String::new(), size: 0, built: None },
        }
    }

    fn live(version: &str) -> LiveRelease {
        LiveRelease { version: version.to_string(), url: String::new(), sha256: String::new(), size: 0 }
    }

    fn github(version: &str) -> GitHubLookup {
        GitHubLookup::Offer(GitHubOffer {
            repo: "ElenaMe-siaglobe/Test".to_string(), tag: format!("v{version}"), version: version.to_string(),
            file_name: "Test.zip".to_string(), url: String::new(), sha256: String::new(), size: 0,
            page_url: String::new(),
        })
    }

    fn review_state() -> AppState {
        let manifest = Manifest {
            schema: "sia.setup.manifest/1".to_string(), bundle_id: "test".to_string(),
            store: StoreInfo { catalog_url: String::new(), schema_version: 1 },
            default_install_dir: String::new(), programs: vec![card("A"), card("B"), card("C"), card("D")],
            dependencies: BTreeMap::new(),
        };
        let mut state = AppState::new(manifest, std::env::temp_dir().to_string_lossy().into_owned());
        state.live.insert("A".to_string(), live("10.0"));
        state.live.insert("B".to_string(), live("20.0"));
        state.live.insert("C".to_string(), live("30.0"));
        state.live.insert("D".to_string(), live("40.0"));
        state.github.insert("A".to_string(), github("10.0.0"));
        state.github.insert("B".to_string(), github("20.1"));
        state.github.insert("C".to_string(), GitHubLookup::Unavailable("нет связи".to_string()));
        state.github.insert("D".to_string(), github("40.1"));
        state.checked = vec![true, false, true, false];
        state.installed = vec![Some("10.0".to_string()), None, Some("30.0".to_string()), Some("39.9".to_string())];
        state
    }

    #[test]
    fn reports_only_real_differences_between_two_sources() {
        assert!(versions_differ(Some("0.1.65"), Some("0.1.66")));
        assert!(!versions_differ(Some("0.1.66"), Some("0.1.66.0")));
        assert!(!versions_differ(Some("0.1.66"), Some("0.1.66")));
        assert!(!versions_differ(None, Some("0.1.66")));
        assert!(!versions_differ(Some("0.1.66"), None));
        assert!(!versions_differ(None, None));
    }

    #[test]
    fn mismatches_move_first_with_their_own_row_data_and_return_to_base_order() {
        let mut state = review_state();
        assert!(state.prioritize_catalog_mismatches());
        let ids: Vec<&str> = state.manifest.programs.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(ids, ["B", "D", "A", "C"]);
        assert_eq!(state.checked, [false, false, true, true]);
        assert_eq!(state.installed, [None, Some("39.9".to_string()), Some("10.0".to_string()), Some("30.0".to_string())]);
        assert_eq!(state.catalog_order, [1, 3, 0, 2]);
        assert_eq!(state.manifest.programs[1].stack, "D-stack");
        assert!(!state.prioritize_catalog_mismatches(), "повторная сортировка не должна менять места равных");

        state.github.insert("B".to_string(), github("20.0.0"));
        state.github.insert("D".to_string(), github("40.0"));
        assert!(state.prioritize_catalog_mismatches());
        let ids: Vec<&str> = state.manifest.programs.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(ids, ["A", "B", "C", "D"]);
        assert_eq!(state.checked, [true, false, true, false]);
        assert_eq!(state.installed, [Some("10.0".to_string()), None, Some("30.0".to_string()), Some("39.9".to_string())]);
        assert_eq!(state.catalog_order, [0, 1, 2, 3]);
    }

    #[test]
    fn switching_bundle_rebuilds_programs_and_keeps_each_folder() {
        let manifest = Manifest {
            schema: "sia.setup.manifest/1".to_string(), bundle_id: "test".to_string(),
            store: StoreInfo { catalog_url: String::new(), schema_version: 1 },
            default_install_dir: String::new(),
            programs: vec![card("SiaSetup"), card("SiaBlank"), card("SiaEdit"), card("SiaPLC-FBD-Mini")],
            dependencies: BTreeMap::new(),
        };
        let mut dirs = BTreeMap::new();
        dirs.insert("plc".to_string(), r"C:\packs\plc".to_string());
        dirs.insert("sys".to_string(), r"C:\packs\sys".to_string());
        dirs.insert("user".to_string(), r"C:\packs\user".to_string());
        dirs.insert("siadesk".to_string(), r"C:\packs\desk".to_string());
        let mut state = AppState::new(manifest, r"C:\packs\generic".to_string());
        state.activate_bundle(BUNDLE_NONE, dirs.clone());
        let ids = |s: &AppState| s.manifest.programs.iter().map(|p| p.id.clone()).collect::<Vec<_>>();
        assert_eq!(state.bundle_profile, BUNDLE_NONE);
        assert!(ids(&state).is_empty());
        assert!(state.checked.is_empty() && state.installed.is_empty() && state.catalog_order.is_empty());
        assert!(state.live.is_empty() && state.github.is_empty());
        assert!(state.install_dir.is_empty());
        assert!(!state.catalog_loading, "до выбора комплекта каталог не загружается");
        assert_eq!(state.full_manifest.programs.len(), 4, "полный манифест сохранён для будущих наборов");
        assert_eq!(state.switch_bundle("sys").as_deref(), Some(r"C:\packs\sys"));
        assert_eq!(ids(&state), ["SiaBlank"], "SiaSetup не показывается строкой программы");
        assert_eq!(state.install_dir, r"C:\packs\sys");

        // Каталог ещё грузится: переключать набор нельзя.
        assert!(state.switch_bundle("user").is_none());
        state.catalog_loading = false;
        state.live.insert("SiaSetup".to_string(), live("9.9"));
        state.github.insert("SiaSetup".to_string(), github("9.9"));
        state.install_dir = r"C:\my\custom-system-dir".to_string();

        assert_eq!(state.switch_bundle("user").as_deref(), Some(r"C:\packs\user"));
        assert_eq!(ids(&state), ["SiaEdit"]);
        assert_eq!(state.install_dir, r"C:\packs\user");
        assert_eq!(state.bundle_dirs["sys"], r"C:\my\custom-system-dir");
        assert!(state.live.is_empty() && state.github.is_empty(), "каталог старого набора не должен показываться новому");
        assert!(state.catalog_loading);
        assert_eq!(state.checked, [true], "выбранные программы набора отмечены");

        state.catalog_loading = false;
        assert_eq!(state.switch_bundle("sys").as_deref(), Some(r"C:\my\custom-system-dir"));
        assert_eq!(ids(&state), ["SiaBlank"]);
        assert_eq!(state.bundle_dirs["user"], r"C:\packs\user");
        assert!(state.switch_bundle("base").is_none(), "base — алиас plc, но переключение по нему в интерфейсе не предлагается");
        state.catalog_loading = false;
        assert_eq!(state.switch_bundle("base").as_deref(), Some(r"C:\packs\plc"));
        assert_eq!(ids(&state), ["SiaPLC-FBD-Mini"], "plc-набор показывает только программы, не сам установщик");
        assert!(state.manifest.programs.iter().all(|p| p.id != "SiaSetup"));

        state.catalog_loading = false;
        assert_eq!(state.switch_bundle(BUNDLE_NONE).as_deref(), Some(""));
        assert_eq!(state.bundle_profile, BUNDLE_NONE);
        assert!(ids(&state).is_empty() && state.checked.is_empty() && state.installed.is_empty());
        assert!(state.manifest.dependencies.is_empty() && !state.catalog_loading);
        assert!(state.live.is_empty() && state.github.is_empty());
        assert_eq!(state.bundle_dirs["plc"], r"C:\packs\plc");
        assert_eq!(state.switch_bundle("plc").as_deref(), Some(r"C:\packs\plc"));
    }
}
