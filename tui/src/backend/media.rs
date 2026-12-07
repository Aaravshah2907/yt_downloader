use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{anyhow, Result};
use lofty::file::{AudioFile, TaggedFileExt};
use lofty::prelude::Accessor;
use reqwest::Client;
use serde::Deserialize;
use tokio::process::Command;
use tokio::sync::Semaphore;

use super::backup::{build_backup_path, BACKUP_DIR_NAME};
use super::download::embed_cover_art_bytes;
use super::logger::TuiLogger;
use super::ops::{
    collect_audio_files, extract_cover_art_bytes, refresh_mpd_database, repair_history,
    send_alert_notification,
};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LrcLibItem {
    synced_lyrics: Option<String>,
    plain_lyrics: Option<String>,
}

pub fn pick_lyrics_text(synced: Option<&str>, plain: Option<&str>) -> Option<String> {
    if let Some(s) = synced.map(str::trim).filter(|s| !s.is_empty()) {
        return Some(format!("{s}\n"));
    }
    plain
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| format!("{s}\n"))
}

pub async fn sync_lyrics(
    audio_dir: &Path,
    lyrics_dir: &Path,
    dry_run: bool,
    logger: Arc<TuiLogger>,
) -> Result<String> {
    if !audio_dir.is_dir() {
        return Ok(format!("Audio directory not found: {}", audio_dir.display()));
    }

    let mut files = Vec::new();
    collect_audio_files(audio_dir, &mut files);
    files.sort();

    let mut missing = Vec::new();
    let mut skipped = 0usize;
    for fp in files {
        let Ok(rel) = fp.strip_prefix(audio_dir) else {
            continue;
        };
        let lrc_out = lyrics_dir
            .join("Yt-Music")
            .join(rel)
            .with_extension("lrc");
        if lrc_out.is_file() {
            skipped += 1;
        } else {
            missing.push((fp, lrc_out));
        }
    }

    if dry_run {
        return Ok(format!(
            "[dry-run] Would sync lyrics for {} track(s) (skipped {skipped} existing).",
            missing.len()
        ));
    }

    if missing.is_empty() {
        return Ok(format!("All {skipped} track(s) already have .lrc files."));
    }

    let client = Client::builder()
        .timeout(Duration::from_secs(6))
        .user_agent("pyytdl-tui/0.1")
        .build()?;

    let mut saved = 0usize;
    let mut missed = 0usize;

    for (fp, lrc_out) in missing {
        let (title, artist, album, dur_secs) = match lofty::read_from_path(&fp) {
            Ok(tagged) => {
                let tag = tagged.primary_tag();
                let title = tag
                    .and_then(|t| t.title())
                    .map(|s| s.to_string())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| {
                        fp.file_stem()
                            .map(|s| s.to_string_lossy().to_string())
                            .unwrap_or_default()
                    });
                let artist = tag
                    .and_then(|t| t.artist())
                    .map(|s| s.to_string())
                    .unwrap_or_default();
                let album = tag
                    .and_then(|t| t.album())
                    .map(|s| s.to_string())
                    .unwrap_or_default();
                let dur = tagged.properties().duration().as_secs();
                (title, artist, album, dur)
            }
            Err(_) => {
                missed += 1;
                continue;
            }
        };

        let mut query = vec![("track_name", title.clone())];
        if !artist.is_empty() {
            query.push(("artist_name", artist.clone()));
        }
        if !album.is_empty() {
            query.push(("album_name", album));
        }
        if dur_secs > 0 {
            query.push(("duration", dur_secs.to_string()));
        }

        let lyrics_opt = match client
            .get("https://lrclib.net/api/get")
            .query(&query)
            .send()
            .await
        {
            Ok(resp) if resp.status().is_success() => resp
                .json::<LrcLibItem>()
                .await
                .ok()
                .and_then(|item| pick_lyrics_text(item.synced_lyrics.as_deref(), item.plain_lyrics.as_deref())),
            _ => None,
        };

        let lyrics_text = if lyrics_opt.is_some() {
            lyrics_opt
        } else {
            let q = if artist.is_empty() {
                title.clone()
            } else {
                format!("{artist} {title}")
            };
            match client
                .get("https://lrclib.net/api/search")
                .query(&[("q", q)])
                .send()
                .await
            {
                Ok(resp) if resp.status().is_success() => resp
                    .json::<Vec<LrcLibItem>>()
                    .await
                    .ok()
                    .and_then(|items| {
                        items.into_iter().find_map(|item| {
                            pick_lyrics_text(
                                item.synced_lyrics.as_deref(),
                                item.plain_lyrics.as_deref(),
                            )
                        })
                    }),
                Err(e) => {
                    logger.log_err("sync-lyrics", &format!("lrclib search failed for {title}: {e}"));
                    None
                }
                _ => None,
            }
        };

        if let Some(text) = lyrics_text {
            if let Some(parent) = lrc_out.parent() {
                let _ = fs::create_dir_all(parent);
            }
            if fs::write(&lrc_out, text).is_ok() {
                logger.log_out("sync-lyrics", &format!("Saved {}", lrc_out.display()));
                saved += 1;
            } else {
                missed += 1;
            }
        } else {
            missed += 1;
        }
    }

    Ok(format!(
        "Lyrics sync complete: saved={saved}, skipped={skipped}, missed={missed}."
    ))
}

fn copy_dir_excluding_backups(src: &Path, dst: &Path) -> Result<()> {
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let name = entry.file_name();
        if name.to_string_lossy() == BACKUP_DIR_NAME {
            continue;
        }
        let from = entry.path();
        let to = dst.join(&name);
        if from.is_dir() {
            copy_dir_excluding_backups(&from, &to)?;
        } else if from.is_file() {
            fs::copy(&from, &to)?;
        }
    }
    Ok(())
}

pub async fn optimize_library(
    audio_dir: &Path,
    archive_json: &Path,
    dry_run: bool,
    logger: Arc<TuiLogger>,
) -> Result<String> {
    if !audio_dir.is_dir() {
        return Ok(format!("Audio directory not found: {}", audio_dir.display()));
    }

    let mut all_audio = Vec::new();
    collect_audio_files(audio_dir, &mut all_audio);
    let targets: Vec<PathBuf> = all_audio
        .into_iter()
        .filter(|p| {
            p.extension()
                .and_then(|e| e.to_str())
                .map(|e| matches!(e.to_ascii_lowercase().as_str(), "mp3" | "m4a"))
                .unwrap_or(false)
        })
        .collect();

    if targets.is_empty() {
        return Ok("No MP3/M4A files found to optimize.".to_string());
    }

    let before_bytes: u64 = targets
        .iter()
        .filter_map(|p| fs::metadata(p).ok().map(|m| m.len()))
        .sum();
    let before_mb = before_bytes as f64 / (1024.0 * 1024.0);

    if dry_run {
        let est_saved = before_mb * 0.55;
        return Ok(format!(
            "[dry-run] Would convert {} MP3/M4A file(s) ({before_mb:.1} MB, est. saved {est_saved:.1} MB) to 128k Opus.",
            targets.len()
        ));
    }

    let bak_dir = build_backup_path(
        &audio_dir.join("library"),
        Some("optimize-library"),
        Some("bak"),
        None,
    )?;
    copy_dir_excluding_backups(audio_dir, &bak_dir)?;
    logger.log_out(
        "optimize-library",
        &format!("Created full backup at {}", bak_dir.display()),
    );

    let sem = Arc::new(Semaphore::new(4));
    let mut handles = Vec::with_capacity(targets.len());

    for src in targets {
        let sem = sem.clone();
        let logger = logger.clone();
        handles.push(tokio::spawn(async move {
            let _permit = sem.acquire().await.map_err(|e| anyhow!("{e}"))?;
            let dst = src.with_extension("opus");
            let status = Command::new("ffmpeg")
                .args(["-y", "-i"])
                .arg(&src)
                .args(["-c:a", "libopus", "-b:a", "128k", "-vn"])
                .arg(&dst)
                .output()
                .await?;
            if !status.status.success() || !dst.is_file() {
                let err = String::from_utf8_lossy(&status.stderr);
                logger.log_err("optimize-library", &format!("ffmpeg failed for {}: {err}", src.display()));
                return Ok::<Option<(PathBuf, PathBuf)>, anyhow::Error>(None);
            }
            if lofty::read_from_path(&dst).is_err() {
                let _ = fs::remove_file(&dst);
                return Ok(None);
            }
            // Preserve embedded cover art (padded to square <=600x600 JPEG) into the converted Opus file.
            if let Some(art_bytes) = extract_cover_art_bytes(&src, "audio") {
                if let Ok(img) = image::load_from_memory(&art_bytes) {
                    let target = img.width().max(img.height()).min(600).max(1);
                    let fitted = img.resize(target, target, image::imageops::FilterType::Triangle).to_rgb8();
                    let mut canvas = image::RgbImage::from_pixel(target, target, image::Rgb([0, 0, 0]));
                    let x_off = (target - fitted.width()) / 2;
                    let y_off = (target - fitted.height()) / 2;
                    image::imageops::overlay(&mut canvas, &fitted, x_off as i64, y_off as i64);
                    let mut jpg_out = std::io::Cursor::new(Vec::new());
                    if image::DynamicImage::ImageRgb8(canvas)
                        .write_to(&mut jpg_out, image::ImageFormat::Jpeg)
                        .is_ok()
                    {
                        if let Err(err) = embed_cover_art_bytes(&dst, jpg_out.into_inner()) {
                            logger.log_err("optimize-library", &format!("Cover embed warning for {}: {err}", dst.display()));
                        }
                    }
                }
            }
            Ok(Some((src, dst)))
        }));
    }

    let mut converted = Vec::new();
    let mut failed = 0usize;
    for h in handles {
        match h.await {
            Ok(Ok(Some(pair))) => converted.push(pair),
            _ => failed += 1,
        }
    }

    let mut after_bytes = 0u64;
    for (src, dst) in &converted {
        if let Ok(m) = fs::metadata(dst) {
            after_bytes += m.len();
        }
        let _ = fs::remove_file(src);
    }

    let repair_msg = repair_history(archive_json, false).unwrap_or_else(|e| e.to_string());
    refresh_mpd_database();
    send_alert_notification(&format!("ruytdl Optimized {} file(s)", converted.len()), false);
    let after_mb = after_bytes as f64 / (1024.0 * 1024.0);
    let msg = format!(
        "Optimized {} file(s) (failed={failed}): {before_mb:.1} MB -> {after_mb:.1} MB. {repair_msg}. Backup: {}",
        converted.len(),
        bak_dir.display()
    );
    logger.log_out("optimize-library", &msg);
    Ok(msg)
}
