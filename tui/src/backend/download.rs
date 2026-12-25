use std::fs;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;

use anyhow::{anyhow, Context, Result};
use chrono::Utc;
use lofty::config::WriteOptions;
use lofty::file::{AudioFile, TaggedFileExt};
use lofty::picture::{MimeType, Picture, PictureType};
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;
use tokio::sync::Mutex;

use super::backup::{atomic_write_json, create_timestamped_backup, restore_backups};
use super::logger::TuiLogger;
use super::ops::refresh_mpd_database;
use super::ops::send_alert_notification;
use super::{DownloadRequest, RedownloadRequest, TaskStatus, TaskSummary};

#[derive(Clone)]
pub struct NativeJobState {
    pub status: Arc<Mutex<TaskStatus>>,
    pub history: Arc<Mutex<Vec<TaskSummary>>>,
    pub active_pid: Arc<Mutex<Option<u32>>>,
    pub cancelled: Arc<Mutex<bool>>,
}

impl Default for NativeJobState {
    fn default() -> Self {
        Self {
            status: Arc::new(Mutex::new(TaskStatus::default())),
            history: Arc::new(Mutex::new(Vec::new())),
            active_pid: Arc::new(Mutex::new(None)),
            cancelled: Arc::new(Mutex::new(false)),
        }
    }
}

const SQUARE_PAD_FILTER: &str =
    "scale=600:600:force_original_aspect_ratio=decrease,pad=600:600:(ow-iw)/2:(oh-ih)/2:black";

pub fn parse_ytdlp_percent(line: &str) -> Option<f64> {
    let idx = line.find('%')?;
    let prefix = line[..idx].trim_end();
    let token = prefix.split_whitespace().last()?;
    token.parse::<f64>().ok().filter(|v| (0.0..=100.0).contains(v))
}

fn is_bot_or_no_formats_error(stderr: &str) -> bool {
    let lower = stderr.to_ascii_lowercase();
    lower.contains("sign in to confirm")
        || lower.contains("not a bot")
        || lower.contains("no video formats")
        || lower.contains("requested format is not available")
}

fn has_real_metadata(val: &Value) -> bool {
    if val.get("_type").and_then(|v| v.as_str()) == Some("playlist") {
        return val
            .get("entries")
            .and_then(|v| v.as_array())
            .is_some_and(|e| !e.is_empty());
    }
    val.get("uploader")
        .and_then(|v| v.as_str())
        .is_some_and(|s| !s.trim().is_empty())
        || val.get("duration").is_some_and(|v| !v.is_null())
}

pub fn append_ytdlp_auth_and_env_args(
    args: &mut Vec<String>,
    env_path: &Path,
    po_token_override: Option<&str>,
) {
    let env_po = crate::config::load_shared_env_key(env_path, "YT_PO_TOKEN");
    let effective_po = po_token_override
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| {
            let t = env_po.trim();
            if t.is_empty() { None } else { Some(t) }
        });
    if let Some(tok) = effective_po {
        args.extend([
            "--extractor-args".to_string(),
            format!("youtube:po_token={tok}"),
        ]);
    }
    let cookies_browser = crate::config::load_shared_env_key(env_path, "YT_COOKIES_FROM_BROWSER");
    if !cookies_browser.trim().is_empty() {
        args.extend([
            "--cookies-from-browser".to_string(),
            cookies_browser.trim().to_string(),
        ]);
    }
    let cookies_file = crate::config::load_shared_env_key(env_path, "YT_COOKIES_FILE");
    if !cookies_file.trim().is_empty() {
        args.extend(["--cookies".to_string(), cookies_file.trim().to_string()]);
    }
    let rc = crate::config::load_shared_env_key(env_path, "YT_YTDLP_REMOTE_COMPONENTS");
    let extra = crate::config::load_shared_env_key(env_path, "YT_YTDLP_EXTRA_ARGS");
    append_ytdlp_env_args(args, &rc, &extra);
}

pub fn build_preview_info_args(
    url: &str,
    playlist: bool,
    env_path: &Path,
    ignore_no_formats: bool,
) -> Vec<String> {
    let mut args = vec![
        "--dump-single-json".to_string(),
        "--skip-download".to_string(),
        "--no-warnings".to_string(),
        if playlist {
            "--flat-playlist".to_string()
        } else {
            "--no-playlist".to_string()
        },
    ];
    if ignore_no_formats {
        args.push("--ignore-no-formats-error".to_string());
    }
    append_ytdlp_auth_and_env_args(&mut args, env_path, None);
    args.push(url.to_string());
    args
}

const COOKIES_MAX_AGE_SECS: u64 = 15 * 24 * 60 * 60;

fn is_cookies_file_stale(path: &Path, max_age_secs: u64) -> bool {
    let Ok(meta) = fs::metadata(path) else {
        return true;
    };
    let Ok(modified) = meta.modified() else {
        return true;
    };
    match std::time::SystemTime::now().duration_since(modified) {
        Ok(age) => age.as_secs() >= max_age_secs,
        Err(_) => false,
    }
}

fn resolve_cookies_refresh_target(env_path: &Path) -> Option<(PathBuf, String)> {
    let raw = crate::config::load_shared_env_key(env_path, "YT_COOKIES_FILE");
    let trimmed = raw.trim();
    let cookies_path = if trimmed.is_empty() {
        crate::config::default_data_dir().join("cookies.txt")
    } else {
        expand_tilde(trimmed)
    };
    let refresh_browser = crate::config::load_shared_env_key(env_path, "YT_COOKIES_REFRESH_BROWSER");
    let fallback_browser = crate::config::load_shared_env_key(env_path, "YT_COOKIES_FROM_BROWSER");
    let browser = if !refresh_browser.trim().is_empty() {
        refresh_browser.trim().to_string()
    } else if !fallback_browser.trim().is_empty() {
        fallback_browser.trim().to_string()
    } else if cfg!(target_os = "macos") {
        "safari".to_string()
    } else {
        return None;
    };
    Some((cookies_path, browser))
}

async fn pull_cookies_from_browser(
    cookies_path: &Path,
    browser: &str,
    logger: &TuiLogger,
) -> Result<()> {
    if let Some(parent) = cookies_path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp_path = PathBuf::from(format!("{}.tmp", cookies_path.display()));
    let _ = fs::remove_file(&tmp_path);

    logger.log_out(
        "yt-dlp:cookies",
        &format!("Pulling cookies from {browser} into {}...", cookies_path.display()),
    );
    let out = Command::new("yt-dlp")
        .args([
            "--cookies-from-browser",
            browser,
            "--cookies",
            &tmp_path.display().to_string(),
            "--skip-download",
            "--no-warnings",
            "--no-playlist",
            "https://www.youtube.com/watch?v=dQw4w9WgXcQ",
        ])
        .output()
        .await
        .context("Failed to spawn yt-dlp for cookie refresh")?;

    if out.status.success() && fs::metadata(&tmp_path).is_ok_and(|m| m.len() > 0) {
        fs::rename(&tmp_path, cookies_path)?;
        logger.log_out(
            "yt-dlp:cookies",
            &format!("Refreshed cookies file from {browser}."),
        );
        Ok(())
    } else {
        let _ = fs::remove_file(&tmp_path);
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        Err(anyhow!("Cookie pull from {browser} failed: {err}"))
    }
}

pub async fn refresh_cookies_now(
    env_path: &Path,
    dry_run: bool,
    logger: &TuiLogger,
) -> Result<String> {
    let Some((cookies_path, browser)) = resolve_cookies_refresh_target(env_path) else {
        return Err(anyhow!(
            "Set YT_COOKIES_REFRESH_BROWSER or YT_COOKIES_FROM_BROWSER in env first."
        ));
    };
    if dry_run {
        return Ok(format!(
            "[dry-run] Would pull YouTube cookies from {browser} into {}.",
            cookies_path.display()
        ));
    }
    pull_cookies_from_browser(&cookies_path, &browser, logger).await?;
    Ok(format!(
        "Refreshed cookies from {browser} into {}.",
        cookies_path.display()
    ))
}

async fn refresh_cookies_file_if_stale(env_path: &Path, logger: &TuiLogger) {
    let raw = crate::config::load_shared_env_key(env_path, "YT_COOKIES_FILE");
    if raw.trim().is_empty() {
        return;
    }
    let Some((cookies_path, browser)) = resolve_cookies_refresh_target(env_path) else {
        return;
    };
    if !is_cookies_file_stale(&cookies_path, COOKIES_MAX_AGE_SECS) {
        return;
    }
    if let Err(e) = pull_cookies_from_browser(&cookies_path, &browser, logger).await {
        logger.log_err(
            "yt-dlp:cookies",
            &format!("{e} (keeping existing file)"),
        );
    }
}

pub async fn preview_info(url: &str, playlist: bool, logger: &TuiLogger) -> Result<Value> {
    let env_path = crate::config::default_env_path();
    refresh_cookies_file_if_stale(&env_path, logger).await;
    let args = build_preview_info_args(url, playlist, &env_path, false);

    logger.log_out("yt-dlp:info", &format!("Fetching info for {url}"));
    let out = Command::new("yt-dlp")
        .args(&args)
        .output()
        .await
        .context("Failed to execute yt-dlp")?;
    if out.status.success() {
        let parsed: Value = serde_json::from_slice(&out.stdout)
            .context("Invalid JSON returned by yt-dlp --dump-single-json")?;
        return Ok(parsed);
    }

    let err = String::from_utf8_lossy(&out.stderr).to_string();
    // Retry with --ignore-no-formats-error so metadata-only --info still works when YouTube gates formats behind bot checks.
    if is_bot_or_no_formats_error(&err) {
        let fallback_args = build_preview_info_args(url, playlist, &env_path, true);
        if let Ok(fb_out) = Command::new("yt-dlp").args(&fallback_args).output().await {
            if fb_out.status.success() {
                if let Ok(parsed) = serde_json::from_slice::<Value>(&fb_out.stdout) {
                    if has_real_metadata(&parsed) {
                        logger.log_out(
                            "yt-dlp:info",
                            "Fetched metadata with --ignore-no-formats-error (formats unavailable without cookies/PO token)",
                        );
                        return Ok(parsed);
                    }
                }
            }
        }
    }

    logger.log_err("yt-dlp:info", &err);
    Err(anyhow!("yt-dlp --dump-single-json failed: {err}"))
}

pub fn build_ytdlp_args(
    req: &DownloadRequest,
    audio_dir: &Path,
    video_dir: &Path,
) -> Vec<String> {
    build_ytdlp_args_ex(req, audio_dir, video_dir, false)
}

pub fn build_ytdlp_args_ex(
    req: &DownloadRequest,
    audio_dir: &Path,
    video_dir: &Path,
    force_overwrites: bool,
) -> Vec<String> {
    let mut args = vec![
        "--newline".to_string(),
        "--progress".to_string(),
        "--no-quiet".to_string(),
        "--no-warnings".to_string(),
        "--ignore-config".to_string(),
    ];
    if force_overwrites {
        args.push("--force-overwrites".to_string());
    }
    if !req.playlist && !req.channel {
        args.push("--no-playlist".to_string());
    }
    let base_dir = req
        .output_dir
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(expand_tilde)
        .unwrap_or_else(|| {
            if req.media_type == "video" {
                video_dir.to_path_buf()
            } else {
                audio_dir.to_path_buf()
            }
        });
    let tmpl = if req.playlist || req.channel {
        base_dir
            .join("%(playlist_title,uploader)s/%(playlist_index|)s%(title)s.%(ext)s")
            .display()
            .to_string()
    } else {
        base_dir.join("%(title)s.%(ext)s").display().to_string()
    };
    args.extend(["-o".to_string(), tmpl]);

    if req.media_type == "video" {
        let height = req.quality.trim_end_matches('p');
        let fmt = if height.chars().all(|c| c.is_ascii_digit()) && !height.is_empty() {
            format!("bestvideo[height<={height}]+bestaudio/best[height<={height}]/best")
        } else {
            "bestvideo+bestaudio/best".to_string()
        };
        let container = match req.codec.trim() {
            "mkv" => "mkv",
            "webm" => "webm",
            _ => "mp4",
        };
        args.extend([
            "-f".to_string(),
            fmt,
            "--merge-output-format".to_string(),
            container.to_string(),
            "--write-subs".to_string(),
            "--sub-langs".to_string(),
            "en".to_string(),
        ]);
    } else {
        let q = req.quality.trim_end_matches('k');
        let codec = if req.codec.is_empty() { "opus" } else { &req.codec };
        args.extend([
            "-x".to_string(),
            "--audio-format".to_string(),
            codec.to_string(),
            "--audio-quality".to_string(),
            if q.is_empty() { "0" } else { q }.to_string(),
            "--write-thumbnail".to_string(),
            "--convert-thumbnails".to_string(),
            "jpg".to_string(),
            "--embed-metadata".to_string(),
        ]);
    }
    let env_path = crate::config::default_env_path();
    append_ytdlp_auth_and_env_args(&mut args, &env_path, req.po_token.as_deref());
    if req.sponsorblock {
        let cats = crate::config::load_shared_env_key(
            &env_path,
            crate::config::ENV_SPONSORBLOCK_KEY,
        );
        let resolved = if cats.trim().is_empty() {
            crate::config::DEFAULT_SPONSORBLOCK_CATEGORIES
        } else {
            cats.trim()
        };
        args.push("--sponsorblock-remove".to_string());
        args.push(resolved.to_string());
    }
    args.extend([
        "--print".to_string(),
        "after_move:PYYTDL_RECORD:%(id)s\t%(title)s\t%(webpage_url)s\t%(filepath)s".to_string(),
    ]);
    args.push(req.url.clone());
    args
}

pub fn split_shell_words(raw: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    for ch in raw.chars() {
        match quote {
            Some(q) if ch == q => quote = None,
            Some(_) => cur.push(ch),
            None if ch == '\'' || ch == '"' => quote = Some(ch),
            None if ch.is_whitespace() => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
            None => cur.push(ch),
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

pub fn append_ytdlp_env_args(args: &mut Vec<String>, remote_components: &str, extra_args: &str) {
    let rc = remote_components.trim();
    if !rc.is_empty() {
        args.push("--remote-components".to_string());
        args.push(rc.to_string());
    }
    args.extend(split_shell_words(extra_args));
}

pub async fn run_download_job(
    req: DownloadRequest,
    audio_dir: PathBuf,
    video_dir: PathBuf,
    archive_json: PathBuf,
    state: NativeJobState,
    logger: Arc<TuiLogger>,
) {
    run_download_job_ex(req, audio_dir, video_dir, archive_json, false, state, logger).await;
}

pub async fn run_download_job_ex(
    req: DownloadRequest,
    audio_dir: PathBuf,
    video_dir: PathBuf,
    archive_json: PathBuf,
    force_overwrites: bool,
    state: NativeJobState,
    logger: Arc<TuiLogger>,
) {
    let task_id = format!("rust-dl-{}", Utc::now().timestamp());
    let started_at = Utc::now().to_rfc3339();
    {
        let mut st = state.status.lock().await;
        *st = TaskStatus {
            active: true,
            status: Some("downloading".to_string()),
            title: Some(req.url.clone()),
            percent: Some(0.0),
            message: Some("Starting yt-dlp...".to_string()),
            can_cancel: Some(true),
            output: Some(String::new()),
            ..Default::default()
        };
        *state.cancelled.lock().await = false;
    }

    if req.dry_run {
        refresh_cookies_file_if_stale(&crate::config::default_env_path(), &logger).await;
    let args = build_ytdlp_args_ex(&req, &audio_dir, &video_dir, force_overwrites);
        let msg = format!("[dry-run] Would run: yt-dlp {}", args.join(" "));
        logger.log_out("yt-dlp:dry-run", &msg);
        let mut st = state.status.lock().await;
        st.active = false;
        st.percent = Some(100.0);
        st.status = Some("complete".to_string());
        st.message = Some("Dry-run complete".to_string());
        st.output = Some(msg);
        return;
    }

    refresh_cookies_file_if_stale(&crate::config::default_env_path(), &logger).await;
    let args = build_ytdlp_args_ex(&req, &audio_dir, &video_dir, force_overwrites);
    logger.log_out("yt-dlp:start", &format!("yt-dlp {}", args.join(" ")));

    let mut cmd = Command::new("yt-dlp");
    cmd.args(&args)
        .env("PYTHONUNBUFFERED", "1")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);

    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            logger.log_err("yt-dlp", &format!("Spawn failed: {e}"));
            let mut st = state.status.lock().await;
            st.active = false;
            st.status = Some("error".to_string());
            st.error = Some(format!("Failed to spawn yt-dlp: {e}"));
            return;
        }
    };

    *state.active_pid.lock().await = child.id();
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();

    if let Some(err_pipe) = stderr {
        let log_err = logger.clone();
        let st_err = state.status.clone();
        tokio::spawn(async move {
            let mut lines = BufReader::new(err_pipe).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                log_err.log_err("yt-dlp", &line);
                let mut st = st_err.lock().await;
                let buf = st.output.get_or_insert_with(String::new);
                buf.push_str(&line);
                buf.push('\n');
            }
        });
    }

    if let Some(out_pipe) = stdout {
        let mut lines = BufReader::new(out_pipe).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            if let Some(rec) = line.strip_prefix("PYYTDL_RECORD:") {
                let parts: Vec<&str> = rec.splitn(4, '\t').collect();
                if parts.len() == 4 {
                    if req.media_type != "video" {
                        embed_downloaded_thumbnail(Path::new(parts[3]), &logger);
                    }
                    let _ = record_downloaded_entry(
                        &archive_json,
                        parts[0],
                        parts[1],
                        parts[2],
                        parts[3],
                        &req.media_type,
                    );
                }
                continue;
            }
            logger.log_out("yt-dlp", &line);
            let mut st = state.status.lock().await;
            if let Some(pct) = parse_ytdlp_percent(&line) {
                st.percent = Some(pct);
            }
            st.message = Some(line.clone());
            let buf = st.output.get_or_insert_with(String::new);
            buf.push_str(&line);
            buf.push('\n');
        }
    }

    let exit = child.wait().await;
    *state.active_pid.lock().await = None;
    let was_cancelled = *state.cancelled.lock().await;

    let final_status = match exit {
        Ok(s) if s.success() && !was_cancelled => "complete",
        _ if was_cancelled => "cancelled",
        _ => "error",
    };

    {
        let mut st = state.status.lock().await;
        st.active = false;
        st.status = Some(final_status.to_string());
        if final_status == "complete" {
            st.percent = Some(100.0);
            st.message = Some("Download complete".to_string());
            send_alert_notification(&format!("ruytdl Downloaded: {}", req.url), req.no_alerts);
        } else if final_status == "cancelled" {
            st.message = Some("Download cancelled".to_string());
        } else {
            st.error = Some("yt-dlp exited with non-zero status".to_string());
            send_alert_notification(&format!("ruytdl Failed: {}", req.url), req.no_alerts);
        }
    }

    state.history.lock().await.insert(
        0,
        TaskSummary {
            id: task_id,
            operation: Some("download".to_string()),
            status: Some(final_status.to_string()),
            started_at: Some(started_at),
            finished_at: Some(Utc::now().to_rfc3339()),
        },
    );
}

pub fn resolve_entry_id(
    archive_json: &Path,
    id: Option<&str>,
    url: Option<&str>,
    path: Option<&str>,
) -> Result<String> {
    if let Some(vid) = id.filter(|s| !s.trim().is_empty()) {
        return Ok(vid.trim().to_string());
    }
    if !archive_json.is_file() {
        return Err(anyhow!("Archive not found: {}", archive_json.display()));
    }
    let raw = fs::read_to_string(archive_json)?;
    let doc: Value = serde_json::from_str(&raw)?;
    let entries = doc
        .get("entries")
        .and_then(|v| v.as_object())
        .ok_or_else(|| anyhow!("Invalid entries object"))?;

    if let Some(u) = url.filter(|s| !s.trim().is_empty()) {
        let needle = u.trim();
        for (vid, entry) in entries {
            if entry.get("webpage_url").and_then(|v| v.as_str()) == Some(needle) {
                return Ok(vid.clone());
            }
        }
        return Err(anyhow!("No tracked entry matching URL: {needle}"));
    }
    if let Some(p) = path.filter(|s| !s.trim().is_empty()) {
        let target = PathBuf::from(p)
            .canonicalize()
            .unwrap_or_else(|_| PathBuf::from(p));
        for (vid, entry) in entries {
            if let Some(pf) = entry.get("primary_file").and_then(|v| v.as_str()) {
                let cand = PathBuf::from(pf)
                    .canonicalize()
                    .unwrap_or_else(|_| PathBuf::from(pf));
                if cand == target {
                    return Ok(vid.clone());
                }
            }
        }
        return Err(anyhow!("No tracked entry matching path: {p}"));
    }
    Err(anyhow!("Provide --id, --url, or --path"))
}

pub fn delete_entry(
    archive_json: &Path,
    deleted_json: &Path,
    video_id: &str,
    delete_files: bool,
) -> Result<String> {
    if !archive_json.is_file() {
        return Err(anyhow!("Archive not found: {}", archive_json.display()));
    }
    let raw = fs::read_to_string(archive_json)?;
    let mut doc: Value = serde_json::from_str(&raw)?;
    let entries = doc
        .get_mut("entries")
        .and_then(|v| v.as_object_mut())
        .ok_or_else(|| anyhow!("Invalid entries object"))?;
    let entry = entries
        .remove(video_id)
        .ok_or_else(|| anyhow!("Unknown video_id: {video_id}"))?;

    let mut backups = Vec::new();
    if let Some(bak) = create_timestamped_backup(archive_json, Some("delete"))? {
        backups.push((archive_json.to_path_buf(), bak));
    }
    if deleted_json.is_file() {
        if let Some(bak) = create_timestamped_backup(deleted_json, Some("delete"))? {
            backups.push((deleted_json.to_path_buf(), bak));
        }
    }

    let mut deleted_doc: Value = if deleted_json.is_file() {
        serde_json::from_str(&fs::read_to_string(deleted_json)?)
            .unwrap_or_else(|_| json!({ "entries": [] }))
    } else {
        json!({ "entries": [] })
    };
    if let Some(arr) = deleted_doc.get_mut("entries").and_then(|v| v.as_array_mut()) {
        arr.push(json!({
            "video_id": video_id,
            "deleted_at": Utc::now().to_rfc3339(),
            "reason": "tui_delete",
            "entry": entry,
            "files_deleted": [],
            "shared_files": []
        }));
    }

    if let Err(err) = atomic_write_json(deleted_json, &deleted_doc)
        .and_then(|_| atomic_write_json(archive_json, &doc))
    {
        restore_backups(&backups);
        return Err(err);
    }

    let mut files_removed = 0usize;
    if delete_files {
        if let Some(pf) = entry.get("primary_file").and_then(|v| v.as_str()) {
            let p = PathBuf::from(pf);
            if p.is_file() && fs::remove_file(&p).is_ok() {
                files_removed += 1;
            }
        }
    }
    refresh_mpd_database();

    Ok(format!(
        "Removed {video_id} from history (files_removed={files_removed})."
    ))
}

pub async fn redownload_entry(
    archive_json: &Path,
    req: RedownloadRequest,
    audio_dir: PathBuf,
    video_dir: PathBuf,
    state: NativeJobState,
    logger: Arc<TuiLogger>,
) -> Result<String> {
    let raw = fs::read_to_string(archive_json)?;
    let doc: Value = serde_json::from_str(&raw)?;
    let entry = doc
        .get("entries")
        .and_then(|v| v.get(&req.video_id))
        .ok_or_else(|| anyhow!("Unknown video_id: {}", req.video_id))?;
    let url = entry
        .get("webpage_url")
        .and_then(|v| v.as_str())
        .ok_or_else(|| anyhow!("No webpage_url recorded for {}", req.video_id))?
        .to_string();
    let media_kind = entry
        .get("media_kind")
        .and_then(|v| v.as_str())
        .unwrap_or("audio")
        .to_string();

    if let Some(pf) = entry.get("primary_file").and_then(|v| v.as_str()) {
        let _ = create_timestamped_backup(Path::new(pf), Some("redownload"))?;
    }

    let dl_req = DownloadRequest {
        url,
        media_type: media_kind.clone(),
        playlist: false,
        channel: false,
        codec: req.codec.unwrap_or_else(|| "opus".to_string()),
        quality: req
            .quality
            .unwrap_or_else(|| if media_kind == "video" { "1080p" } else { "320k" }.to_string()),
        compact: true,
        output_dir: None,
        po_token: None,
        auto_po_token: false,
        no_musicbrainz: false,
        no_alerts: false,
        sponsorblock: false,
        dry_run: req.dry_run,
    };

    let archive_buf = archive_json.to_path_buf();
    tokio::spawn(async move {
        run_download_job_ex(
            dl_req,
            audio_dir,
            video_dir,
            archive_buf,
            true,
            state,
            logger,
        )
        .await;
    });
    Ok(format!("Redownload started for {}", req.video_id))
}

pub async fn download_subtitles(
    archive_json: &Path,
    video_id: &str,
    language: &str,
    logger: Arc<TuiLogger>,
) -> Result<String> {
    let raw = fs::read_to_string(archive_json)?;
    let doc: Value = serde_json::from_str(&raw)?;
    let entry = doc
        .get("entries")
        .and_then(|v| v.get(video_id))
        .ok_or_else(|| anyhow!("Unknown video_id: {video_id}"))?;
    let url = entry
        .get("webpage_url")
        .and_then(|v| v.as_str())
        .ok_or_else(|| anyhow!("No webpage_url for {video_id}"))?;
    let pf = entry
        .get("primary_file")
        .and_then(|v| v.as_str())
        .ok_or_else(|| anyhow!("No primary_file for {video_id}"))?;
    let media_path = PathBuf::from(pf);
    let sub_dir = media_path
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join("Subtitles");
    fs::create_dir_all(&sub_dir)?;

    let stem = media_path
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| video_id.to_string());
    if let Ok(rd) = fs::read_dir(&sub_dir) {
        for f in rd.flatten() {
            let name = f.file_name().to_string_lossy().to_string();
            if name.starts_with(&format!("{stem}.")) {
                let _ = create_timestamped_backup(&f.path(), Some("download-subs"))?;
            }
        }
    }

    let out = Command::new("yt-dlp")
        .args([
            "--skip-download",
            "--write-subs",
            "--write-auto-subs",
            "--sub-langs",
            language,
            "-o",
        ])
        .arg(sub_dir.join(format!("{stem}.%(ext)s")))
        .arg(url)
        .output()
        .await?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr).to_string();
        logger.log_err("subtitles", &err);
        return Err(anyhow!("Subtitle download failed: {err}"));
    }
    Ok(format!("Subtitles ({language}) saved in {}", sub_dir.display()))
}

pub async fn refresh_artwork(
    archive_json: &Path,
    video_id: &str,
    timestamp: Option<&str>,
    logger: Arc<TuiLogger>,
) -> Result<String> {
    let raw = fs::read_to_string(archive_json)?;
    let doc: Value = serde_json::from_str(&raw)?;
    let entry = doc
        .get("entries")
        .and_then(|v| v.get(video_id))
        .ok_or_else(|| anyhow!("Unknown video_id: {video_id}"))?;
    let url = entry
        .get("webpage_url")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let media_kind = entry
        .get("media_kind")
        .and_then(|v| v.as_str())
        .unwrap_or("audio");
    let pf = entry
        .get("primary_file")
        .and_then(|v| v.as_str())
        .ok_or_else(|| anyhow!("No primary_file for {video_id}"))?;
    let media_path = PathBuf::from(pf);
    let _ = create_timestamped_backup(&media_path, Some("redownload-cover"))?;

    let tmp_dir = std::env::temp_dir().join(format!("pyytdl_art_{}_{}", std::process::id(), Utc::now().timestamp_nanos_opt().unwrap_or(0)));
    fs::create_dir_all(&tmp_dir)?;
    let cover_jpg = tmp_dir.join("cover.jpg");

    let prep_res: Result<()> = async {
        if let Some(ts) = timestamp.filter(|s| !s.trim().is_empty()) {
            let out = Command::new("ffmpeg")
                .args(["-y", "-ss", ts, "-i"])
                .arg(&media_path)
                .args(["-vframes", "1", "-vf", SQUARE_PAD_FILTER, "-q:v", "2"])
                .arg(&cover_jpg)
                .output()
                .await?;
            if !out.status.success() {
                let err = String::from_utf8_lossy(&out.stderr).to_string();
                logger.log_err("artwork", &err);
                return Err(anyhow!("ffmpeg frame capture failed: {err}"));
            }
        } else {
            let src_url = resolve_cover_target_url(&media_path, url);
            let out = Command::new("yt-dlp")
                .args(["--skip-download", "--write-thumbnail", "--no-warnings", "-o"])
                .arg(tmp_dir.join("thumb.%(ext)s"))
                .arg(&src_url)
                .output()
                .await?;
            if !out.status.success() {
                let err = String::from_utf8_lossy(&out.stderr).to_string();
                logger.log_err("artwork", &err);
                return Err(anyhow!("yt-dlp thumbnail fetch failed: {err}"));
            }
            let raw_thumb = fs::read_dir(&tmp_dir)?
                .flatten()
                .map(|e| e.path())
                .find(|p| p.is_file() && p.file_name().and_then(|n| n.to_str()).map(|n| n.starts_with("thumb.")).unwrap_or(false))
                .ok_or_else(|| anyhow!("yt-dlp did not produce a thumbnail file"))?;
            let crop = Command::new("ffmpeg")
                .args(["-y", "-i"])
                .arg(&raw_thumb)
                .args(["-vf", SQUARE_PAD_FILTER, "-q:v", "2"])
                .arg(&cover_jpg)
                .output()
                .await?;
            if !crop.status.success() {
                let err = String::from_utf8_lossy(&crop.stderr).to_string();
                logger.log_err("artwork", &err);
                return Err(anyhow!("ffmpeg thumbnail crop failed: {err}"));
            }
        }
        Ok(())
    }
    .await;

    if let Err(err) = prep_res {
        let _ = fs::remove_dir_all(&tmp_dir);
        return Err(err);
    }

    let apply_res = if media_kind == "video" {
        let poster = media_path.with_extension("jpg");
        let _ = create_timestamped_backup(&poster, Some("redownload-cover"))?;
        fs::copy(&cover_jpg, &poster)
            .map(|_| format!("Updated video poster at {}", poster.display()))
            .map_err(anyhow::Error::from)
    } else {
        let bytes = fs::read(&cover_jpg)?;
        embed_cover_art_bytes(&media_path, bytes)
            .map(|_| format!("Embedded cover art into {}", media_path.display()))
    };

    let _ = fs::remove_dir_all(&tmp_dir);
    apply_res
}

fn embed_downloaded_thumbnail(media_path: &Path, logger: &TuiLogger) {
    for ext in ["jpg", "jpeg", "webp", "png"] {
        let thumb = media_path.with_extension(ext);
        if !thumb.is_file() {
            continue;
        }
        match fs::read(&thumb) {
            Ok(bytes) => {
                if let Err(e) = embed_cover_art_bytes(media_path, bytes) {
                    logger.log_err(
                        "yt-dlp:cover",
                        &format!("{}: {e}", media_path.display()),
                    );
                }
            }
            Err(e) => logger.log_err("yt-dlp:cover", &format!("{}: {e}", thumb.display())),
        }
        let _ = fs::remove_file(&thumb);
    }
}

pub fn embed_cover_art_bytes(audio_path: &Path, bytes: Vec<u8>) -> Result<()> {
    let pic = Picture::new_unchecked(
        PictureType::CoverFront,
        Some(MimeType::Jpeg),
        None,
        bytes,
    );
    let mut tagged = lofty::read_from_path(audio_path)?;
    if let Some(tag) = tagged.primary_tag_mut() {
        tag.set_picture(0, pic);
    } else {
        return Err(anyhow!("No tag container in {}", audio_path.display()));
    }
    tagged.save_to_path(audio_path, WriteOptions::default())?;
    Ok(())
}

fn resolve_cover_target_url(p: &Path, stored_url: Option<String>) -> String {
    if let Some(u) = stored_url.filter(|s| !s.trim().is_empty()) {
        return u;
    }
    let clean = |s: &str| s.replace(['_', '⧸', '｜'], " ");
    if let Ok(tagged) = lofty::read_from_path(p) {
        use lofty::prelude::Accessor;
        if let Some(tag) = tagged.primary_tag() {
            if let Some(c) = tag.comment() {
                if c.starts_with("http://") || c.starts_with("https://") {
                    return c.to_string();
                }
            }
            let title = tag.title().unwrap_or_default().to_string();
            let artist = tag.artist().unwrap_or_default().to_string();
            if !title.trim().is_empty() {
                return format!("ytsearch1:{} {}", clean(&artist), clean(&title));
            }
        }
    }
    let stem = p
        .file_stem()
        .map(|s| clean(&s.to_string_lossy()))
        .unwrap_or_default();
    format!("ytsearch1:{stem}")
}

pub async fn backfill_covers(
    audio_dir: &Path,
    archive_json: &Path,
    dry_run: bool,
    force: bool,
    logger: Arc<TuiLogger>,
) -> Result<String> {
    if !audio_dir.is_dir() {
        return Ok(format!("Audio directory not found: {}", audio_dir.display()));
    }

    let mut url_by_file: std::collections::HashMap<PathBuf, String> =
        std::collections::HashMap::new();
    if archive_json.is_file() {
        if let Ok(raw) = fs::read_to_string(archive_json) {
            if let Ok(doc) = serde_json::from_str::<Value>(&raw) {
                if let Some(entries) = doc.get("entries").and_then(|v| v.as_object()) {
                    for entry in entries.values() {
                        let Some(url) = entry.get("webpage_url").and_then(|v| v.as_str()) else {
                            continue;
                        };
                        if let Some(pf) = entry.get("primary_file").and_then(|v| v.as_str()) {
                            let p = PathBuf::from(pf);
                            url_by_file.insert(p.canonicalize().unwrap_or(p), url.to_string());
                        }
                    }
                }
            }
        }
    }

    let mut all_files = Vec::new();
    super::ops::collect_audio_files(audio_dir, &mut all_files);
    all_files.sort();

    let mut missing = Vec::new();
    let total_audio = all_files.len();
    for p in all_files {
        if force || super::ops::extract_cover_art_bytes(&p, "audio").is_none() {
            let canon = p.canonicalize().unwrap_or_else(|_| p.clone());
            let target = resolve_cover_target_url(&p, url_by_file.get(&canon).cloned());
            missing.push((p, target));
        }
    }

    if dry_run {
        return Ok(format!(
            "[dry-run] Would fetch & embed cover art for {} of {} audio file(s) on disk.",
            missing.len(),
            total_audio
        ));
    }

    let mut updated = 0usize;
    let mut failed = 0usize;
    let total_missing = missing.len();
    for (idx, (path, target_url)) in missing.into_iter().enumerate() {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        super::ops::render_cli_progress("Backfill Covers", idx + 1, total_missing, &name);
        match fetch_and_embed_cover_for_file(&path, &target_url, logger.clone()).await {
            Ok(_) => updated += 1,
            Err(e) => {
                logger.log_err("backfill-covers", &format!("{}: {e}", path.display()));
                failed += 1;
            }
        }
    }

    if updated > 0 {
        refresh_mpd_database();
        send_alert_notification(&format!("ruytdl Cover Art Backfilled: {updated} track(s)"), false);
    }

    Ok(format!(
        "Cover art backfill complete: updated={updated}, failed={failed}, already_had={}.",
        total_audio.saturating_sub(total_missing)
    ))
}

async fn fetch_and_embed_cover_for_file(
    media_path: &Path,
    target_url: &str,
    logger: Arc<TuiLogger>,
) -> Result<()> {
    let _ = create_timestamped_backup(media_path, Some("backfill-covers"))?;
    let tmp_dir = std::env::temp_dir().join(format!(
        "pyytdl_bf_{}_{}",
        std::process::id(),
        Utc::now().timestamp_nanos_opt().unwrap_or(0)
    ));
    fs::create_dir_all(&tmp_dir)?;
    let cover_jpg = tmp_dir.join("cover.jpg");

    let res: Result<()> = async {
        let out = Command::new("yt-dlp")
            .args(["--skip-download", "--write-thumbnail", "--no-warnings", "-o"])
            .arg(tmp_dir.join("thumb.%(ext)s"))
            .arg(target_url)
            .output()
            .await?;
        if !out.status.success() {
            let err = String::from_utf8_lossy(&out.stderr).to_string();
            logger.log_err("backfill-covers", &err);
            return Err(anyhow!("yt-dlp thumbnail fetch failed: {err}"));
        }
        let raw_thumb = fs::read_dir(&tmp_dir)?
            .flatten()
            .map(|e| e.path())
            .find(|p| {
                p.is_file()
                    && p.file_name()
                        .and_then(|n| n.to_str())
                        .map(|n| n.starts_with("thumb."))
                        .unwrap_or(false)
            })
            .ok_or_else(|| anyhow!("yt-dlp did not produce a thumbnail file"))?;
        let crop = Command::new("ffmpeg")
            .args(["-y", "-i"])
            .arg(&raw_thumb)
            .args(["-vf", SQUARE_PAD_FILTER, "-q:v", "2"])
            .arg(&cover_jpg)
            .output()
            .await?;
        if !crop.status.success() {
            let err = String::from_utf8_lossy(&crop.stderr).to_string();
            return Err(anyhow!("ffmpeg crop failed: {err}"));
        }
        let bytes = fs::read(&cover_jpg)?;
        embed_cover_art_bytes(media_path, bytes)?;
        Ok(())
    }
    .await;

    let _ = fs::remove_dir_all(&tmp_dir);
    res
}

#[allow(clippy::too_many_arguments)]
pub async fn redownload_all(
    archive_json: &Path,
    audio_dir: PathBuf,
    video_dir: PathBuf,
    codec: Option<String>,
    quality: Option<String>,
    dry_run: bool,
    state: NativeJobState,
    logger: Arc<TuiLogger>,
) -> Result<String> {
    if !archive_json.is_file() {
        return Ok(format!("Archive not found: {}", archive_json.display()));
    }
    let raw = fs::read_to_string(archive_json)?;
    let doc: Value = serde_json::from_str(&raw)?;
    let Some(entries) = doc.get("entries").and_then(|v| v.as_object()) else {
        return Ok("No entries found in download_history.json.".to_string());
    };

    let targets: Vec<(String, String, String, Option<String>)> = entries
        .iter()
        .filter_map(|(vid, entry)| {
            let url = entry.get("webpage_url").and_then(|v| v.as_str())?.trim().to_string();
            if url.is_empty() {
                return None;
            }
            let kind = entry
                .get("media_kind")
                .and_then(|v| v.as_str())
                .unwrap_or("audio")
                .to_string();
            let pf = entry
                .get("primary_file")
                .and_then(|v| v.as_str())
                .map(str::to_string);
            Some((vid.clone(), url, kind, pf))
        })
        .collect();

    if dry_run {
        return Ok(format!(
            "[dry-run] Would redownload {} tracked entry(s) (with backups in .pyytdl_backups).",
            targets.len()
        ));
    }

    let total = targets.len();
    let mut requests = Vec::with_capacity(total);
    for (_vid, url, kind, pf) in targets {
        if let Some(p) = &pf {
            let _ = create_timestamped_backup(Path::new(p), Some("redownload-all"));
        }
        requests.push(DownloadRequest {
            url,
            media_type: kind.clone(),
            playlist: false,
            channel: false,
            codec: codec.clone().unwrap_or_else(|| "opus".to_string()),
            quality: quality.clone().unwrap_or_else(|| {
                if kind == "video" { "1080p" } else { "320k" }.to_string()
            }),
            compact: true,
            output_dir: pf
                .as_deref()
                .and_then(|p| Path::new(p).parent())
                .map(|d| d.display().to_string()),
            po_token: None,
            auto_po_token: false,
            no_musicbrainz: false,
            no_alerts: true,
            sponsorblock: false,
            dry_run: false,
        });
    }
    let concurrency = configured_concurrency();
    let (ok_count, _) = run_download_pool(
        requests,
        audio_dir,
        video_dir,
        archive_json.to_path_buf(),
        true,
        state,
        logger,
        concurrency,
    )
    .await;

    refresh_mpd_database();
    send_alert_notification(&format!("ruytdl Rebuilt Library: {ok_count}/{total}"), false);
    Ok(format!("Redownloaded {ok_count}/{total} tracked entry(s)."))
}

pub fn configured_concurrency() -> usize {
    let env_path = crate::config::default_env_path();
    crate::config::load_shared_env_key(&env_path, "YT_CONCURRENT_JOBS")
        .trim()
        .parse::<usize>()
        .unwrap_or(1)
        .clamp(1, 8)
}

#[allow(clippy::too_many_arguments)]
pub async fn run_download_pool(
    requests: Vec<DownloadRequest>,
    audio_dir: PathBuf,
    video_dir: PathBuf,
    archive_json: PathBuf,
    force_overwrites: bool,
    state: NativeJobState,
    logger: Arc<TuiLogger>,
    concurrency: usize,
) -> (usize, usize) {
    let total = requests.len();
    if total == 0 {
        return (0, 0);
    }
    let workers = concurrency.clamp(1, 8);
    if workers == 1 || total == 1 {
        let mut ok = 0usize;
        for req in requests {
            run_download_job_ex(
                req,
                audio_dir.clone(),
                video_dir.clone(),
                archive_json.clone(),
                force_overwrites,
                state.clone(),
                logger.clone(),
            )
            .await;
            if state.status.lock().await.status.as_deref() == Some("complete") {
                ok += 1;
            }
        }
        return (ok, total);
    }

    {
        let mut st = state.status.lock().await;
        st.active = true;
        st.status = Some("downloading".to_string());
        st.title = Some(format!("Pool: {total} job(s) (x{workers})"));
        st.percent = Some(0.0);
        st.message = Some(format!("Running {total} download(s) with {workers} workers..."));
        st.output = Some(String::new());
    }

    let sem = Arc::new(tokio::sync::Semaphore::new(workers));
    let completed = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let mut handles = Vec::with_capacity(total);

    for req in requests {
        let permit = sem.clone().acquire_owned().await;
        let a_dir = audio_dir.clone();
        let v_dir = video_dir.clone();
        let arch = archive_json.clone();
        let log = logger.clone();
        let parent_state = state.clone();
        let done_cnt = completed.clone();
        handles.push(tokio::spawn(async move {
            let _permit = permit;
            let worker_state = NativeJobState::default();
            let url_label = req.url.clone();
            run_download_job_ex(req, a_dir, v_dir, arch, force_overwrites, worker_state.clone(), log).await;
            let ok = worker_state.status.lock().await.status.as_deref() == Some("complete");
            let done = done_cnt.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
            let mut st = parent_state.status.lock().await;
            st.percent = Some((done as f64 / total as f64) * 100.0);
            st.message = Some(format!("Finished {done}/{total}: {url_label}"));
            if let Some(buf) = st.output.as_mut() {
                buf.push_str(&format!(
                    "[pool {done}/{total}] {} — {url_label}\n",
                    if ok { "OK" } else { "ERR" }
                ));
            }
            ok
        }));
    }

    let mut ok_count = 0usize;
    for h in handles {
        if let Ok(true) = h.await {
            ok_count += 1;
        }
    }

    {
        let mut st = state.status.lock().await;
        st.active = false;
        st.status = Some(if ok_count == total { "complete" } else { "error" }.to_string());
        st.percent = Some(100.0);
        st.message = Some(format!("Pool finished: {ok_count}/{total} succeeded"));
    }

    (ok_count, total)
}

static ARCHIVE_WRITE_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

pub fn record_downloaded_entry(
    archive_json: &Path,
    video_id: &str,
    title: &str,
    webpage_url: &str,
    filepath: &str,
    media_kind: &str,
) -> Result<()> {
    let _guard = ARCHIVE_WRITE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut doc: Value = if archive_json.is_file() {
        serde_json::from_str(&fs::read_to_string(archive_json)?)
            .unwrap_or_else(|_| json!({ "schema_version": 2, "entries": {} }))
    } else {
        json!({ "schema_version": 2, "entries": {} })
    };
    if doc.get("schema_version").is_none() {
        doc["schema_version"] = json!(2);
    }
    if !doc["entries"].is_object() {
        doc["entries"] = json!({});
    }
    let norm = PathBuf::from(filepath)
        .canonicalize()
        .unwrap_or_else(|_| PathBuf::from(filepath))
        .display()
        .to_string();
    doc["entries"][video_id] = json!({
        "video_id": video_id,
        "title": title,
        "media_kind": media_kind,
        "primary_file": norm,
        "files": [norm],
        "webpage_url": webpage_url,
        "downloaded_at": Utc::now().to_rfc3339(),
    });
    atomic_write_json(archive_json, &doc)
}

pub fn expand_tilde(raw: &str) -> PathBuf {
    let trimmed = raw.trim();
    if trimmed == "~" {
        return crate::config::user_home_dir();
    } else if let Some(rest) = trimmed.strip_prefix("~/").or_else(|| trimmed.strip_prefix("~\\")) {
        return crate::config::user_home_dir().join(rest);
    }
    PathBuf::from(trimmed)
}

fn move_file_cross_fs(src: &Path, dst: &Path) -> Result<()> {
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent)?;
    }
    if fs::rename(src, dst).is_err() {
        fs::copy(src, dst)?;
        fs::remove_file(src)?;
    }
    Ok(())
}

fn move_matching_sidecars(src: &Path, target: &Path) -> Vec<(String, String)> {
    let mut moved = Vec::new();
    let (Some(src_dir), Some(dst_dir)) = (src.parent(), target.parent()) else {
        return moved;
    };
    let (Some(src_stem), Some(dst_stem)) = (
        src.file_stem().and_then(|s| s.to_str()),
        target.file_stem().and_then(|s| s.to_str()),
    ) else {
        return moved;
    };
    let prefix = format!("{src_stem}.");
    let Ok(rd) = fs::read_dir(src_dir) else {
        return moved;
    };
    for ent in rd.flatten() {
        let p = ent.path();
        if !p.is_file() || p == src {
            continue;
        }
        let Some(name) = p.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        let Some(rest) = name.strip_prefix(&prefix) else {
            continue;
        };
        let lower = rest.to_ascii_lowercase();
        let is_sidecar = matches!(lower.as_str(), "lrc" | "srt" | "vtt")
            || lower.ends_with(".lrc")
            || lower.ends_with(".srt")
            || lower.ends_with(".vtt");
        if !is_sidecar {
            continue;
        }
        let dst_sidecar = dst_dir.join(format!("{dst_stem}.{rest}"));
        if dst_sidecar.exists() {
            continue;
        }
        if move_file_cross_fs(&p, &dst_sidecar).is_ok() {
            let norm_dst = dst_sidecar.canonicalize().unwrap_or(dst_sidecar);
            moved.push((p.display().to_string(), norm_dst.display().to_string()));
        }
    }
    moved
}

fn update_m3u_playlists(playlist_dir: &Path, old_paths: &[&str], new_path: &str) {
    let Ok(rd) = fs::read_dir(playlist_dir) else {
        return;
    };
    for ent in rd.flatten() {
        let p = ent.path();
        let is_m3u = p
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("m3u") || e.eq_ignore_ascii_case("m3u8"));
        if !is_m3u || !p.is_file() {
            continue;
        }
        let Ok(raw) = fs::read_to_string(&p) else {
            continue;
        };
        let mut changed = false;
        let updated: Vec<String> = raw
            .lines()
            .map(|line| {
                let trimmed = line.trim();
                if old_paths.contains(&trimmed) {
                    changed = true;
                    new_path.to_string()
                } else {
                    line.to_string()
                }
            })
            .collect();
        if changed {
            let mut body = updated.join("\n");
            if raw.ends_with('\n') {
                body.push('\n');
            }
            let _ = fs::write(&p, body);
        }
    }
}

/// Move a tracked media file on disk and update `primary_file` / `files` in `download_history.json`.
pub fn move_entry_file(
    archive_json: &Path,
    video_id: &str,
    dest_raw: &str,
    dry_run: bool,
) -> Result<(PathBuf, PathBuf)> {
    move_entry_file_with_playlists(archive_json, video_id, dest_raw, None, dry_run)
}

/// Move a tracked media file, matching sidecars (`.lrc`/`.srt`/`.vtt`), and update `.m3u` playlists.
pub fn move_entry_file_with_playlists(
    archive_json: &Path,
    video_id: &str,
    dest_raw: &str,
    playlist_dir: Option<&Path>,
    dry_run: bool,
) -> Result<(PathBuf, PathBuf)> {
    let dest_trimmed = dest_raw.trim();
    if dest_trimmed.is_empty() {
        return Err(anyhow!("Destination path cannot be empty"));
    }
    if !archive_json.is_file() {
        return Err(anyhow!("Archive not found: {}", archive_json.display()));
    }
    let mut doc: Value = serde_json::from_str(&fs::read_to_string(archive_json)?)?;
    let entry = doc
        .get_mut("entries")
        .and_then(|v| v.get_mut(video_id))
        .ok_or_else(|| anyhow!("Video ID not found in history: {video_id}"))?;

    let src_str = entry
        .get("primary_file")
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty())
        .map(str::to_string)
        .ok_or_else(|| anyhow!("Entry {video_id} has no primary_file"))?;
    let src = PathBuf::from(&src_str);
    if !src.is_file() {
        return Err(anyhow!("Source file does not exist: {}", src.display()));
    }

    let dest_expanded = expand_tilde(dest_trimmed);
    let treat_as_dir = dest_trimmed.ends_with('/')
        || dest_expanded.is_dir()
        || (dest_expanded.extension().is_none() && src.extension().is_some());
    let target = if treat_as_dir {
        let name = src
            .file_name()
            .ok_or_else(|| anyhow!("Source path has no filename"))?;
        dest_expanded.join(name)
    } else {
        dest_expanded
    };

    if target == src {
        return Err(anyhow!("Source and destination are identical"));
    }
    if target.exists() {
        return Err(anyhow!("Destination already exists: {}", target.display()));
    }
    if dry_run {
        return Ok((src, target));
    }

    move_file_cross_fs(&src, &target)?;
    let sidecars = move_matching_sidecars(&src, &target);
    let norm = target
        .canonicalize()
        .unwrap_or_else(|_| target.clone());
    let norm_str = norm.display().to_string();
    let old_str = src.display().to_string();

    if let Some(pdir) = playlist_dir.filter(|p| p.is_dir()) {
        update_m3u_playlists(pdir, &[old_str.as_str(), src_str.as_str()], &norm_str);
    }

    if let Some(obj) = entry.as_object_mut() {
        obj.insert("primary_file".to_string(), json!(norm_str));
        let updated_files: Vec<Value> = match obj.get("files").and_then(|v| v.as_array()) {
            Some(arr) if !arr.is_empty() => arr
                .iter()
                .map(|v| {
                    if v.as_str() == Some(old_str.as_str()) || v.as_str() == Some(src_str.as_str()) {
                        json!(norm_str)
                    } else if let Some((_, new_sc)) = sidecars.iter().find(|(old_sc, _)| v.as_str() == Some(old_sc.as_str())) {
                        json!(new_sc)
                    } else {
                        v.clone()
                    }
                })
                .collect(),
            _ => vec![json!(norm_str)],
        };
        obj.insert("files".to_string(), Value::Array(updated_files));
    }
    atomic_write_json(archive_json, &doc)?;
    Ok((src, norm))
}

pub fn extract_youtube_id(url: &str) -> Option<String> {
    let trimmed = url.trim();
    if let Some(pos) = trimmed.find("youtu.be/") {
        let rest = &trimmed[pos + "youtu.be/".len()..];
        let id = rest.split(&['?', '&', '/'][..]).next().unwrap_or("");
        if !id.is_empty() {
            return Some(id.to_string());
        }
    }
    if let Some(pos) = trimmed.find("shorts/") {
        let rest = &trimmed[pos + "shorts/".len()..];
        let id = rest.split(&['?', '&', '/'][..]).next().unwrap_or("");
        if !id.is_empty() {
            return Some(id.to_string());
        }
    }
    if let Some((_, query)) = trimmed.split_once('?') {
        for part in query.split('&') {
            if let Some(id) = part.strip_prefix("v=") {
                if !id.is_empty() {
                    return Some(id.to_string());
                }
            }
        }
    }
    None
}

pub fn find_history_duplicate(
    archive_json: &Path,
    url: &str,
) -> Option<(String, String, Option<String>)> {
    let vid = extract_youtube_id(url)?;
    let raw = fs::read_to_string(archive_json).ok()?;
    let doc: Value = serde_json::from_str(&raw).ok()?;
    let entry = doc.get("entries")?.get(&vid)?;
    let pf = entry
        .get("primary_file")
        .and_then(|v| v.as_str())
        .map(str::to_string);
    let present = pf
        .as_deref()
        .is_some_and(|p| !p.trim().is_empty() && Path::new(p).exists());
    if !present {
        return None;
    }
    let title = entry
        .get("title")
        .and_then(|v| v.as_str())
        .unwrap_or(&vid)
        .to_string();
    Some((vid, title, pf))
}

fn merge_skip_segments(duration: f64, segments: &[(f64, f64)]) -> Vec<(f64, f64)> {
    let mut clamped: Vec<(f64, f64)> = segments
        .iter()
        .map(|&(s, e)| (s.clamp(0.0, duration), e.clamp(0.0, duration)))
        .filter(|(s, e)| e - s > 0.05)
        .collect();
    clamped.sort_by(|a, b| a.0.total_cmp(&b.0));

    let mut merged: Vec<(f64, f64)> = Vec::new();
    for (s, e) in clamped {
        if let Some(last) = merged.last_mut() {
            if s <= last.1 + 0.05 {
                last.1 = last.1.max(e);
                continue;
            }
        }
        merged.push((s, e));
    }
    merged
}

/// Given total `duration` and SponsorBlock `[start, end]` skip segments, compute merged
/// non-overlapping `[keep_start, keep_end]` intervals to retain.
pub fn compute_keep_ranges(duration: f64, segments: &[(f64, f64)]) -> Vec<(f64, f64)> {
    if duration <= 0.05 {
        return Vec::new();
    }
    let merged = merge_skip_segments(duration, segments);
    let mut keep = Vec::new();
    let mut cursor = 0.0f64;
    for (s, e) in merged {
        if s - cursor > 0.05 {
            keep.push((cursor, s));
        }
        cursor = cursor.max(e);
    }
    if duration - cursor > 0.05 {
        keep.push((cursor, duration));
    }
    keep
}

pub fn parse_lrc_timestamp(inner: &str) -> Option<f64> {
    let (m_str, s_str) = inner.trim().split_once(':')?;
    let mins: f64 = m_str.parse().ok()?;
    let secs: f64 = s_str.parse().ok()?;
    if mins < 0.0 || secs < 0.0 || secs >= 60.0 {
        return None;
    }
    Some(mins * 60.0 + secs)
}

pub fn format_lrc_timestamp(secs: f64) -> String {
    let clamped = secs.max(0.0);
    let total_cs = (clamped * 100.0).round() as u64;
    let mins = total_cs / 6000;
    let rem_cs = total_cs % 6000;
    let whole_s = rem_cs / 100;
    let cs = rem_cs % 100;
    format!("[{mins:02}:{whole_s:02}.{cs:02}]")
}

pub fn max_lrc_timestamp(lrc: &str) -> Option<f64> {
    let mut max_t: Option<f64> = None;
    for line in lrc.lines() {
        let mut rest = line;
        while let Some(start) = rest.find('[') {
            let after = &rest[start + 1..];
            if let Some(end) = after.find(']') {
                if let Some(t) = parse_lrc_timestamp(&after[..end]) {
                    max_t = Some(max_t.map_or(t, |m| m.max(t)));
                }
                rest = &after[end + 1..];
            } else {
                break;
            }
        }
    }
    max_t
}

/// Shift `.lrc` timestamps for removed SponsorBlock segments and clamp within `[0, final_duration]`.
/// Returns `(adjusted_lrc, unshifted_overflow_secs)` where `unshifted_overflow_secs` is how far
/// the latest shifted lyric timestamp exceeded `final_duration` before clamping.
pub fn adjust_lrc_for_removed_segments(
    lrc: &str,
    segments: &[(f64, f64)],
    original_duration: f64,
    final_duration: f64,
) -> (String, f64) {
    let merged = merge_skip_segments(original_duration, segments);
    let mut max_overflow = 0.0f64;
    let mut out_lines = Vec::new();

    for line in lrc.lines() {
        let mut rebuilt = String::with_capacity(line.len());
        let mut rest = line;
        while let Some(start) = rest.find('[') {
            rebuilt.push_str(&rest[..start]);
            let after = &rest[start + 1..];
            if let Some(end) = after.find(']') {
                let inner = &after[..end];
                if let Some(t) = parse_lrc_timestamp(inner) {
                    let removed_before: f64 = merged
                        .iter()
                        .filter(|&&(s, _)| s < t)
                        .map(|&(s, e)| t.min(e) - s)
                        .sum();
                    let shifted = (t - removed_before).max(0.0);
                    if shifted > final_duration {
                        max_overflow = max_overflow.max(shifted - final_duration);
                    }
                    rebuilt.push_str(&format_lrc_timestamp(shifted.min(final_duration)));
                } else {
                    rebuilt.push('[');
                    rebuilt.push_str(inner);
                    rebuilt.push(']');
                }
                rest = &after[end + 1..];
            } else {
                rebuilt.push('[');
                rebuilt.push_str(after);
                rest = "";
                break;
            }
        }
        rebuilt.push_str(rest);
        out_lines.push(rebuilt);
    }

    let mut body = out_lines.join("\n");
    if lrc.ends_with('\n') {
        body.push('\n');
    }
    (body, max_overflow)
}

fn find_matching_lrc(media_path: &Path, lyrics_dir: Option<&Path>) -> Option<PathBuf> {
    let sidecar = media_path.with_extension("lrc");
    if sidecar.is_file() {
        return Some(sidecar);
    }
    if let (Some(ldir), Some(stem)) = (lyrics_dir, media_path.file_stem()) {
        let candidate = ldir.join(format!("{}.lrc", stem.to_string_lossy()));
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

pub async fn strip_sponsorblock_from_file(
    archive_json: &Path,
    target_id: Option<&str>,
    target_url: Option<&str>,
    target_path: Option<&str>,
    dry_run: bool,
) -> Result<String> {
    strip_sponsorblock_from_file_ex(
        archive_json,
        target_id,
        target_url,
        target_path,
        None,
        dry_run,
        false,
    )
    .await
}

pub async fn strip_sponsorblock_from_file_ex(
    archive_json: &Path,
    target_id: Option<&str>,
    target_url: Option<&str>,
    target_path: Option<&str>,
    lyrics_dir: Option<&Path>,
    dry_run: bool,
    force: bool,
) -> Result<String> {
    let vid = resolve_entry_id(archive_json, target_id, target_url, target_path)?;
    let media_path = if let Some(p) = target_path.map(str::trim).filter(|s| !s.is_empty()) {
        PathBuf::from(p)
    } else {
        let raw = fs::read_to_string(archive_json)?;
        let doc: Value = serde_json::from_str(&raw)?;
        let pf = doc
            .get("entries")
            .and_then(|e| e.get(&vid))
            .and_then(|e| e.get("primary_file"))
            .and_then(|v| v.as_str())
            .filter(|s| !s.trim().is_empty())
            .ok_or_else(|| anyhow!("No primary_file recorded for {vid}"))?;
        PathBuf::from(pf)
    };
    if !media_path.is_file() {
        return Err(anyhow!("File does not exist: {}", media_path.display()));
    }

    let env_path = crate::config::default_env_path();
    let cats_raw = crate::config::load_shared_env_key(&env_path, crate::config::ENV_SPONSORBLOCK_KEY);
    let cats: Vec<String> = if cats_raw.trim().is_empty() {
        crate::config::DEFAULT_SPONSORBLOCK_CATEGORIES
    } else {
        cats_raw.trim()
    }
    .split(',')
    .map(|s| s.trim().to_string())
    .filter(|s| !s.is_empty())
    .collect();
    let cats_json = serde_json::to_string(&cats)?;

    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(10))
        .build()?;
    let resp = client
        .get("https://sponsor.ajay.app/api/skipSegments")
        .query(&[("videoID", vid.as_str()), ("categories", cats_json.as_str())])
        .send()
        .await?;
    if resp.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(format!("No SponsorBlock segments found for {vid}."));
    }
    if !resp.status().is_success() {
        return Err(anyhow!("SponsorBlock API returned {}", resp.status()));
    }
    let items: Vec<Value> = resp.json().await?;
    let segments: Vec<(f64, f64)> = items
        .iter()
        .filter_map(|it| {
            let arr = it.get("segment")?.as_array()?;
            Some((arr.first()?.as_f64()?, arr.get(1)?.as_f64()?))
        })
        .collect();
    if segments.is_empty() {
        return Ok(format!("No SponsorBlock segments found for {vid}."));
    }

    let probe = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-show_entries",
            "format=duration",
            "-of",
            "default=noprint_wrappers=1:nokey=1",
        ])
        .arg(&media_path)
        .output()
        .await?;
    if !probe.status.success() {
        return Err(anyhow!("ffprobe failed on {}", media_path.display()));
    }
    let duration: f64 = String::from_utf8_lossy(&probe.stdout)
        .trim()
        .parse()
        .context("Invalid duration from ffprobe")?;

    let keep_ranges = compute_keep_ranges(duration, &segments);
    if keep_ranges.is_empty() {
        return Err(anyhow!("SponsorBlock segments cover entire file; aborting"));
    }
    let final_duration: f64 = keep_ranges.iter().map(|(s, e)| e - s).sum();
    let removed_secs: f64 = duration - final_duration;

    let lrc_update = if let Some(lrc_path) = find_matching_lrc(&media_path, lyrics_dir) {
        if let Ok(raw_lrc) = fs::read_to_string(&lrc_path) {
            let (adjusted, overflow) =
                adjust_lrc_for_removed_segments(&raw_lrc, &segments, duration, final_duration);
            if !force && overflow > 5.0 {
                return Ok(format!(
                    "Skipped {vid}: SponsorBlock cut ({final_duration:.1}s) would truncate .lrc lyrics by {overflow:.1}s (pass --force to override)."
                ));
            }
            Some((lrc_path, adjusted))
        } else {
            None
        }
    } else {
        None
    };

    if dry_run {
        let lrc_note = if lrc_update.is_some() {
            " + sync .lrc timestamps"
        } else {
            ""
        };
        return Ok(format!(
            "[dry-run] Would strip {} SponsorBlock segment(s) ({removed_secs:.1}s removed, final {final_duration:.1}s{lrc_note}) from {} (backup in .pyytdl_backups).",
            segments.len(),
            media_path.display()
        ));
    }

    let _ = create_timestamped_backup(&media_path, Some("strip-sponsorblock"))?;
    let cover_art = super::ops::extract_cover_art_bytes(&media_path, "audio");

    let ext = media_path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("opus");
    let tmp_dir = std::env::temp_dir().join(format!(
        "ruytdl_sb_{}_{}",
        std::process::id(),
        Utc::now().timestamp_millis()
    ));
    fs::create_dir_all(&tmp_dir)?;

    let res = async {
        let mut list_lines = Vec::new();
        for (i, (start, end)) in keep_ranges.iter().enumerate() {
            let part = tmp_dir.join(format!("part_{i}.{ext}"));
            let out = Command::new("ffmpeg")
                .args([
                    "-y",
                    "-ss",
                    &format!("{start:.3}"),
                    "-to",
                    &format!("{end:.3}"),
                    "-i",
                ])
                .arg(&media_path)
                .args(["-vn", "-c", "copy"])
                .arg(&part)
                .output()
                .await?;
            if !out.status.success() {
                let err = String::from_utf8_lossy(&out.stderr);
                return Err(anyhow!("ffmpeg segment cut failed: {err}"));
            }
            list_lines.push(format!("file '{}'", part.display()));
        }
        let list_path = tmp_dir.join("concat.txt");
        fs::write(&list_path, list_lines.join("\n"))?;
        let merged = tmp_dir.join(format!("merged.{ext}"));
        let concat_out = Command::new("ffmpeg")
            .args(["-y", "-f", "concat", "-safe", "0", "-i"])
            .arg(&list_path)
            .arg("-i")
            .arg(&media_path)
            .args(["-map", "0", "-map_metadata", "1", "-c", "copy"])
            .arg(&merged)
            .output()
            .await?;
        if !concat_out.status.success() || !merged.is_file() {
            let err = String::from_utf8_lossy(&concat_out.stderr);
            return Err(anyhow!("ffmpeg concat failed: {err}"));
        }
        move_file_cross_fs(&merged, &media_path)?;
        if let Some(art) = cover_art {
            let _ = embed_cover_art_bytes(&media_path, art);
        }
        if let Some((lrc_path, adjusted_lrc)) = lrc_update {
            let _ = create_timestamped_backup(&lrc_path, Some("strip-sponsorblock"));
            let _ = fs::write(&lrc_path, adjusted_lrc);
        }
        Ok(format!(
            "Stripped {} SponsorBlock segment(s) ({removed_secs:.1}s removed, final {final_duration:.1}s) from {} (backup in .pyytdl_backups).",
            segments.len(),
            media_path.display()
        ))
    }
    .await;

    let _ = fs::remove_dir_all(&tmp_dir);
    res
}

pub async fn strip_sponsorblock_all(
    archive_json: &Path,
    lyrics_dir: Option<&Path>,
    dry_run: bool,
    force: bool,
) -> Result<String> {
    if !archive_json.is_file() {
        return Ok(format!("Archive not found: {}", archive_json.display()));
    }
    let raw = fs::read_to_string(archive_json)?;
    let doc: Value = serde_json::from_str(&raw)?;
    let Some(entries) = doc.get("entries").and_then(|v| v.as_object()) else {
        return Ok("No entries found in download_history.json.".to_string());
    };

    let targets: Vec<(String, String)> = entries
        .iter()
        .filter_map(|(vid, entry)| {
            let pf = entry.get("primary_file")?.as_str()?.trim();
            if pf.is_empty() || !Path::new(pf).is_file() {
                return None;
            }
            Some((vid.clone(), pf.to_string()))
        })
        .collect();

    let total = targets.len();
    let (mut changed, mut clean, mut skipped, mut errors) = (0usize, 0usize, 0usize, 0usize);
    for (vid, pf) in targets {
        match strip_sponsorblock_from_file_ex(
            archive_json,
            Some(&vid),
            None,
            Some(&pf),
            lyrics_dir,
            dry_run,
            force,
        )
        .await
        {
            Ok(msg) => {
                if msg.starts_with("No SponsorBlock segments") {
                    clean += 1;
                } else if msg.starts_with("Skipped ") {
                    skipped += 1;
                    println!("{msg}");
                } else {
                    changed += 1;
                    println!("{msg}");
                }
            }
            Err(e) => {
                errors += 1;
                eprintln!("SponsorBlock error ({vid}): {e}");
            }
        }
    }

    Ok(format!(
        "SponsorBlock scan complete ({total} tracked): stripped/would-strip={changed}, no-segments={clean}, skipped-lrc={skipped}, errors={errors}."
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn preview_info_args_include_auth_env_and_optional_ignore_no_formats() {
        let env_path = std::env::temp_dir().join(format!(
            "ruytdl_preview_info_test_{}.env",
            std::process::id()
        ));
        std::fs::write(
            &env_path,
            "YT_COOKIES_FROM_BROWSER=firefox\nYT_PO_TOKEN=tok123\nYT_YTDLP_EXTRA_ARGS=--sleep-interval 2\n",
        )
        .unwrap();

        let args = build_preview_info_args("https://youtu.be/AtgCcMjtqF0", false, &env_path, true);
        let _ = std::fs::remove_file(&env_path);
        assert!(args.contains(&"--no-playlist".to_string()));
        assert!(args.contains(&"--ignore-no-formats-error".to_string()));
        assert!(args.windows(2).any(|w| w == ["--cookies-from-browser", "firefox"]));
        assert!(args.windows(2).any(|w| w == ["--extractor-args", "youtube:po_token=tok123"]));
        assert!(args.windows(2).any(|w| w == ["--sleep-interval", "2"]));
        assert_eq!(args.last().map(String::as_str), Some("https://youtu.be/AtgCcMjtqF0"));
    }

    #[test]
    fn bot_or_no_formats_and_real_metadata_detection() {
        assert!(is_bot_or_no_formats_error(
            "ERROR: [youtube] AtgCcMjtqF0: Sign in to confirm you’re not a bot."
        ));
        assert!(!is_bot_or_no_formats_error("ERROR: Video unavailable"));

        assert!(has_real_metadata(&json!({
            "title": "I Spent a Year Replacing My Subscriptions",
            "uploader": "Dammit Jeff",
            "duration": null
        })));
        assert!(!has_real_metadata(&json!({
            "title": "youtube video #INVALID_ID_",
            "uploader": null,
            "duration": null
        })));
    }

    #[test]
    fn cookies_file_staleness_check() {
        let missing = std::env::temp_dir().join(format!(
            "ruytdl_missing_cookies_{}.txt",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&missing);
        assert!(is_cookies_file_stale(&missing, COOKIES_MAX_AGE_SECS));

        let fresh = std::env::temp_dir().join(format!(
            "ruytdl_fresh_cookies_{}.txt",
            std::process::id()
        ));
        std::fs::write(&fresh, "# Netscape HTTP Cookie File\n").unwrap();
        assert!(!is_cookies_file_stale(&fresh, COOKIES_MAX_AGE_SECS));
        assert!(is_cookies_file_stale(&fresh, 0));
        let _ = std::fs::remove_file(&fresh);
    }
}
