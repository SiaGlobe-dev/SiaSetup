/* MIT License · Copyright (c) 2026 Elena Me, SiaGlobe, SiaPLC. Source: https://siaplc.ru · Part of SIA GLOBE Ecosystem. · MANIFEST-CODE-MIT */
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Clone, Debug, Deserialize)]
pub struct Manifest {
    pub schema: String,
    pub bundle_id: String,
    pub store: StoreInfo,
    pub default_install_dir: String,
    pub programs: Vec<ProgramCard>,
    pub dependencies: BTreeMap<String, Dependency>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct StoreInfo {
    pub catalog_url: String,
    pub schema_version: u32,
}

#[derive(Clone, Debug, Deserialize)]
pub struct ProgramCard {
    pub id: String,
    pub name: String,
    pub summary: String,
    pub stack: String,
    pub maturity: String,
    pub deps: Vec<String>,
    pub recommended: bool,
    /// Фактическое имя запущенного установщика (SiaSetup.exe или именной SiaSetup-*.exe).
    /// Назначается в main из имени текущего файла, а не берётся из универсального манифеста.
    #[serde(default)]
    pub self_exe: Option<String>,
    /// Штатное имя того же установщика в Sia Store и GitHub. Для браузерной
    /// копии «… (1).exe» здесь остаётся каноническое имя без номера копии.
    #[serde(default)]
    pub self_source_exe: Option<String>,
    /// Основной файл поставки: exe программы или apk для Android-компонента.
    #[serde(default)]
    pub artifact: Option<String>,
    /// runtime из реестра: rust/android не требуют внешнего runtime-пакета.
    #[serde(default)]
    pub runtime: Option<String>,
    /// Путь относительно выбранной папки установки. У SiaSetup это корневой
    /// SiaSetup.exe, у остальных программ — подпапка с их ID.
    #[serde(default)]
    pub target_rel: Option<String>,
    pub snapshot: Snapshot,
}

impl ProgramCard {
    pub fn target_rel(&self) -> String {
        if self.id == "SiaSetup" {
            return self.self_exe.clone().filter(|s| !s.trim().is_empty()).unwrap_or_else(|| "SiaSetup.exe".to_string());
        }
        self.target_rel.clone().filter(|s| !s.trim().is_empty()).unwrap_or_else(|| {
            self.id.clone()
        })
    }

    pub fn display_name(&self) -> String {
        if self.id == "SiaSetup" {
            self.source_exe_name()
        } else {
            self.id.clone()
        }
    }

    /// Штатное имя EXE для поиска своего файла в Store и GitHub. Отличается
    /// от self_exe только у браузерной копии с суффиксом « (1)», « (2)».
    pub fn source_exe_name(&self) -> String {
        if self.id != "SiaSetup" { return String::new(); }
        self.self_source_exe.clone().filter(|s| !s.trim().is_empty())
            .or_else(|| self.self_exe.clone().filter(|s| !s.trim().is_empty()))
            .unwrap_or_else(|| "SiaSetup.exe".to_string())
    }

    pub fn artifact_name(&self) -> String {
        if self.id == "SiaSetup" { return self.target_rel(); }
        self.artifact.clone().filter(|s| !s.trim().is_empty()).unwrap_or_else(|| format!("{}.exe", self.id))
    }

    pub fn is_apk(&self) -> bool {
        self.id != "SiaSetup" && self.artifact_name().to_ascii_lowercase().ends_with(".apk")
    }
}

#[derive(Clone, Debug, Deserialize)]
pub struct Snapshot {
    pub version: String,
    pub url: String,
    pub sha256: String,
    pub size: u64,
    #[serde(default)]
    pub built: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Dependency {
    pub id: String,
    pub token: String,
    pub kind: String,
    pub version: String,
    #[serde(default)]
    pub major: Option<u32>,
    pub url: String,
    pub filename: String,
    pub sha256: String,
    pub size: u64,
    pub install_args: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct LiveRelease {
    pub version: String,
    pub url: String,
    pub sha256: String,
    pub size: u64,
}

/// Проверенный последний стабильный релиз GitHub: выбранный файл поставки
/// (именной exe установщика или ZIP программы) и его SHA-256 из SHA256SUMS.txt
/// этого же релиза. При равных версиях первым берётся источник, выбранный
/// автоматическим приоритетом по близости сайта; второй остаётся резервом.
#[derive(Clone, Debug)]
pub struct GitHubOffer {
    pub repo: String,
    pub tag: String,
    pub version: String,
    pub file_name: String,
    pub url: String,
    pub sha256: String,
    pub size: u64,
    pub page_url: String,
}

#[derive(Clone, Debug)]
pub enum GitHubLookup {
    Offer(GitHubOffer),
    Unavailable(String),
}

impl GitHubLookup {
    pub fn offer(&self) -> Option<&GitHubOffer> {
        match self { Self::Offer(o) => Some(o), Self::Unavailable(_) => None }
    }
    pub fn problem(&self) -> Option<&str> {
        match self { Self::Unavailable(e) => Some(e), Self::Offer(_) => None }
    }
}

impl GitHubOffer {
    pub fn as_release(&self) -> LiveRelease {
        LiveRelease { version: self.version.clone(), url: self.url.clone(), sha256: self.sha256.clone(), size: self.size }
    }
}

/// Наборы, среди которых пользователь выбирает в одном универсальном SiaSetup.exe.
/// «base» остаётся совместимым алиасом SiaPLC и отдельной строкой не показывается.
pub const BUNDLE_PROFILES: [&str; 4] = ["plc", "sys", "user", "siadesk"];
/// Стартовое состояние: комплект ещё не выбран пользователем.
pub const BUNDLE_NONE: &str = "none";

/// Имя папки набора по умолчанию (рядом с папкой комплекта или под общей папкой).
pub fn bundle_folder_name(profile: &str) -> &'static str {
    match profile {
        "sys" => "SiaSetup-System-Utilities",
        "user" => "SiaSetup-User-Utilities",
        "siadesk" => "SiaSetup-CORE-SIADESK",
        _ => "SiaSetup-Core-SiaPLC-Applications",
    }
}

fn bundle_hint_from_folder(name: &str) -> Option<&'static str> {
    let n = name.trim().to_ascii_lowercase().replace(['_', ' '], "-");
    if n.contains("siadesk") { Some("siadesk") }
    else if n.contains("system-utilities") { Some("sys") }
    else if n.contains("user-utilities") { Some("user") }
    else if n.contains("core-siaplc") || n.contains("siaplc-applications") { Some("plc") }
    else { None }
}

/// Автовыбор набора по папке запуска. Смотрим саму папку и ближайших
/// родителей: SiaSetup.exe может лежать как в папке набора, так и в её
/// подпапке SiaSetup. Явный выбор пользователя в окне всегда важнее.
pub fn detect_bundle_from_dir(path: &str) -> Option<&'static str> {
    for ancestor in std::path::Path::new(path).ancestors().take(5) {
        if let Some(name) = ancestor.file_name().and_then(|s| s.to_str()) {
            if let Some(profile) = bundle_hint_from_folder(name) { return Some(profile); }
        }
    }
    None
}

/// Папки по умолчанию для каждого набора. Если SiaSetup.exe лежит в папке
/// названного набора, этот набор ставится в неё, а соседние — в одноимённые
/// папки рядом. В произвольной папке каждый набор получает свою подпапку.
pub fn initial_bundle_dirs(default_dir: &str) -> BTreeMap<String, String> {
    let dir = std::path::Path::new(default_dir);
    let matched = detect_bundle_from_dir(default_dir);
    let root = if matched.is_some() { dir.parent().unwrap_or(dir).to_path_buf() } else { dir.to_path_buf() };
    let mut map = BTreeMap::new();
    for profile in BUNDLE_PROFILES {
        let target = if Some(profile) == matched { dir.to_path_buf() } else { root.join(bundle_folder_name(profile)) };
        map.insert(profile.to_string(), target.to_string_lossy().into_owned());
    }
    map
}

impl Manifest {
    /// Именной установщик показывает и устанавливает сам себя: его имя — имя
    /// запущенного файла, а не универсальная строка SiaSetup из манифеста.
    pub fn set_self_executable(&mut self, file_name: &str, source_file_name: &str) {
        if let Some(p) = self.programs.iter_mut().find(|p| p.id == "SiaSetup") {
            let leaf = file_name.rsplit(['/', '\\']).next().unwrap_or("").trim();
            if !leaf.is_empty() && !leaf.contains(['/', '\\', ':', '\0']) {
                p.self_exe = Some(leaf.to_string());
            }
            let source = source_file_name.rsplit(['/', '\\']).next().unwrap_or("").trim();
            if !source.is_empty() && !source.contains(['/', '\\', ':', '\0']) {
                p.self_source_exe = Some(source.to_string());
            }
        }
    }

    pub fn parse(bytes: &[u8]) -> Result<Self, String> {
        let m: Manifest = serde_json::from_slice(bytes).map_err(|e| format!("вшитый манифест не разобран: {e}"))?;
        if m.schema != "sia.setup.manifest/1" { return Err(format!("неизвестная схема вшитого манифеста: {}", m.schema)); }
        if m.programs.is_empty() { return Err("вшитый манифест не содержит программ".to_string()); }
        for p in &m.programs {
            let dependency_free = p.id == "SiaSetup" || matches!(p.runtime.as_deref(), Some("rust") | Some("android"));
            if p.summary.trim().is_empty() || p.stack.trim().is_empty() || p.maturity.trim().is_empty()
                || (p.deps.is_empty() && !dependency_free) {
                return Err(format!("в манифесте не заполнена карточка {}", p.id));
            }
            for d in &p.deps {
                if !m.dependencies.contains_key(d) { return Err(format!("в манифесте {} требует неизвестную зависимость {d}", p.id)); }
            }
        }
        Ok(m)
    }

    /// Оставить в универсальном манифесте только программы выбранного комплекса.
    pub fn select_bundle(&mut self, profile: &str) {
        let ids: &[&str] = match profile {
            "plc" => &["SiaPLC-FBD-Mini", "SiaPLC-HMI-Mini", "SiaPLC-Flasher", "SiaPLC-Atlas", "SiaPLC-AiStudio", "SiaPLC-Map"],
            "sys" => &["SiaAI-Status", "SiaBlank", "SiaMirror"],
            "user" => &["SiaEdit", "SiaTaskRun", "SiaMotion", "SiaMaxStart", "SiaNumLockOn", "SiaZapretYoutube", "SiaScreens", "SiaPogoda", "SiaVolumeControl", "SiaRadioPlayer", "SiaBarClock", "SiaTaskClock"],
            "siadesk" => &["SiaDeskClient", "SiaDeskServer", "SiaDeskService", "SiaDeskAndroid"],
            _ => &[],
        };
        self.programs.retain(|p| ids.contains(&p.id.as_str()));
        if ids.is_empty() { self.dependencies.clear(); }
        self.bundle_id = profile.to_string();
    }
}

#[cfg(test)]
mod bundle_folder_tests {
    use super::{detect_bundle_from_dir, initial_bundle_dirs, BUNDLE_PROFILES};
    use std::collections::BTreeMap;

    #[test]
    fn example_desktop_folder_selects_system_utilities() {
        let dir = r"C:\Users\user\Desktop\111111111\SiaSetup-System-Utilities";
        assert_eq!(detect_bundle_from_dir(dir), Some("sys"));
        let dirs = initial_bundle_dirs(dir);
        assert_eq!(dirs["sys"], dir);
        for profile in BUNDLE_PROFILES {
            if profile != "sys" {
                assert_eq!(std::path::Path::new(&dirs[profile]).parent().unwrap(), std::path::Path::new(r"C:\Users\user\Desktop\111111111"));
            }
        }
        assert!(dirs["plc"].ends_with("SiaSetup-Core-SiaPLC-Applications"));
        assert!(dirs["user"].ends_with("SiaSetup-User-Utilities"));
        assert!(dirs["siadesk"].ends_with("SiaSetup-CORE-SIADESK"));
    }

    #[test]
    fn subfolder_of_named_section_still_selects_its_bundle() {
        assert_eq!(detect_bundle_from_dir(r"C:\Tools\SiaSetup-System-Utilities\SiaSetup"), Some("sys"));
        assert_eq!(detect_bundle_from_dir(r"C:\Apps\SiaSetup-User-Utilities\SiaSetup"), Some("user"));
        assert_eq!(detect_bundle_from_dir(r"C:\Apps\SiaSetup-CORE-SIADESK\inner"), Some("siadesk"));
        assert_eq!(detect_bundle_from_dir(r"C:\Apps\SiaSetup-Core-SiaPLC-Applications\inner"), Some("plc"));
    }

    #[test]
    fn unknown_folder_creates_bundle_subfolders_without_preselecting() {
        let dir = r"C:\Temp\111111111";
        assert_eq!(detect_bundle_from_dir(dir), None);
        let dirs: BTreeMap<String, String> = initial_bundle_dirs(dir);
        for (profile, target) in &dirs {
            assert_eq!(std::path::Path::new(target).parent().unwrap(), std::path::Path::new(dir), "{profile}");
            assert!(std::path::Path::new(target).file_name().is_some());
        }
        assert!(dirs["plc"].ends_with("SiaSetup-Core-SiaPLC-Applications"));
    }
}
