use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{anyhow, Context, Result};
use lofty::config::WriteOptions;
use lofty::file::{AudioFile, TaggedFileExt};
use lofty::prelude::{Accessor, ItemKey};
use lofty::tag::{Tag, TagType};
use serde_json::{Map, Value};

use super::backup::{
    atomic_write_json, create_timestamped_backup, restore_backups, BACKUP_DIR_NAME,
};

fn expand_tilde(raw: &str) -> PathBuf {
    crate::backend::download::expand_tilde(raw)
}

fn find_sibling_opus(stored: &str) -> Option<String> {
    let p = expand_tilde(stored);
    let ext = p.extension()?.to_str()?.to_ascii_lowercase();
    if ext != "mp3" && ext != "m4a" {
        return None;
    }
    if p.is_file() {
        return None;
    }
    let opus = p.with_extension("opus");
    if opus.is_file() {
        Some(opus.display().to_string())
    } else {
        None
    }
}

pub fn repair_history(archive_json: &Path, dry_run: bool) -> Result<String> {
    if !archive_json.is_file() {
        return Ok(format!(
            "History archive not found: {}",
            archive_json.display()
        ));
    }
    let raw = fs::read_to_string(archive_json)?;
    let mut doc: Value = serde_json::from_str(&raw)?;
    let entries = doc
        .get_mut("entries")
        .and_then(|v| v.as_object_mut())
        .ok_or_else(|| anyhow!("Invalid entries object in {}", archive_json.display()))?;

    let mut changes = 0usize;
    for (_vid, entry) in entries.iter_mut() {
        let Some(obj) = entry.as_object_mut() else {
            continue;
        };
        if let Some(pf) = obj.get("primary_file").and_then(|v| v.as_str()) {
            if let Some(opus) = find_sibling_opus(pf) {
                obj.insert("primary_file".to_string(), Value::String(opus));
                changes += 1;
            }
        }
        if let Some(files) = obj.get_mut("files").and_then(|v| v.as_array_mut()) {
            for item in files.iter_mut() {
                if let Some(s) = item.as_str() {
                    if let Some(opus) = find_sibling_opus(s) {
                        *item = Value::String(opus);
                        changes += 1;
                    }
                }
            }
        }
    }

    if dry_run {
        return Ok(format!(
            "[dry-run] Would repair {changes} stale history path reference(s)."
        ));
    }
    if changes == 0 {
        return Ok("No stale history paths with matching Opus files were found.".to_string());
    }

    let backup = create_timestamped_backup(archive_json, Some("repair-history"))?;
    if let Err(err) = atomic_write_json(archive_json, &doc) {
        if let Some(bak) = backup {
            restore_backups(&[(archive_json.to_path_buf(), bak)]);
        }
        return Err(err);
    }
    Ok(format!(
        "Repaired {changes} history path reference(s). Backup: {}",
        backup
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| "none".to_string())
    ))
}

pub fn prune_history(archive_json: &Path, min_kb: Option<u64>, dry_run: bool) -> Result<String> {
    if !archive_json.is_file() {
        return Ok(format!(
            "History archive not found: {}",
            archive_json.display()
        ));
    }
    let min_bytes = min_kb.map(|k| k * 1024).unwrap_or(10 * 1024);
    let raw = fs::read_to_string(archive_json)?;
    let mut doc: Value = serde_json::from_str(&raw)?;
    let entries = doc
        .get_mut("entries")
        .and_then(|v| v.as_object_mut())
        .ok_or_else(|| anyhow!("Invalid entries object in {}", archive_json.display()))?;

    let mut missing_ids = Vec::new();
    let mut tiny_targets: Vec<(String, PathBuf)> = Vec::new();

    for (vid, entry) in entries.iter() {
        let Some(pf) = entry.get("primary_file").and_then(|v| v.as_str()) else {
            missing_ids.push(vid.clone());
            continue;
        };
        let path = expand_tilde(pf);
        match fs::metadata(&path) {
            Err(_) => missing_ids.push(vid.clone()),
            Ok(meta) if meta.len() < min_bytes => tiny_targets.push((vid.clone(), path)),
            Ok(_) => {}
        }
    }

    if dry_run {
        return Ok(format!(
            "[dry-run] Would prune {} missing and {} tiny (<{} B) entries.",
            missing_ids.len(),
            tiny_targets.len(),
            min_bytes
        ));
    }

    if missing_ids.is_empty() && tiny_targets.is_empty() {
        return Ok(format!(
            "No missing or tiny (<{min_bytes} B) entries to prune."
        ));
    }

    let mut backups = Vec::new();
    if let Some(bak) = create_timestamped_backup(archive_json, Some("prune-history"))? {
        backups.push((archive_json.to_path_buf(), bak));
    }
    for (_vid, path) in &tiny_targets {
        if let Some(bak) = create_timestamped_backup(path, Some("prune-history"))? {
            backups.push((path.clone(), bak));
        }
    }

    let mut deleted_files = 0usize;
    for (vid, path) in &tiny_targets {
        if let Err(err) = fs::remove_file(path) {
            restore_backups(&backups);
            return Err(anyhow!(
                "Failed to remove tiny file {} ({vid}): {err}",
                path.display()
            ));
        }
        deleted_files += 1;
        entries.remove(vid);
    }
    for vid in &missing_ids {
        entries.remove(vid);
    }

    let remaining = entries.len();
    if let Err(err) = atomic_write_json(archive_json, &doc) {
        restore_backups(&backups);
        return Err(err);
    }

    Ok(format!(
        "Pruned history: removed={}, deleted_files={}, remaining={remaining} (backups in .pyytdl_backups).",
        missing_ids.len() + tiny_targets.len(),
        deleted_files,
    ))
}

pub fn render_cli_progress(label: &str, current: usize, total: usize, detail: &str) {
    use std::io::{IsTerminal, Write};
    if total == 0 {
        return;
    }
    let width = 24usize;
    let ratio = (current as f64 / total as f64).clamp(0.0, 1.0);
    let filled = (width as f64 * ratio).round() as usize;
    let bar = format!(
        "{}{}",
        "█".repeat(filled),
        "░".repeat(width.saturating_sub(filled))
    );
    let pct = (ratio * 100.0).round() as usize;
    let short: String = detail.chars().take(32).collect();
    let line = format!("{label}: [{bar}] {current}/{total} ({pct:3}%) | {short}");
    if std::io::stdout().is_terminal() {
        print!("\r\x1b[K{line}");
        let _ = std::io::stdout().flush();
        if current >= total {
            println!();
        }
    } else {
        println!("{line}");
    }
}

pub fn should_clean_target_dir(exe_path: &Path, target_dir: &Path) -> bool {
    !exe_path.starts_with(target_dir)
}

/// Remove leftover Cargo debug/test and release build directories when running an installed binary.
pub fn cleanup_old_rust_builds() {
    let target_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target");
    if !target_dir.is_dir() {
        return;
    }
    let Ok(exe_path) = std::env::current_exe() else {
        return;
    };
    if !should_clean_target_dir(&exe_path, &target_dir) {
        return;
    }
    std::thread::spawn(move || {
        for sub in ["debug", "release"] {
            let p = target_dir.join(sub);
            if p.is_dir() {
                let _ = std::fs::remove_dir_all(p);
            }
        }
    });
}

pub fn notification_command(message: &str, target_os: &str) -> (&'static str, Vec<String>) {
    match target_os {
        "macos" => {
            let escaped = message.replace('\\', "\\\\").replace('"', "\\\"");
            (
                "osascript",
                vec![
                    "-e".to_string(),
                    format!("display notification \"{escaped}\" with title \"ruytdl\""),
                ],
            )
        }
        "windows" => {
            let escaped = message.replace('\'', "''");
            (
                "powershell",
                vec![
                    "-NoProfile".to_string(),
                    "-Command".to_string(),
                    format!(
                        "Add-Type -AssemblyName System.Windows.Forms; \
                         $n = New-Object System.Windows.Forms.NotifyIcon; \
                         $n.Icon = [System.Drawing.SystemIcons]::Information; \
                         $n.Visible = $true; \
                         $n.ShowBalloonTip(4000, 'ruytdl', '{escaped}', [System.Windows.Forms.ToolTipIcon]::Info)"
                    ),
                ],
            )
        }
        _ => ("notify-send", vec!["ruytdl".to_string(), message.to_string()]),
    }
}

pub fn send_alert_notification(message: &str, no_alerts: bool) {
    if no_alerts || std::env::var("YTDL_NO_ALERTS").as_deref() == Ok("1") {
        return;
    }
    let home = crate::config::user_home_dir();
    let functions_sh = home.join(".config/shell/functions.sh");
    let msg = message.to_string();
    std::thread::spawn(move || {
        if functions_sh.is_file() {
            let ran = std::process::Command::new("zsh")
                .args([
                    "-c",
                    r#"source "$1" >/dev/null 2>&1 && alert "$2""#,
                    "_",
                    &functions_sh.to_string_lossy(),
                    &msg,
                ])
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status()
                .is_ok_and(|s| s.success());
            if ran {
                return;
            }
        }
        let (bin, args) = notification_command(&msg, std::env::consts::OS);
        let _ = std::process::Command::new(bin)
            .args(&args)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
    });
}

pub fn probe_track_summary(path: &Path) -> Option<String> {
    let tagged = lofty::read_from_path(path).ok()?;
    let props = tagged.properties();
    let secs = props.duration().as_secs();
    let bitrate = props.audio_bitrate().unwrap_or(0);
    let tag = tagged.primary_tag();
    let artist = tag.and_then(|t| t.artist()).unwrap_or_default();
    let album = tag.and_then(|t| t.album()).unwrap_or_default();
    let genre = tag.and_then(|t| t.genre()).unwrap_or_default();
    let cover_info = match tag.and_then(|t| t.pictures().first()) {
        Some(pic) => {
            let kb = (pic.data().len() as f64) / 1024.0;
            let mime = pic
                .mime_type()
                .map(|m| m.as_str())
                .unwrap_or("image");
            format!("Embedded ({kb:.1} KB, {mime})")
        }
        None => "None".to_string(),
    };
    Some(format!(
        "Artist:  {}\nAlbum:   {}\nGenre:   {}\nLength:  {:02}:{:02} ({} kbps)\nCover:   {}",
        if artist.is_empty() { "-" } else { &artist },
        if album.is_empty() { "-" } else { &album },
        if genre.is_empty() { "-" } else { &genre },
        secs / 60,
        secs % 60,
        bitrate,
        cover_info
    ))
}

pub fn extract_cover_art_bytes(path: &Path, media_kind: &str) -> Option<Vec<u8>> {
    if media_kind == "video" {
        for ext in ["jpg", "jpeg", "png", "webp"] {
            let cand = path.with_extension(ext);
            if cand.is_file() {
                if let Ok(bytes) = fs::read(cand) {
                    return Some(bytes);
                }
            }
        }
        return None;
    }
    let tagged = lofty::read_from_path(path).ok()?;
    let tag = tagged.primary_tag()?;
    let pic = tag.pictures().first()?;
    Some(pic.data().to_vec())
}

pub fn refresh_mpd_database() {
    let _ = std::process::Command::new("rmpc")
        .arg("update")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn();
}

pub fn write_audio_tags(path: &Path, updates: &Map<String, Value>) -> Result<()> {
    let mut tagged = lofty::read_from_path(path)
        .with_context(|| format!("Failed to read audio tags from {}", path.display()))?;
    if tagged.primary_tag().is_none() {
        let tag_type = match path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase()
            .as_str()
        {
            "opus" | "ogg" => TagType::VorbisComments,
            "m4a" | "mp4" => TagType::Mp4Ilst,
            _ => TagType::Id3v2,
        };
        tagged.insert_tag(Tag::new(tag_type));
    }
    let tag = tagged
        .primary_tag_mut()
        .ok_or_else(|| anyhow!("No writable tag container for {}", path.display()))?;

    for (key, val) in updates {
        let Some(text) = val.as_str().map(str::trim).filter(|s| !s.is_empty()) else {
            continue;
        };
        match key.as_str() {
            "title" => tag.set_title(text.to_string()),
            "artist" => tag.set_artist(text.to_string()),
            "album" => tag.set_album(text.to_string()),
            "genre" => tag.set_genre(text.to_string()),
            "comment" => tag.set_comment(text.to_string()),
            "album_artist" => {
                tag.insert_text(ItemKey::AlbumArtist, text.to_string());
            }
            "composer" => {
                tag.insert_text(ItemKey::Composer, text.to_string());
            }
            _ => {}
        }
    }

    tagged
        .save_to_path(path, WriteOptions::default())
        .with_context(|| format!("Failed to save tags to {}", path.display()))?;
    Ok(())
}

pub fn edit_entry_tags(
    archive_json: &Path,
    video_id: &str,
    tags: &Map<String, Value>,
    dry_run: bool,
) -> Result<String> {
    if !archive_json.is_file() {
        return Err(anyhow!(
            "History archive not found: {}",
            archive_json.display()
        ));
    }
    let raw = fs::read_to_string(archive_json)?;
    let doc: Value = serde_json::from_str(&raw)?;
    let entry = doc
        .get("entries")
        .and_then(|v| v.get(video_id))
        .ok_or_else(|| anyhow!("Unknown video_id: {video_id}"))?;
    let primary = entry
        .get("primary_file")
        .and_then(|v| v.as_str())
        .ok_or_else(|| anyhow!("Missing primary_file for {video_id}"))?;
    let path = expand_tilde(primary);
    if !path.is_file() {
        return Err(anyhow!("Audio file missing: {}", path.display()));
    }
    if dry_run {
        return Ok(format!(
            "[dry-run] Would update {} with {} tag(s).",
            path.display(),
            tags.len()
        ));
    }

    let backup = create_timestamped_backup(&path, Some("edit-tags"))?
        .ok_or_else(|| anyhow!("Could not create backup for {}", path.display()))?;
    if let Err(err) = write_audio_tags(&path, tags) {
        restore_backups(&[(path.clone(), backup)]);
        return Err(err);
    }
    refresh_mpd_database();
    Ok(format!(
        "Updated tags for {}. Backup retained: {}",
        path.display(),
        backup.display()
    ))
}

fn infer_genre(rel_path: &str, existing_genre: Option<&str>, album: Option<&str>) -> String {
    if let Some(g) = existing_genre.map(str::trim).filter(|s| !s.is_empty()) {
        return g.to_string();
    }
    let low = rel_path.to_ascii_lowercase();
    let alb = album.unwrap_or("").to_ascii_lowercase();
    if low.contains("acoustic covers") || alb == "cover song" {
        return "Acoustic Cover".to_string();
    }
    if [
        "cosmere",
        "kaladin",
        "stormlight",
        "mistborn",
        "hedwig",
        "imperial march",
        "daredevil",
        "test drive",
    ]
    .iter()
    .any(|k| low.contains(k) || alb.contains(k))
    {
        return "Soundtrack".to_string();
    }
    if ["shangri-la", "zoltraak", "slime", "lumos"]
        .iter()
        .any(|k| low.contains(k))
    {
        return "Anime".to_string();
    }
    if [
        "one direction",
        "midnight memories",
        "girl of your dreams",
        "rasputin",
        "never gonna give you up",
    ]
    .iter()
    .any(|k| low.contains(k) || alb.contains(k))
    {
        return "Pop".to_string();
    }
    "Music".to_string()
}

pub fn backfill_tags(audio_dir: &Path, archive_json: &Path, dry_run: bool) -> Result<String> {
    if !audio_dir.is_dir() {
        return Ok(format!("Audio directory not found: {}", audio_dir.display()));
    }

    let mut url_by_file: HashMap<PathBuf, String> = HashMap::new();
    if archive_json.is_file() {
        if let Ok(raw) = fs::read_to_string(archive_json) {
            if let Ok(doc) = serde_json::from_str::<Value>(&raw) {
                if let Some(entries) = doc.get("entries").and_then(|v| v.as_object()) {
                    for entry in entries.values() {
                        let Some(url) = entry.get("webpage_url").and_then(|v| v.as_str()) else {
                            continue;
                        };
                        if let Some(pf) = entry.get("primary_file").and_then(|v| v.as_str()) {
                            url_by_file.insert(expand_tilde(pf), url.to_string());
                        }
                    }
                }
            }
        }
    }

    let mut files = Vec::new();
    collect_audio_files(audio_dir, &mut files);
    files.sort();

    let mut updated = 0usize;
    let mut skipped = 0usize;
    let total = files.len();

    for (idx, fp) in files.into_iter().enumerate() {
        let name = fp
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        if !dry_run {
            render_cli_progress("Backfill Tags", idx + 1, total, &name);
        }
        let Ok(tagged) = lofty::read_from_path(&fp) else {
            skipped += 1;
            continue;
        };
        let tag = tagged.primary_tag();
        let existing_genre = tag.and_then(|t| t.genre()).map(|s| s.to_string());
        let existing_comment = tag.and_then(|t| t.comment()).map(|s| s.to_string());
        let album = tag.and_then(|t| t.album()).map(|s| s.to_string());

        let rel = fp
            .strip_prefix(audio_dir)
            .unwrap_or(&fp)
            .to_string_lossy()
            .to_string();
        let mut updates = Map::new();
        if existing_genre
            .as_deref()
            .map(str::trim)
            .unwrap_or("")
            .is_empty()
        {
            updates.insert(
                "genre".to_string(),
                Value::String(infer_genre(
                    &rel,
                    existing_genre.as_deref(),
                    album.as_deref(),
                )),
            );
        }
        if existing_comment
            .as_deref()
            .map(str::trim)
            .unwrap_or("")
            .is_empty()
        {
            if let Some(url) = url_by_file.get(&fp) {
                updates.insert("comment".to_string(), Value::String(url.clone()));
            }
        }
        if updates.is_empty() {
            skipped += 1;
            continue;
        }
        if dry_run {
            updated += 1;
            continue;
        }
        let backup = create_timestamped_backup(&fp, Some("backfill-tags"))?;
        if let Err(err) = write_audio_tags(&fp, &updates) {
            if let Some(bak) = backup {
                restore_backups(&[(fp.clone(), bak)]);
            }
            return Err(err);
        }
        updated += 1;
    }

    let prefix = if dry_run { "[dry-run] " } else { "" };
    Ok(format!(
        "{prefix}Backfill complete: updated={updated}, skipped={skipped}."
    ))
}

fn fnv1a_hex(input: &str) -> String {
    let mut hash: u64 = 0xcbf29ce484222325;
    for b in input.as_bytes() {
        hash ^= *b as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("{hash:016x}")
}

fn extract_yt_id_from_url(url: &str) -> Option<String> {
    if let Some(pos) = url.find("youtu.be/") {
        let id = url[pos + 9..].split(&['?', '&', '/'][..]).next().unwrap_or("");
        if !id.is_empty() {
            return Some(id.to_string());
        }
    }
    if let Some((_, q)) = url.split_once('?') {
        for part in q.split('&') {
            if let Some(id) = part.strip_prefix("v=") {
                if !id.is_empty() {
                    return Some(id.to_string());
                }
            }
        }
    }
    None
}

fn collect_video_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = fs::read_dir(dir) else {
        return;
    };
    for entry in rd.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if path.file_name().and_then(|n| n.to_str()) == Some(BACKUP_DIR_NAME) {
                continue;
            }
            collect_video_files(&path, out);
        } else if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
            if matches!(
                ext.to_ascii_lowercase().as_str(),
                "mp4" | "mkv" | "webm" | "mov" | "avi" | "m4v"
            ) {
                out.push(path);
            }
        }
    }
}

pub fn track_untracked(
    audio_dir: &Path,
    video_dir: &Path,
    archive_json: &Path,
    dry_run: bool,
) -> Result<String> {
    let mut doc: Value = if archive_json.is_file() {
        serde_json::from_str(&fs::read_to_string(archive_json)?)
            .unwrap_or_else(|_| serde_json::json!({ "schema_version": 2, "entries": {} }))
    } else {
        serde_json::json!({ "schema_version": 2, "entries": {} })
    };
    if doc.get("schema_version").is_none() {
        doc["schema_version"] = serde_json::json!(2);
    }
    if !doc["entries"].is_object() {
        doc["entries"] = serde_json::json!({});
    }

    let entries = doc["entries"].as_object_mut().unwrap();
    let mut tracked_paths = std::collections::HashSet::new();
    for entry in entries.values() {
        if let Some(pf) = entry.get("primary_file").and_then(|v| v.as_str()) {
            let p = expand_tilde(pf);
            tracked_paths.insert(p.canonicalize().unwrap_or(p));
        }
        if let Some(arr) = entry.get("files").and_then(|v| v.as_array()) {
            for f in arr {
                if let Some(s) = f.as_str() {
                    let p = expand_tilde(s);
                    tracked_paths.insert(p.canonicalize().unwrap_or(p));
                }
            }
        }
    }

    let mut audio_files = Vec::new();
    if audio_dir.is_dir() {
        collect_audio_files(audio_dir, &mut audio_files);
    }
    let mut video_files = Vec::new();
    if video_dir.is_dir() {
        collect_video_files(video_dir, &mut video_files);
    }

    let mut added_audio = 0usize;
    let mut added_video = 0usize;

    for (kind, files) in [("audio", audio_files), ("video", video_files)] {
        for p in files {
            let canon = p.canonicalize().unwrap_or_else(|_| p.clone());
            if tracked_paths.contains(&canon) {
                continue;
            }
            let mut title = p
                .file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_else(|| "Unknown".to_string());
            let mut webpage_url: Option<String> = None;

            if kind == "audio" {
                if let Ok(tagged) = lofty::read_from_path(&p) {
                    if let Some(tag) = tagged.primary_tag() {
                        if let Some(t) = tag.title().filter(|s| !s.trim().is_empty()) {
                            title = t.to_string();
                        }
                        if let Some(c) = tag.comment().filter(|s| s.starts_with("http://") || s.starts_with("https://")) {
                            webpage_url = Some(c.to_string());
                        }
                    }
                }
            }

            let base_id = webpage_url
                .as_deref()
                .and_then(extract_yt_id_from_url)
                .unwrap_or_else(|| format!("local-{}", fnv1a_hex(&canon.to_string_lossy())));
            let mut vid = base_id.clone();
            let mut n = 1usize;
            while entries.contains_key(&vid) {
                vid = format!("{base_id}-{n}");
                n += 1;
            }

            let path_str = canon.display().to_string();
            let ts = chrono::Utc::now().to_rfc3339();
            entries.insert(
                vid.clone(),
                serde_json::json!({
                    "video_id": vid,
                    "title": title,
                    "media_kind": kind,
                    "primary_file": path_str,
                    "files": [path_str],
                    "webpage_url": webpage_url,
                    "downloaded_at": ts,
                }),
            );
            tracked_paths.insert(canon);
            if kind == "audio" {
                added_audio += 1;
            } else {
                added_video += 1;
            }
        }
    }

    let total_added = added_audio + added_video;
    if dry_run {
        return Ok(format!(
            "[dry-run] Would add {total_added} untracked file(s) ({added_audio} audio, {added_video} video) to download_history.json."
        ));
    }
    if total_added == 0 {
        return Ok("All audio and video files on disk are already tracked.".to_string());
    }

    let backup = create_timestamped_backup(archive_json, Some("track-untracked"))?;
    let total_entries = entries.len();
    if let Err(err) = atomic_write_json(archive_json, &doc) {
        if let Some(bak) = backup {
            restore_backups(&[(archive_json.to_path_buf(), bak)]);
        }
        return Err(err);
    }
    Ok(format!(
        "Tracked {total_added} untracked file(s) ({added_audio} audio, {added_video} video). Total in history: {total_entries}."
    ))
}

pub fn collect_audio_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = fs::read_dir(dir) else {
        return;
    };
    for entry in rd.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if path.file_name().and_then(|n| n.to_str()) == Some(BACKUP_DIR_NAME) {
                continue;
            }
            collect_audio_files(&path, out);
        } else if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
            if matches!(ext.to_ascii_lowercase().as_str(), "mp3" | "m4a" | "opus") {
                out.push(path);
            }
        }
    }
}

/// Generate MPD `.m3u` playlists (`Recent.m3u` + per-genre playlists with >= 3 tracks).
pub fn generate_playlists(
    archive_json: &Path,
    audio_dir: &Path,
    playlist_dir: &Path,
    dry_run: bool,
) -> Result<String> {
    use lofty::prelude::{Accessor, TaggedFileExt};
    use std::collections::BTreeMap;

    if !archive_json.is_file() {
        return Ok(format!("Archive not found: {}", archive_json.display()));
    }
    let doc: Value = serde_json::from_str(&fs::read_to_string(archive_json)?)?;
    let Some(entries) = doc.get("entries").and_then(|v| v.as_object()) else {
        return Ok("No entries found in download_history.json.".to_string());
    };

    let rel_or_abs = |p: &Path| -> String {
        p.strip_prefix(audio_dir)
            .map(|r| r.display().to_string())
            .unwrap_or_else(|_| p.display().to_string())
    };

    let mut recent: Vec<(String, String)> = Vec::new();
    let mut by_genre: BTreeMap<String, Vec<String>> = BTreeMap::new();

    for (_vid, entry) in entries {
        if entry.get("media_kind").and_then(|v| v.as_str()) == Some("video") {
            continue;
        }
        let Some(pf) = entry.get("primary_file").and_then(|v| v.as_str()) else {
            continue;
        };
        let p = PathBuf::from(pf);
        if !p.is_file() {
            continue;
        }
        let line = rel_or_abs(&p);
        let dt = entry
            .get("downloaded_at")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        recent.push((dt, line.clone()));

        if let Ok(tagged) = lofty::read_from_path(&p) {
            if let Some(tag) = tagged.primary_tag() {
                if let Some(g) = tag.genre().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()) {
                    let safe_g: String = g
                        .chars()
                        .map(|c| if c.is_ascii_alphanumeric() || c == ' ' || c == '-' { c } else { '_' })
                        .collect();
                    by_genre.entry(safe_g).or_default().push(line);
                }
            }
        }
    }

    recent.sort_by(|a, b| b.0.cmp(&a.0));
    let recent_lines: Vec<String> = recent.into_iter().take(50).map(|(_, l)| l).collect();
    let mut playlists: Vec<(String, Vec<String>)> = Vec::new();
    if !recent_lines.is_empty() {
        playlists.push(("Recent.m3u".to_string(), recent_lines));
    }
    for (genre, tracks) in by_genre {
        if tracks.len() >= 3 {
            playlists.push((format!("{genre}.m3u"), tracks));
        }
    }

    if dry_run {
        return Ok(format!(
            "[dry-run] Would write {} playlist(s) to {}",
            playlists.len(),
            playlist_dir.display()
        ));
    }
    fs::create_dir_all(playlist_dir)?;
    for (name, lines) in &playlists {
        fs::write(playlist_dir.join(name), format!("{}\n", lines.join("\n")))?;
    }
    refresh_mpd_database();
    Ok(format!(
        "Generated {} playlist(s) in {}",
        playlists.len(),
        playlist_dir.display()
    ))
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct LibraryStats {
    pub total_entries: usize,
    pub audio_count: usize,
    pub video_count: usize,
    pub present_count: usize,
    pub missing_count: usize,
    pub total_media_bytes: u64,
    pub by_extension: std::collections::BTreeMap<String, usize>,
}

pub fn compute_library_stats(archive_json: &Path) -> Result<LibraryStats> {
    let mut stats = LibraryStats {
        total_entries: 0,
        audio_count: 0,
        video_count: 0,
        present_count: 0,
        missing_count: 0,
        total_media_bytes: 0,
        by_extension: std::collections::BTreeMap::new(),
    };
    if !archive_json.is_file() {
        return Ok(stats);
    }
    let doc: Value = serde_json::from_str(&fs::read_to_string(archive_json)?)?;
    let Some(entries) = doc.get("entries").and_then(|v| v.as_object()) else {
        return Ok(stats);
    };
    stats.total_entries = entries.len();
    for (_vid, entry) in entries {
        if entry.get("media_kind").and_then(|v| v.as_str()) == Some("video") {
            stats.video_count += 1;
        } else {
            stats.audio_count += 1;
        }
        let pf = entry.get("primary_file").and_then(|v| v.as_str()).unwrap_or("");
        let p = Path::new(pf);
        if !pf.is_empty() && p.is_file() {
            stats.present_count += 1;
            if let Ok(meta) = p.metadata() {
                stats.total_media_bytes += meta.len();
            }
            let ext = p
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("unknown")
                .to_ascii_lowercase();
            *stats.by_extension.entry(ext).or_insert(0) += 1;
        } else {
            stats.missing_count += 1;
        }
    }
    Ok(stats)
}

pub fn export_catalog(archive_json: &Path, format: &str) -> Result<String> {
    if !archive_json.is_file() {
        return Ok(String::new());
    }
    let doc: Value = serde_json::from_str(&fs::read_to_string(archive_json)?)?;
    let Some(entries) = doc.get("entries").and_then(|v| v.as_object()) else {
        return Ok(String::new());
    };
    match format.trim().to_ascii_lowercase().as_str() {
        "json" => Ok(serde_json::to_string_pretty(&doc)?),
        "csv" => {
            let mut out = String::from("video_id,title,media_kind,status,primary_file,webpage_url\n");
            let esc = |s: &str| format!("\"{}\"", s.replace('"', "\"\""));
            for (vid, e) in entries {
                let title = e.get("title").and_then(|v| v.as_str()).unwrap_or("");
                let kind = e.get("media_kind").and_then(|v| v.as_str()).unwrap_or("audio");
                let pf = e.get("primary_file").and_then(|v| v.as_str()).unwrap_or("");
                let url = e.get("webpage_url").and_then(|v| v.as_str()).unwrap_or("");
                let st = if !pf.is_empty() && Path::new(pf).is_file() { "present" } else { "missing" };
                out.push_str(&format!(
                    "{},{},{},{},{},{}\n",
                    esc(vid),
                    esc(title),
                    esc(kind),
                    esc(st),
                    esc(pf),
                    esc(url)
                ));
            }
            Ok(out)
        }
        _ => {
            let mut out = String::from("| ID | Title | Type | Status |\n| --- | --- | --- | --- |\n");
            for (vid, e) in entries {
                let title = e.get("title").and_then(|v| v.as_str()).unwrap_or("").replace('|', "\\|");
                let kind = e.get("media_kind").and_then(|v| v.as_str()).unwrap_or("audio");
                let pf = e.get("primary_file").and_then(|v| v.as_str()).unwrap_or("");
                let st = if !pf.is_empty() && Path::new(pf).is_file() { "present" } else { "missing" };
                out.push_str(&format!("| {vid} | {title} | {kind} | {st} |\n"));
            }
            Ok(out)
        }
    }
}

pub async fn normalize_loudness(
    archive_json: &Path,
    target_id: Option<&str>,
    target_url: Option<&str>,
    target_path: Option<&str>,
    dry_run: bool,
) -> Result<String> {
    let media_path = if let Some(p) = target_path.map(str::trim).filter(|s| !s.is_empty()) {
        PathBuf::from(p)
    } else {
        let vid = crate::backend::download::resolve_entry_id(
            archive_json,
            target_id,
            target_url,
            target_path,
        )?;
        let doc: Value = serde_json::from_str(&fs::read_to_string(archive_json)?)?;
        let pf = doc
            .get("entries")
            .and_then(|e| e.get(&vid))
            .and_then(|e| e.get("primary_file"))
            .and_then(|v| v.as_str())
            .ok_or_else(|| anyhow!("No primary_file recorded for {vid}"))?;
        PathBuf::from(pf)
    };
    if !media_path.is_file() {
        return Err(anyhow!("File does not exist: {}", media_path.display()));
    }
    if dry_run {
        return Ok(format!(
            "[dry-run] Would normalize loudness (-14 LUFS) for {} (backup in .pyytdl_backups).",
            media_path.display()
        ));
    }
    let _ = create_timestamped_backup(&media_path, Some("normalize"))?;
    let cover_art = extract_cover_art_bytes(&media_path, "audio");
    let ext = media_path.extension().and_then(|e| e.to_str()).unwrap_or("opus");
    let tmp_out = media_path.with_extension(format!("norm.{ext}"));
    let out = tokio::process::Command::new("ffmpeg")
        .args(["-y", "-i"])
        .arg(&media_path)
        .args(["-vn", "-af", "loudnorm=I=-14:TP=-1.5:LRA=11", "-map_metadata", "0"])
        .arg(&tmp_out)
        .output()
        .await?;
    if !out.status.success() || !tmp_out.is_file() {
        let _ = fs::remove_file(&tmp_out);
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(anyhow!("ffmpeg loudnorm failed: {err}"));
    }
    if fs::rename(&tmp_out, &media_path).is_err() {
        fs::copy(&tmp_out, &media_path)?;
        let _ = fs::remove_file(&tmp_out);
    }
    if let Some(art) = cover_art {
        let _ = crate::backend::download::embed_cover_art_bytes(&media_path, art);
    }
    Ok(format!(
        "Normalized loudness (-14 LUFS) for {} (backup in .pyytdl_backups).",
        media_path.display()
    ))
}
