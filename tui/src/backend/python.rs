use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use anyhow::{anyhow, Context, Result};
use async_trait::async_trait;
use reqwest::Client;
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::Mutex;

use super::{
    BackendClient, BackupEntry, DeletedItem, DoctorInfo, DownloadRequest, HistoryItem,
    RedownloadRequest, TaskStatus, TaskSummary,
};

pub struct PythonBackend {
    base_url: String,
    client: Client,
    child: Mutex<Option<Child>>,
    label: String,
}

impl PythonBackend {
    pub fn connect(base_url: impl Into<String>) -> Result<Self> {
        let url = base_url.into().trim_end_matches('/').to_string();
        let client = Client::builder()
            .timeout(Duration::from_secs(30))
            .build()
            .context("Failed to build HTTP client")?;
        Ok(Self {
            label: format!("python ({url})"),
            base_url: url,
            client,
            child: Mutex::new(None),
        })
    }

    pub async fn spawn(script_path: &Path, python_bin: &str) -> Result<Self> {
        let mut cmd = Command::new(python_bin);
        cmd.arg(script_path)
            .args(["--web", "--no-browser", "--port", "0"])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true);

        let mut child = cmd
            .spawn()
            .with_context(|| format!("Failed to spawn Python backend: {}", script_path.display()))?;

        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| anyhow!("Python backend did not expose stdout"))?;

        let mut reader = BufReader::new(stdout).lines();
        let base_url = tokio::time::timeout(Duration::from_secs(15), async {
            while let Some(line) = reader.next_line().await? {
                if let Some(pos) = line.find("http://127.0.0.1:") {
                    let url = line[pos..].trim().to_string();
                    return Ok::<String, anyhow::Error>(url);
                }
            }
            Err(anyhow!("Python backend exited before reporting its HTTP URL"))
        })
        .await
        .context("Timed out waiting for Python backend HTTP server")??;

        // Drain remaining stdout so the Python process never blocks on a full pipe.
        tokio::spawn(async move {
            while let Ok(Some(_)) = reader.next_line().await {}
        });

        let client = Client::builder()
            .timeout(Duration::from_secs(30))
            .build()
            .context("Failed to build HTTP client")?;

        Ok(Self {
            label: format!("python ({base_url})"),
            base_url,
            client,
            child: Mutex::new(Some(child)),
        })
    }

    pub async fn shutdown(&self) {
        if let Some(mut child) = self.child.lock().await.take() {
            let _ = child.kill().await;
            let _ = child.wait().await;
        }
    }

    async fn get_json<T: serde::de::DeserializeOwned>(&self, path: &str) -> Result<T> {
        let url = format!("{}{}", self.base_url, path);
        let resp = self.client.get(&url).send().await?;
        let status = resp.status();
        let body = resp.text().await?;
        if !status.is_success() {
            return Err(anyhow!("GET {path} failed ({status}): {body}"));
        }
        serde_json::from_str(&body).with_context(|| format!("Invalid JSON from GET {path}"))
    }

    async fn post_json(&self, path: &str, payload: Value) -> Result<Value> {
        let url = format!("{}{}", self.base_url, path);
        let resp = self.client.post(&url).json(&payload).send().await?;
        let status = resp.status();
        let body = resp.text().await?;
        let parsed: Value = serde_json::from_str(&body).unwrap_or_else(|_| json!({ "raw": body }));
        if !status.is_success() {
            let msg = parsed
                .get("error")
                .and_then(|v| v.as_str())
                .unwrap_or(&body);
            return Err(anyhow!("{msg}"));
        }
        Ok(parsed)
    }
}

pub fn find_python_script(explicit: Option<&Path>) -> Result<PathBuf> {
    if let Some(p) = explicit {
        if p.is_file() {
            return Ok(p.to_path_buf());
        }
        return Err(anyhow!("Script not found: {}", p.display()));
    }
    let cwd = std::env::current_dir()?;
    let candidates = [
        cwd.join("Songs.Downloader.Youtube.py"),
        cwd.join("../Songs.Downloader.Youtube.py"),
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../Songs.Downloader.Youtube.py"),
    ];
    for c in candidates {
        if c.is_file() {
            return Ok(c.canonicalize().unwrap_or(c));
        }
    }
    Err(anyhow!(
        "Could not locate Songs.Downloader.Youtube.py; pass --script <path>"
    ))
}

#[async_trait]
impl BackendClient for PythonBackend {
    async fn fetch_history(&self) -> Result<Vec<HistoryItem>> {
        self.get_json("/api/history").await
    }

    async fn fetch_deleted(&self) -> Result<Vec<DeletedItem>> {
        self.get_json("/api/deleted").await
    }

    async fn fetch_doctor(&self) -> Result<DoctorInfo> {
        self.get_json("/api/doctor").await
    }

    async fn fetch_status(&self) -> Result<TaskStatus> {
        self.get_json("/api/status").await
    }

    async fn fetch_task_history(&self) -> Result<Vec<TaskSummary>> {
        self.get_json("/api/task-history").await
    }

    async fn fetch_backups(&self) -> Result<Vec<BackupEntry>> {
        self.get_json("/api/backups").await
    }

    async fn preview_info(&self, url: &str, playlist: bool) -> Result<Value> {
        self.post_json("/api/info", json!({ "url": url, "playlist": playlist }))
            .await
    }

    async fn start_download(&self, req: DownloadRequest) -> Result<String> {
        let res = self.post_json("/api/download", serde_json::to_value(req)?).await?;
        Ok(res
            .get("message")
            .and_then(|v| v.as_str())
            .unwrap_or("Download started")
            .to_string())
    }

    async fn start_redownload(&self, req: RedownloadRequest) -> Result<String> {
        let res = self.post_json("/api/redownload", serde_json::to_value(req)?).await?;
        Ok(res
            .get("message")
            .and_then(|v| v.as_str())
            .unwrap_or("Redownload started")
            .to_string())
    }

    async fn start_subtitles(&self, video_id: &str, language: &str) -> Result<String> {
        let res = self
            .post_json(
                "/api/subtitles",
                json!({ "video_id": video_id, "language": language }),
            )
            .await?;
        Ok(res
            .get("message")
            .and_then(|v| v.as_str())
            .unwrap_or("Subtitle download started")
            .to_string())
    }

    async fn start_artwork(&self, video_id: &str, timestamp: Option<&str>) -> Result<String> {
        let res = self
            .post_json(
                "/api/artwork",
                json!({ "video_id": video_id, "timestamp": timestamp }),
            )
            .await?;
        Ok(res
            .get("message")
            .and_then(|v| v.as_str())
            .unwrap_or("Artwork refresh started")
            .to_string())
    }

    async fn delete_entry(&self, video_id: &str, delete_files: bool) -> Result<String> {
        let res = self
            .post_json(
                "/api/delete",
                json!({ "video_id": video_id, "delete_files": delete_files }),
            )
            .await?;
        Ok(res
            .get("message")
            .and_then(|v| v.as_str())
            .unwrap_or("Delete started")
            .to_string())
    }

    async fn run_maintenance(&self, operation: &str, mut payload: Value) -> Result<String> {
        if let Some(obj) = payload.as_object_mut() {
            obj.insert("operation".to_string(), json!(operation));
        }
        let res = self.post_json("/api/maintenance", payload).await?;
        Ok(res
            .get("message")
            .and_then(|v| v.as_str())
            .unwrap_or("Maintenance task started")
            .to_string())
    }

    async fn answer_prompt(&self, answer: &str) -> Result<()> {
        self.post_json("/api/answer", json!({ "answer": answer }))
            .await?;
        Ok(())
    }

    async fn cancel_active(&self) -> Result<()> {
        self.post_json("/api/cancel", json!({})).await?;
        Ok(())
    }

    fn backend_label(&self) -> &str {
        &self.label
    }
}
