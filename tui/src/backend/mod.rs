pub mod backup;
pub mod download;
pub mod logger;
pub mod media;
pub mod native;
pub mod ops;
pub mod review;
pub mod web;

use anyhow::Result;
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct HistoryItem {
    pub video_id: String,
    pub title: String,
    pub media_kind: String,
    pub status: String,
    pub primary_file: Option<String>,
    pub downloaded_at: Option<String>,
    pub webpage_url: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct DeletedItem {
    pub video_id: Option<String>,
    pub title: String,
    pub media_kind: String,
    pub deleted_at: Option<String>,
    pub reason: String,
    pub primary_file: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct DoctorInfo {
    pub deno: Option<String>,
    pub yazi: Option<String>,
    pub ytdlp: Option<String>,
    pub ffmpeg: Option<String>,
    pub ffprobe: Option<String>,
    pub audio_dir: String,
    pub video_dir: String,
    pub audio_writable: bool,
    pub video_writable: bool,
}

#[derive(Debug, Clone, Deserialize, Serialize, Default)]
pub struct TaskStatus {
    pub active: bool,
    pub status: Option<String>,
    pub title: Option<String>,
    pub percent: Option<f64>,
    pub speed: Option<f64>,
    pub eta: Option<f64>,
    pub message: Option<String>,
    pub can_cancel: Option<bool>,
    pub prompt: Option<String>,
    pub output: Option<String>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct TaskSummary {
    pub id: String,
    pub operation: Option<String>,
    pub status: Option<String>,
    pub started_at: Option<String>,
    pub finished_at: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct BackupEntry {
    pub dir: String,
    pub name: String,
    pub path: String,
    pub size: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct DownloadRequest {
    pub url: String,
    pub media_type: String,
    pub playlist: bool,
    pub channel: bool,
    pub codec: String,
    pub quality: String,
    pub compact: bool,
    pub output_dir: Option<String>,
    pub po_token: Option<String>,
    pub auto_po_token: bool,
    pub no_musicbrainz: bool,
    pub no_alerts: bool,
    pub sponsorblock: bool,
    pub dry_run: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct RedownloadRequest {
    pub video_id: String,
    pub codec: Option<String>,
    pub quality: Option<String>,
    pub dry_run: bool,
}

#[async_trait]
pub trait BackendClient: Send + Sync {
    async fn fetch_history(&self) -> Result<Vec<HistoryItem>>;
    async fn fetch_deleted(&self) -> Result<Vec<DeletedItem>>;
    async fn fetch_doctor(&self) -> Result<DoctorInfo>;
    async fn fetch_status(&self) -> Result<TaskStatus>;
    async fn fetch_task_history(&self) -> Result<Vec<TaskSummary>>;
    async fn fetch_backups(&self) -> Result<Vec<BackupEntry>>;
    async fn preview_info(&self, url: &str, playlist: bool) -> Result<Value>;
    async fn start_download(&self, req: DownloadRequest) -> Result<String>;
    async fn start_redownload(&self, req: RedownloadRequest) -> Result<String>;
    async fn start_subtitles(&self, video_id: &str, language: &str) -> Result<String>;
    async fn start_artwork(&self, video_id: &str, timestamp: Option<&str>) -> Result<String>;
    async fn delete_entry(&self, video_id: &str, delete_files: bool) -> Result<String>;
    async fn move_entry(&self, video_id: &str, dest: &str) -> Result<String>;
    async fn run_maintenance(&self, operation: &str, payload: Value) -> Result<String>;
    async fn answer_prompt(&self, answer: &str) -> Result<()>;
    async fn cancel_active(&self) -> Result<()>;
    fn backend_label(&self) -> &str;
}
