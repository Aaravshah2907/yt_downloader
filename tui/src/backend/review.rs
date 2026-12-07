use std::fs;
use std::io::{self, Write};
use std::path::Path;
use std::time::Duration;

use anyhow::Result;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::backup::{atomic_write_json, create_timestamped_backup, restore_backups};
use super::ops::write_audio_tags;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ReviewItem {
    pub file: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub artist: String,
    #[serde(default)]
    pub album: String,
    #[serde(default)]
    pub album_artist: String,
    #[serde(default)]
    pub composer: String,
    #[serde(default)]
    pub yt_url: String,
}

#[derive(Deserialize)]
struct MbSearchResp {
    #[serde(default)]
    recordings: Vec<MbRecording>,
}

#[derive(Deserialize)]
struct MbRecording {
    title: Option<String>,
    #[serde(rename = "artist-credit", default)]
    artist_credit: Vec<MbArtistCredit>,
    #[serde(default)]
    releases: Vec<MbRelease>,
}

#[derive(Deserialize)]
struct MbArtistCredit {
    name: Option<String>,
}

#[derive(Deserialize)]
struct MbRelease {
    title: Option<String>,
}

pub async fn lookup_musicbrainz(
    client: &Client,
    title: &str,
    artist: &str,
) -> Option<Map<String, Value>> {
    let t = title.trim();
    if t.is_empty() {
        return None;
    }
    let query = if artist.trim().is_empty() {
        format!("recording:\"{t}\"")
    } else {
        format!("recording:\"{t}\" AND artist:\"{}\"", artist.trim())
    };
    let resp = client
        .get("https://musicbrainz.org/ws/2/recording/")
        .query(&[("query", query.as_str()), ("fmt", "json"), ("limit", "3")])
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let data: MbSearchResp = resp.json().await.ok()?;
    let rec = data.recordings.into_iter().next()?;
    let matched_title = rec.title.filter(|s| !s.trim().is_empty())?;
    let matched_artist = rec
        .artist_credit
        .into_iter()
        .filter_map(|c| c.name)
        .collect::<Vec<_>>()
        .join(", ");
    let matched_album = rec
        .releases
        .into_iter()
        .filter_map(|r| r.title)
        .next()
        .unwrap_or_default();

    let mut map = Map::new();
    map.insert("title".to_string(), Value::String(matched_title));
    if !matched_artist.is_empty() {
        map.insert("artist".to_string(), Value::String(matched_artist.clone()));
        map.insert("album_artist".to_string(), Value::String(matched_artist));
    }
    if !matched_album.is_empty() {
        map.insert("album".to_string(), Value::String(matched_album));
    }
    Some(map)
}

pub async fn review_metadata(
    audio_dir: &Path,
    dry_run: bool,
    interactive: bool,
) -> Result<String> {
    let review_path = audio_dir.join("metadata_review.json");
    if !review_path.is_file() {
        return Ok("No tracks pending metadata review.".to_string());
    }
    let raw = fs::read_to_string(&review_path)?;
    let items: Vec<ReviewItem> = serde_json::from_str(&raw).unwrap_or_default();
    if items.is_empty() {
        return Ok("No tracks pending metadata review.".to_string());
    }

    let client = Client::builder()
        .timeout(Duration::from_secs(6))
        .user_agent("yt-downloader/1.0 (https://github.com/Aaravshah2907)")
        .build()?;

    let mut still_failed = Vec::new();
    let mut resolved_count = 0usize;
    let mut log = Vec::new();

    for (idx, item) in items.iter().enumerate() {
        let fpath = Path::new(&item.file);
        if !fpath.is_file() {
            continue;
        }
        if idx > 0 {
            tokio::time::sleep(Duration::from_millis(1100)).await;
        }
        if let Some(mb) = lookup_musicbrainz(&client, &item.title, &item.artist).await {
            if dry_run {
                let t = mb.get("title").and_then(|v| v.as_str()).unwrap_or("");
                let a = mb.get("artist").and_then(|v| v.as_str()).unwrap_or("");
                log.push(format!("[dry-run] Would update {}: {a} - {t}", item.file));
                still_failed.push(item.clone());
                continue;
            }
            if let Some(bak) = create_timestamped_backup(fpath, Some("review-metadata"))? {
                if write_audio_tags(fpath, &mb).is_ok() {
                    resolved_count += 1;
                    log.push(format!("[✓] Resolved {}", item.file));
                    continue;
                }
                restore_backups(&[(fpath.to_path_buf(), bak)]);
            }
        }
        still_failed.push(item.clone());
    }

    if dry_run {
        log.push(format!(
            "[dry-run] Review preview complete. Would keep {} unresolved item(s).",
            still_failed.len()
        ));
        return Ok(log.join("\n"));
    }

    let mut remaining = Vec::new();
    if interactive && !still_failed.is_empty() {
        for (i, item) in still_failed.iter().enumerate() {
            println!("\n[{}/{}] Unresolved: {}", i + 1, still_failed.len(), item.file);
            println!("  Title:  {}", item.title);
            println!("  Artist: {}", item.artist);
            println!("  Album:  {}", item.album);
            print!("  Action: [m] Manual, [k] Keep, [d] Dismiss, [q] Quit > ");
            io::stdout().flush()?;
            let mut choice = String::new();
            io::stdin().read_line(&mut choice)?;
            match choice.trim().to_ascii_lowercase().as_str() {
                "q" => {
                    remaining.extend(still_failed[i..].iter().cloned());
                    break;
                }
                "d" => continue,
                "m" => {
                    let new_title = prompt_default("Title", &item.title)?;
                    let new_artist = prompt_default("Artist", &item.artist)?;
                    let new_album = prompt_default("Album", &item.album)?;
                    let mut tags = Map::new();
                    if !new_title.is_empty() { tags.insert("title".into(), Value::String(new_title)); }
                    if !new_artist.is_empty() { tags.insert("artist".into(), Value::String(new_artist)); }
                    if !new_album.is_empty() { tags.insert("album".into(), Value::String(new_album)); }
                    let fpath = Path::new(&item.file);
                    if let Some(bak) = create_timestamped_backup(fpath, Some("review-metadata"))? {
                        if write_audio_tags(fpath, &tags).is_ok() {
                            resolved_count += 1;
                            println!("  [✓] Updated tags. Backup: {}", bak.display());
                            continue;
                        }
                        restore_backups(&[(fpath.to_path_buf(), bak)]);
                    }
                    remaining.push(item.clone());
                }
                _ => remaining.push(item.clone()),
            }
        }
    } else {
        remaining = still_failed;
    }

    if remaining != items {
        let _ = create_timestamped_backup(&review_path, Some("review-metadata"))?;
        atomic_write_json(&review_path, &serde_json::to_value(&remaining)?)?;
    }

    log.push(format!(
        "Review complete: resolved={resolved_count}, remaining={}.",
        remaining.len()
    ));
    Ok(log.join("\n"))
}

fn prompt_default(label: &str, default: &str) -> Result<String> {
    print!("  {label} [{default}]: ");
    io::stdout().flush()?;
    let mut line = String::new();
    io::stdin().read_line(&mut line)?;
    let trimmed = line.trim();
    if trimmed.is_empty() {
        Ok(default.to_string())
    } else {
        Ok(trimmed.to_string())
    }
}
