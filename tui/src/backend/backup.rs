use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use chrono::Local;
use serde_json::Value;

pub const BACKUP_DIR_NAME: &str = ".pyytdl_backups";

pub fn format_backup_timestamp() -> String {
    Local::now().format("%Y-%m-%d--%H-%M-%S").to_string()
}

pub fn sanitize_operation(operation: &str) -> String {
    let mut out = String::with_capacity(operation.len());
    let mut prev_dash = false;
    for ch in operation.trim().to_ascii_lowercase().chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch);
            prev_dash = false;
        } else if !prev_dash && !out.is_empty() {
            out.push('-');
            prev_dash = true;
        }
    }
    out.trim_matches('-').to_string()
}

pub fn build_backup_path(
    target_path: &Path,
    operation: Option<&str>,
    suffix: Option<&str>,
    timestamp: Option<&str>,
) -> Result<PathBuf> {
    let parent_dir = target_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let backup_dir = parent_dir.join(BACKUP_DIR_NAME);
    fs::create_dir_all(&backup_dir)
        .with_context(|| format!("Failed to create backup dir {}", backup_dir.display()))?;

    let basename = target_path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "backup".to_string());
    let op_token = operation.map(sanitize_operation).unwrap_or_default();
    let ts = timestamp
        .map(str::to_string)
        .unwrap_or_else(format_backup_timestamp);

    let mut parts = vec![basename];
    if !op_token.is_empty() {
        parts.push(op_token);
    }
    if let Some(sfx) = suffix.filter(|s| !s.is_empty()) {
        parts.push(sfx.to_string());
    }
    parts.push(ts);
    let stem = parts.join(".");

    let mut candidate = backup_dir.join(&stem);
    let mut counter = 1usize;
    while candidate.exists() {
        candidate = backup_dir.join(format!("{stem}.{counter}"));
        counter += 1;
    }
    Ok(candidate)
}

pub fn create_timestamped_backup(path: &Path, operation: Option<&str>) -> Result<Option<PathBuf>> {
    if !path.is_file() {
        return Ok(None);
    }
    let backup_path = build_backup_path(path, operation, Some("bak"), None)?;
    fs::copy(path, &backup_path).with_context(|| {
        format!(
            "Failed to copy {} to {}",
            path.display(),
            backup_path.display()
        )
    })?;
    Ok(Some(backup_path))
}

pub fn restore_backups(pairs: &[(PathBuf, PathBuf)]) {
    for (original, backup) in pairs {
        if let Err(err) = fs::copy(backup, original) {
            eprintln!(
                "Could not restore backup {} -> {}: {err}",
                backup.display(),
                original.display()
            );
        }
    }
}

/// Derive original file path from `<dir>/.pyytdl_backups/<filename>.<op>.bak.<ts>`
pub fn infer_original_path(backup_path: &Path) -> Option<PathBuf> {
    let bak_dir = backup_path.parent()?;
    if bak_dir.file_name()?.to_str()? != BACKUP_DIR_NAME {
        return None;
    }
    let orig_dir = bak_dir.parent()?;
    let fname = backup_path.file_name()?.to_str()?;
    for marker in [".bak.", ".corrupted."] {
        if let Some(pos) = fname.rfind(marker) {
            let before_marker = &fname[..pos];
            // Strip optional `.<operation>` suffix before `.bak.`
            let orig_name = match before_marker.rfind('.') {
                Some(dot) => &before_marker[..dot],
                None => before_marker,
            };
            if !orig_name.is_empty() {
                return Some(orig_dir.join(orig_name));
            }
        }
    }
    None
}

pub fn restore_single_backup(backup_path: &Path) -> Result<PathBuf> {
    if !backup_path.is_file() {
        anyhow::bail!("Backup file does not exist: {}", backup_path.display());
    }
    let target = infer_original_path(backup_path)
        .ok_or_else(|| anyhow::anyhow!("Cannot infer original path from {}", backup_path.display()))?;
    fs::copy(backup_path, &target).with_context(|| {
        format!(
            "Failed to restore {} -> {}",
            backup_path.display(),
            target.display()
        )
    })?;
    Ok(target)
}

pub fn atomic_write_json(path: &Path, value: &Value) -> Result<()> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)?;
    let tmp = parent.join(format!(
        ".tmp.{}.{}.json",
        path.file_name().and_then(|n| n.to_str()).unwrap_or("data"),
        std::process::id()
    ));
    let body = serde_json::to_string_pretty(value)?;
    fs::write(&tmp, body)?;
    fs::rename(&tmp, path)?;
    Ok(())
}
