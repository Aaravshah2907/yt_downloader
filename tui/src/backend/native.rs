use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::Result;
use serde::Deserialize;
use tokio::fs;

use super::backup::BACKUP_DIR_NAME;
use super::logger::TuiLogger;
use super::{media, ops};
use super::{BackupEntry, DeletedItem, DoctorInfo, HistoryItem};

#[derive(Debug, Clone)]
pub struct NativeRustBackend {
    pub audio_dir: PathBuf,
    pub video_dir: PathBuf,
    pub archive_json: PathBuf,
    pub deleted_json: PathBuf,
    pub lyrics_dir: PathBuf,
}

#[derive(Deserialize)]
struct RawArchive {
    #[serde(default)]
    entries: HashMap<String, RawArchiveEntry>,
}

#[derive(Deserialize)]
struct RawArchiveEntry {
    title: Option<String>,
    media_kind: Option<String>,
    primary_file: Option<String>,
    downloaded_at: Option<String>,
    webpage_url: Option<String>,
}

#[derive(Deserialize)]
struct RawDeletedArchive {
    #[serde(default)]
    entries: Vec<RawDeletedRecord>,
}

#[derive(Deserialize)]
struct RawDeletedRecord {
    video_id: Option<String>,
    deleted_at: Option<String>,
    reason: Option<String>,
    entry: Option<RawArchiveEntry>,
}

impl NativeRustBackend {
    pub fn from_default_dirs() -> Self {
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."));
        let audio_dir = std::env::var_os("YT_DOWNLOAD_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join("Documents/Personal/Yt-Music"));
        let video_dir = home.join("Documents/Personal/Yt-Videos");
        let archive_json = audio_dir.join("download_history.json");
        let deleted_json = audio_dir.join("deleted_history.json");
        let lyrics_dir = home.join("Documents/Personal/mpd/lyrics");
        Self {
            audio_dir,
            video_dir,
            archive_json,
            deleted_json,
            lyrics_dir,
        }
    }

    pub async fn fetch_history(&self) -> Result<Vec<HistoryItem>> {
        if !self.archive_json.is_file() {
            return Ok(Vec::new());
        }
        let raw = fs::read_to_string(&self.archive_json).await?;
        let parsed: RawArchive = serde_json::from_str(&raw)?;
        let mut pairs: Vec<(String, RawArchiveEntry)> = parsed.entries.into_iter().collect();
        pairs.sort_by(|a, b| {
            let da = a.1.downloaded_at.as_deref().unwrap_or("");
            let db = b.1.downloaded_at.as_deref().unwrap_or("");
            db.cmp(da)
        });

        let items = pairs
            .into_iter()
            .map(|(video_id, entry)| {
                let present = entry
                    .primary_file
                    .as_deref()
                    .map(|p| expand_tilde(p).exists())
                    .unwrap_or(false);
                HistoryItem {
                    video_id,
                    title: entry.title.unwrap_or_else(|| "(untitled)".to_string()),
                    media_kind: entry.media_kind.unwrap_or_else(|| "unknown".to_string()),
                    status: if present { "present" } else { "missing" }.to_string(),
                    primary_file: entry.primary_file,
                    downloaded_at: entry.downloaded_at,
                    webpage_url: entry.webpage_url,
                }
            })
            .collect();
        Ok(items)
    }

    pub async fn fetch_deleted(&self) -> Result<Vec<DeletedItem>> {
        if !self.deleted_json.is_file() {
            return Ok(Vec::new());
        }
        let raw = fs::read_to_string(&self.deleted_json).await?;
        let parsed: RawDeletedArchive = serde_json::from_str(&raw)?;
        let items = parsed
            .entries
            .into_iter()
            .rev()
            .map(|rec| {
                let entry = rec.entry;
                let title = entry
                    .as_ref()
                    .and_then(|e| e.title.clone())
                    .unwrap_or_else(|| "(untitled)".to_string());
                let media_kind = entry
                    .as_ref()
                    .and_then(|e| e.media_kind.clone())
                    .unwrap_or_else(|| "unknown".to_string());
                let primary_file = entry.and_then(|e| e.primary_file);
                DeletedItem {
                    video_id: rec.video_id,
                    title,
                    media_kind,
                    deleted_at: rec.deleted_at,
                    reason: rec.reason.unwrap_or_else(|| "deleted".to_string()),
                    primary_file,
                }
            })
            .collect();
        Ok(items)
    }

    pub async fn fetch_doctor(&self) -> Result<DoctorInfo> {
        let python = find_in_path("python3").unwrap_or_else(|| "missing".to_string());
        let ytdlp = find_in_path("yt-dlp");
        let ffmpeg = find_in_path("ffmpeg");
        let ffprobe = find_in_path("ffprobe");

        Ok(DoctorInfo {
            python,
            ytdlp,
            ffmpeg,
            ffprobe,
            audio_dir: self.audio_dir.display().to_string(),
            video_dir: self.video_dir.display().to_string(),
            audio_writable: dir_writable_or_missing(&self.audio_dir),
            video_writable: dir_writable_or_missing(&self.video_dir),
        })
    }

    pub async fn fetch_backups(&self) -> Result<Vec<BackupEntry>> {
        let mut roots = BTreeSet::new();
        if self.audio_dir.is_dir() {
            roots.insert(self.audio_dir.clone());
        }
        if self.video_dir.is_dir() {
            roots.insert(self.video_dir.clone());
        }
        if let Some(parent) = self.archive_json.parent() {
            if parent.is_dir() {
                roots.insert(parent.to_path_buf());
            }
        }

        let out = tokio::task::spawn_blocking(move || {
            let mut entries = Vec::new();
            for root in roots {
                collect_backups_in_dir(&root, &mut entries);
            }
            entries.sort_by(|a, b| a.path.cmp(&b.path));
            entries
        })
        .await?;
        Ok(out)
    }

    pub async fn run_repair(&self, dry_run: bool) -> Result<String> {
        let archive = self.archive_json.clone();
        tokio::task::spawn_blocking(move || ops::repair_history(&archive, dry_run)).await?
    }

    pub async fn run_prune(&self, min_kb: Option<u64>, dry_run: bool) -> Result<String> {
        let archive = self.archive_json.clone();
        tokio::task::spawn_blocking(move || ops::prune_history(&archive, min_kb, dry_run)).await?
    }

    pub async fn run_backfill(&self, dry_run: bool) -> Result<String> {
        let audio_dir = self.audio_dir.clone();
        let archive = self.archive_json.clone();
        tokio::task::spawn_blocking(move || ops::backfill_tags(&audio_dir, &archive, dry_run)).await?
    }

    pub async fn run_edit(
        &self,
        video_id: String,
        tags: serde_json::Map<String, serde_json::Value>,
        dry_run: bool,
    ) -> Result<String> {
        let archive = self.archive_json.clone();
        tokio::task::spawn_blocking(move || ops::edit_entry_tags(&archive, &video_id, &tags, dry_run))
            .await?
    }

    pub async fn run_sync_lyrics(&self, dry_run: bool, logger: Arc<TuiLogger>) -> Result<String> {
        media::sync_lyrics(&self.audio_dir, &self.lyrics_dir, dry_run, logger).await
    }

    pub async fn run_optimize(&self, dry_run: bool, logger: Arc<TuiLogger>) -> Result<String> {
        media::optimize_library(&self.audio_dir, &self.archive_json, dry_run, logger).await
    }
}

fn collect_backups_in_dir(dir: &Path, out: &mut Vec<BackupEntry>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in rd.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        if path.file_name().and_then(|n| n.to_str()) == Some(BACKUP_DIR_NAME) {
            if let Ok(files) = std::fs::read_dir(&path) {
                for f in files.flatten() {
                    let fpath = f.path();
                    let size = f.metadata().map(|m| m.len()).unwrap_or(0);
                    out.push(BackupEntry {
                        dir: path.display().to_string(),
                        name: f.file_name().to_string_lossy().to_string(),
                        path: fpath.display().to_string(),
                        size,
                    });
                }
            }
        } else {
            collect_backups_in_dir(&path, out);
        }
    }
}

fn expand_tilde(raw: &str) -> PathBuf {
    if let Some(rest) = raw.strip_prefix("~/") {
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home).join(rest);
        }
    }
    PathBuf::from(raw)
}

fn find_in_path(bin: &str) -> Option<String> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let cand = dir.join(bin);
        if cand.is_file() {
            return Some(cand.display().to_string());
        }
    }
    None
}

fn dir_writable_or_missing(dir: &Path) -> bool {
    if !dir.exists() {
        return true;
    }
    dir.metadata()
        .map(|m| !m.permissions().readonly())
        .unwrap_or(false)
}
