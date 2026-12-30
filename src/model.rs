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
    pub snapshot: Snapshot,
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

impl Manifest {
    pub fn parse(bytes: &[u8]) -> Result<Self, String> {
        let m: Manifest = serde_json::from_slice(bytes).map_err(|e| format!("вшитый манифест не разобран: {e}"))?;
        if m.schema != "sia.setup.manifest/1" { return Err(format!("неизвестная схема вшитого манифеста: {}", m.schema)); }
        if m.programs.is_empty() { return Err("вшитый манифест не содержит программ".to_string()); }
        for p in &m.programs {
            if p.summary.trim().is_empty() || p.stack.trim().is_empty() || p.maturity.trim().is_empty() || p.deps.is_empty() {
                return Err(format!("в манифесте не заполнена карточка {}", p.id));
            }
            for d in &p.deps {
                if !m.dependencies.contains_key(d) { return Err(format!("в манифесте {} требует неизвестную зависимость {d}", p.id)); }
            }
        }
        Ok(m)
    }
}
