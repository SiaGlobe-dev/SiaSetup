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
/// этого же релиза. GitHub — основной канал, Store — резерв.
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

/// Разобрать имя файла установщика: точное штатное имя либо копия, которую
/// браузер сохранил с номером « (1)», « (2)». Любые добавленные вручную
/// окончания не принимаются: по имени EXE выбирается комплект и самообновление.
/// Возвращает (штатное имя файла, профиль комплекта).
pub fn installer_identity(file_name: &str) -> Option<(&'static str, &'static str)> {
    const NAMES: [(&str, &str, &str); 5] = [
        ("SiaSetup.exe", "siasetup", "base"),
        ("SiaSetup-Core-SiaPLC-Applications.exe", "siasetup-core-siaplc-applications", "plc"),
        ("SiaSetup-System-Utilities-SiaGlobe.exe", "siasetup-system-utilities-siaglobe", "sys"),
        ("SiaSetup-User-Utilities.exe", "siasetup-user-utilities", "user"),
        ("SiaSetup-CORE-SIADESK.exe", "siasetup-core-siadesk", "siadesk"),
    ];
    let lower = file_name.trim().to_ascii_lowercase();
    let stem = lower.strip_suffix(".exe")?;
    let mut name = stem.trim_end();
    loop {
        let Some(open) = name.rfind('(') else { break; };
        if !name.ends_with(')') { break; }
        let inner = &name[open + 1..name.len() - 1];
        let before = &name[..open];
        let spaced = before.as_bytes().last().map(|b| b.is_ascii_whitespace()).unwrap_or(false);
        if !spaced || inner.is_empty() || !inner.bytes().all(|b| b.is_ascii_digit()) { break; }
        name = before.trim_end();
    }
    NAMES.iter().find(|(_, lower_name, _)| *lower_name == name)
        .map(|(canonical, _, profile)| (*canonical, *profile))
}

pub fn canonical_installer_for_profile(profile: &str) -> &'static str {
    match profile {
        "plc" => "SiaSetup-Core-SiaPLC-Applications.exe",
        "sys" => "SiaSetup-System-Utilities-SiaGlobe.exe",
        "user" => "SiaSetup-User-Utilities.exe",
        "siadesk" => "SiaSetup-CORE-SIADESK.exe",
        _ => "SiaSetup.exe",
    }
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
            "plc" => &["SiaSetup", "SiaPLC-FBD-Mini", "SiaPLC-HMI-Mini", "SiaPLC-Flasher", "SiaPLC-Atlas", "SiaPLC-AiStudio", "SiaPLC-Map"],
            "sys" => &["SiaSetup", "SiaAI-Status", "SiaBlank", "SiaMirror"],
            "user" => &["SiaSetup", "SiaEdit", "SiaTaskRun", "SiaMotion", "SiaMaxStart", "SiaNumLockOn", "SiaZapretYoutube", "SiaScreens", "SiaPogoda", "SiaVolumeControl", "SiaRadioPlayer", "SiaBarClock", "SiaActivityWidget", "SiaTaskClock"],
            "siadesk" => &["SiaSetup", "SiaDeskClient", "SiaDeskServer", "SiaDeskService", "SiaDeskAndroid"],
            _ => &["SiaSetup", "SiaPLC-FBD-Mini", "SiaPLC-HMI-Mini", "SiaPLC-Flasher", "SiaPLC-Atlas", "SiaPLC-AiStudio", "SiaPLC-Map"],
        };
        self.programs.retain(|p| ids.contains(&p.id.as_str()));
        self.bundle_id = profile.to_string();
    }
}

#[cfg(test)]
mod installer_name_tests {
    use super::installer_identity;

    #[test]
    fn recognizes_all_five_canonical_installers() {
        assert_eq!(installer_identity("SiaSetup.exe").map(|x| x.1), Some("base"));
        assert_eq!(installer_identity("SiaSetup-Core-SiaPLC-Applications.exe").map(|x| x.1), Some("plc"));
        assert_eq!(installer_identity("SiaSetup-System-Utilities-SiaGlobe.exe").map(|x| x.1), Some("sys"));
        assert_eq!(installer_identity("SiaSetup-User-Utilities.exe").map(|x| x.1), Some("user"));
        assert_eq!(installer_identity("SiaSetup-CORE-SIADESK.exe").map(|x| x.1), Some("siadesk"));
    }

    #[test]
    fn browser_duplicate_numbers_keep_canonical_name_and_bundle() {
        for file in [
            "SiaSetup-System-Utilities-SiaGlobe (1).exe",
            "SiaSetup-System-Utilities-SiaGlobe (2).exe",
            "siasetup-system-utilities-siaglobe (12).EXE",
            "SiaSetup-System-Utilities-SiaGlobe (1) (2).exe",
        ] {
            assert_eq!(installer_identity(file), Some(("SiaSetup-System-Utilities-SiaGlobe.exe", "sys")), "{file}");
        }
        assert_eq!(installer_identity("SiaSetup (1).exe"), Some(("SiaSetup.exe", "base")));
        assert_eq!(installer_identity("SiaSetup-User-Utilities (2).exe").map(|x| x.1), Some("user"));
    }

    #[test]
    fn arbitrary_rename_is_not_treated_as_a_bundle() {
        for file in [
            "SiaSetup-System-Utilities-SiaGlobe-sdfsdfdsfsdfsds.exe",
            "SiaSetup-System-Utilities-SiaGlobe - копия.exe",
            "SiaSetup-System-Utilities-SiaGlobe (1) extra.exe",
            "SiaSetup-System-Utilities-SiaGlobe().exe",
            "SiaSetup-System-Utilities-SiaGlobe.exe.exe",
            "MySetup.exe",
        ] {
            assert_eq!(installer_identity(file), None, "{file}");
        }
    }
}
