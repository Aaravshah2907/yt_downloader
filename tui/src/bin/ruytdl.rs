use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;

use anyhow::{anyhow, Result};
use clap::{CommandFactory, Parser};
use clap_complete::{generate, Shell};
use serde_json::json;

use pyytdl_tui::backend::backup::clean_backups;
use pyytdl_tui::backend::download::{
    self, backfill_covers, delete_entry, download_subtitles, preview_info, redownload_all,
    refresh_artwork, resolve_entry_id, NativeJobState,
};
use pyytdl_tui::backend::logger::TuiLogger;
use pyytdl_tui::backend::media::{optimize_library, sync_lyrics};
use pyytdl_tui::backend::native::NativeRustBackend;
use pyytdl_tui::backend::ops::{self, backfill_tags, prune_history, repair_history, track_untracked};
use pyytdl_tui::backend::review::review_metadata;
use pyytdl_tui::backend::web::serve_web_ui;
use pyytdl_tui::backend::{DownloadRequest, RedownloadRequest};

#[derive(Parser, Debug)]
#[command(
    name = "ruytdl",
    version,
    about = "Standalone Rust YouTube audio/video downloader & library manager (pyytdl parity)"
)]
struct Cli {
    #[arg(short = 'a', long, conflicts_with = "video")]
    audio: bool,
    #[arg(short = 'v', long)]
    video: bool,
    #[arg(short = 'p', long, conflicts_with = "channel")]
    playlist: bool,
    #[arg(short = 'c', long)]
    channel: bool,
    #[arg(short = 'b', long)]
    batch_file: Option<PathBuf>,
    #[arg(short = 'o', long)]
    output_dir: Option<PathBuf>,
    #[arg(short = 'q', long)]
    quality: Option<String>,
    #[arg(long)]
    codec: Option<String>,
    #[arg(long, default_value_t = true, action = clap::ArgAction::SetTrue)]
    compact: bool,
    #[arg(long = "no-compact", action = clap::ArgAction::SetFalse)]
    no_compact: bool,
    #[arg(long)]
    po_token: Option<String>,
    #[arg(long)]
    auto_po_token: bool,
    #[arg(long)]
    no_musicbrainz: bool,
    #[arg(long)]
    no_alerts: bool,
    #[arg(long)]
    sponsorblock: bool,
    #[arg(long)]
    dry_run: bool,
    #[arg(long)]
    force: bool,
    #[arg(long)]
    quiet: bool,
    #[arg(long)]
    verbose: bool,

    #[arg(short = 'd', long)]
    delete: bool,
    #[arg(long = "move", visible_alias = "mv")]
    move_entry: bool,
    #[arg(long = "to", visible_alias = "dest")]
    move_to: Option<String>,
    #[arg(long)]
    list_history: bool,
    #[arg(long)]
    list_deleted: bool,
    #[arg(long)]
    prune_history: bool,
    #[arg(long = "review-metadata", visible_alias = "fix-metadata")]
    review_metadata: bool,
    #[arg(long)]
    edit_metadata: bool,
    #[arg(long)]
    backfill_tags: bool,
    #[arg(long)]
    redownload: bool,
    #[arg(long)]
    redownload_cover: bool,
    #[arg(long)]
    backfill_covers: bool,
    #[arg(long)]
    track_untracked: bool,
    #[arg(long)]
    redownload_all: bool,
    #[arg(long)]
    download_subs: bool,
    #[arg(long)]
    optimize_library: bool,
    #[arg(long)]
    strip_sponsorblock: bool,
    #[arg(long)]
    strip_sponsorblock_all: bool,
    #[arg(long)]
    generate_playlists: bool,
    #[arg(long)]
    stats: bool,
    #[arg(long)]
    export: Option<String>,
    #[arg(long)]
    normalize_loudness: bool,
    #[arg(long)]
    repair_history: bool,
    #[arg(long)]
    sync_lyrics: bool,
    #[arg(long = "doctor", visible_alias = "check")]
    doctor: bool,

    #[arg(long)]
    timestamp: Option<String>,
    #[arg(long, default_value = "en")]
    subtitle_lang: String,
    #[arg(long = "id")]
    target_id: Option<String>,
    #[arg(long = "url")]
    target_url: Option<String>,
    #[arg(long = "path")]
    target_path: Option<String>,
    #[arg(long)]
    prune_min_kb: Option<u64>,
    #[arg(long)]
    clean_backups: bool,
    #[arg(long)]
    keep: Option<usize>,
    #[arg(long)]
    older_than: Option<u64>,
    #[arg(long = "json")]
    as_json: bool,
    #[arg(long)]
    search_history: Option<String>,
    #[arg(long)]
    filter: Option<String>,
    #[arg(long)]
    info: bool,

    #[arg(long = "web", visible_alias = "gui")]
    web_gui: bool,
    #[arg(long)]
    tui: bool,
    #[arg(long)]
    theme: Option<String>,
    #[arg(long, value_enum)]
    completions: Option<Shell>,
    #[arg(long, default_value_t = 8080)]
    port: u16,
    #[arg(long)]
    no_browser: bool,

    url: Option<String>,
}

fn find_repo_file(rel: &str) -> Option<PathBuf> {
    if let Ok(exe) = std::env::current_exe() {
        let resolved = exe.canonicalize().unwrap_or(exe);
        // Homebrew pkgshare layout: <prefix>/Cellar/ruytdl/<ver>/bin/ruytdl -> ../share/ruytdl/<rel>
        if let Some(bin_dir) = resolved.parent() {
            let pkgshare = bin_dir.join("..").join("share").join("ruytdl").join(rel);
            if pkgshare.exists() {
                return Some(pkgshare);
            }
        }
        for ancestor in resolved.ancestors().skip(1) {
            let p = ancestor.join(rel);
            if p.exists() {
                return Some(p);
            }
        }
    }
    let manifest_rel = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..").join(rel);
    if manifest_rel.exists() {
        return Some(manifest_rel);
    }
    None
}

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();
    if let Some(shell) = cli.completions {
        let mut cmd = Cli::command();
        generate(shell, &mut cmd, "ruytdl", &mut std::io::stdout());
        return Ok(());
    }
    pyytdl_tui::backend::ops::cleanup_old_rust_builds();
    let prefs = pyytdl_tui::config::resolve_prefs(
        &pyytdl_tui::config::default_env_path(),
        &pyytdl_tui::config::default_config_path(),
    );
    let eff_dry_run = cli.dry_run || prefs.dry_run;
    let logger = Arc::new(TuiLogger::from_default_dir());
    let native = NativeRustBackend::from_default_dirs(logger.clone());

    if cli.tui {
        let exe = std::env::current_exe()?;
        let tui_bin = exe
            .parent()
            .map(|p| p.join("pyytdl-tui"))
            .filter(|p| p.is_file())
            .unwrap_or_else(|| PathBuf::from("pyytdl-tui"));
        let mut cmd = Command::new(tui_bin);
        let theme_arg = cli.theme.as_deref().unwrap_or(prefs.theme.label());
        cmd.args(["--theme", theme_arg]);
        let status = cmd.status()?;
        std::process::exit(status.code().unwrap_or(1));
    }

    if cli.web_gui {
        serve_web_ui(Arc::new(native), cli.port, !cli.no_browser).await?;
        return Ok(());
    }

    if cli.edit_metadata {
        #[cfg(windows)]
        {
            let has_bash = std::env::var_os("PATH").is_some_and(|pv| {
                std::env::split_paths(&pv).any(|d| d.join("bash.exe").is_file() || d.join("bash").is_file())
            });
            if !has_bash {
                return Err(anyhow!(
                    "Interactive shell script requires Git Bash/WSL on Windows. Use `ruytdl --review-metadata` or `ruytdl-tui` ([e] Edit Tags) instead."
                ));
            }
        }
        let mut temp_script: Option<PathBuf> = None;
        let sh = match find_repo_file("edit_metadata.sh") {
            Some(p) => p,
            None => {
                let tmp = std::env::temp_dir().join(format!("ruytdl_edit_metadata_{}.sh", std::process::id()));
                fs::write(&tmp, include_str!("../../../edit_metadata.sh"))?;
                temp_script = Some(tmp.clone());
                tmp
            }
        };
        let mut cmd = Command::new("bash");
        cmd.arg(&sh);
        if cli.dry_run {
            cmd.arg("--dry-run");
        }
        let status = cmd.status()?;
        if let Some(tmp) = temp_script {
            let _ = fs::remove_file(tmp);
        }
        std::process::exit(status.code().unwrap_or(1));
    }

    if cli.review_metadata {
        println!(
            "{}",
            review_metadata(&pyytdl_tui::config::default_data_dir(), cli.dry_run, true).await?
        );
        return Ok(());
    }

    if cli.doctor {
        let doc = native.fetch_doctor().await?;
        let baks = native.fetch_backups().await?;
        if cli.as_json {
            println!("{}", serde_json::to_string_pretty(&doc)?);
        } else {
            println!("System Check (--doctor):");
            println!("  yt-dlp:    {}", doc.ytdlp.as_deref().unwrap_or("missing"));
            println!("  ffmpeg:    {}", doc.ffmpeg.as_deref().unwrap_or("missing"));
            println!("  ffprobe:   {}", doc.ffprobe.as_deref().unwrap_or("missing"));
            println!("  deno:      {}", doc.deno.as_deref().unwrap_or("missing"));
            println!("  yazi:      {}", doc.yazi.as_deref().unwrap_or("missing"));
            println!("  audio_dir: {} (writable={})", doc.audio_dir, doc.audio_writable);
            println!("  video_dir: {} (writable={})", doc.video_dir, doc.video_writable);
            println!("  backups:   {} file(s) in .pyytdl_backups", baks.len());
            println!("  logs:      {}, {}", logger.out_path.display(), logger.err_path.display());
        }
        return Ok(());
    }

    if cli.list_history {
        let items = native.fetch_history().await?;
        let q = cli.search_history.as_deref().unwrap_or("").to_ascii_lowercase();
        let filtered: Vec<_> = items
            .into_iter()
            .filter(|i| match cli.filter.as_deref() {
                Some("audio") => i.media_kind == "audio",
                Some("video") => i.media_kind == "video",
                Some("present") => i.status == "present",
                Some("missing") => i.status != "present",
                _ => true,
            })
            .filter(|i| {
                q.is_empty()
                    || i.title.to_ascii_lowercase().contains(&q)
                    || i.video_id.to_ascii_lowercase().contains(&q)
            })
            .collect();
        if cli.as_json {
            println!("{}", serde_json::to_string_pretty(&filtered)?);
        } else {
            for item in &filtered {
                println!(
                    "[{}] [{}] {} ({}) -> {}",
                    item.status,
                    item.media_kind,
                    item.title,
                    item.video_id,
                    item.primary_file.as_deref().unwrap_or("-")
                );
            }
            println!("Total: {}", filtered.len());
        }
        return Ok(());
    }

    if cli.list_deleted {
        let items = native.fetch_deleted().await?;
        if cli.as_json {
            println!("{}", serde_json::to_string_pretty(&items)?);
        } else {
            for item in &items {
                println!(
                    "[{}] {} ({}) reason={}",
                    item.media_kind,
                    item.title,
                    item.video_id.as_deref().unwrap_or("-"),
                    item.reason
                );
            }
            println!("Total deleted: {}", items.len());
        }
        return Ok(());
    }

    if cli.move_entry {
        let dest = cli
            .move_to
            .as_deref()
            .ok_or_else(|| anyhow!("--move requires --to <DEST_DIR_OR_PATH>"))?;
        let vid = resolve_entry_id(
            &native.archive_json,
            cli.target_id.as_deref(),
            cli.target_url.as_deref(),
            cli.target_path.as_deref(),
        )?;
        let (src, target) = download::move_entry_file_with_playlists(
            &native.archive_json,
            &vid,
            dest,
            Some(&native.mpd_playlist_dir),
            cli.dry_run,
        )?;
        if cli.dry_run {
            println!("[dry-run] Would move {} -> {}", src.display(), target.display());
        } else {
            println!("Moved {} -> {}", src.display(), target.display());
        }
        return Ok(());
    }

    if cli.repair_history {
        println!("{}", repair_history(&native.archive_json, cli.dry_run)?);
        return Ok(());
    }

    if cli.prune_history {
        println!(
            "{}",
            prune_history(&native.archive_json, cli.prune_min_kb, cli.dry_run)?
        );
        return Ok(());
    }

    if cli.clean_backups {
        let mut roots = vec![native.audio_dir.clone(), native.video_dir.clone()];
        if let Some(p) = native.archive_json.parent() {
            roots.push(p.to_path_buf());
        }
        println!(
            "{}",
            clean_backups(&roots, cli.keep.or(prefs.backup_keep), cli.older_than, eff_dry_run)?
        );
        return Ok(());
    }

    if cli.backfill_tags {
        println!(
            "{}",
            backfill_tags(&native.audio_dir, &native.archive_json, cli.dry_run)?
        );
        return Ok(());
    }

    if cli.sync_lyrics {
        println!(
            "{}",
            sync_lyrics(&native.audio_dir, &native.lyrics_dir, cli.dry_run, logger).await?
        );
        return Ok(());
    }

    if cli.strip_sponsorblock {
        println!(
            "{}",
            download::strip_sponsorblock_from_file_ex(
                &native.archive_json,
                cli.target_id.as_deref(),
                cli.target_url.as_deref(),
                cli.target_path.as_deref(),
                Some(&native.lyrics_dir),
                eff_dry_run,
                cli.force,
            )
            .await?
        );
        return Ok(());
    }

    if cli.strip_sponsorblock_all {
        println!(
            "{}",
            download::strip_sponsorblock_all(
                &native.archive_json,
                Some(&native.lyrics_dir),
                eff_dry_run,
                cli.force,
            )
            .await?
        );
        return Ok(());
    }

    if cli.generate_playlists {
        println!(
            "{}",
            ops::generate_playlists(
                &native.archive_json,
                &native.audio_dir,
                &native.mpd_playlist_dir,
                eff_dry_run,
            )?
        );
        return Ok(());
    }

    if cli.stats {
        let st = ops::compute_library_stats(&native.archive_json)?;
        if cli.as_json {
            println!("{}", serde_json::to_string_pretty(&st)?);
        } else {
            let mb = st.total_media_bytes as f64 / (1024.0 * 1024.0);
            println!(
                "Library Stats:\n  Entries: {} ({} audio, {} video)\n  On Disk: {} present, {} missing ({:.1} MB)\n  Formats: {:?}",
                st.total_entries, st.audio_count, st.video_count, st.present_count, st.missing_count, mb, st.by_extension
            );
        }
        return Ok(());
    }

    if let Some(fmt) = cli.export.as_deref() {
        print!("{}", ops::export_catalog(&native.archive_json, fmt)?);
        return Ok(());
    }

    if cli.normalize_loudness {
        println!(
            "{}",
            ops::normalize_loudness(
                &native.archive_json,
                cli.target_id.as_deref(),
                cli.target_url.as_deref(),
                cli.target_path.as_deref(),
                eff_dry_run,
            )
            .await?
        );
        return Ok(());
    }

    if cli.optimize_library {
        println!(
            "{}",
            optimize_library(&native.audio_dir, &native.archive_json, cli.dry_run, logger).await?
        );
        return Ok(());
    }

    if cli.delete {
        let vid = resolve_entry_id(
            &native.archive_json,
            cli.target_id.as_deref(),
            cli.target_url.as_deref(),
            cli.target_path.as_deref(),
        )?;
        if cli.dry_run {
            println!("[dry-run] Would delete entry {vid} and its tracked media.");
            return Ok(());
        }
        println!(
            "{}",
            delete_entry(&native.archive_json, &native.deleted_json, &vid, true)?
        );
        return Ok(());
    }

    if cli.download_subs {
        let vid = resolve_entry_id(
            &native.archive_json,
            cli.target_id.as_deref(),
            cli.target_url.as_deref(),
            cli.target_path.as_deref(),
        )?;
        if cli.dry_run {
            println!(
                "[dry-run] Would download subtitles ({}) for {vid}.",
                cli.subtitle_lang
            );
            return Ok(());
        }
        println!(
            "{}",
            download_subtitles(&native.archive_json, &vid, &cli.subtitle_lang, logger).await?
        );
        return Ok(());
    }

    if cli.redownload_cover {
        let vid = resolve_entry_id(
            &native.archive_json,
            cli.target_id.as_deref(),
            cli.target_url.as_deref(),
            cli.target_path.as_deref(),
        )?;
        if cli.dry_run {
            println!("[dry-run] Would refresh cover art for {vid}.");
            return Ok(());
        }
        println!(
            "{}",
            refresh_artwork(
                &native.archive_json,
                &vid,
                cli.timestamp.as_deref(),
                logger
            )
            .await?
        );
        return Ok(());
    }

    if cli.backfill_covers {
        println!(
            "{}",
            backfill_covers(
                &native.audio_dir,
                &native.archive_json,
                cli.dry_run,
                cli.force,
                logger
            )
            .await?
        );
        return Ok(());
    }

    if cli.track_untracked {
        println!(
            "{}",
            track_untracked(&native.audio_dir, &native.video_dir, &native.archive_json, cli.dry_run)?
        );
        return Ok(());
    }

    if cli.redownload_all {
        println!(
            "{}",
            redownload_all(
                &native.archive_json,
                native.audio_dir.clone(),
                native.video_dir.clone(),
                Some(cli.codec.clone().unwrap_or_else(|| prefs.audio_format.clone())),
                cli.quality.clone().or_else(|| Some(prefs.audio_quality.clone())),
                eff_dry_run,
                NativeJobState::default(),
                logger,
            )
            .await?
        );
        return Ok(());
    }

    if cli.redownload {
        let vid = resolve_entry_id(
            &native.archive_json,
            cli.target_id.as_deref(),
            cli.target_url.as_deref(),
            cli.target_path.as_deref(),
        )?;
        let msg = download::redownload_entry(
            &native.archive_json,
            RedownloadRequest {
                video_id: vid,
                codec: cli.codec.clone().or_else(|| Some(prefs.audio_format.clone())),
                quality: cli.quality.clone(),
                dry_run: eff_dry_run,
            },
            native.audio_dir.clone(),
            native.video_dir.clone(),
            NativeJobState::default(),
            logger,
        )
        .await?;
        println!("{msg}");
        return Ok(());
    }

    if cli.info {
        let url = cli
            .url
            .as_deref()
            .ok_or_else(|| anyhow!("Provide a URL for --info"))?;
        let val = preview_info(url, cli.playlist, &logger).await?;
        if cli.as_json {
            println!("{}", serde_json::to_string_pretty(&val)?);
        } else {
            println!(
                "{}",
                serde_json::to_string_pretty(&json!({
                    "title": val.get("title"),
                    "uploader": val.get("uploader"),
                    "duration": val.get("duration"),
                    "webpage_url": val.get("webpage_url"),
                }))?
            );
        }
        return Ok(());
    }

    let compact = if !cli.no_compact { false } else { cli.compact && prefs.compact };
    let media_type = if cli.video { "video" } else { "audio" };
    let codec = cli.codec.unwrap_or_else(|| {
        if media_type == "video" {
            prefs.video_format.clone()
        } else {
            prefs.audio_format.clone()
        }
    });
    let quality = cli.quality.unwrap_or_else(|| {
        if media_type == "video" {
            prefs.video_quality.clone()
        } else {
            prefs.audio_quality.clone()
        }
    });
    let output_dir = cli
        .output_dir
        .as_ref()
        .map(|p| p.display().to_string())
        .or_else(|| prefs.output_dir.clone());

    let urls: Vec<String> = if let Some(batch) = &cli.batch_file {
        fs::read_to_string(batch)?
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
            .map(str::to_string)
            .collect()
    } else if let Some(u) = cli.url {
        vec![u]
    } else {
        return Err(anyhow!("Provide a URL, --batch-file, or a subcommand (try --help)."));
    };

    let mut requests = Vec::new();
    for u in urls {
        if !cli.force && !cli.playlist && !cli.channel {
            if let Some((vid, title, pf)) = download::find_history_duplicate(&native.archive_json, &u) {
                eprintln!(
                    "Skipping duplicate: {} ({}) already at {} (pass --force to download anyway)",
                    title,
                    vid,
                    pf.as_deref().unwrap_or("-")
                );
                continue;
            }
        }
        requests.push(DownloadRequest {
            url: u,
            media_type: media_type.to_string(),
            playlist: cli.playlist,
            channel: cli.channel,
            codec: codec.clone(),
            quality: quality.clone(),
            compact,
            output_dir: output_dir.clone(),
            po_token: cli.po_token.clone().or_else(|| prefs.po_token.clone()),
            auto_po_token: cli.auto_po_token || prefs.auto_po_token,
            no_musicbrainz: cli.no_musicbrainz || prefs.no_musicbrainz,
            no_alerts: cli.no_alerts || cli.quiet || prefs.no_alerts,
            sponsorblock: cli.sponsorblock || prefs.sponsorblock,
            dry_run: eff_dry_run,
        });
    }

    let state = NativeJobState::default();
    let (ok_count, total) = download::run_download_pool(
        requests,
        native.audio_dir.clone(),
        native.video_dir.clone(),
        native.archive_json.clone(),
        false,
        state.clone(),
        logger.clone(),
        prefs.concurrent_jobs,
    )
    .await;
    let st = state.status.lock().await;
    if let Some(out) = st.output.as_deref() {
        if !cli.quiet {
            print!("{out}");
        }
    }
    if total > 0 && ok_count < total {
        return Err(anyhow!(
            "{} of {} download(s) failed",
            total - ok_count,
            total
        ));
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ruytdl_parses_all_major_cli_flags_and_subcommands() {
        let c = Cli::try_parse_from(["ruytdl", "--web", "--port", "9090", "--no-browser"]).unwrap();
        assert!(c.web_gui);
        assert_eq!(c.port, 9090);
        assert!(c.no_browser);

        let c2 = Cli::try_parse_from(["ruytdl", "--tui", "--theme", "cosmere"]).unwrap();
        assert!(c2.tui);
        assert_eq!(c2.theme.as_deref(), Some("cosmere"));

        let c3 = Cli::try_parse_from([
            "ruytdl",
            "--list-history",
            "--filter",
            "audio",
            "--search-history",
            "syl",
            "--json",
        ])
        .unwrap();
        assert!(c3.list_history);
        assert_eq!(c3.filter.as_deref(), Some("audio"));
        assert_eq!(c3.search_history.as_deref(), Some("syl"));
        assert!(c3.as_json);

        let c4 = Cli::try_parse_from(["ruytdl", "--repair-history", "--dry-run"]).unwrap();
        assert!(c4.repair_history && c4.dry_run);

        let c5 = Cli::try_parse_from(["ruytdl", "--move", "--id", "vid1", "--to", "/tmp/dest"]).unwrap();
        assert!(c5.move_entry);
        assert_eq!(c5.target_id.as_deref(), Some("vid1"));
        assert_eq!(c5.move_to.as_deref(), Some("/tmp/dest"));

        let c6 = Cli::try_parse_from(["ruytdl", "--completions", "zsh"]).unwrap();
        assert_eq!(c6.completions, Some(Shell::Zsh));

        let c7 = Cli::try_parse_from(["ruytdl", "-a", "--sponsorblock", "https://youtu.be/abc"]).unwrap();
        assert!(c7.audio && c7.sponsorblock);

        // Additional flag combinations (batch, channel, compact, po_token, backfill-covers, clean-backups, doctor, redownload, subs, delete)
        let c8 = Cli::try_parse_from([
            "ruytdl", "-v", "-c", "--no-compact", "-q", "1080p", "-o", "/tmp/out",
            "--po-token", "tok", "--auto-po-token", "--no-musicbrainz", "--no-alerts",
            "--force", "--quiet", "--batch-file", "urls.txt",
        ]).unwrap();
        assert!(c8.video && c8.channel && !c8.no_compact && c8.force && c8.quiet);
        assert_eq!(c8.quality.as_deref(), Some("1080p"));
        assert_eq!(c8.output_dir.as_deref(), Some(std::path::Path::new("/tmp/out")));
        assert_eq!(c8.po_token.as_deref(), Some("tok"));
        assert_eq!(c8.batch_file.as_deref(), Some(std::path::Path::new("urls.txt")));

        let c9 = Cli::try_parse_from(["ruytdl", "--backfill-covers", "--force", "--dry-run"]).unwrap();
        assert!(c9.backfill_covers && c9.force && c9.dry_run);

        let c10 = Cli::try_parse_from(["ruytdl", "--clean-backups", "--keep", "3", "--older-than", "7"]).unwrap();
        assert!(c10.clean_backups);
        assert_eq!(c10.keep, Some(3));
        assert_eq!(c10.older_than, Some(7));

        let c11 = Cli::try_parse_from(["ruytdl", "--doctor", "--json"]).unwrap();
        assert!(c11.doctor && c11.as_json);

        let c12 = Cli::try_parse_from(["ruytdl", "--info", "https://youtu.be/abc"]).unwrap();
        assert!(c12.info);
        assert_eq!(c12.url.as_deref(), Some("https://youtu.be/abc"));

        let c13 = Cli::try_parse_from(["ruytdl", "--mv", "--dest", "/tmp/d", "--url", "https://youtu.be/x"]).unwrap();
        assert!(c13.move_entry);
        assert_eq!(c13.move_to.as_deref(), Some("/tmp/d"));
        assert_eq!(c13.target_url.as_deref(), Some("https://youtu.be/x"));

        let c14 = Cli::try_parse_from(["ruytdl", "--redownload-cover", "--timestamp", "01:23", "--path", "a.opus"]).unwrap();
        assert!(c14.redownload_cover);
        assert_eq!(c14.timestamp.as_deref(), Some("01:23"));
        assert_eq!(c14.target_path.as_deref(), Some("a.opus"));

        let c15 = Cli::try_parse_from(["ruytdl", "--download-subs", "--subtitle-lang", "all", "--id", "v1"]).unwrap();
        assert!(c15.download_subs);
        assert_eq!(c15.subtitle_lang, "all");

        let c16 = Cli::try_parse_from(["ruytdl", "--list-deleted", "--delete", "--id", "v2"]).unwrap();
        assert!(c16.list_deleted && c16.delete);

        let c17 = Cli::try_parse_from(["ruytdl", "--strip-sponsorblock", "--id", "v3", "--dry-run"]).unwrap();
        assert!(c17.strip_sponsorblock && c17.dry_run);
        assert_eq!(c17.target_id.as_deref(), Some("v3"));

        let c18 = Cli::try_parse_from(["ruytdl", "--strip-sponsorblock-all", "--dry-run", "--force"]).unwrap();
        assert!(c18.strip_sponsorblock_all && c18.dry_run && c18.force);

        let c19 = Cli::try_parse_from(["ruytdl", "--generate-playlists", "--dry-run"]).unwrap();
        assert!(c19.generate_playlists && c19.dry_run);

        let c20 = Cli::try_parse_from(["ruytdl", "--stats", "--json"]).unwrap();
        assert!(c20.stats && c20.as_json);

        let c21 = Cli::try_parse_from(["ruytdl", "--export", "csv"]).unwrap();
        assert_eq!(c21.export.as_deref(), Some("csv"));

        let c22 = Cli::try_parse_from(["ruytdl", "--normalize-loudness", "--id", "e1", "--dry-run"]).unwrap();
        assert!(c22.normalize_loudness && c22.dry_run);
    }

    #[test]
    fn ruytdl_rejects_conflicting_and_invalid_flags() {
        use clap::error::ErrorKind;

        let err_av = Cli::try_parse_from(["ruytdl", "-a", "-v", "https://youtu.be/abc"]).unwrap_err();
        assert_eq!(err_av.kind(), ErrorKind::ArgumentConflict);
        assert_ne!(err_av.exit_code(), 0);

        let err_pc = Cli::try_parse_from(["ruytdl", "-a", "-p", "-c", "https://youtu.be/abc"]).unwrap_err();
        assert_eq!(err_pc.kind(), ErrorKind::ArgumentConflict);

        let err_unk = Cli::try_parse_from(["ruytdl", "--not-a-real-flag"]).unwrap_err();
        assert_eq!(err_unk.kind(), ErrorKind::UnknownArgument);
        assert_ne!(err_unk.exit_code(), 0);

        let err_shell = Cli::try_parse_from(["ruytdl", "--completions", "tcsh"]).unwrap_err();
        assert_eq!(err_shell.kind(), ErrorKind::InvalidValue);

        let err_port = Cli::try_parse_from(["ruytdl", "--web", "--port", "abc"]).unwrap_err();
        assert_eq!(err_port.kind(), ErrorKind::ValueValidation);

        let help = Cli::try_parse_from(["ruytdl", "--help"]).unwrap_err();
        assert_eq!(help.kind(), ErrorKind::DisplayHelp);
        assert_eq!(help.exit_code(), 0);
    }
}
