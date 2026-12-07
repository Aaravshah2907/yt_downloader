use std::sync::Arc;

use anyhow::Result;
use async_trait::async_trait;
use serde_json::Value;

use super::logger::TuiLogger;
use super::native::NativeRustBackend;
use super::python::PythonBackend;
use super::{
    BackendClient, BackupEntry, DeletedItem, DoctorInfo, DownloadRequest, HistoryItem,
    RedownloadRequest, TaskStatus, TaskSummary,
};

pub struct HybridBackend {
    native: NativeRustBackend,
    python: Arc<PythonBackend>,
    logger: Arc<TuiLogger>,
    label: String,
}

impl HybridBackend {
    pub fn new(
        native: NativeRustBackend,
        python: Arc<PythonBackend>,
        logger: Arc<TuiLogger>,
    ) -> Self {
        let label = format!("hybrid (rust+{})", python.backend_label());
        Self {
            native,
            python,
            logger,
            label,
        }
    }
}

#[async_trait]
impl BackendClient for HybridBackend {
    async fn fetch_history(&self) -> Result<Vec<HistoryItem>> {
        self.native.fetch_history().await
    }

    async fn fetch_deleted(&self) -> Result<Vec<DeletedItem>> {
        self.native.fetch_deleted().await
    }

    async fn fetch_doctor(&self) -> Result<DoctorInfo> {
        self.native.fetch_doctor().await
    }

    async fn fetch_backups(&self) -> Result<Vec<BackupEntry>> {
        self.native.fetch_backups().await
    }

    async fn fetch_status(&self) -> Result<TaskStatus> {
        self.python.fetch_status().await
    }

    async fn fetch_task_history(&self) -> Result<Vec<TaskSummary>> {
        self.python.fetch_task_history().await
    }

    async fn preview_info(&self, url: &str, playlist: bool) -> Result<Value> {
        self.python.preview_info(url, playlist).await
    }

    async fn start_download(&self, req: DownloadRequest) -> Result<String> {
        self.python.start_download(req).await
    }

    async fn start_redownload(&self, req: RedownloadRequest) -> Result<String> {
        self.python.start_redownload(req).await
    }

    async fn start_subtitles(&self, video_id: &str, language: &str) -> Result<String> {
        self.python.start_subtitles(video_id, language).await
    }

    async fn start_artwork(&self, video_id: &str, timestamp: Option<&str>) -> Result<String> {
        self.python.start_artwork(video_id, timestamp).await
    }

    async fn delete_entry(&self, video_id: &str, delete_files: bool) -> Result<String> {
        self.python.delete_entry(video_id, delete_files).await
    }

    async fn run_maintenance(&self, operation: &str, payload: Value) -> Result<String> {
        let dry_run = payload
            .get("dry_run")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let res = match operation {
            "repair" => self.native.run_repair(dry_run).await,
            "prune" => {
                let min_kb = payload.get("prune_min_kb").and_then(|v| v.as_u64());
                self.native.run_prune(min_kb, dry_run).await
            }
            "backfill" => self.native.run_backfill(dry_run).await,
            "lyrics" => self.native.run_sync_lyrics(dry_run, self.logger.clone()).await,
            "optimize" => self.native.run_optimize(dry_run, self.logger.clone()).await,
            "review" => self.native.run_maintenance("review", payload).await,
            "backfill-covers" => self.native.run_maintenance("backfill-covers", payload).await,
            "track-untracked" => self.native.run_maintenance("track-untracked", payload).await,
            "redownload-all" => self.native.run_maintenance("redownload-all", payload).await,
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
                self.native.run_edit(video_id, tags, dry_run).await
            }
            _ => self.python.run_maintenance(operation, payload).await,
        };
        match &res {
            Ok(msg) => self.logger.log_out(&format!("maint:{operation}"), msg),
            Err(err) => self.logger.log_err(&format!("maint:{operation}"), &err.to_string()),
        }
        res
    }

    async fn answer_prompt(&self, answer: &str) -> Result<()> {
        self.python.answer_prompt(answer).await
    }

    async fn cancel_active(&self) -> Result<()> {
        self.python.cancel_active().await
    }

    fn backend_label(&self) -> &str {
        &self.label
    }
}
