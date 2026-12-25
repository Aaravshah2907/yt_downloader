use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{anyhow, Result};
use async_trait::async_trait;
use serde::Deserialize;
use serde_json::Value;
use tokio::fs;

use super::backup::BACKUP_DIR_NAME;
use super::download::{self, NativeJobState};
use super::logger::TuiLogger;
use super::{media, ops, review};
use super::{
    BackendClient, BackupEntry, DeletedItem, DoctorInfo, DownloadRequest, HistoryItem,
    RedownloadRequest, TaskStatus, TaskSummary,
};

#[derive(Clone)]
pub struct NativeRustBackend {
    pub audio_dir: PathBuf,
    pub video_dir: PathBuf,
    pub archive_json: PathBuf,
    pub deleted_json: PathBuf,
    pub lyrics_dir: PathBuf,
    pub mpd_playlist_dir: PathBuf,
    pub jobs: NativeJobState,
    pub logger: Arc<TuiLogger>,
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

fn load_shared_env_map() -> HashMap<String, String> {
    let mut map = HashMap::new();
    let env_path = crate::config::default_env_path();
    let Ok(raw) = std::fs::read_to_string(env_path) else {
        return map;
    };
    for line in raw.lines() {
        let s = line.trim();
        if s.is_empty() || s.starts_with('#') || !s.contains('=') {
            continue;
        }
        if let Some((k, v)) = s.split_once('=') {
            let key = k.trim().to_string();
            let val = v.trim().trim_matches('"').trim_matches('\'').to_string();
            if !key.is_empty() {
                map.insert(key, val);
            }
        }
    }
    map
}

fn resolve_dir(env_map: &HashMap<String, String>, key: &str, default_path: PathBuf) -> PathBuf {
    if let Some(v) = std::env::var_os(key) {
        return expand_tilde(&v.to_string_lossy());
    }
    if let Some(v) = env_map.get(key) {
        return expand_tilde(v);
    }
    default_path
}

impl NativeRustBackend {
    pub fn from_default_dirs(logger: Arc<TuiLogger>) -> Self {
        let home = crate::config::user_home_dir();
        let env_map = load_shared_env_map();
        let audio_dir = resolve_dir(&env_map, "YT_DOWNLOAD_DIR", home.join("Documents/Personal/Yt-Music"));
        let video_dir = resolve_dir(&env_map, "YT_VIDEO_DIR", home.join("Documents/Personal/Yt-Videos"));
        let lyrics_dir = resolve_dir(&env_map, "MPD_LYRICS_DIR", home.join("Documents/Personal/mpd/lyrics"));
        let mpd_playlist_dir = resolve_dir(&env_map, "MPD_PLAYLIST_DIR", home.join("Documents/Personal/mpd/playlists"));
        let data_dir = crate::config::default_data_dir();
        let archive_json = data_dir.join("download_history.json");
        let deleted_json = data_dir.join("deleted_history.json");
        crate::config::migrate_db_file(&audio_dir.join("download_history.json"), &archive_json);
        crate::config::migrate_db_file(&audio_dir.join("deleted_history.json"), &deleted_json);
        crate::config::migrate_db_file(
            &audio_dir.join("metadata_review.json"),
            &data_dir.join("metadata_review.json"),
        );
        Self {
            audio_dir,
            video_dir,
            archive_json,
            deleted_json,
            lyrics_dir,
            mpd_playlist_dir,
            jobs: NativeJobState::default(),
            logger,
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
        let deno = find_in_path("deno");
        let yazi = find_in_path("yazi");
        let ytdlp = find_in_path("yt-dlp");
        let ffmpeg = find_in_path("ffmpeg");
        let ffprobe = find_in_path("ffprobe");

        Ok(DoctorInfo {
            deno,
            yazi,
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

#[async_trait]
impl BackendClient for NativeRustBackend {
    async fn fetch_history(&self) -> Result<Vec<HistoryItem>> {
        self.fetch_history().await
    }

    async fn fetch_deleted(&self) -> Result<Vec<DeletedItem>> {
        self.fetch_deleted().await
    }

    async fn fetch_doctor(&self) -> Result<DoctorInfo> {
        self.fetch_doctor().await
    }

    async fn fetch_status(&self) -> Result<TaskStatus> {
        Ok(self.jobs.status.lock().await.clone())
    }

    async fn fetch_task_history(&self) -> Result<Vec<TaskSummary>> {
        Ok(self.jobs.history.lock().await.clone())
    }

    async fn fetch_backups(&self) -> Result<Vec<BackupEntry>> {
        self.fetch_backups().await
    }

    async fn preview_info(&self, url: &str, playlist: bool) -> Result<Value> {
        download::preview_info(url, playlist, &self.logger).await
    }

    async fn start_download(&self, req: DownloadRequest) -> Result<String> {
        let audio_dir = self.audio_dir.clone();
        let video_dir = self.video_dir.clone();
        let archive_json = self.archive_json.clone();
        let jobs = self.jobs.clone();
        let logger = self.logger.clone();
        tokio::spawn(async move {
            download::run_download_job(req, audio_dir, video_dir, archive_json, jobs, logger).await;
        });
        Ok("Native Rust download started".to_string())
    }

    async fn start_redownload(&self, req: RedownloadRequest) -> Result<String> {
        download::redownload_entry(
            &self.archive_json,
            req,
            self.audio_dir.clone(),
            self.video_dir.clone(),
            self.jobs.clone(),
            self.logger.clone(),
        )
        .await
    }

    async fn start_subtitles(&self, video_id: &str, language: &str) -> Result<String> {
        download::download_subtitles(&self.archive_json, video_id, language, self.logger.clone())
            .await
    }

    async fn start_artwork(&self, video_id: &str, timestamp: Option<&str>) -> Result<String> {
        download::refresh_artwork(&self.archive_json, video_id, timestamp, self.logger.clone())
            .await
    }

    async fn delete_entry(&self, video_id: &str, delete_files: bool) -> Result<String> {
        let archive = self.archive_json.clone();
        let deleted = self.deleted_json.clone();
        let vid = video_id.to_string();
        tokio::task::spawn_blocking(move || {
            download::delete_entry(&archive, &deleted, &vid, delete_files)
        })
        .await?
    }

    async fn move_entry(&self, video_id: &str, dest: &str) -> Result<String> {
        let archive = self.archive_json.clone();
        let playlist_dir = self.mpd_playlist_dir.clone();
        let vid = video_id.to_string();
        let dest_owned = dest.to_string();
        let (src, target) = tokio::task::spawn_blocking(move || {
            download::move_entry_file_with_playlists(
                &archive,
                &vid,
                &dest_owned,
                Some(&playlist_dir),
                false,
            )
        })
        .await??;
        let msg = format!("Moved {} -> {}", src.display(), target.display());
        self.logger.log_out("move", &msg);
        Ok(msg)
    }

    async fn run_maintenance(&self, operation: &str, payload: Value) -> Result<String> {
        let dry_run = payload
            .get("dry_run")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        match operation {
            "repair" => self.run_repair(dry_run).await,
            "prune" => {
                let min_kb = payload.get("prune_min_kb").and_then(|v| v.as_u64());
                self.run_prune(min_kb, dry_run).await
            }
            "backfill" => self.run_backfill(dry_run).await,
            "lyrics" => self.run_sync_lyrics(dry_run, self.logger.clone()).await,
            "playlists" => {
                let arch = self.archive_json.clone();
                let a_dir = self.audio_dir.clone();
                let p_dir = self.mpd_playlist_dir.clone();
                tokio::task::spawn_blocking(move || {
                    ops::generate_playlists(&arch, &a_dir, &p_dir, dry_run)
                })
                .await?
            }
            "optimize" => self.run_optimize(dry_run, self.logger.clone()).await,
            "review" => {
                review::review_metadata(&crate::config::default_data_dir(), dry_run, false).await
            }
            "backfill-covers" => {
                let force = payload
                    .get("force")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                download::backfill_covers(
                    &self.audio_dir,
                    &self.archive_json,
                    dry_run,
                    force,
                    self.logger.clone(),
                )
                .await
            }
            "track-untracked" => {
                let a = self.audio_dir.clone();
                let v = self.video_dir.clone();
                let j = self.archive_json.clone();
                tokio::task::spawn_blocking(move || ops::track_untracked(&a, &v, &j, dry_run))
                    .await?
            }
            "redownload-all" => {
                download::redownload_all(
                    &self.archive_json,
                    self.audio_dir.clone(),
                    self.video_dir.clone(),
                    None,
                    None,
                    dry_run,
                    self.jobs.clone(),
                    self.logger.clone(),
                )
                .await
            }
            "edit" => {
                let video_id = payload
                    .get("video_id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let tags = payload
                    .get("tags")
                    .and_then(|v| v.as_object())
                    .cloned()
                    .unwrap_or_default();
                self.run_edit(video_id, tags, dry_run).await
            }
            "batch" => {
                let urls = payload
                    .get("urls")
                    .and_then(|v| v.as_array())
                    .cloned()
                    .unwrap_or_default();
                let requests: Vec<DownloadRequest> = urls
                    .into_iter()
                    .filter_map(|item| item.as_str().map(str::to_string))
                    .map(|u| DownloadRequest {
                        url: u,
                        media_type: "audio".to_string(),
                        playlist: false,
                        channel: false,
                        codec: "opus".to_string(),
                        quality: "320k".to_string(),
                        compact: true,
                        output_dir: None,
                        po_token: None,
                        auto_po_token: false,
                        no_musicbrainz: false,
                        no_alerts: false,
                        sponsorblock: false,
                        dry_run,
                    })
                    .collect();
                let concurrency = download::configured_concurrency();
                let (ok_count, total) = download::run_download_pool(
                    requests,
                    self.audio_dir.clone(),
                    self.video_dir.clone(),
                    self.archive_json.clone(),
                    false,
                    self.jobs.clone(),
                    self.logger.clone(),
                    concurrency,
                )
                .await;
                Ok(format!(
                    "Native batch processed {ok_count}/{total} URL(s) (concurrency={concurrency})."
                ))
            }
            "refresh-cookies" => {
                download::refresh_cookies_now(
                    &crate::config::default_env_path(),
                    dry_run,
                    &self.logger,
                )
                .await
            }
            other => Err(anyhow!("Unsupported maintenance operation: '{other}'")),
        }
    }

    async fn answer_prompt(&self, _answer: &str) -> Result<()> {
        Ok(())
    }

    async fn cancel_active(&self) -> Result<()> {
        *self.jobs.cancelled.lock().await = true;
        if let Some(pid) = *self.jobs.active_pid.lock().await {
            #[cfg(windows)]
            let _ = tokio::process::Command::new("taskkill")
                .args(["/PID", &pid.to_string(), "/T", "/F"])
                .status()
                .await;
            #[cfg(not(windows))]
            let _ = tokio::process::Command::new("kill")
                .args(["-TERM", &pid.to_string()])
                .status()
                .await;
        }
        Ok(())
    }

    fn backend_label(&self) -> &str {
        "rust (standalone)"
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
    download::expand_tilde(raw)
}

fn find_in_path(bin: &str) -> Option<String> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let cand = dir.join(bin);
        if cand.is_file() {
            return Some(cand.display().to_string());
        }
        #[cfg(windows)]
        for ext in [".exe", ".cmd", ".bat"] {
            let win_cand = dir.join(format!("{bin}{ext}"));
            if win_cand.is_file() {
                return Some(win_cand.display().to_string());
            }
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
