use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::app::{AppState, LibraryFilter};
use crate::theme::ThemeId;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TuiConfig {
    pub theme: ThemeId,
    pub maintenance_dry_run: bool,
    pub default_backend: String,
    pub download_media_type: String,
    pub download_codec: String,
    pub download_quality: String,
    pub download_compact: bool,
    pub download_output_dir: String,
    pub download_auto_po_token: bool,
    pub download_no_musicbrainz: bool,
    pub download_dry_run: bool,
    pub library_filter: String,
}

impl Default for TuiConfig {
    fn default() -> Self {
        Self {
            theme: ThemeId::Sylphrena,
            maintenance_dry_run: true,
            default_backend: "hybrid".to_string(),
            download_media_type: "audio".to_string(),
            download_codec: "opus".to_string(),
            download_quality: "320k".to_string(),
            download_compact: true,
            download_output_dir: String::new(),
            download_auto_po_token: false,
            download_no_musicbrainz: false,
            download_dry_run: false,
            library_filter: "all".to_string(),
        }
    }
}

impl TuiConfig {
    pub fn from_app(app: &AppState, backend_mode: &str) -> Self {
        Self {
            theme: app.theme.id,
            maintenance_dry_run: app.maintenance_dry_run,
            default_backend: backend_mode.to_string(),
            download_media_type: app.download.media_type.to_string(),
            download_codec: app.download.codec.to_string(),
            download_quality: app.download.quality.to_string(),
            download_compact: app.download.compact,
            download_output_dir: app.download.output_dir.clone(),
            download_auto_po_token: app.download.auto_po_token,
            download_no_musicbrainz: app.download.no_musicbrainz,
            download_dry_run: app.download.dry_run,
            library_filter: app.library_filter.label().to_string(),
        }
    }

    pub fn apply_to_app(&self, app: &mut AppState) {
        app.maintenance_dry_run = self.maintenance_dry_run;
        app.library_filter = LibraryFilter::from_label(&self.library_filter);
        app.download.media_type = match self.download_media_type.as_str() {
            "video" => "video",
            _ => "audio",
        };
        app.download.codec = match self.download_codec.as_str() {
            "mp3" => "mp3",
            "m4a" => "m4a",
            _ => "opus",
        };
        app.download.quality = match self.download_quality.as_str() {
            "128k" => "128k",
            "192k" => "192k",
            "256k" => "256k",
            "720p" => "720p",
            "1080p" => "1080p",
            "best" => "best",
            _ if app.download.media_type == "video" => "1080p",
            _ => "320k",
        };
        app.download.compact = self.download_compact;
        app.download.output_dir = self.download_output_dir.clone();
        app.download.auto_po_token = self.download_auto_po_token;
        app.download.no_musicbrainz = self.download_no_musicbrainz;
        app.download.dry_run = self.download_dry_run;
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
