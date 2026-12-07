use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::theme::ThemeId;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TuiConfig {
    pub theme: ThemeId,
    pub maintenance_dry_run: bool,
}

impl Default for TuiConfig {
    fn default() -> Self {
        Self {
            theme: ThemeId::Sylphrena,
            maintenance_dry_run: true,
        }
    }
}

pub fn default_config_path() -> PathBuf {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    home.join(".config/pyytdl-tui/config.json")
}

pub fn load_config(path: &Path) -> TuiConfig {
    let Ok(raw) = fs::read_to_string(path) else {
        return TuiConfig::default();
    };
    serde_json::from_str(&raw).unwrap_or_default()
}

pub fn save_config(path: &Path, cfg: &TuiConfig) {
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(body) = serde_json::to_string_pretty(cfg) {
        let _ = fs::write(path, body);
    }
}
