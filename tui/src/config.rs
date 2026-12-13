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
    pub download_sponsorblock: bool,
    pub download_dry_run: bool,
    pub persist_download_dry_run: bool,
    pub library_filter: String,
}

impl Default for TuiConfig {
    fn default() -> Self {
        Self {
            theme: ThemeId::Sylphrena,
            maintenance_dry_run: true,
            default_backend: "rust".to_string(),
            download_media_type: "audio".to_string(),
            download_codec: "opus".to_string(),
            download_quality: "320k".to_string(),
            download_compact: true,
            download_output_dir: String::new(),
            download_auto_po_token: false,
            download_no_musicbrainz: false,
            download_sponsorblock: false,
            download_dry_run: false,
            persist_download_dry_run: false,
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
            download_sponsorblock: app.download.sponsorblock,
            download_dry_run: if app.persist_download_dry_run {
                app.download.dry_run
            } else {
                false
            },
            persist_download_dry_run: app.persist_download_dry_run,
            library_filter: app.library_filter.label().to_string(),
        }
    }

    pub fn apply_to_app(&self, app: &mut AppState) {
        app.backend_mode = "rust".to_string();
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
        app.download.sponsorblock = self.download_sponsorblock;
        app.persist_download_dry_run = self.persist_download_dry_run;
        app.download.dry_run = if self.persist_download_dry_run {
            self.download_dry_run
        } else {
            false
        };
    }
}

pub fn default_config_path() -> PathBuf {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    home.join(".config/pyytdl-tui/config.json")
}

pub fn default_data_dir() -> PathBuf {
    if let Some(custom) = std::env::var_os("RUYTDL_DATA_DIR") {
        if !custom.is_empty() {
            return PathBuf::from(custom);
        }
    }
    if let Some(xdg) = std::env::var_os("XDG_DATA_HOME") {
        if !xdg.is_empty() {
            return PathBuf::from(xdg).join("ruytdl");
        }
    }
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    home.join(".local/share/ruytdl")
}

/// Move a legacy database file from `legacy_path` to `target_path` if `target_path` does not exist yet.
pub fn migrate_db_file(legacy_path: &Path, target_path: &Path) {
    if target_path.exists() || !legacy_path.is_file() {
        return;
    }
    if let Some(parent) = target_path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if fs::rename(legacy_path, target_path).is_err() {
        if fs::copy(legacy_path, target_path).is_ok() {
            let _ = fs::remove_file(legacy_path);
        }
    }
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

pub const ENV_PATH_KEYS: [&str; 4] = [
    "YT_DOWNLOAD_DIR",
    "YT_VIDEO_DIR",
    "MPD_LYRICS_DIR",
    "MPD_PLAYLIST_DIR",
];

pub const ENV_YTDLP_KEYS: [&str; 2] = [
    "YT_YTDLP_REMOTE_COMPONENTS",
    "YT_YTDLP_EXTRA_ARGS",
];

pub const ENV_SPONSORBLOCK_KEY: &str = "YT_SPONSORBLOCK_CATEGORIES";
pub const DEFAULT_SPONSORBLOCK_CATEGORIES: &str = "music_offtopic,intro,outro,sponsor";

pub fn default_env_path() -> PathBuf {
    if let Ok(p) = std::env::var("PYYTDL_ENV_FILE") {
        if !p.trim().is_empty() {
            return PathBuf::from(p);
        }
    }
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    home.join(".config/pyytdl/env")
}

pub fn load_shared_env_paths(path: &Path) -> [String; 4] {
    let mut vals: [String; 4] = std::array::from_fn(|i| {
        std::env::var(ENV_PATH_KEYS[i]).unwrap_or_default()
    });
    let Ok(raw) = fs::read_to_string(path) else {
        return vals;
    };
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let Some((k, v)) = trimmed.split_once('=') else {
            continue;
        };
        let key = k.trim().strip_prefix("export ").unwrap_or(k.trim()).trim();
        let val = v.trim().trim_matches('"').trim_matches('\'').to_string();
        if let Some(idx) = ENV_PATH_KEYS.iter().position(|&ek| ek == key) {
            vals[idx] = val;
        }
    }
    vals
}

pub fn load_shared_env_key(path: &Path, target_key: &str) -> String {
    if let Ok(v) = std::env::var(target_key) {
        if !v.trim().is_empty() {
            return v;
        }
    }
    let Ok(raw) = fs::read_to_string(path) else {
        return String::new();
    };
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let Some((k, v)) = trimmed.split_once('=') else {
            continue;
        };
        let key = k.trim().strip_prefix("export ").unwrap_or(k.trim()).trim();
        if key == target_key {
            return v.trim().trim_matches('"').trim_matches('\'').to_string();
        }
    }
    String::new()
}

pub fn load_shared_env_ytdlp(path: &Path) -> [String; 2] {
    [
        load_shared_env_key(path, ENV_YTDLP_KEYS[0]),
        load_shared_env_key(path, ENV_YTDLP_KEYS[1]),
    ]
}

pub fn save_shared_env_pairs(path: &Path, pairs: &[(&str, &str)]) {
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let existing = fs::read_to_string(path).unwrap_or_default();
    let mut seen = vec![false; pairs.len()];
    let mut out_lines: Vec<String> = existing
        .lines()
        .map(|line| {
            let trimmed = line.trim();
            if !trimmed.is_empty() && !trimmed.starts_with('#') {
                if let Some((k, _)) = trimmed.split_once('=') {
                    let key = k.trim().strip_prefix("export ").unwrap_or(k.trim()).trim();
                    if let Some(idx) = pairs.iter().position(|(pk, _)| *pk == key) {
                        seen[idx] = true;
                        let clean = pairs[idx].1.trim().replace('"', "");
                        return format!("{key}=\"{clean}\"");
                    }
                }
            }
            line.to_string()
        })
        .collect();
    for (idx, &was_seen) in seen.iter().enumerate() {
        if !was_seen {
            let clean = pairs[idx].1.trim().replace('"', "");
            out_lines.push(format!("{}=\"{clean}\"", pairs[idx].0));
        }
    }
    let mut body = out_lines.join("\n");
    if !body.ends_with('\n') {
        body.push('\n');
    }
    let _ = fs::write(path, body);
}

pub fn save_shared_env_paths(path: &Path, values: &[String; 4]) {
    let pairs: Vec<(&str, &str)> = ENV_PATH_KEYS
        .iter()
        .enumerate()
        .map(|(i, &k)| (k, values[i].as_str()))
        .collect();
    save_shared_env_pairs(path, &pairs);
}

pub fn save_shared_env_ytdlp(path: &Path, values: &[String; 2]) {
    let pairs = [
        (ENV_YTDLP_KEYS[0], values[0].as_str()),
        (ENV_YTDLP_KEYS[1], values[1].as_str()),
    ];
    save_shared_env_pairs(path, &pairs);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfigKind {
    Bool,
    Cycle(&'static [&'static str]),
    Theme,
    Text,
}

pub struct ConfigField {
    pub label: &'static str,
    pub source: &'static str,
    pub kind: ConfigKind,
    pub get: fn(&AppState) -> String,
    pub set: fn(&mut AppState, String),
}

fn bstr(v: bool) -> String {
    if v { "true" } else { "false" }.to_string()
}

fn parse_bool(s: &str) -> bool {
    matches!(s.trim(), "true" | "1" | "yes" | "on")
}

/// Data-driven registry of all editable TUI and shared env settings.
/// Add new config options here to expose them automatically in `[5] About`.
pub const CONFIG_FIELDS: &[ConfigField] = &[
    ConfigField {
        label: "Theme",
        source: "tui",
        kind: ConfigKind::Theme,
        get: |a| a.theme.id.label().to_string(),
        set: |a, v| {
            if let Some(id) = ThemeId::from_name(&v) {
                a.set_theme(id);
            }
        },
    },
    ConfigField {
        label: "Maint Dry-Run",
        source: "tui",
        kind: ConfigKind::Bool,
        get: |a| bstr(a.maintenance_dry_run),
        set: |a, v| a.maintenance_dry_run = parse_bool(&v),
    },
    ConfigField {
        label: "Media Type",
        source: "tui",
        kind: ConfigKind::Cycle(&["audio", "video"]),
        get: |a| a.download.media_type.to_string(),
        set: |a, v| {
            a.download.media_type = if v == "video" { "video" } else { "audio" };
        },
    },
    ConfigField {
        label: "Audio Codec",
        source: "tui",
        kind: ConfigKind::Cycle(&["opus", "mp3", "m4a"]),
        get: |a| a.download.codec.to_string(),
        set: |a, v| {
            a.download.codec = match v.as_str() {
                "mp3" => "mp3",
                "m4a" => "m4a",
                _ => "opus",
            };
        },
    },
    ConfigField {
        label: "Quality",
        source: "tui",
        kind: ConfigKind::Cycle(&["320k", "256k", "192k", "128k", "1080p", "720p", "best"]),
        get: |a| a.download.quality.to_string(),
        set: |a, v| {
            a.download.quality = match v.as_str() {
                "128k" => "128k",
                "192k" => "192k",
                "256k" => "256k",
                "720p" => "720p",
                "1080p" => "1080p",
                "best" => "best",
                _ => "320k",
            };
        },
    },
    ConfigField {
        label: "Compact Mode",
        source: "tui",
        kind: ConfigKind::Bool,
        get: |a| bstr(a.download.compact),
        set: |a, v| a.download.compact = parse_bool(&v),
    },
    ConfigField {
        label: "Output Dir",
        source: "tui",
        kind: ConfigKind::Text,
        get: |a| a.download.output_dir.clone(),
        set: |a, v| a.download.output_dir = v,
    },
    ConfigField {
        label: "Auto PO Token",
        source: "tui",
        kind: ConfigKind::Bool,
        get: |a| bstr(a.download.auto_po_token),
        set: |a, v| a.download.auto_po_token = parse_bool(&v),
    },
    ConfigField {
        label: "No MusicBrainz",
        source: "tui",
        kind: ConfigKind::Bool,
        get: |a| bstr(a.download.no_musicbrainz),
        set: |a, v| a.download.no_musicbrainz = parse_bool(&v),
    },
    ConfigField {
        label: "Download Dry-Run",
        source: "tui",
        kind: ConfigKind::Bool,
        get: |a| bstr(a.download.dry_run),
        set: |a, v| a.download.dry_run = parse_bool(&v),
    },
    ConfigField {
        label: "Persist DL Dry-Run",
        source: "tui",
        kind: ConfigKind::Bool,
        get: |a| bstr(a.persist_download_dry_run),
        set: |a, v| a.persist_download_dry_run = parse_bool(&v),
    },
    ConfigField {
        label: "SponsorBlock",
        source: "tui",
        kind: ConfigKind::Bool,
        get: |a| bstr(a.download.sponsorblock),
        set: |a, v| a.download.sponsorblock = parse_bool(&v),
    },
    ConfigField {
        label: "Library Filter",
        source: "tui",
        kind: ConfigKind::Cycle(&["all", "audio", "video", "missing"]),
        get: |a| a.library_filter.label().to_string(),
        set: |a, v| a.library_filter = LibraryFilter::from_label(&v),
    },
    ConfigField {
        label: "YT_DOWNLOAD_DIR",
        source: "env",
        kind: ConfigKind::Text,
        get: |a| a.env_paths[0].clone(),
        set: |a, v| a.env_paths[0] = v,
    },
    ConfigField {
        label: "YT_VIDEO_DIR",
        source: "env",
        kind: ConfigKind::Text,
        get: |a| a.env_paths[1].clone(),
        set: |a, v| a.env_paths[1] = v,
    },
    ConfigField {
        label: "MPD_LYRICS_DIR",
        source: "env",
        kind: ConfigKind::Text,
        get: |a| a.env_paths[2].clone(),
        set: |a, v| a.env_paths[2] = v,
    },
    ConfigField {
        label: "MPD_PLAYLIST_DIR",
        source: "env",
        kind: ConfigKind::Text,
        get: |a| a.env_paths[3].clone(),
        set: |a, v| a.env_paths[3] = v,
    },
    ConfigField {
        label: "YT_YTDLP_REMOTE_COMPONENTS",
        source: "env",
        kind: ConfigKind::Cycle(&["", "ejs:github", "ejs:npm"]),
        get: |a| a.env_ytdlp[0].clone(),
        set: |a, v| a.env_ytdlp[0] = v,
    },
    ConfigField {
        label: "YT_YTDLP_EXTRA_ARGS",
        source: "env",
        kind: ConfigKind::Text,
        get: |a| a.env_ytdlp[1].clone(),
        set: |a, v| a.env_ytdlp[1] = v,
    },
    ConfigField {
        label: "YT_SPONSORBLOCK_CATEGORIES",
        source: "env",
        kind: ConfigKind::Text,
        get: |a| a.env_sponsorblock.clone(),
        set: |a, v| a.env_sponsorblock = v,
    },
];

pub fn step_config_field(app: &mut AppState, idx: usize, forward: bool) {
    let Some(field) = CONFIG_FIELDS.get(idx) else {
        return;
    };
    match field.kind {
        ConfigKind::Bool => {
            let cur = parse_bool(&(field.get)(app));
            (field.set)(app, bstr(!cur));
        }
        ConfigKind::Cycle(opts) => {
            let cur = (field.get)(app);
            let pos = opts.iter().position(|&o| o == cur).unwrap_or(0);
            let next = if forward {
                (pos + 1) % opts.len()
            } else {
                (pos + opts.len() - 1) % opts.len()
            };
            (field.set)(app, opts[next].to_string());
        }
        ConfigKind::Theme => {
            let all = ThemeId::ALL;
            let pos = all.iter().position(|&id| id == app.theme.id).unwrap_or(0);
            let next = if forward {
                (pos + 1) % all.len()
            } else {
                (pos + all.len() - 1) % all.len()
            };
            app.set_theme(all[next]);
        }
        ConfigKind::Text => {
            app.about_editing = true;
        }
    }
}
