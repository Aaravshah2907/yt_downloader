use pyytdl_tui::{app, backend, config, theme, ui};

use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;
use clap::Parser;
use crossterm::event::{
    DisableMouseCapture, EnableMouseCapture, Event, EventStream, KeyCode, KeyEvent, KeyEventKind,
    KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use crossterm::execute;
use crossterm::terminal::{
    disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen,
};
use futures::StreamExt;
use ratatui::backend::CrosstermBackend;
use ratatui::Terminal;
use serde_json::json;
use tokio::sync::mpsc;

use app::{
    AppState, DownloadField, Modal, PreviewPlayer, Tab, TabCompletionState, TextInputAction,
    YaziTarget, MAINTENANCE_OPS,
};
use backend::logger::TuiLogger;
use backend::native::NativeRustBackend;
use backend::{
    BackendClient, BackupEntry, DeletedItem, DoctorInfo, HistoryItem, RedownloadRequest,
    TaskStatus, TaskSummary,
};
use theme::ThemeId;

#[derive(Parser, Debug)]
#[command(name = "ruytdl-tui", version, about = "Ratatui TUI dashboard for ruytdl (native Rust)")]
struct Cli {
    /// Initial theme (overrides saved ~/.config/ruytdl-tui/config.json if specified)
    #[arg(long)]
    theme: Option<String>,
}

enum BgEvent {
    History(Result<Vec<HistoryItem>>),
    Deleted(Result<Vec<DeletedItem>>),
    Doctor(Result<DoctorInfo>),
    TaskHistory(Result<Vec<TaskSummary>>),
    Backups(Result<Vec<BackupEntry>>),
    Status(Result<TaskStatus>),
    InfoPreview(Result<String>),
    MaintenanceOutput(String),
    MaintenanceConfirm { op_id: String, label: String, preview: String },
    Banner(String),
}

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();
    backend::ops::cleanup_old_rust_builds();
    let cfg_path = config::default_config_path();
    let saved_cfg = config::load_config(&cfg_path);
    let theme_id = cli
        .theme
        .as_deref()
        .and_then(ThemeId::from_name)
        .unwrap_or(saved_cfg.theme);
    let custom_theme = cli.theme.as_deref().and_then(theme::Theme::load_custom);

    let logger = Arc::new(TuiLogger::from_default_dir());
    let log_paths = (
        logger.out_path.display().to_string(),
        logger.err_path.display().to_string(),
    );

    let backend_mode = "rust".to_string();
    let backend: Arc<dyn BackendClient> =
        Arc::new(NativeRustBackend::from_default_dirs(logger.clone()));

    enable_raw_mode()?;
    let picker = ratatui_image::picker::Picker::from_query_stdio()
        .unwrap_or_else(|_| ratatui_image::picker::Picker::from_fontsize((8, 16)));
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen, EnableMouseCapture)?;
    let mut terminal = Terminal::new(CrosstermBackend::new(stdout))?;

    let res = run_app(&mut terminal, backend, logger, theme_id, custom_theme, &saved_cfg, &backend_mode, log_paths, cfg_path, picker).await;

    disable_raw_mode()?;
    execute!(terminal.backend_mut(), LeaveAlternateScreen, DisableMouseCapture)?;
    terminal.show_cursor()?;

    res
}

fn extract_youtube_id(url: &str) -> Option<String> {
    backend::download::extract_youtube_id(url)
}

fn find_duplicate_in_history<'a>(app: &'a AppState, url: &str) -> Option<&'a HistoryItem> {
    let vid = extract_youtube_id(url)?;
    app.history
        .iter()
        .find(|h| h.video_id == vid && h.status == "present")
}

fn update_library_inspector(app: &mut AppState) {
    let Some(item) = app.selected_history_item() else {
        app.library_inspector = None;
        app.cover_art_state = None;
        return;
    };
    let vid = item.video_id.clone();
    let pf = item.primary_file.clone();
    let kind = item.media_kind.clone();

    if !app
        .library_inspector
        .as_ref()
        .map(|(cached, _)| cached == &vid)
        .unwrap_or(false)
    {
        let summary = if kind == "audio" {
            pf.as_deref()
                .and_then(|p| backend::ops::probe_track_summary(std::path::Path::new(p)))
        } else {
            None
        };
        app.library_inspector = summary.map(|s| (vid.clone(), s));
    }

    if app.show_cover_art
        && !app
            .cover_art_state
            .as_ref()
            .map(|(cached, _)| cached == &vid)
            .unwrap_or(false)
    {
        let proto = pf
            .as_deref()
            .and_then(|p| backend::ops::extract_cover_art_bytes(std::path::Path::new(p), &kind))
            .and_then(|bytes| image::load_from_memory(&bytes).ok())
            .map(|img| app.image_picker.new_resize_protocol(img));
        app.cover_art_state = proto.map(|p| (vid, p));
    }
}

fn target_library_ids(app: &AppState) -> Vec<String> {
    if !app.library_marked.is_empty() {
        app.library_marked.iter().cloned().collect()
    } else if let Some(item) = app.selected_history_item() {
        vec![item.video_id.clone()]
    } else {
        Vec::new()
    }
}

fn clean_youtube_url(raw: &str) -> (String, bool) {
    let trimmed = raw.trim();
    let Some((base, query)) = trimmed.split_once('?') else {
        return (trimmed.to_string(), false);
    };
    let mut has_v = false;
    let mut has_list = false;
    let kept: Vec<&str> = query
        .split('&')
        .filter(|part| {
            let key = part.split('=').next().unwrap_or("");
            if key == "v" { has_v = true; }
            if key == "list" { has_list = true; }
            !part.is_empty() && key != "si" && key != "pp"
        })
        .collect();
    let cleaned = if kept.is_empty() {
        base.to_string()
    } else {
        format!("{base}?{}", kept.join("&"))
    };
    (cleaned, has_v && has_list)
}

fn is_youtube_url(raw: &str) -> Option<String> {
    let text = raw.trim();
    if text.starts_with("https://www.youtube.com/")
        || text.starts_with("https://youtube.com/")
        || text.starts_with("https://youtu.be/")
        || text.starts_with("https://m.youtube.com/")
    {
        Some(text.to_string())
    } else {
        None
    }
}

fn read_clipboard_youtube_url() -> Option<String> {
    let mut cb = arboard::Clipboard::new().ok()?;
    let text = cb.get_text().ok()?;
    is_youtube_url(&text)
}

fn read_log_tail(out_path: &str, err_path: &str) -> String {
    let mut lines = Vec::new();
    for (tag, path) in [("OUT", out_path), ("ERR", err_path)] {
        if let Ok(raw) = std::fs::read_to_string(path) {
            let tail: Vec<&str> = raw.lines().rev().take(8).collect();
            for line in tail.into_iter().rev() {
                lines.push(format!("[{tag}] {line}"));
            }
        }
    }
    lines.join("\n")
}

#[allow(clippy::too_many_arguments)]
async fn run_app(
    terminal: &mut Terminal<CrosstermBackend<io::Stdout>>,
    mut backend: Arc<dyn BackendClient>,
    logger: Arc<TuiLogger>,
    theme_id: ThemeId,
    custom_theme: Option<theme::Theme>,
    saved_cfg: &config::TuiConfig,
    backend_mode: &str,
    log_paths: (String, String),
    cfg_path: PathBuf,
    picker: ratatui_image::picker::Picker,
) -> Result<()> {
    let mut app = AppState::new(theme_id, backend.backend_label().to_string());
    app.image_picker = picker;
    saved_cfg.apply_to_app(&mut app);
    if let Some(ct) = custom_theme {
        app.theme = ct;
    }
    app.backend_mode = backend_mode.to_string();
    let env_path = config::default_env_path();
    config::load_shared_env_all_into_app(&env_path, &mut app);
    if app.auto_paste_clipboard && app.download.url.is_empty() {
        if let Some(clip) = read_clipboard_youtube_url() {
            let (cleaned, _) = clean_youtube_url(&clip);
            app.download.url = cleaned;
            app.banner = Some("Auto-filled YouTube URL from clipboard".to_string());
        }
    }
    app.log_paths = log_paths.clone();
    app.log_tail = read_log_tail(&log_paths.0, &log_paths.1);
    let (tx, mut rx) = mpsc::unbounded_channel::<BgEvent>();

    refresh_all(&backend, &tx);

    let mut events = EventStream::new();
    let mut tick = tokio::time::interval(Duration::from_millis(450));
    let mut last_theme_mtime = std::fs::metadata(theme::Theme::active_theme_path())
        .and_then(|m| m.modified())
        .ok();

    loop {
        terminal.draw(|f| ui::render(f, &mut app))?;
        if app.should_quit {
            break;
        }

        tokio::select! {
            _ = tick.tick() => {
                let b = backend.clone();
                let t = tx.clone();
                tokio::spawn(async move {
                    let _ = t.send(BgEvent::Status(b.fetch_status().await));
                });
                if app.tab == Tab::Doctor {
                    app.log_tail = read_log_tail(&app.log_paths.0, &app.log_paths.1);
                }
                if app.theme.id == ThemeId::Active {
                    let cur_mtime = std::fs::metadata(theme::Theme::active_theme_path())
                        .and_then(|m| m.modified())
                        .ok();
                    if cur_mtime != last_theme_mtime && cur_mtime.is_some() {
                        last_theme_mtime = cur_mtime;
                        app.theme = theme::Theme::from_id(ThemeId::Active);
                    }
                }
                if let Some(p) = &mut app.preview_player {
                    if p.child.try_wait().ok().flatten().is_some() {
                        app.preview_player = None;
                    }
                }
            }
            Some(ev) = rx.recv() => {
                apply_bg_event(&mut app, ev);
            }
            Some(Ok(ev)) = events.next() => match ev {
                Event::Key(key) if key.kind == KeyEventKind::Press => {
                    let before = config::TuiConfig::from_app(&app, &app.backend_mode);
                    let before_env = app.env_paths.clone();
                    let before_ytdlp = app.env_ytdlp.clone();
                    let before_sb = app.env_sponsorblock.clone();
                    let before_extra = (
                        app.env_cookies_browser.clone(),
                        app.env_cookies_file.clone(),
                        app.env_po_token.clone(),
                        app.env_backup_keep.clone(),
                        app.env_no_alerts,
                        app.env_auto_sync_lyrics,
                        app.env_concurrent_jobs.clone(),
                    );
                    handle_key(&mut app, key, &backend, &tx);
                    if let Some(target) = app.pending_yazi_pick.take() {
                        let initial = match target {
                            YaziTarget::DownloadOutputDir => app.download.output_dir.clone(),
                            YaziTarget::AboutField(idx) => config::CONFIG_FIELDS
                                .get(idx)
                                .map(|f| (f.get)(&app))
                                .unwrap_or_default(),
                            YaziTarget::MoveModal => match &app.modal {
                                Some(Modal::TextInput { input, .. }) => input.clone(),
                                _ => String::new(),
                            },
                        };
                        match run_yazi_dir_picker(terminal, &initial) {
                            Ok(Some(picked)) => {
                                match target {
                                    YaziTarget::DownloadOutputDir => {
                                        app.download.output_dir = picked.clone();
                                        app.download.editing_text = false;
                                    }
                                    YaziTarget::AboutField(idx) => {
                                        if let Some(field) = config::CONFIG_FIELDS.get(idx) {
                                            (field.set)(&mut app, picked.clone());
                                        }
                                        app.about_editing = false;
                                    }
                                    YaziTarget::MoveModal => {
                                        if let Some(Modal::TextInput { input, .. }) = &mut app.modal {
                                            *input = picked.clone();
                                        }
                                    }
                                }
                                app.banner = Some(format!("Picked directory: {picked}"));
                            }
                            Ok(None) => {
                                app.banner = Some("Yazi cancelled (directory unchanged)".to_string());
                            }
                            Err(e) => {
                                app.banner = Some(format!("Yazi failed: {e}"));
                            }
                        }
                    }
                    let after = config::TuiConfig::from_app(&app, &app.backend_mode);
                    let format_changed = after.download_codec != before.download_codec
                        || after.download_quality != before.download_quality
                        || after.download_video_format != before.download_video_format
                        || after.download_video_quality != before.download_video_quality
                        || after.download_auto_po_token != before.download_auto_po_token;
                    if after != before {
                        config::save_config(&cfg_path, &after);
                    }
                    let after_extra = (
                        app.env_cookies_browser.clone(),
                        app.env_cookies_file.clone(),
                        app.env_po_token.clone(),
                        app.env_backup_keep.clone(),
                        app.env_no_alerts,
                        app.env_auto_sync_lyrics,
                        app.env_concurrent_jobs.clone(),
                    );
                    let paths_changed = app.env_paths != before_env;
                    if paths_changed
                        || app.env_ytdlp != before_ytdlp
                        || app.env_sponsorblock != before_sb
                        || after_extra != before_extra
                        || format_changed
                    {
                        if paths_changed {
                            let mut err_msg = None;
                            for raw in &app.env_paths {
                                let trimmed = raw.trim();
                                if !trimmed.is_empty() {
                                    let expanded = backend::download::expand_tilde(trimmed);
                                    if let Err(e) = std::fs::create_dir_all(&expanded) {
                                        err_msg = Some(format!("Dir error ({}): {e}", expanded.display()));
                                        break;
                                    }
                                }
                            }
                            config::save_shared_env_from_app(&config::default_env_path(), &app);
                            backend = Arc::new(NativeRustBackend::from_default_dirs(logger.clone()));
                            app.backend_label = backend.backend_label().to_string();
                            refresh_all(&backend, &tx);
                            app.banner = Some(err_msg.unwrap_or_else(|| {
                                "Saved paths & hot-reloaded library".to_string()
                            }));
                        } else {
                            config::save_shared_env_from_app(&config::default_env_path(), &app);
                        }
                    }
                }
                Event::Mouse(mouse) => {
                    let width = terminal.size().map(|s| s.width).unwrap_or(100);
                    handle_mouse(&mut app, mouse, width);
                }
                _ => {}
            }
        }
    }
    Ok(())
}

fn apply_bg_event(app: &mut AppState, ev: BgEvent) {
    match ev {
        BgEvent::History(Ok(items)) => {
            app.history = items;
            update_library_inspector(app);
        }
        BgEvent::History(Err(e)) => app.banner = Some(format!("History error: {e}")),
        BgEvent::Deleted(Ok(items)) => app.deleted = items,
        BgEvent::Deleted(Err(e)) => app.banner = Some(format!("Deleted history error: {e}")),
        BgEvent::Doctor(Ok(d)) => app.doctor = Some(d),
        BgEvent::Doctor(Err(e)) => app.banner = Some(format!("Doctor error: {e}")),
        BgEvent::TaskHistory(Ok(t)) => app.task_history = t,
        BgEvent::TaskHistory(Err(e)) => app.banner = Some(format!("Task history error: {e}")),
        BgEvent::Backups(Ok(b)) => app.backups = b,
        BgEvent::Backups(Err(e)) => app.banner = Some(format!("Backups error: {e}")),
        BgEvent::Status(Ok(st)) => {
            if let Some(prompt) = st.prompt.clone().filter(|p| !p.is_empty()) {
                if !matches!(app.modal, Some(Modal::Prompt { .. })) {
                    app.modal = Some(Modal::Prompt {
                        question: prompt,
                        input: String::new(),
                    });
                }
            }
            app.status = st;
        }
        BgEvent::Status(Err(_)) => {}
        BgEvent::InfoPreview(Ok(txt)) => app.info_preview = Some(txt),
        BgEvent::InfoPreview(Err(e)) => app.info_preview = Some(format!("Info error: {e}")),
        BgEvent::MaintenanceOutput(msg) => {
            app.maintenance_output = Some(msg.clone());
            app.banner = Some(msg);
        }
        BgEvent::MaintenanceConfirm { op_id, label, preview } => {
            app.modal = Some(Modal::ConfirmMaintenance { op_id, label, preview });
        }
        BgEvent::Banner(msg) => app.banner = Some(msg),
    }
}

fn refresh_all(backend: &Arc<dyn BackendClient>, tx: &mpsc::UnboundedSender<BgEvent>) {
    let b = backend.clone();
    let t = tx.clone();
    tokio::spawn(async move {
        let _ = t.send(BgEvent::History(b.fetch_history().await));
        let _ = t.send(BgEvent::Deleted(b.fetch_deleted().await));
        let _ = t.send(BgEvent::Doctor(b.fetch_doctor().await));
        let _ = t.send(BgEvent::TaskHistory(b.fetch_task_history().await));
        let _ = t.send(BgEvent::Backups(b.fetch_backups().await));
    });
}

fn handle_key(
    app: &mut AppState,
    key: KeyEvent,
    backend: &Arc<dyn BackendClient>,
    tx: &mpsc::UnboundedSender<BgEvent>,
) {
    if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
        app.should_quit = true;
        return;
    }

    if app.modal.is_some() {
        handle_modal_key(app, key, backend, tx);
        return;
    }

    if app.tab == Tab::Download && app.download.editing_text {
        handle_download_text_key(app, key);
        return;
    }

    if app.tab == Tab::Library && app.searching_library {
        match key.code {
            KeyCode::Esc | KeyCode::Enter => app.searching_library = false,
            KeyCode::Backspace => {
                app.library_search.pop();
                app.library_selected = 0;
            }
            KeyCode::Char(c) => {
                app.library_search.push(c);
                app.library_selected = 0;
            }
            _ => {}
        }
        return;
    }

    if app.tab == Tab::About && app.about_editing {
        handle_about_text_key(app, key);
        return;
    }

    // Global shortcuts
    match key.code {
        KeyCode::Char('q') => {
            app.should_quit = true;
            return;
        }
        KeyCode::Char('1') => {
            app.tab = Tab::Download;
            return;
        }
        KeyCode::Char('2') => {
            app.tab = Tab::Library;
            return;
        }
        KeyCode::Char('3') => {
            app.tab = Tab::Maintenance;
            return;
        }
        KeyCode::Char('4') => {
            app.tab = Tab::Doctor;
            return;
        }
        KeyCode::Char('5') => {
            app.tab = Tab::About;
            return;
        }
        KeyCode::Tab => {
            app.tab = app.tab.next();
            return;
        }
        KeyCode::BackTab => {
            app.tab = app.tab.prev();
            return;
        }
        KeyCode::Char('T') => {
            let selected = ThemeId::ALL
                .iter()
                .position(|id| *id == app.theme.id)
                .unwrap_or(0);
            app.modal = Some(Modal::ThemePicker { selected });
            return;
        }
        KeyCode::Char('?') => {
            app.modal = Some(Modal::Help);
            return;
        }
        KeyCode::Char('x') => {
            let b = backend.clone();
            let t = tx.clone();
            tokio::spawn(async move {
                let msg = match b.cancel_active().await {
                    Ok(()) => "Cancellation requested".to_string(),
                    Err(e) => format!("Cancel failed: {e}"),
                };
                let _ = t.send(BgEvent::Banner(msg));
            });
            return;
        }
        _ => {}
    }

    match app.tab {
        Tab::Download => handle_download_key(app, key, backend, tx),
        Tab::Library => handle_library_key(app, key, backend, tx),
        Tab::Maintenance => handle_maintenance_key(app, key, backend, tx),
        Tab::Doctor => handle_doctor_key(app, key, backend, tx),
        Tab::About => handle_about_key(app, key),
    }
}

fn handle_download_text_key(app: &mut AppState, key: KeyEvent) {
    let field = app.download.focused_field();
    if field == DownloadField::OutputDir {
        if matches!(key.code, KeyCode::Tab | KeyCode::BackTab) {
            let cur = app.download.output_dir.clone();
            app.download.output_dir =
                step_dir_completion(app, &cur, key.code == KeyCode::Tab);
            return;
        }
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('y') {
            app.tab_completion = None;
            app.pending_yazi_pick = Some(YaziTarget::DownloadOutputDir);
            return;
        }
    }
    app.tab_completion = None;
    let target = match field {
        DownloadField::Url => &mut app.download.url,
        DownloadField::OutputDir => &mut app.download.output_dir,
        _ => {
            app.download.editing_text = false;
            return;
        }
    };
    match key.code {
        KeyCode::Esc | KeyCode::Enter => app.download.editing_text = false,
        KeyCode::Backspace => {
            target.pop();
        }
        KeyCode::Char(c) => target.push(c),
        _ => {}
    }
}

fn handle_download_key(
    app: &mut AppState,
    key: KeyEvent,
    backend: &Arc<dyn BackendClient>,
    tx: &mpsc::UnboundedSender<BgEvent>,
) {
    match key.code {
        KeyCode::Up | KeyCode::Char('k') => {
            app.download.focused = app.download.focused.saturating_sub(1);
        }
        KeyCode::Down | KeyCode::Char('j') => {
            app.download.focused = (app.download.focused + 1).min(DownloadField::ALL.len() - 1);
        }
        KeyCode::Enter | KeyCode::Char(' ') => match app.download.focused_field() {
            DownloadField::Url | DownloadField::OutputDir => {
                app.download.editing_text = true;
            }
            DownloadField::MediaType => {
                if app.download.media_type == "audio" {
                    app.download.media_type = "video";
                    app.download.quality = "1080p";
                } else {
                    app.download.media_type = "audio";
                    app.download.quality = "320k";
                }
            }
            DownloadField::Mode => {
                if !app.download.playlist && !app.download.channel {
                    app.download.playlist = true;
                } else if app.download.playlist {
                    app.download.playlist = false;
                    app.download.channel = true;
                } else {
                    app.download.channel = false;
                }
            }
            DownloadField::Codec => {
                if app.download.media_type == "video" {
                    app.download.video_format = match app.download.video_format {
                        "mp4" => "mkv",
                        "mkv" => "webm",
                        _ => "mp4",
                    };
                } else {
                    app.download.codec = match app.download.codec {
                        "opus" => "mp3",
                        "mp3" => "m4a",
                        _ => "opus",
                    };
                }
            }
            DownloadField::Quality => {
                if app.download.media_type == "video" {
                    app.download.video_quality = match app.download.video_quality {
                        "480p" => "720p",
                        "720p" => "1080p",
                        "1080p" => "best",
                        _ => "480p",
                    };
                } else {
                    app.download.quality = match app.download.quality {
                        "128k" => "192k",
                        "192k" => "256k",
                        "256k" => "320k",
                        _ => "128k",
                    };
                }
            }
            DownloadField::Compact => app.download.compact = !app.download.compact,
            DownloadField::AutoPoToken => app.download.auto_po_token = !app.download.auto_po_token,
            DownloadField::NoMusicBrainz => {
                app.download.no_musicbrainz = !app.download.no_musicbrainz
            }
            DownloadField::SponsorBlock => app.download.sponsorblock = !app.download.sponsorblock,
            DownloadField::DryRun => app.download.dry_run = !app.download.dry_run,
        },
        KeyCode::PageUp => {
            app.download_scroll = app.download_scroll.saturating_sub(5);
        }
        KeyCode::PageDown => {
            app.download_scroll = app.download_scroll.saturating_add(5);
        }
        KeyCode::Char('y') => {
            if app.download.focused_field() == DownloadField::OutputDir {
                app.pending_yazi_pick = Some(YaziTarget::DownloadOutputDir);
            }
        }
        KeyCode::Char('v') => {
            if let Some(clip) = read_clipboard_youtube_url() {
                let (cleaned, both) = clean_youtube_url(&clip);
                app.download.url = cleaned.clone();
                if both && !app.download.playlist && !app.download.channel {
                    app.modal = Some(Modal::PlaylistChoice {
                        url: cleaned,
                        start_immediately: false,
                    });
                } else {
                    app.banner = Some("Pasted YouTube URL from clipboard".to_string());
                }
            } else {
                app.banner = Some("No YouTube URL found in clipboard".to_string());
            }
        }
        KeyCode::Char('i') => {
            let url = app.download.url.trim().to_string();
            if url.is_empty() {
                app.banner = Some("Enter a URL first to preview --info".to_string());
                return;
            }
            let playlist = app.download.playlist;
            let b = backend.clone();
            let t = tx.clone();
            app.info_preview = Some("Fetching metadata (--info)...".to_string());
            tokio::spawn(async move {
                let res = b
                    .preview_info(&url, playlist)
                    .await
                    .map(|v| serde_json::to_string_pretty(&v).unwrap_or_default());
                let _ = t.send(BgEvent::InfoPreview(res));
            });
        }
        KeyCode::Char('s') => {
            let (cleaned, both) = clean_youtube_url(&app.download.url);
            app.download.url = cleaned.clone();
            if cleaned.is_empty() {
                app.banner = Some("Enter a URL first".to_string());
                return;
            }
            if let Some(dup) = find_duplicate_in_history(app, &cleaned) {
                app.modal = Some(Modal::DuplicateWarning {
                    url: cleaned,
                    title: dup.title.clone(),
                    path: dup.primary_file.clone().unwrap_or_default(),
                });
                return;
            }
            if both && !app.download.playlist && !app.download.channel {
                app.modal = Some(Modal::PlaylistChoice {
                    url: cleaned,
                    start_immediately: true,
                });
                return;
            }
            start_download_now(app, backend, tx);
        }
        _ => {}
    }
}

fn handle_library_key(
    app: &mut AppState,
    key: KeyEvent,
    backend: &Arc<dyn BackendClient>,
    tx: &mpsc::UnboundedSender<BgEvent>,
) {
    let len = if app.show_deleted {
        app.deleted.len()
    } else {
        app.filtered_history().len()
    };

    match key.code {
        KeyCode::Up | KeyCode::Char('k') => {
            app.library_selected = app.library_selected.saturating_sub(1);
            update_library_inspector(app);
        }
        KeyCode::Down | KeyCode::Char('j') => {
            if len > 0 {
                app.library_selected = (app.library_selected + 1).min(len - 1);
            }
            update_library_inspector(app);
        }
        KeyCode::Char(' ') if !app.show_deleted => {
            if let Some(item) = app.selected_history_item() {
                let vid = item.video_id.clone();
                if !app.library_marked.remove(&vid) {
                    app.library_marked.insert(vid);
                }
            }
        }
        KeyCode::Char('A') if !app.show_deleted => {
            app.library_marked.clear();
            app.banner = Some("Cleared library marks".to_string());
        }
        KeyCode::Char('a') if !app.show_deleted => {
            app.show_cover_art = !app.show_cover_art;
            update_library_inspector(app);
        }
        KeyCode::Char('/') => {
            app.searching_library = true;
        }
        KeyCode::Char('f') => {
            app.library_filter = app.library_filter.next();
            app.library_selected = 0;
        }
        KeyCode::Char('t') => {
            app.show_deleted = !app.show_deleted;
            app.library_selected = 0;
        }
        KeyCode::Char('R') => {
            refresh_all(backend, tx);
            app.banner = Some("Refreshing library & status...".to_string());
        }
        KeyCode::Char('r') if !app.show_deleted => {
            if let Some(item) = app.selected_history_item() {
                let req = RedownloadRequest {
                    video_id: item.video_id.clone(),
                    codec: None,
                    quality: None,
                    dry_run: false,
                };
                app.info_preview = None;
                app.download_scroll = 0;
                let b = backend.clone();
                let t = tx.clone();
                tokio::spawn(async move {
                    let msg = b
                        .start_redownload(req)
                        .await
                        .unwrap_or_else(|e| format!("Redownload error: {e}"));
                    let _ = t.send(BgEvent::Banner(msg));
                });
            }
        }
        KeyCode::Char('s') if !app.show_deleted => {
            if app.selected_history_item().is_some() {
                app.modal = Some(Modal::TextInput {
                    title: "Subtitle Language (e.g. en, all)".to_string(),
                    action: TextInputAction::Subtitles {},
                    input: "en".to_string(),
                });
            }
        }
        KeyCode::Char('m') if !app.show_deleted => {
            let ids = target_library_ids(app);
            if !ids.is_empty() {
                let initial = app
                    .selected_history_item()
                    .and_then(|item| item.primary_file.as_deref())
                    .and_then(|p| std::path::Path::new(p).parent())
                    .map(|d| format!("{}/", d.display()))
                    .unwrap_or_default();
                let title = if ids.len() > 1 {
                    format!("Move {} Marked Files To Dir (Tab:Complete  Ctrl+Y:Yazi  Enter:Move)", ids.len())
                } else {
                    "Move File To (Tab:Complete  Ctrl+Y:Yazi  Enter:Move)".to_string()
                };
                app.modal = Some(Modal::TextInput {
                    title,
                    action: TextInputAction::MoveEntry { video_ids: ids },
                    input: initial,
                });
            }
        }
        KeyCode::Char('c') if !app.show_deleted => {
            if app.selected_history_item().is_some() {
                app.modal = Some(Modal::TextInput {
                    title: "Cover Art Timestamp (blank for thumbnail)".to_string(),
                    action: TextInputAction::ArtworkTimestamp,
                    input: String::new(),
                });
            }
        }
        KeyCode::Char('e') if !app.show_deleted => {
            if let Some(item) = app.selected_history_item() {
                if item.media_kind == "audio" {
                    let mut fields = vec![
                        ("title".to_string(), item.title.clone()),
                        ("artist".to_string(), String::new()),
                        ("album".to_string(), String::new()),
                        ("album_artist".to_string(), String::new()),
                        ("composer".to_string(), String::new()),
                        ("genre".to_string(), String::new()),
                        ("comment".to_string(), String::new()),
                    ];
                    if let Some(pf) = &item.primary_file {
                        if let Ok(tagged) = lofty::read_from_path(pf) {
                            use lofty::file::TaggedFileExt;
                            use lofty::prelude::{Accessor, ItemKey};
                            if let Some(tag) = tagged.primary_tag() {
                                if let Some(v) = tag.title() { fields[0].1 = v.to_string(); }
                                if let Some(v) = tag.artist() { fields[1].1 = v.to_string(); }
                                if let Some(v) = tag.album() { fields[2].1 = v.to_string(); }
                                if let Some(v) = tag.get_string(&ItemKey::AlbumArtist) { fields[3].1 = v.to_string(); }
                                if let Some(v) = tag.get_string(&ItemKey::Composer) { fields[4].1 = v.to_string(); }
                                if let Some(v) = tag.genre() { fields[5].1 = v.to_string(); }
                                if let Some(v) = tag.comment() { fields[6].1 = v.to_string(); }
                            }
                        }
                    }
                    app.modal = Some(Modal::EditTags {
                        video_id: item.video_id.clone(),
                        fields,
                        focused: 0,
                    });
                } else {
                    app.banner = Some("Tag editing is only available for audio entries".to_string());
                }
            }
        }
        KeyCode::Char('o') if !app.show_deleted => {
            if let Some(item) = app.selected_history_item() {
                if let Some(pf) = &item.primary_file {
                    let msg = match opener::reveal(pf) {
                        Ok(()) => format!("Revealed file: {pf}"),
                        Err(e) => format!("Reveal failed: {e}"),
                    };
                    app.banner = Some(msg);
                }
            }
        }
        KeyCode::Char('P') if !app.show_deleted => {
            if let Some(item) = app.selected_history_item() {
                if item.media_kind == "audio" {
                    if let Some(pf) = &item.primary_file {
                        let rel = pf
                            .split("Yt-Music/")
                            .nth(1)
                            .map(|s| format!("Yt-Music/{s}"))
                            .unwrap_or_else(|| pf.clone());
                        let _ = std::process::Command::new("mpc").args(["add", &rel]).status();
                        let _ = std::process::Command::new("mpc").arg("play").status();
                        app.banner = Some(format!("Queued in mpc: {}", item.title));
                    }
                } else {
                    app.banner = Some("mpc playback is only for audio tracks".to_string());
                }
            }
        }
        KeyCode::Char('p') if !app.show_deleted => {
            toggle_audio_preview(app);
        }
        KeyCode::Char('d') if !app.show_deleted => {
            let ids = target_library_ids(app);
            if !ids.is_empty() {
                let title = if ids.len() == 1 {
                    app.selected_history_item()
                        .map(|i| i.title.clone())
                        .unwrap_or_else(|| ids[0].clone())
                } else {
                    format!("{} marked tracks", ids.len())
                };
                app.modal = Some(Modal::ConfirmDelete {
                    video_ids: ids,
                    title,
                    delete_files: app.default_hard_delete,
                });
            }
        }
        _ => {}
    }
}

fn toggle_audio_preview(app: &mut AppState) {
    let Some(item) = app.selected_history_item().cloned() else {
        return;
    };
    if let Some(active) = &app.preview_player {
        let same = active.video_id == item.video_id;
        app.preview_player = None;
        if same {
            app.banner = Some("Stopped audio preview".to_string());
            return;
        }
    }
    let Some(pf) = item.primary_file.as_deref().filter(|p| std::path::Path::new(p).is_file()) else {
        app.banner = Some("Cannot preview: file missing on disk".to_string());
        return;
    };
    match std::process::Command::new("ffplay")
        .args(["-nodisp", "-autoexit", "-loglevel", "quiet", pf])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
    {
        Ok(child) => {
            app.banner = Some(format!("Playing preview: {} ([p] to stop)", item.title));
            app.preview_player = Some(PreviewPlayer {
                video_id: item.video_id,
                title: item.title,
                child,
            });
        }
        Err(e) => {
            app.banner = Some(format!("Audio preview failed (ffplay): {e}"));
        }
    }
}

fn handle_maintenance_key(
    app: &mut AppState,
    key: KeyEvent,
    backend: &Arc<dyn BackendClient>,
    tx: &mpsc::UnboundedSender<BgEvent>,
) {
    match key.code {
        KeyCode::Up | KeyCode::Char('k') => {
            app.maintenance_selected = app.maintenance_selected.saturating_sub(1);
        }
        KeyCode::Down | KeyCode::Char('j') => {
            app.maintenance_selected = (app.maintenance_selected + 1).min(MAINTENANCE_OPS.len() - 1);
        }
        KeyCode::Char('y') => {
            if let Some(field) = config::CONFIG_FIELDS.get(app.about_selected) {
                if config::ENV_PATH_KEYS.contains(&field.label) || field.label == "Output Dir" {
                    app.pending_yazi_pick = Some(YaziTarget::AboutField(app.about_selected));
                }
            }
        }
        KeyCode::PageUp => {
            app.maintenance_scroll = app.maintenance_scroll.saturating_sub(5);
        }
        KeyCode::PageDown => {
            app.maintenance_scroll = app.maintenance_scroll.saturating_add(5);
        }
        KeyCode::Char(' ') => {
            app.maintenance_dry_run = !app.maintenance_dry_run;
        }
        KeyCode::Enter => {
            let op = MAINTENANCE_OPS[app.maintenance_selected];
            if op.id == "batch" {
                app.modal = Some(Modal::TextInput {
                    title: "Batch URLs (comma-separated)".to_string(),
                    action: TextInputAction::BatchUrls,
                    input: String::new(),
                });
                return;
            }
            app.maintenance_output = None;
            let dry_run = app.maintenance_dry_run;
            let op_id = op.id;
            let op_label = op.label;
            let b = backend.clone();
            let t = tx.clone();
            if !dry_run && matches!(op_id, "prune" | "repair" | "optimize" | "backfill-covers" | "track-untracked" | "redownload-all") {
                tokio::spawn(async move {
                    let preview = b
                        .run_maintenance(op_id, json!({ "dry_run": true }))
                        .await
                        .unwrap_or_else(|e| format!("Preview error: {e}"));
                    let _ = t.send(BgEvent::MaintenanceConfirm {
                        op_id: op_id.to_string(),
                        label: op_label.to_string(),
                        preview,
                    });
                });
                return;
            }
            tokio::spawn(async move {
                let msg = b
                    .run_maintenance(op_id, json!({ "dry_run": dry_run }))
                    .await
                    .unwrap_or_else(|e| format!("Maintenance error: {e}"));
                let _ = t.send(BgEvent::MaintenanceOutput(msg));
                let _ = t.send(BgEvent::History(b.fetch_history().await));
                let _ = t.send(BgEvent::Backups(b.fetch_backups().await));
            });
        }
        _ => {}
    }
}

fn handle_doctor_key(
    app: &mut AppState,
    key: KeyEvent,
    backend: &Arc<dyn BackendClient>,
    tx: &mpsc::UnboundedSender<BgEvent>,
) {
    match key.code {
        KeyCode::Up | KeyCode::Char('k') => {
            app.backup_selected = app.backup_selected.saturating_sub(1);
        }
        KeyCode::Down | KeyCode::Char('j') => {
            if !app.backups.is_empty() {
                app.backup_selected = (app.backup_selected + 1).min(app.backups.len() - 1);
            }
        }
        KeyCode::Char('R') => {
            refresh_all(backend, tx);
            app.log_tail = read_log_tail(&app.log_paths.0, &app.log_paths.1);
            app.banner = Some("Refreshed doctor diagnostics, logs & .pyytdl_backups".to_string());
        }
        KeyCode::Char('u') => {
            let t = tx.clone();
            app.banner = Some("Updating yt-dlp...".to_string());
            tokio::spawn(async move {
                let msg = match tokio::process::Command::new("yt-dlp").arg("-U").output().await {
                    Ok(out) => {
                        let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
                        if s.is_empty() {
                            String::from_utf8_lossy(&out.stderr).trim().to_string()
                        } else {
                            s.lines().last().unwrap_or("yt-dlp updated").to_string()
                        }
                    }
                    Err(e) => format!("yt-dlp -U failed: {e}"),
                };
                let _ = t.send(BgEvent::Banner(msg));
            });
        }
        KeyCode::Char('C') => {
            let roots = vec![
                NativeRustBackend::from_default_dirs(Arc::new(TuiLogger::from_default_dir())).audio_dir,
                NativeRustBackend::from_default_dirs(Arc::new(TuiLogger::from_default_dir())).video_dir,
            ];
            let preview = backend::backup::clean_backups(&roots, Some(2), None, true)
                .unwrap_or_else(|e| format!("Preview error: {e}"));
            app.modal = Some(Modal::ConfirmMaintenance {
                op_id: "clean-backups".to_string(),
                label: "Clean Backups (keep 2)".to_string(),
                preview,
            });
        }
        KeyCode::Char('D') => {
            if let Some(bak) = app.backups.get(app.backup_selected) {
                app.modal = Some(Modal::ConfirmDeleteBackup {
                    path: bak.path.clone(),
                    name: bak.name.clone(),
                });
            }
        }
        KeyCode::Char('b') => {
            if let Some(bak) = app.backups.get(app.backup_selected) {
                let target = backend::backup::infer_original_path(std::path::Path::new(&bak.path))
                    .map(|p| p.display().to_string())
                    .unwrap_or_else(|| "(unknown target)".to_string());
                app.modal = Some(Modal::ConfirmRestore {
                    backup_path: bak.path.clone(),
                    backup_name: bak.name.clone(),
                    target_path: target,
                });
            }
        }
        _ => {}
    }
}

fn handle_about_key(app: &mut AppState, key: KeyEvent) {
    let total = config::CONFIG_FIELDS.len();
    match key.code {
        KeyCode::Up | KeyCode::Char('k') => {
            app.about_selected = app.about_selected.saturating_sub(1);
        }
        KeyCode::Down | KeyCode::Char('j') => {
            if app.about_selected + 1 < total {
                app.about_selected += 1;
            }
        }
        KeyCode::Enter | KeyCode::Char(' ') | KeyCode::Right | KeyCode::Char('l') => {
            config::step_config_field(app, app.about_selected, true);
        }
        KeyCode::Left | KeyCode::Char('h') => {
            config::step_config_field(app, app.about_selected, false);
        }
        KeyCode::Char('y') => {
            if let Some(field) = config::CONFIG_FIELDS.get(app.about_selected) {
                if config::ENV_PATH_KEYS.contains(&field.label) || field.label == "Output Dir" {
                    app.pending_yazi_pick = Some(YaziTarget::AboutField(app.about_selected));
                }
            }
        }
        KeyCode::PageUp => {
            app.about_scroll = app.about_scroll.saturating_sub(6);
        }
        KeyCode::PageDown => {
            app.about_scroll = app.about_scroll.saturating_add(6);
        }
        _ => {}
    }
}

fn handle_about_text_key(app: &mut AppState, key: KeyEvent) {
    let Some(field) = config::CONFIG_FIELDS.get(app.about_selected) else {
        app.about_editing = false;
        return;
    };
    let is_path_field = config::ENV_PATH_KEYS.contains(&field.label) || field.label == "Output Dir";
    if is_path_field {
        if matches!(key.code, KeyCode::Tab | KeyCode::BackTab) {
            let cur = (field.get)(app);
            let completed = step_dir_completion(app, &cur, key.code == KeyCode::Tab);
            (field.set)(app, completed);
            return;
        }
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('y') {
            app.tab_completion = None;
            app.pending_yazi_pick = Some(YaziTarget::AboutField(app.about_selected));
            return;
        }
    }
    app.tab_completion = None;
    match key.code {
        KeyCode::Esc | KeyCode::Enter => app.about_editing = false,
        KeyCode::Backspace => {
            let mut cur = (field.get)(app);
            cur.pop();
            (field.set)(app, cur);
        }
        KeyCode::Char(c) => {
            let mut cur = (field.get)(app);
            cur.push(c);
            (field.set)(app, cur);
        }
        _ => {}
    }
}

fn handle_modal_key(
    app: &mut AppState,
    key: KeyEvent,
    backend: &Arc<dyn BackendClient>,
    tx: &mpsc::UnboundedSender<BgEvent>,
) {
    let Some(modal) = app.modal.take() else {
        return;
    };
    match modal {
        Modal::Help => {
            if !matches!(key.code, KeyCode::Esc | KeyCode::Enter | KeyCode::Char('?')) {
                app.modal = Some(Modal::Help);
            }
        }
        Modal::ThemePicker { mut selected } => match key.code {
            KeyCode::Esc => {}
            KeyCode::Up | KeyCode::Char('k') => {
                selected = selected.saturating_sub(1);
                app.set_theme(ThemeId::ALL[selected]);
                app.modal = Some(Modal::ThemePicker { selected });
            }
            KeyCode::Down | KeyCode::Char('j') => {
                selected = (selected + 1).min(ThemeId::ALL.len() - 1);
                app.set_theme(ThemeId::ALL[selected]);
                app.modal = Some(Modal::ThemePicker { selected });
            }
            KeyCode::Enter => {
                app.set_theme(ThemeId::ALL[selected]);
            }
            _ => app.modal = Some(Modal::ThemePicker { selected }),
        },
        Modal::Prompt { question, mut input } => match key.code {
            KeyCode::Esc => {}
            KeyCode::Backspace => {
                input.pop();
                app.modal = Some(Modal::Prompt { question, input });
            }
            KeyCode::Enter => {
                let b = backend.clone();
                let t = tx.clone();
                tokio::spawn(async move {
                    let msg = match b.answer_prompt(&input).await {
                        Ok(()) => "Submitted answer".to_string(),
                        Err(e) => format!("Answer error: {e}"),
                    };
                    let _ = t.send(BgEvent::Banner(msg));
                });
            }
            KeyCode::Char(c) => {
                input.push(c);
                app.modal = Some(Modal::Prompt { question, input });
            }
            _ => app.modal = Some(Modal::Prompt { question, input }),
        },
        Modal::ConfirmDelete {
            video_ids,
            title,
            mut delete_files,
        } => match key.code {
            KeyCode::Esc | KeyCode::Char('n') => {}
            KeyCode::Char(' ') => {
                delete_files = !delete_files;
                app.modal = Some(Modal::ConfirmDelete {
                    video_ids,
                    title,
                    delete_files,
                });
            }
            KeyCode::Enter | KeyCode::Char('y') => {
                app.library_marked.clear();
                let b = backend.clone();
                let t = tx.clone();
                tokio::spawn(async move {
                    let mut last_msg = String::new();
                    for vid in &video_ids {
                        last_msg = b
                            .delete_entry(vid, delete_files)
                            .await
                            .unwrap_or_else(|e| format!("Delete error: {e}"));
                    }
                    let msg = if video_ids.len() > 1 {
                        format!("Deleted {} entries", video_ids.len())
                    } else {
                        last_msg
                    };
                    let _ = t.send(BgEvent::Banner(msg));
                    let _ = t.send(BgEvent::History(b.fetch_history().await));
                    let _ = t.send(BgEvent::Deleted(b.fetch_deleted().await));
                });
            }
            _ => {
                app.modal = Some(Modal::ConfirmDelete {
                    video_ids,
                    title,
                    delete_files,
                })
            }
        },
        Modal::ConfirmDeleteBackup { path, name } => match key.code {
            KeyCode::Esc | KeyCode::Char('n') => {}
            KeyCode::Enter | KeyCode::Char('y') => {
                let p = std::path::Path::new(&path);
                let res = if p.is_dir() {
                    std::fs::remove_dir_all(p)
                } else {
                    std::fs::remove_file(p)
                };
                match res {
                    Ok(()) => {
                        app.banner = Some(format!("Deleted backup: {name}"));
                        refresh_all(backend, tx);
                    }
                    Err(e) => app.banner = Some(format!("Delete backup failed: {e}")),
                }
            }
            _ => app.modal = Some(Modal::ConfirmDeleteBackup { path, name }),
        },
        Modal::DuplicateWarning { url, title, path } => match key.code {
            KeyCode::Esc => {}
            KeyCode::Enter | KeyCode::Char('r') => {
                start_download_now(app, backend, tx);
            }
            _ => app.modal = Some(Modal::DuplicateWarning { url, title, path }),
        },
        Modal::ConfirmRestore {
            backup_path,
            backup_name,
            target_path,
        } => match key.code {
            KeyCode::Esc | KeyCode::Char('n') => {}
            KeyCode::Enter | KeyCode::Char('y') => {
                match backend::backup::restore_single_backup(std::path::Path::new(&backup_path)) {
                    Ok(restored) => {
                        app.banner = Some(format!("Restored backup to {}", restored.display()));
                        refresh_all(backend, tx);
                    }
                    Err(err) => {
                        app.banner = Some(format!("Restore failed: {err}"));
                    }
                }
            }
            _ => {
                app.modal = Some(Modal::ConfirmRestore {
                    backup_path,
                    backup_name,
                    target_path,
                });
            }
        },
        Modal::ConfirmMaintenance { op_id, label, preview } => match key.code {
            KeyCode::Esc | KeyCode::Char('n') => {}
            KeyCode::Enter | KeyCode::Char('y') => {
                if op_id == "clean-backups" {
                    let n = NativeRustBackend::from_default_dirs(Arc::new(TuiLogger::from_default_dir()));
                    let msg = backend::backup::clean_backups(&[n.audio_dir, n.video_dir], Some(2), None, false)
                        .unwrap_or_else(|e| format!("Clean backups failed: {e}"));
                    app.banner = Some(msg);
                    refresh_all(backend, tx);
                    return;
                }
                app.maintenance_output = None;
                let b = backend.clone();
                let t = tx.clone();
                tokio::spawn(async move {
                    let msg = b
                        .run_maintenance(&op_id, json!({ "dry_run": false }))
                        .await
                        .unwrap_or_else(|e| format!("Maintenance error: {e}"));
                    let _ = t.send(BgEvent::MaintenanceOutput(msg));
                    let _ = t.send(BgEvent::History(b.fetch_history().await));
                    let _ = t.send(BgEvent::Backups(b.fetch_backups().await));
                });
            }
            _ => {
                app.modal = Some(Modal::ConfirmMaintenance { op_id, label, preview });
            }
        },
        Modal::PlaylistChoice { url, start_immediately } => match key.code {
            KeyCode::Esc => {}
            KeyCode::Char('s') => {
                app.download.playlist = false;
                app.download.channel = false;
                if start_immediately {
                    start_download_now(app, backend, tx);
                }
            }
            KeyCode::Char('p') => {
                app.download.playlist = true;
                app.download.channel = false;
                if start_immediately {
                    start_download_now(app, backend, tx);
                }
            }
            _ => {
                app.modal = Some(Modal::PlaylistChoice { url, start_immediately });
            }
        },
        Modal::EditTags {
            video_id,
            mut fields,
            mut focused,
        } => match key.code {
            KeyCode::Esc => {}
            KeyCode::Up => {
                focused = focused.saturating_sub(1);
                app.modal = Some(Modal::EditTags { video_id, fields, focused });
            }
            KeyCode::Down | KeyCode::Tab => {
                focused = (focused + 1) % fields.len();
                app.modal = Some(Modal::EditTags { video_id, fields, focused });
            }
            KeyCode::Backspace => {
                fields[focused].1.pop();
                app.modal = Some(Modal::EditTags { video_id, fields, focused });
            }
            KeyCode::Char(c) => {
                fields[focused].1.push(c);
                app.modal = Some(Modal::EditTags { video_id, fields, focused });
            }
            KeyCode::Enter => {
                let mut tags = serde_json::Map::new();
                for (k, v) in fields {
                    let trimmed = v.trim();
                    if !trimmed.is_empty() {
                        tags.insert(k, serde_json::Value::String(trimmed.to_string()));
                    }
                }
                let b = backend.clone();
                let t = tx.clone();
                tokio::spawn(async move {
                    let msg = b
                        .run_maintenance(
                            "edit",
                            json!({
                                "dry_run": false,
                                "video_id": video_id,
                                "tags": tags
                            }),
                        )
                        .await
                        .unwrap_or_else(|e| format!("Edit error: {e}"));
                    let _ = t.send(BgEvent::Banner(msg));
                    let _ = t.send(BgEvent::History(b.fetch_history().await));
                });
            }
            _ => app.modal = Some(Modal::EditTags { video_id, fields, focused }),
        },
        Modal::TextInput {
            title,
            action,
            mut input,
        } => match key.code {
            KeyCode::Esc => {
                app.tab_completion = None;
            }
            KeyCode::Tab | KeyCode::BackTab
                if matches!(action, TextInputAction::MoveEntry { .. }) =>
            {
                input = step_dir_completion(app, &input, key.code == KeyCode::Tab);
                app.modal = Some(Modal::TextInput { title, action, input });
            }
            KeyCode::Char('y')
                if key.modifiers.contains(KeyModifiers::CONTROL)
                    && matches!(action, TextInputAction::MoveEntry { .. }) =>
            {
                app.tab_completion = None;
                app.modal = Some(Modal::TextInput { title, action, input });
                app.pending_yazi_pick = Some(YaziTarget::MoveModal);
            }
            KeyCode::Backspace => {
                app.tab_completion = None;
                input.pop();
                app.modal = Some(Modal::TextInput { title, action, input });
            }
            KeyCode::Enter => match action {
                TextInputAction::Subtitles {} => {
                    let ids = target_library_ids(app);
                    if !ids.is_empty() {
                        let lang = if input.trim().is_empty() {
                            "en".to_string()
                        } else {
                            input.trim().to_string()
                        };
                        let b = backend.clone();
                        let t = tx.clone();
                        tokio::spawn(async move {
                            let mut last = String::new();
                            for vid in &ids {
                                last = b
                                    .start_subtitles(vid, &lang)
                                    .await
                                    .unwrap_or_else(|e| format!("Subtitle error: {e}"));
                            }
                            let msg = if ids.len() > 1 {
                                format!("Subtitles ({lang}) finished for {} tracks", ids.len())
                            } else {
                                last
                            };
                            let _ = t.send(BgEvent::Banner(msg));
                        });
                    }
                }
                TextInputAction::ArtworkTimestamp => {
                    let ids = target_library_ids(app);
                    if !ids.is_empty() {
                        app.cover_art_state = None;
                        app.library_inspector = None;
                        let ts = input.trim().to_string();
                        let b = backend.clone();
                        let t = tx.clone();
                        tokio::spawn(async move {
                            let opt = if ts.is_empty() { None } else { Some(ts.as_str()) };
                            let mut last = String::new();
                            for vid in &ids {
                                last = b
                                    .start_artwork(vid, opt)
                                    .await
                                    .unwrap_or_else(|e| format!("Artwork error: {e}"));
                            }
                            let msg = if ids.len() > 1 {
                                format!("Artwork updated for {} tracks", ids.len())
                            } else {
                                last
                            };
                            let _ = t.send(BgEvent::Banner(msg));
                            let _ = t.send(BgEvent::History(b.fetch_history().await));
                            let _ = t.send(BgEvent::Backups(b.fetch_backups().await));
                        });
                    }
                }
                TextInputAction::MoveEntry { video_ids } => {
                    let dest = input.trim().to_string();
                    if !dest.is_empty() {
                        app.library_inspector = None;
                        app.library_marked.clear();
                        let b = backend.clone();
                        let t = tx.clone();
                        tokio::spawn(async move {
                            let mut moved = 0usize;
                            let mut last = String::new();
                            for vid in &video_ids {
                                match b.move_entry(vid, &dest).await {
                                    Ok(m) => {
                                        moved += 1;
                                        last = m;
                                    }
                                    Err(e) => last = format!("Move error ({vid}): {e}"),
                                }
                            }
                            let msg = if video_ids.len() > 1 {
                                format!("Moved {moved}/{} file(s) -> {dest}", video_ids.len())
                            } else {
                                last
                            };
                            let _ = t.send(BgEvent::Banner(msg));
                            let _ = t.send(BgEvent::History(b.fetch_history().await));
                        });
                    }
                }
                TextInputAction::BatchUrls => {
                    app.maintenance_output = None;
                    let urls: Vec<String> = input
                        .split(',')
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty())
                        .collect();
                    let dry_run = app.maintenance_dry_run;
                    let b = backend.clone();
                    let t = tx.clone();
                    tokio::spawn(async move {
                        let msg = b
                            .run_maintenance(
                                "batch",
                                json!({
                                    "dry_run": dry_run,
                                    "urls": urls,
                                    "media_type": "audio",
                                    "codec": "opus",
                                    "quality": "320k"
                                }),
                            )
                            .await
                            .unwrap_or_else(|e| format!("Batch error: {e}"));
                        let _ = t.send(BgEvent::Banner(msg));
                    });
                }
            },
            KeyCode::Char(c) => {
                input.push(c);
                app.modal = Some(Modal::TextInput { title, action, input });
            }
            _ => app.modal = Some(Modal::TextInput { title, action, input }),
        },
    }
}

fn start_download_now(
    app: &mut AppState,
    backend: &Arc<dyn BackendClient>,
    tx: &mpsc::UnboundedSender<BgEvent>,
) {
    let req = app.download.to_request();
    app.info_preview = None;
    app.download_scroll = 0;
    let b = backend.clone();
    let t = tx.clone();
    tokio::spawn(async move {
        let msg = match b.start_download(req).await {
            Ok(m) => m,
            Err(e) => format!("Download error: {e}"),
        };
        let _ = t.send(BgEvent::Banner(msg));
    });
}

fn handle_mouse(app: &mut AppState, mouse: MouseEvent, _width: u16) {
    if app.modal.is_some() {
        return;
    }
    match mouse.kind {
        MouseEventKind::Down(MouseButton::Left) if mouse.row == 1 => {
            let x = mouse.column;
            if x < 16 {
                app.tab = Tab::Download;
            } else if x < 31 {
                app.tab = Tab::Library;
            } else if x < 49 {
                app.tab = Tab::Maintenance;
            } else if x < 72 {
                app.tab = Tab::Doctor;
            } else if x < 86 {
                app.tab = Tab::About;
            }
        }
        MouseEventKind::ScrollUp => match app.tab {
            Tab::Download => app.download_scroll = app.download_scroll.saturating_sub(3),
            Tab::Library => app.library_selected = app.library_selected.saturating_sub(1),
            Tab::Maintenance => app.maintenance_scroll = app.maintenance_scroll.saturating_sub(3),
            Tab::Doctor => app.backup_selected = app.backup_selected.saturating_sub(1),
            Tab::About => app.about_scroll = app.about_scroll.saturating_sub(3),
        },
        MouseEventKind::ScrollDown => match app.tab {
            Tab::Download => app.download_scroll = app.download_scroll.saturating_add(3),
            Tab::Library => {
                let len = if app.show_deleted {
                    app.deleted.len()
                } else {
                    app.filtered_history().len()
                };
                if len > 0 {
                    app.library_selected = (app.library_selected + 1).min(len - 1);
                }
            }
            Tab::Maintenance => app.maintenance_scroll = app.maintenance_scroll.saturating_add(3),
            Tab::Doctor => {
                if !app.backups.is_empty() {
                    app.backup_selected = (app.backup_selected + 1).min(app.backups.len() - 1);
                }
            }
            Tab::About => app.about_scroll = app.about_scroll.saturating_add(3),
        },
        _ => {}
    }
}

fn format_dir_candidate(path: &std::path::Path, uses_tilde: bool, home: Option<&PathBuf>) -> String {
    if uses_tilde {
        if let Some(h) = home {
            if let Ok(rel) = path.strip_prefix(h) {
                let s = rel.to_string_lossy();
                return if s.is_empty() {
                    "~/".to_string()
                } else {
                    format!("~/{s}")
                };
            }
        }
    }
    path.to_string_lossy().to_string()
}

fn collect_dir_completions(input: &str) -> (Vec<String>, Vec<String>, Option<String>) {
    let home = Some(config::user_home_dir());
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return (vec!["~/".to_string()], vec!["~/".to_string()], Some("~/".to_string()));
    }
    let uses_tilde = trimmed == "~" || trimmed.starts_with("~/");
    let expanded = if trimmed == "~" {
        home.clone().unwrap_or_else(|| PathBuf::from("~"))
    } else if let Some(rest) = trimmed.strip_prefix("~/") {
        home.as_ref()
            .map(|h| h.join(rest))
            .unwrap_or_else(|| PathBuf::from(trimmed))
    } else {
        PathBuf::from(trimmed)
    };

    let (search_dir, prefix) = if trimmed.ends_with('/') || trimmed == "~" {
        (expanded.clone(), String::new())
    } else {
        let parent = expanded
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| std::path::Path::new("/"));
        let stem = expanded
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default();
        (parent.to_path_buf(), stem)
    };

    let Ok(rd) = std::fs::read_dir(&search_dir) else {
        return (Vec::new(), Vec::new(), None);
    };
    let mut names: Vec<String> = rd
        .flatten()
        .filter(|e| e.path().is_dir())
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().to_string();
            name.starts_with(&prefix).then_some(name)
        })
        .collect();
    if names.is_empty() && !prefix.is_empty() {
        let lower_prefix = prefix.to_lowercase();
        if let Ok(rd2) = std::fs::read_dir(&search_dir) {
            names = rd2
                .flatten()
                .filter(|e| e.path().is_dir())
                .filter_map(|e| {
                    let name = e.file_name().to_string_lossy().to_string();
                    name.to_lowercase().starts_with(&lower_prefix).then_some(name)
                })
                .collect();
        }
    }
    if names.is_empty() {
        return (Vec::new(), Vec::new(), None);
    }
    names.sort();

    let lcp_ext = if names.len() > 1 {
        let mut lcp = names[0].clone();
        for m in &names[1..] {
            while !m.starts_with(&lcp) {
                lcp.pop();
            }
        }
        (lcp.len() > prefix.len())
            .then(|| format_dir_candidate(&search_dir.join(lcp), uses_tilde, home.as_ref()))
    } else {
        None
    };

    let candidates: Vec<String> = names
        .iter()
        .map(|n| format_dir_candidate(&search_dir.join(format!("{n}/")), uses_tilde, home.as_ref()))
        .collect();
    (names, candidates, lcp_ext)
}

fn format_candidate_banner(names: &[String], active_idx: Option<usize>) -> String {
    let preview: Vec<String> = names
        .iter()
        .take(6)
        .enumerate()
        .map(|(i, n)| {
            if active_idx == Some(i) {
                format!("[{n}/]")
            } else {
                format!("{n}/")
            }
        })
        .collect();
    let extra = if names.len() > 6 {
        format!(" (+{} more)", names.len() - 6)
    } else {
        String::new()
    };
    match active_idx {
        Some(idx) => format!("Dirs ({}/{}): {}{}", idx + 1, names.len(), preview.join("  "), extra),
        None => format!("Matches ({}): {}{}", names.len(), preview.join("  "), extra),
    }
}

fn step_dir_completion(app: &mut AppState, current: &str, forward: bool) -> String {
    if let Some(st) = &mut app.tab_completion {
        if !st.candidates.is_empty() && st.candidates.get(st.index).map(String::as_str) == Some(current) {
            let len = st.candidates.len();
            st.index = if forward {
                (st.index + 1) % len
            } else {
                (st.index + len - 1) % len
            };
            let short_names: Vec<String> = st
                .candidates
                .iter()
                .map(|p| {
                    std::path::Path::new(p.trim_end_matches('/'))
                        .file_name()
                        .map(|s| s.to_string_lossy().to_string())
                        .unwrap_or_else(|| p.clone())
                })
                .collect();
            app.banner = Some(format_candidate_banner(&short_names, Some(st.index)));
            return st.candidates[st.index].clone();
        }
    }

    let (names, candidates, lcp_ext) = collect_dir_completions(current);
    if candidates.is_empty() {
        app.tab_completion = None;
        app.banner = Some("No matching directories".to_string());
        return current.to_string();
    }
    if candidates.len() == 1 {
        app.tab_completion = None;
        app.banner = Some(format!("Completed: {}", candidates[0]));
        return candidates[0].clone();
    }
    if let Some(lcp) = lcp_ext {
        app.tab_completion = Some(TabCompletionState {
            candidates,
            index: usize::MAX,
        });
        app.banner = Some(format_candidate_banner(&names, None));
        return lcp;
    }

    let idx = if forward { 0 } else { candidates.len() - 1 };
    let chosen = candidates[idx].clone();
    app.tab_completion = Some(TabCompletionState {
        candidates,
        index: idx,
    });
    app.banner = Some(format_candidate_banner(&names, Some(idx)));
    chosen
}

#[cfg(test)]
fn complete_dir_path(input: &str) -> String {
    let (_, candidates, lcp_ext) = collect_dir_completions(input);
    if candidates.len() == 1 {
        candidates[0].clone()
    } else if let Some(lcp) = lcp_ext {
        lcp
    } else {
        input.to_string()
    }
}

fn run_yazi_dir_picker(
    terminal: &mut Terminal<CrosstermBackend<io::Stdout>>,
    initial: &str,
) -> Result<Option<String>> {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let chooser_file = std::env::temp_dir().join(format!("pyytdl_yazi_choose_{stamp}"));
    let cwd_file = std::env::temp_dir().join(format!("pyytdl_yazi_cwd_{stamp}"));

    let start_dir = {
        let expanded = backend::download::expand_tilde(initial);
        if expanded.is_dir() {
            Some(expanded)
        } else if expanded.parent().is_some_and(|p| p.is_dir()) {
            expanded.parent().map(PathBuf::from)
        } else {
            Some(config::user_home_dir())
        }
    };

    disable_raw_mode()?;
    execute!(terminal.backend_mut(), LeaveAlternateScreen, DisableMouseCapture)?;
    terminal.show_cursor()?;

    let mut cmd = std::process::Command::new("yazi");
    cmd.arg("--chooser-file").arg(&chooser_file);
    cmd.arg("--cwd-file").arg(&cwd_file);
    if let Some(dir) = &start_dir {
        cmd.arg(dir);
    }
    let status = cmd.status();

    let _ = enable_raw_mode();
    let _ = execute!(terminal.backend_mut(), EnterAlternateScreen, EnableMouseCapture);
    let _ = terminal.clear();

    let status = status.map_err(|e| anyhow::anyhow!("Could not launch yazi: {e}"))?;
    let picked = std::fs::read_to_string(&chooser_file)
        .ok()
        .and_then(|s| s.lines().next().map(str::trim).filter(|l| !l.is_empty()).map(str::to_string))
        .map(|p| {
            let pb = PathBuf::from(&p);
            if pb.is_file() {
                pb.parent().map(|d| d.display().to_string()).unwrap_or(p)
            } else {
                p
            }
        })
        .or_else(|| {
            std::fs::read_to_string(&cwd_file)
                .ok()
                .and_then(|s| s.lines().next().map(str::trim).filter(|l| !l.is_empty()).map(str::to_string))
        });

    let _ = std::fs::remove_file(&chooser_file);
    let _ = std::fs::remove_file(&cwd_file);

    if !status.success() && picked.is_none() {
        return Ok(None);
    }
    Ok(picked)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::LibraryFilter;
    use crate::backend::DownloadRequest;
    use crate::theme::Theme;
    use ratatui::backend::TestBackend;

    #[test]
    fn all_themes_parse_and_resolve() {
        for id in ThemeId::ALL {
            let theme = Theme::from_id(*id);
            assert_eq!(theme.id, *id);
        }
        assert_eq!(ThemeId::from_name("sylphrena"), Some(ThemeId::Sylphrena));
        assert_eq!(ThemeId::from_name("cosmere"), Some(ThemeId::Cosmere));
        assert_eq!(ThemeId::from_name("ansi16"), Some(ThemeId::Ansi16));
        assert_eq!(ThemeId::from_name("tokyo-night"), Some(ThemeId::TokyoNight));
        assert_eq!(ThemeId::from_name("catppuccin-mocha"), Some(ThemeId::CatppuccinMocha));
        assert_eq!(ThemeId::from_name("solarized-light"), Some(ThemeId::SolarizedLight));
    }

    #[test]
    fn app_state_filters_history_and_renders_all_tabs() {
        let mut app = AppState::new(ThemeId::Sylphrena, "test".to_string());
        app.history.push(HistoryItem {
            video_id: "vid1".into(),
            title: "Kaladin Theme".into(),
            media_kind: "audio".into(),
            status: "present".into(),
            primary_file: Some("/tmp/kaladin.opus".into()),
            downloaded_at: None,
            webpage_url: None,
        });
        app.library_search = "kaladin".into();
        assert_eq!(app.filtered_history().len(), 1);
        app.library_filter = LibraryFilter::Video;
        assert_eq!(app.filtered_history().len(), 0);

        let backend = TestBackend::new(100, 30);
        let mut terminal = Terminal::new(backend).unwrap();
        for tab in Tab::ALL {
            app.tab = *tab;
            terminal.draw(|f| ui::render(f, &mut app)).unwrap();
        }
        app.modal = Some(Modal::ThemePicker { selected: 0 });
        terminal.draw(|f| ui::render(f, &mut app)).unwrap();
    }

    #[tokio::test]
    async fn native_rust_backend_reads_history_deleted_and_backups() {
        let base = std::env::temp_dir().join(format!(
            "pyytdl_tui_test_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(base.join(".pyytdl_backups")).unwrap();
        let track = base.join("song.opus");
        std::fs::write(&track, b"opus").unwrap();
        std::fs::write(
            base.join(".pyytdl_backups/song.opus.edit-tags.bak.2026-12-07--17-15-00"),
            b"bak",
        )
        .unwrap();
        std::fs::write(
            base.join("download_history.json"),
            serde_json::json!({
                "schema_version": 2,
                "entries": {
                    "v1": {
                        "title": "Syl Song",
                        "media_kind": "audio",
                        "primary_file": track.display().to_string(),
                        "downloaded_at": "2026-12-07T10:00:00Z"
                    }
                }
            })
            .to_string(),
        )
        .unwrap();
        std::fs::write(
            base.join("deleted_history.json"),
            serde_json::json!({
                "entries": [{
                    "video_id": "v0",
                    "deleted_at": "2026-12-06T10:00:00Z",
                    "reason": "manual",
                    "entry": { "title": "Old Track", "media_kind": "audio" }
                }]
            })
            .to_string(),
        )
        .unwrap();

        let native = NativeRustBackend {
            audio_dir: base.clone(),
            video_dir: base.join("videos"),
            archive_json: base.join("download_history.json"),
            deleted_json: base.join("deleted_history.json"),
            lyrics_dir: base.join("lyrics"),
            mpd_playlist_dir: base.join("playlists"),
            jobs: Default::default(),
            logger: Arc::new(TuiLogger::in_dir(base.join("logs"))),
        };

        let hist = native.fetch_history().await.unwrap();
        assert_eq!(hist.len(), 1);
        assert_eq!(hist[0].status, "present");
        assert_eq!(hist[0].title, "Syl Song");

        let del = native.fetch_deleted().await.unwrap();
        assert_eq!(del.len(), 1);
        assert_eq!(del[0].video_id.as_deref(), Some("v0"));

        let baks = native.fetch_backups().await.unwrap();
        assert_eq!(baks.len(), 1);
        assert!(baks[0].name.contains("edit-tags.bak."));

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn native_backup_and_repair_prune_parity() {
        use crate::backend::{backup, ops};

        let base = std::env::temp_dir().join(format!(
            "pyytdl_tui_ops_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&base).unwrap();

        let opus = base.join("track.opus");
        std::fs::write(&opus, vec![b'a'; 2048]).unwrap();
        let tiny = base.join("tiny.mp4");
        std::fs::write(&tiny, b"x").unwrap();

        let archive = base.join("download_history.json");
        std::fs::write(
            &archive,
            serde_json::json!({
                "schema_version": 2,
                "entries": {
                    "rep1": {
                        "title": "Converted",
                        "media_kind": "audio",
                        "primary_file": base.join("track.mp3").display().to_string(),
                        "files": [base.join("track.mp3").display().to_string()]
                    },
                    "tiny1": {
                        "title": "Tiny",
                        "media_kind": "video",
                        "primary_file": tiny.display().to_string()
                    }
                }
            })
            .to_string(),
        )
        .unwrap();

        // Repair converts stale track.mp3 -> track.opus and creates repair-history backup
        let rep_msg = ops::repair_history(&archive, false).unwrap();
        assert!(rep_msg.contains("Repaired 2"));
        let doc: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&archive).unwrap()).unwrap();
        assert_eq!(
            doc["entries"]["rep1"]["primary_file"].as_str(),
            Some(opus.to_string_lossy().as_ref())
        );

        // Prune removes tiny1 and creates prune-history backups in .pyytdl_backups
        let prune_msg = ops::prune_history(&archive, Some(1), false).unwrap();
        assert!(prune_msg.contains("deleted_files=1"));
        assert!(!tiny.exists());

        let bak_names: Vec<String> = std::fs::read_dir(base.join(backup::BACKUP_DIR_NAME))
            .unwrap()
            .filter_map(|e| e.ok())
            .map(|e| e.file_name().to_string_lossy().to_string())
            .collect();
        assert!(bak_names
            .iter()
            .any(|n| n.starts_with("download_history.json.repair-history.bak.")));
        assert!(bak_names
            .iter()
            .any(|n| n.starts_with("tiny.mp4.prune-history.bak.")));

        let _ = std::fs::remove_dir_all(&base);
    }

    #[tokio::test]
    async fn logger_and_media_dry_run_work() {
        use crate::backend::{logger::TuiLogger, media};

        let base = std::env::temp_dir().join(format!(
            "pyytdl_tui_p4_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let log_dir = base.join("logs");
        let audio_dir = base.join("audio");
        let lyrics_dir = base.join("lyrics");
        std::fs::create_dir_all(&audio_dir).unwrap();
        std::fs::write(audio_dir.join("song.mp3"), vec![b'x'; 2048]).unwrap();

        let logger = Arc::new(TuiLogger::in_dir(log_dir.clone()));
        logger.log_out("test", "hello out");
        logger.log_err("test", "hello err");
        assert!(std::fs::read_to_string(&logger.out_path)
            .unwrap()
            .contains("[test] hello out"));
        assert!(std::fs::read_to_string(&logger.err_path)
            .unwrap()
            .contains("[test] hello err"));

        let lyr_msg = media::sync_lyrics(&audio_dir, &lyrics_dir, true, logger.clone())
            .await
            .unwrap();
        assert!(lyr_msg.contains("[dry-run] Would sync lyrics for 1 track(s)"));

        let opt_msg = media::optimize_library(
            &audio_dir,
            &audio_dir.join("download_history.json"),
            true,
            logger,
        )
        .await
        .unwrap();
        assert!(opt_msg.contains("[dry-run] Would convert 1 MP3/M4A file(s)"));

        let _ = std::fs::remove_dir_all(&base);
    }

    #[tokio::test]
    async fn native_download_args_percent_and_delete_work() {
        use crate::backend::download;

        assert_eq!(
            download::parse_ytdlp_percent("[download]  42.5% of   10.00MiB at  2.00MiB/s"),
            Some(42.5)
        );
        let req = DownloadRequest {
            url: "https://youtu.be/abc".into(),
            media_type: "audio".into(),
            playlist: false,
            channel: false,
            codec: "opus".into(),
            quality: "320k".into(),
            compact: true,
            output_dir: None,
            po_token: None,
            auto_po_token: false,
            no_musicbrainz: false,
            no_alerts: false,
            sponsorblock: true,
            dry_run: true,
        };
        let args = download::build_ytdlp_args(&req, std::path::Path::new("/a"), std::path::Path::new("/v"));
        assert!(args.contains(&"--progress".to_string()));
        assert!(args.contains(&"--no-quiet".to_string()));
        assert!(args.contains(&"opus".to_string()));
        assert!(args.contains(&"--write-thumbnail".to_string()));
        assert!(!args.contains(&"--embed-thumbnail".to_string()));
        assert!(args.contains(&"--sponsorblock-remove".to_string()));
        assert!(args.contains(&"https://youtu.be/abc".to_string()));

        let base = std::env::temp_dir().join(format!(
            "pyytdl_tui_p5_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&base).unwrap();
        let track = base.join("del.opus");
        std::fs::write(&track, b"opus").unwrap();
        let archive = base.join("download_history.json");
        let deleted = base.join("deleted_history.json");
        std::fs::write(
            &archive,
            serde_json::json!({
                "schema_version": 2,
                "entries": {
                    "d1": { "title": "ToDelete", "media_kind": "audio", "primary_file": track.display().to_string() }
                }
            })
            .to_string(),
        )
        .unwrap();

        let native = NativeRustBackend {
            audio_dir: base.clone(),
            video_dir: base.join("videos"),
            archive_json: archive.clone(),
            deleted_json: deleted.clone(),
            lyrics_dir: base.join("lyrics"),
            mpd_playlist_dir: base.join("playlists"),
            jobs: Default::default(),
            logger: Arc::new(TuiLogger::in_dir(base.join("logs"))),
        };
        let client: &dyn BackendClient = &native;
        let msg = client.delete_entry("d1", true).await.unwrap();
        assert!(msg.contains("files_removed=1"));
        assert!(!track.exists());
        assert!(deleted.is_file());

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn config_persistence_and_backup_restore_work() {
        use crate::backend::backup;

        let base = std::env::temp_dir().join(format!(
            "pyytdl_tui_ux_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&base).unwrap();

        let cfg_file = base.join("config.json");
        let cfg = config::TuiConfig {
            theme: ThemeId::Cosmere,
            maintenance_dry_run: false,
            default_backend: "rust".into(),
            download_media_type: "video".into(),
            download_codec: "mp3".into(),
            download_quality: "720p".into(),
            download_compact: false,
            download_output_dir: "/tmp/out".into(),
            download_auto_po_token: true,
            download_no_musicbrainz: true,
            download_sponsorblock: true,
            download_dry_run: true,
            persist_download_dry_run: true,
            library_filter: "audio".into(),
            ..Default::default()
        };
        config::save_config(&cfg_file, &cfg);
        let loaded = config::load_config(&cfg_file);
        assert_eq!(loaded, cfg);

        // Legacy 2-field config upgrades cleanly with defaults
        let legacy_file = base.join("legacy.json");
        std::fs::write(&legacy_file, r#"{"theme":"nord","maintenance_dry_run":false}"#).unwrap();
        let legacy = config::load_config(&legacy_file);
        assert_eq!(legacy.theme, ThemeId::Nord);
        assert_eq!(legacy.default_backend, "rust");
        assert_eq!(legacy.download_codec, "opus");

        let song = base.join("track.opus");
        std::fs::write(&song, b"original").unwrap();
        let bak = backup::create_timestamped_backup(&song, Some("edit-tags"))
            .unwrap()
            .unwrap();
        std::fs::write(&song, b"corrupted").unwrap();
        let restored = backup::restore_single_backup(&bak).unwrap();
        assert_eq!(restored, song);
        assert_eq!(std::fs::read(&song).unwrap(), b"original");

        let mut app = AppState::new(ThemeId::Cosmere, "rust".into());
        let backend = TestBackend::new(100, 30);
        let mut terminal = Terminal::new(backend).unwrap();
        app.modal = Some(Modal::EditTags {
            video_id: "v1".into(),
            fields: vec![("title".into(), "Test".into())],
            focused: 0,
        });
        terminal.draw(|f| ui::render(f, &mut app)).unwrap();
        app.modal = Some(Modal::ConfirmRestore {
            backup_path: bak.display().to_string(),
            backup_name: "track.opus.edit-tags.bak".into(),
            target_path: song.display().to_string(),
        });
        terminal.draw(|f| ui::render(f, &mut app)).unwrap();

        let bak2 = backup::build_backup_path(&song, Some("edit-tags"), Some("bak"), Some("2020-01-01--00-00-00")).unwrap();
        std::fs::write(&bak2, b"old").unwrap();
        let dry = backup::clean_backups(std::slice::from_ref(&base), Some(1), None, true).unwrap();
        assert!(dry.contains("[dry-run] Would remove 1 backup(s)"));
        let cleaned = backup::clean_backups(std::slice::from_ref(&base), Some(1), None, false).unwrap();
        assert!(cleaned.contains("Cleaned 1 backup(s)"));
        assert!(!bak2.exists());
        assert!(bak.exists());

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn about_settings_editor_and_env_persistence_work() {
        let base = std::env::temp_dir().join(format!(
            "pyytdl_tui_about_cfg_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&base).unwrap();

        let env_file = base.join("env");
        std::fs::write(
            &env_file,
            "# user comment\nexport YT_DOWNLOAD_DIR='/old/music'\nCUSTOM_VAR=keep\n",
        )
        .unwrap();
        let mut paths = config::load_shared_env_paths(&env_file);
        assert_eq!(paths[0], "/old/music");
        paths[0] = "/new/music".into();
        paths[2] = "/new/lyrics".into();
        config::save_shared_env_paths(&env_file, &paths);
        let raw_env = std::fs::read_to_string(&env_file).unwrap();
        assert!(raw_env.contains("# user comment"));
        assert!(raw_env.contains("CUSTOM_VAR=keep"));
        assert!(raw_env.contains("YT_DOWNLOAD_DIR=\"/new/music\""));
        assert!(raw_env.contains("MPD_LYRICS_DIR=\"/new/lyrics\""));
        assert_eq!(config::load_shared_env_paths(&env_file)[0], "/new/music");

        let mut app = AppState::new(ThemeId::Sylphrena, "rust".into());
        app.tab = Tab::About;

        // 0: Theme -> cycle forward & backward
        handle_about_key(&mut app, KeyEvent::from(KeyCode::Enter));
        assert_eq!(app.theme.id, ThemeId::Cosmere);
        handle_about_key(&mut app, KeyEvent::from(KeyCode::Left));
        assert_eq!(app.theme.id, ThemeId::Sylphrena);

        // 1: Maint Dry-Run -> toggle bool (true -> false)
        handle_about_key(&mut app, KeyEvent::from(KeyCode::Down));
        handle_about_key(&mut app, KeyEvent::from(KeyCode::Char(' ')));
        assert!(!app.maintenance_dry_run);

        // Every CONFIG_FIELDS entry is readable and non-panicking
        assert_eq!(config::CONFIG_FIELDS.len(), 33);
        for field in config::CONFIG_FIELDS {
            let _ = (field.get)(&app);
        }

        // 13: YT_DOWNLOAD_DIR -> text edit mode (typing 'q' should not quit, Backspace edits, Esc exits)
        app.about_selected = config::CONFIG_FIELDS
            .iter()
            .position(|f| f.label == "YT_DOWNLOAD_DIR")
            .unwrap();
        handle_about_key(&mut app, KeyEvent::from(KeyCode::Enter));
        assert!(app.about_editing);
        handle_about_text_key(&mut app, KeyEvent::from(KeyCode::Char('q')));
        handle_about_text_key(&mut app, KeyEvent::from(KeyCode::Char('x')));
        assert!(!app.should_quit);
        assert_eq!(app.env_paths[0], "qx");
        handle_about_text_key(&mut app, KeyEvent::from(KeyCode::Backspace));
        assert_eq!(app.env_paths[0], "q");
        handle_about_text_key(&mut app, KeyEvent::from(KeyCode::Esc));
        assert!(!app.about_editing);

        // Roundtrip TuiConfig <-> AppState preserves all fields
        let snapshot = config::TuiConfig::from_app(&app, &app.backend_mode);
        let mut restored = AppState::new(ThemeId::Sylphrena, "rust".into());
        snapshot.apply_to_app(&mut restored);
        assert_eq!(restored.backend_mode, "rust");
        assert!(!restored.maintenance_dry_run);

        let backend = TestBackend::new(110, 34);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal.draw(|f| ui::render(f, &mut app)).unwrap();

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn tab_completion_and_tilde_output_dir_work() {
        use crate::backend::download;

        let base = std::env::temp_dir().join(format!(
            "pyytdl_tui_tab_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(base.join("music_alpha")).unwrap();
        std::fs::create_dir_all(base.join("music_beta")).unwrap();
        std::fs::create_dir_all(base.join("videos")).unwrap();
        std::fs::write(base.join("music_file.txt"), b"x").unwrap();

        // Unique directory completion adds trailing slash
        let unique = complete_dir_path(&base.join("vid").display().to_string());
        assert_eq!(unique, format!("{}/", base.join("videos").display()));

        // Ambiguous prefix completes longest common prefix ("music_")
        let ambig = complete_dir_path(&base.join("mu").display().to_string());
        assert_eq!(ambig, base.join("music_").display().to_string());

        // Blank output_dir falls back to default audio_dir instead of ""
        let req = DownloadRequest {
            url: "https://youtu.be/abc".into(),
            media_type: "audio".into(),
            playlist: false,
            channel: false,
            codec: "opus".into(),
            quality: "320k".into(),
            compact: true,
            output_dir: Some("   ".into()),
            po_token: None,
            auto_po_token: false,
            no_musicbrainz: false,
            no_alerts: false,
            sponsorblock: false,
            dry_run: true,
        };
        let args = download::build_ytdlp_args(&req, std::path::Path::new("/default_audio"), std::path::Path::new("/default_video"));
        let out_idx = args.iter().position(|a| a == "-o").unwrap();
        assert!(args[out_idx + 1].starts_with("/default_audio/"));

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn tab_backtab_cycling_and_candidates_work() {
        let base = std::env::temp_dir().join(format!(
            "pyytdl_tui_tabcycle_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(base.join("alpha")).unwrap();
        std::fs::create_dir_all(base.join("beta")).unwrap();
        std::fs::create_dir_all(base.join("gamma")).unwrap();

        let mut app = AppState::new(ThemeId::Sylphrena, "rust".into());
        app.download.focused = 6; // OutputDir
        app.download.editing_text = true;
        app.download.output_dir = format!("{}/", base.display());

        // Tab 1 -> alpha/, banner shows candidate list
        handle_download_text_key(&mut app, KeyEvent::from(KeyCode::Tab));
        assert_eq!(app.download.output_dir, format!("{}/", base.join("alpha").display()));
        assert!(app.banner.as_deref().unwrap_or("").contains("1/3"));

        // Tab 2 -> beta/
        handle_download_text_key(&mut app, KeyEvent::from(KeyCode::Tab));
        assert_eq!(app.download.output_dir, format!("{}/", base.join("beta").display()));
        assert!(app.banner.as_deref().unwrap_or("").contains("2/3"));

        // BackTab -> alpha/
        handle_download_text_key(&mut app, KeyEvent::from(KeyCode::BackTab));
        assert_eq!(app.download.output_dir, format!("{}/", base.join("alpha").display()));

        // BackTab wraps around -> gamma/
        handle_download_text_key(&mut app, KeyEvent::from(KeyCode::BackTab));
        assert_eq!(app.download.output_dir, format!("{}/", base.join("gamma").display()));
        assert!(app.banner.as_deref().unwrap_or("").contains("3/3"));

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn notification_command_fallbacks_work() {
        use crate::backend::ops::notification_command;

        let (bin, args) = notification_command("Done \"Song\"", "macos");
        assert_eq!(bin, "osascript");
        assert!(args[1].contains("Done \\\"Song\\\""));

        let (bin, args) = notification_command("Done 'Song'", "windows");
        assert_eq!(bin, "powershell");
        assert!(args[2].contains("Done ''Song''"));

        let (bin, args) = notification_command("Done", "linux");
        assert_eq!(bin, "notify-send");
        assert_eq!(args, vec!["ruytdl", "Done"]);
        assert!(crate::backend::ops::should_clean_target_dir(
            std::path::Path::new("/Users/me/.cargo/bin/ruytdl"),
            std::path::Path::new("/Users/me/repo/tui/target"),
        ));
        assert!(!crate::backend::ops::should_clean_target_dir(
            std::path::Path::new("/Users/me/repo/tui/target/debug/ruytdl"),
            std::path::Path::new("/Users/me/repo/tui/target"),
        ));

        // Test 1.5: yt-dlp env persistence & arg injection
        let mut dl_args = vec!["--newline".to_string()];
        crate::backend::download::append_ytdlp_env_args(
            &mut dl_args,
            "ejs:github",
            "--cookies-from-browser firefox --sleep-interval 1",
        );
        assert_eq!(
            dl_args,
            vec![
                "--newline",
                "--remote-components",
                "ejs:github",
                "--cookies-from-browser",
                "firefox",
                "--sleep-interval",
                "1"
            ]
        );
    }

    #[test]
    fn move_entry_updates_file_and_history() {
        use crate::backend::download;

        let base = std::env::temp_dir().join(format!(
            "pyytdl_tui_move_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let src_dir = base.join("src");
        let dst_dir = base.join("dst");
        std::fs::create_dir_all(&src_dir).unwrap();
        let src_file = src_dir.join("song.opus");
        std::fs::write(&src_file, b"opus-audio").unwrap();

        let archive = base.join("download_history.json");
        download::record_downloaded_entry(
            &archive,
            "vid123",
            "Song",
            "https://youtu.be/vid123",
            &src_file.display().to_string(),
            "audio",
        )
        .unwrap();

        // Dry-run leaves source untouched
        let (dry_src, dry_dst) =
            download::move_entry_file(&archive, "vid123", &dst_dir.display().to_string(), true)
                .unwrap();
        assert_eq!(dry_src, src_file.canonicalize().unwrap());
        assert_eq!(dry_dst, dst_dir.join("song.opus"));
        assert!(src_file.exists());
        assert!(!dry_dst.exists());

        // Real move relocates file and updates primary_file + files
        let (_, moved_to) =
            download::move_entry_file(&archive, "vid123", &dst_dir.display().to_string(), false)
                .unwrap();
        assert!(!src_file.exists());
        assert!(moved_to.is_file());
        assert_eq!(std::fs::read(&moved_to).unwrap(), b"opus-audio");

        let raw: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&archive).unwrap()).unwrap();
        let entry = &raw["entries"]["vid123"];
        assert_eq!(entry["primary_file"].as_str(), Some(moved_to.to_string_lossy().as_ref()));
        assert_eq!(entry["files"][0].as_str(), Some(moved_to.to_string_lossy().as_ref()));

        // Duplicate guard finds moved file on disk, and dry-run doesn't persist by default
        let dup = download::find_history_duplicate(&archive, "https://youtu.be/vid123").unwrap();
        assert_eq!(dup.0, "vid123");
        let mut app = AppState::new(ThemeId::Sylphrena, "rust".into());
        app.download.dry_run = true;
        let non_persist = config::TuiConfig::from_app(&app, "rust");
        assert!(!non_persist.download_dry_run);
        app.persist_download_dry_run = true;
        let persist = config::TuiConfig::from_app(&app, "rust");
        assert!(persist.download_dry_run);

        let _ = std::fs::remove_dir_all(&base);
    }

    #[tokio::test]
    async fn native_web_dispatch_and_review_empty_queue_work() {
        use crate::backend::{review, web};

        let base = std::env::temp_dir().join(format!(
            "pyytdl_tui_web_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&base).unwrap();
        let native = NativeRustBackend {
            audio_dir: base.clone(),
            video_dir: base.join("videos"),
            archive_json: base.join("download_history.json"),
            deleted_json: base.join("deleted_history.json"),
            lyrics_dir: base.join("lyrics"),
            mpd_playlist_dir: base.join("playlists"),
            jobs: Default::default(),
            logger: Arc::new(TuiLogger::in_dir(base.join("logs"))),
        };

        let (st, ct, body) = web::dispatch_request(&native, "GET", "/", serde_json::json!({})).await;
        assert_eq!(st, "200 OK");
        assert!(ct.contains("text/html"));
        assert!(body.contains("ruytdl"));

        let (st_h, _, body_h) = web::dispatch_request(&native, "GET", "/api/history", serde_json::json!({})).await;
        assert_eq!(st_h, "200 OK");
        assert_eq!(body_h, "[]");

        let (st_404, _, _) = web::dispatch_request(&native, "GET", "/nope", serde_json::json!({})).await;
        assert_eq!(st_404, "404 Not Found");

        let rev_msg = review::review_metadata(&base, true, false).await.unwrap();
        assert!(rev_msg.contains("No tracks pending metadata review"));

        let (cleaned, both) = clean_youtube_url("https://www.youtube.com/watch?v=abc123&list=PLxyz&si=track&pp=1");
        assert_eq!(cleaned, "https://www.youtube.com/watch?v=abc123&list=PLxyz");
        assert!(both);

        let (cleaned2, both2) = clean_youtube_url("https://youtu.be/abc123?si=xyz");
        assert_eq!(cleaned2, "https://youtu.be/abc123");
        assert!(!both2);

        let mut app = AppState::new(ThemeId::Sylphrena, "rust".into());
        handle_mouse(&mut app, MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: 20,
            row: 1,
            modifiers: KeyModifiers::NONE,
        }, 100);
        assert_eq!(app.tab, Tab::Library);

        app.modal = Some(Modal::PlaylistChoice { url: cleaned, start_immediately: true });
        let backend = TestBackend::new(100, 30);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal.draw(|f| ui::render(f, &mut app)).unwrap();

        app.modal = Some(Modal::ConfirmMaintenance {
            op_id: "prune".into(),
            label: "Prune History".into(),
            preview: "[dry-run] Would prune 1".into(),
        });
        terminal.draw(|f| ui::render(f, &mut app)).unwrap();

        assert_eq!(extract_youtube_id("https://youtu.be/xyz987?si=1").as_deref(), Some("xyz987"));
        assert_eq!(extract_youtube_id("https://www.youtube.com/watch?v=abc123&list=PL").as_deref(), Some("abc123"));

        app.history.push(HistoryItem {
            video_id: "abc123".into(),
            title: "Existing".into(),
            media_kind: "audio".into(),
            status: "present".into(),
            primary_file: Some("/tmp/existing.opus".into()),
            downloaded_at: None,
            webpage_url: None,
        });
        assert!(find_duplicate_in_history(&app, "https://www.youtube.com/watch?v=abc123").is_some());

        app.library_marked.insert("abc123".into());
        assert_eq!(target_library_ids(&app), vec!["abc123".to_string()]);

        app.modal = Some(Modal::DuplicateWarning {
            url: "https://youtu.be/abc123".into(),
            title: "Existing".into(),
            path: "/tmp/existing.opus".into(),
        });
        terminal.draw(|f| ui::render(f, &mut app)).unwrap();

        app.modal = Some(Modal::ConfirmDeleteBackup {
            path: "/tmp/.pyytdl_backups/a.bak".into(),
            name: "a.bak".into(),
        });
        terminal.draw(|f| ui::render(f, &mut app)).unwrap();

        // Native ratatui-image protocol rendering test
        app.modal = None;
        app.tab = Tab::Library;
        app.show_cover_art = true;
        let img = image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(4, 4, image::Rgb([0, 229, 255])));
        let proto = app.image_picker.new_resize_protocol(img);
        app.cover_art_state = Some(("abc123".into(), proto));
        terminal.draw(|f| ui::render(f, &mut app)).unwrap();

        // Tab::About click & render test
        handle_mouse(&mut app, MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: 76,
            row: 1,
            modifiers: KeyModifiers::NONE,
        }, 100);
        assert_eq!(app.tab, Tab::About);
        terminal.draw(|f| ui::render(f, &mut app)).unwrap();

        let _ = std::fs::remove_dir_all(&base);
    }

    #[tokio::test]
    async fn mp3_to_opus_preserves_embedded_cover_art_and_dry_runs_work() {
        use crate::backend::{download, media, ops};

        let base = std::env::temp_dir().join(format!(
            "pyytdl_mp3_opus_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&base).unwrap();
        let cover_png = base.join("cover.png");
        let img = image::RgbImage::from_pixel(32, 32, image::Rgb([0, 229, 255]));
        image::DynamicImage::ImageRgb8(img)
            .save(&cover_png)
            .unwrap();

        std::env::set_var("YTDL_NO_ALERTS", "1");
        let mp3_path = base.join("sample.mp3");
        let mk_mp3 = std::process::Command::new("ffmpeg")
            .args(["-y", "-f", "lavfi", "-t", "1", "-i", "anullsrc=r=44100:cl=mono", "-i"])
            .arg(&cover_png)
            .args(["-map", "0:a", "-map", "1:v", "-c:a", "libmp3lame", "-c:v", "mjpeg", "-disposition:v:0", "attached_pic", "-shortest"])
            .arg(&mp3_path)
            .output();

        if let Ok(res) = mk_mp3 {
            if res.status.success() && mp3_path.is_file() {
                let _ = std::fs::remove_file(&cover_png);
                let archive = base.join("download_history.json");
                std::fs::write(
                    &archive,
                    serde_json::json!({
                        "schema_version": 2,
                        "entries": {
                            "v1": {
                                "title": "Sample",
                                "media_kind": "audio",
                                "primary_file": mp3_path.display().to_string(),
                                "webpage_url": "https://youtu.be/dQw4w9WgXcQ"
                            }
                        }
                    })
                    .to_string(),
                )
                .unwrap();

                let logger = Arc::new(TuiLogger::in_dir(base.join("logs")));
                let opt_msg = media::optimize_library(&base, &archive, false, logger.clone())
                    .await
                    .unwrap();
                assert!(opt_msg.contains("Optimized 1 file(s)"), "{opt_msg}");

                let opus_path = base.join("sample.opus");
                assert!(opus_path.is_file());
                assert!(
                    ops::extract_cover_art_bytes(&opus_path, "audio").is_some(),
                    "Converted Opus file lost embedded cover art!"
                );
                let summary = ops::probe_track_summary(&opus_path).unwrap();
                assert!(summary.contains("Cover:   Embedded"), "{summary}");

                let bf = download::backfill_covers(&base, &archive, true, false, logger.clone()).await.unwrap();
                assert!(bf.contains("Would fetch & embed cover art for 0 of 1"));
                let bf_force = download::backfill_covers(&base, &archive, true, true, logger.clone()).await.unwrap();
                assert!(bf_force.contains("Would fetch & embed cover art for 1 of 1"));

                let rd = download::redownload_all(
                    &archive,
                    base.clone(),
                    base.clone(),
                    None,
                    None,
                    true,
                    Default::default(),
                    logger.clone(),
                )
                .await
                .unwrap();
                assert!(rd.contains("Would redownload 1 tracked entry(s)"));

                // Test refresh_artwork (--redownload-cover) on a video file with --timestamp 00:00
                let mp4_path = base.join("clip.mp4");
                let mk_mp4 = std::process::Command::new("ffmpeg")
                    .args(["-y", "-f", "lavfi", "-t", "1", "-i", "color=c=cyan:s=32x32:r=1", "-c:v", "libx264"])
                    .arg(&mp4_path)
                    .output();
                if let Ok(mres) = mk_mp4 {
                    if mres.status.success() && mp4_path.is_file() {
                        let vid_archive = base.join("vid_history.json");
                        std::fs::write(
                            &vid_archive,
                            serde_json::json!({
                                "schema_version": 2,
                                "entries": {
                                    "vid_art": {
                                        "title": "Clip",
                                        "media_kind": "video",
                                        "primary_file": mp4_path.display().to_string(),
                                        "webpage_url": "https://youtu.be/dQw4w9WgXcQ"
                                    }
                                }
                            })
                            .to_string(),
                        )
                        .unwrap();
                        let art_msg = download::refresh_artwork(&vid_archive, "vid_art", Some("00:00"), logger)
                            .await
                            .unwrap();
                        assert!(art_msg.contains("Updated video poster"), "{art_msg}");
                        assert!(base.join("clip.jpg").is_file());

                        // Test track_untracked adds untracked files and retains backup
                        let trk_dry = ops::track_untracked(&base, &base, &vid_archive, true).unwrap();
                        assert!(trk_dry.contains("Would add 1 untracked file(s)"), "{trk_dry}");
                        let trk_ok = ops::track_untracked(&base, &base, &vid_archive, false).unwrap();
                        assert!(trk_ok.contains("Tracked 1 untracked file(s)"), "{trk_ok}");
                        let trk_again = ops::track_untracked(&base, &base, &vid_archive, false).unwrap();
                        assert!(trk_again.contains("already tracked"), "{trk_again}");
                    }
                }
            }
        }

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn migrate_db_file_moves_legacy_without_overwriting() {
        let base = std::env::temp_dir().join(format!(
            "pyytdl_tui_migrate_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let legacy_dir = base.join("legacy");
        let data_dir = base.join("share/ruytdl");
        std::fs::create_dir_all(&legacy_dir).unwrap();

        let legacy_db = legacy_dir.join("download_history.json");
        let target_db = data_dir.join("download_history.json");
        std::fs::write(&legacy_db, r#"{"entries":{"a":{}}}"#).unwrap();

        config::migrate_db_file(&legacy_db, &target_db);
        assert!(!legacy_db.exists());
        assert_eq!(std::fs::read_to_string(&target_db).unwrap(), r#"{"entries":{"a":{}}}"#);

        // Must not overwrite existing target if another legacy file appears
        std::fs::write(&legacy_db, r#"{"entries":{"old":{}}}"#).unwrap();
        config::migrate_db_file(&legacy_db, &target_db);
        assert_eq!(std::fs::read_to_string(&target_db).unwrap(), r#"{"entries":{"a":{}}}"#);

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn move_sidecars_playlists_and_resolve_prefs_work() {
        let base = std::env::temp_dir().join(format!(
            "pyytdl_tui_51_1_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let src_dir = base.join("src");
        let dst_dir = base.join("dst");
        let pl_dir = base.join("playlists");
        std::fs::create_dir_all(&src_dir).unwrap();
        std::fs::create_dir_all(&dst_dir).unwrap();
        std::fs::create_dir_all(&pl_dir).unwrap();

        let track = src_dir.join("song.opus");
        let lrc = src_dir.join("song.lrc");
        let srt = src_dir.join("song.en.srt");
        std::fs::write(&track, b"opus").unwrap();
        std::fs::write(&lrc, b"[00:00.00] hi").unwrap();
        std::fs::write(&srt, b"1\n00:00:00,000 --> 00:00:01,000\nhi\n").unwrap();

        let track_canon = track.canonicalize().unwrap_or_else(|_| track.clone());
        let m3u = pl_dir.join("favs.m3u");
        std::fs::write(&m3u, format!("{}\n", track_canon.display())).unwrap();

        let archive = base.join("download_history.json");
        std::fs::write(
            &archive,
            serde_json::json!({
                "schema_version": 2,
                "entries": {
                    "s1": {
                        "title": "Song",
                        "media_kind": "audio",
                        "primary_file": track_canon.display().to_string(),
                        "files": [track_canon.display().to_string(), lrc.display().to_string()]
                    }
                }
            })
            .to_string(),
        )
        .unwrap();

        let (_old, new_p) = backend::download::move_entry_file_with_playlists(
            &archive,
            "s1",
            &dst_dir.display().to_string(),
            Some(&pl_dir),
            false,
        )
        .unwrap();
        assert!(!track.exists() && !lrc.exists() && !srt.exists());
        assert!(new_p.is_file());
        assert!(dst_dir.join("song.lrc").is_file());
        assert!(dst_dir.join("song.en.srt").is_file());
        let m3u_after = std::fs::read_to_string(&m3u).unwrap();
        assert!(m3u_after.contains(&new_p.display().to_string()), "{m3u_after}");

        // Config precedence: config.json > env > defaults
        let env_p = base.join("env");
        let cfg_p = base.join("config.json");
        std::fs::write(&env_p, "YT_AUDIO_FORMAT=\"mp3\"\nYT_BACKUP_KEEP=\"4\"\nYT_NO_ALERTS=\"true\"\n").unwrap();
        let p_env = config::resolve_prefs(&env_p, &cfg_p);
        assert_eq!(p_env.audio_format, "mp3");
        assert_eq!(p_env.backup_keep, Some(4));
        assert!(p_env.no_alerts);

        let cfg = config::TuiConfig {
            download_codec: "m4a".to_string(),
            ..Default::default()
        };
        config::save_config(&cfg_p, &cfg);
        let p_cfg = config::resolve_prefs(&env_p, &cfg_p);
        assert_eq!(p_cfg.audio_format, "m4a");
        assert_eq!(p_cfg.backup_keep, Some(4));

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn legacy_config_compat_library_sort_and_ytdlp_video_cookies_work() {
        // 1. Legacy 14-field config.json deserializes cleanly without losing values
        let legacy_json = r#"{
            "theme": "cosmere",
            "maintenance_dry_run": true,
            "default_backend": "rust",
            "download_media_type": "audio",
            "download_codec": "opus",
            "download_quality": "320k",
            "download_compact": true,
            "download_output_dir": "",
            "download_auto_po_token": true,
            "download_no_musicbrainz": false,
            "download_sponsorblock": false,
            "download_dry_run": false,
            "persist_download_dry_run": false,
            "library_filter": "all"
        }"#;
        let parsed: config::TuiConfig = serde_json::from_str(legacy_json).unwrap();
        assert_eq!(parsed.theme, ThemeId::Cosmere);
        assert!(parsed.download_auto_po_token);
        assert_eq!(parsed.download_video_format, "mp4");
        assert_eq!(parsed.download_video_quality, "1080p");
        assert!(parsed.auto_paste_clipboard);
        assert!(!parsed.show_cover_art);
        assert_eq!(parsed.library_sort, "newest");
        assert!(parsed.default_hard_delete);

        // 2. Video format (mkv) + DownloadForm::to_request
        let mut app = AppState::new(ThemeId::Sylphrena, "rust".into());
        app.download.media_type = "video";
        app.download.video_format = "mkv";
        app.download.video_quality = "720p";
        let req = app.download.to_request();
        let args = backend::download::build_ytdlp_args(
            &req,
            std::path::Path::new("/a"),
            std::path::Path::new("/v"),
        );
        assert!(args.windows(2).any(|w| w == ["--merge-output-format", "mkv"]));
        assert!(args.iter().any(|a| a.contains("height<=720")));

        // 3. Library sorting (newest / title / artist)
        app.history = vec![
            HistoryItem {
                video_id: "1".into(),
                title: "Zed - Alpha".into(),
                media_kind: "audio".into(),
                status: "present".into(),
                primary_file: None,
                downloaded_at: None,
                webpage_url: None,
            },
            HistoryItem {
                video_id: "2".into(),
                title: "Amy - Beta".into(),
                media_kind: "audio".into(),
                status: "present".into(),
                primary_file: None,
                downloaded_at: None,
                webpage_url: None,
            },
        ];
        app.library_sort = "newest";
        assert_eq!(app.filtered_history()[0].video_id, "1");
        app.library_sort = "title";
        assert_eq!(app.filtered_history()[0].video_id, "2");
        app.library_sort = "artist";
        assert_eq!(app.filtered_history()[0].video_id, "2");
    }

    #[tokio::test]
    async fn concurrent_pool_and_sponsorblock_keep_ranges_work() {
        // 1. compute_keep_ranges merges overlapping segments and drops tiny slivers
        let keep = backend::download::compute_keep_ranges(
            100.0,
            &[(0.0, 5.0), (20.0, 30.0), (28.0, 35.0), (95.0, 100.0)],
        );
        assert_eq!(keep, vec![(5.0, 20.0), (35.0, 95.0)]);
        assert!(backend::download::compute_keep_ranges(10.0, &[(0.0, 10.0)]).is_empty());

        // 2. run_download_pool processes dry-run batch concurrently
        let base = std::env::temp_dir().join(format!(
            "pyytdl_pool_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&base).unwrap();
        let reqs: Vec<DownloadRequest> = (0..4)
            .map(|i| DownloadRequest {
                url: format!("https://youtu.be/vid{i}"),
                media_type: "audio".into(),
                playlist: false,
                channel: false,
                codec: "opus".into(),
                quality: "320k".into(),
                compact: true,
                output_dir: None,
                po_token: None,
                auto_po_token: false,
                no_musicbrainz: false,
                no_alerts: true,
                sponsorblock: false,
                dry_run: true,
            })
            .collect();
        let state = backend::download::NativeJobState::default();
        let logger = Arc::new(backend::logger::TuiLogger::in_dir(base.join("logs")));
        let (ok, total) = backend::download::run_download_pool(
            reqs,
            base.clone(),
            base.clone(),
            base.join("download_history.json"),
            false,
            state.clone(),
            logger,
            3,
        )
        .await;
        assert_eq!((ok, total), (4, 4));
        assert!(!state.status.lock().await.active);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn lrc_sponsorblock_adjustment_stays_within_final_duration() {
        let lrc = "[00:02.00] Intro\n[00:15.00] Verse 1\n[00:45.00] Chorus\n[01:10.00] Outro\n";
        // Segment [0.0, 10.0] and [60.0, 75.0] removed from 75.0s -> final 50.0s
        let (adj, overflow) = backend::download::adjust_lrc_for_removed_segments(
            lrc,
            &[(0.0, 10.0), (60.0, 75.0)],
            75.0,
            50.0,
        );
        assert!(overflow < 0.01, "unexpected overflow: {overflow}");
        assert!(adj.contains("[00:00.00] Intro"), "{adj}");
        assert!(adj.contains("[00:05.00] Verse 1"), "{adj}");
        assert!(adj.contains("[00:35.00] Chorus"), "{adj}");
        assert!(adj.contains("[00:50.00] Outro"), "{adj}");
        let max_t = backend::download::max_lrc_timestamp(&adj).unwrap();
        assert!(max_t <= 50.01, "max_t={max_t}");
    }

    #[tokio::test]
    async fn concurrent_record_downloaded_entry_is_atomic() {
        let base = std::env::temp_dir().join(format!(
            "pyytdl_concurrent_rec_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&base).unwrap();
        let archive = Arc::new(base.join("download_history.json"));
        let mut handles = Vec::new();
        for i in 0..8 {
            let a = archive.clone();
            let f = base.join(format!("track_{i}.opus"));
            std::fs::write(&f, b"opus").unwrap();
            handles.push(tokio::task::spawn_blocking(move || {
                backend::download::record_downloaded_entry(
                    &a,
                    &format!("vid_{i}"),
                    &format!("Track {i}"),
                    &format!("https://youtu.be/vid_{i}"),
                    &f.display().to_string(),
                    "audio",
                )
                .unwrap();
            }));
        }
        for h in handles {
            h.await.unwrap();
        }
        let doc: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&*archive).unwrap()).unwrap();
        assert_eq!(doc["entries"].as_object().unwrap().len(), 8);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[tokio::test]
    async fn web_api_routes_work_on_isolated_backend() {
        let base = std::env::temp_dir().join(format!(
            "pyytdl_web_test_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&base).unwrap();
        let track = base.join("song.opus");
        std::fs::write(&track, b"opus").unwrap();
        let archive = base.join("download_history.json");
        std::fs::write(
            &archive,
            serde_json::json!({
                "schema_version": 2,
                "entries": {
                    "w1": {
                        "title": "Web Song",
                        "media_kind": "audio",
                        "primary_file": track.display().to_string()
                    }
                }
            })
            .to_string(),
        )
        .unwrap();

        let nb = backend::native::NativeRustBackend {
            audio_dir: base.clone(),
            video_dir: base.clone(),
            archive_json: archive,
            deleted_json: base.join("deleted_history.json"),
            lyrics_dir: base.join("lyrics"),
            mpd_playlist_dir: base.join("playlists"),
            jobs: backend::download::NativeJobState::default(),
            logger: Arc::new(backend::logger::TuiLogger::in_dir(base.join("logs"))),
        };

        let (st, ct, html) = backend::web::dispatch_request(&nb, "GET", "/", serde_json::json!({})).await;
        assert_eq!(st, "200 OK");
        assert!(ct.contains("text/html"));
        assert!(html.contains("ruytdl"));

        let (st_h, _, body_h) = backend::web::dispatch_request(&nb, "GET", "/api/history", serde_json::json!({})).await;
        assert_eq!(st_h, "200 OK");
        assert!(body_h.contains("Web Song"));

        for route in ["/api/deleted", "/api/doctor", "/api/status", "/api/task-history", "/api/backups"] {
            let (s, _, _) = backend::web::dispatch_request(&nb, "GET", route, serde_json::json!({})).await;
            assert_eq!(s, "200 OK", "route {route}");
        }

        let (st_dl, _, _) = backend::web::dispatch_request(
            &nb,
            "POST",
            "/api/download",
            serde_json::json!({ "url": "https://youtu.be/abc", "dry_run": true }),
        )
        .await;
        assert_eq!(st_dl, "200 OK");

        let (st_m, _, body_m) = backend::web::dispatch_request(
            &nb,
            "POST",
            "/api/maintenance",
            serde_json::json!({ "operation": "prune", "dry_run": true }),
        )
        .await;
        assert_eq!(st_m, "200 OK");
        assert!(body_m.contains("dry-run") || body_m.contains("Prune") || body_m.contains("0"));

        let (st_del, _, body_del) = backend::web::dispatch_request(
            &nb,
            "POST",
            "/api/delete",
            serde_json::json!({ "video_id": "w1", "delete_files": false }),
        )
        .await;
        assert_eq!(st_del, "200 OK");
        assert!(body_del.contains("Removed w1"));

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn tui_renders_all_tabs_sizes_modals_and_mouse_hitboxes() {
        use ratatui::backend::TestBackend;
        use ratatui::Terminal;

        let mut app = AppState::new(ThemeId::Cosmere, "rust (standalone)".into());
        for (w, h) in [(80u16, 24u16), (120u16, 40u16)] {
            let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
            for tab in [Tab::Download, Tab::Library, Tab::Maintenance, Tab::Doctor, Tab::About] {
                app.tab = tab;
                terminal.draw(|f| ui::render(f, &mut app)).unwrap();
            }
        }

        // Modals
        let mut terminal = Terminal::new(TestBackend::new(100, 30)).unwrap();
        let modals = vec![
            Modal::Help,
            Modal::ThemePicker { selected: 0 },
            Modal::DuplicateWarning { url: "https://youtu.be/x".into(), title: "Dup".into(), path: "/tmp/x.opus".into() },
            Modal::PlaylistChoice { url: "https://youtu.be/x".into(), start_immediately: false },
            Modal::ConfirmDelete { video_ids: vec!["x".into()], title: "Song".into(), delete_files: true },
            Modal::ConfirmRestore { backup_path: "/tmp/b.bak".into(), backup_name: "b.bak".into(), target_path: "/tmp/b.opus".into() },
            Modal::TextInput { title: "Move".into(), action: TextInputAction::MoveEntry { video_ids: vec!["x".into()] }, input: "/tmp/".into() },
        ];
        for m in modals {
            app.modal = Some(m);
            terminal.draw(|f| ui::render(f, &mut app)).unwrap();
        }
        app.modal = None;

        // Mouse tab clicks & scroll bounds
        for (col, expected) in [(5, Tab::Download), (20, Tab::Library), (35, Tab::Maintenance), (55, Tab::Doctor), (75, Tab::About)] {
            handle_mouse(&mut app, MouseEvent { kind: MouseEventKind::Down(MouseButton::Left), column: col, row: 1, modifiers: KeyModifiers::NONE }, 100);
            assert_eq!(app.tab, expected);
        }
        app.tab = Tab::Download;
        handle_mouse(&mut app, MouseEvent { kind: MouseEventKind::ScrollDown, column: 10, row: 10, modifiers: KeyModifiers::NONE }, 100);
        assert!(app.download_scroll > 0);
        handle_mouse(&mut app, MouseEvent { kind: MouseEventKind::ScrollUp, column: 10, row: 10, modifiers: KeyModifiers::NONE }, 100);
        assert_eq!(app.download_scroll, 0);

        // All 21 themes resolve cleanly by name and build valid palettes
        assert_eq!(ThemeId::ALL.len(), 21);
        for &id in ThemeId::ALL {
            let t = theme::Theme::from_id(id);
            assert_eq!(t.id, id);
            assert!(ThemeId::from_name(id.label()).is_some() || ThemeId::from_name(&format!("{id:?}")).is_some());
        }
    }

    #[tokio::test]
    async fn playlists_stats_export_normalize_and_windows_paths_work() {
        let base = std::env::temp_dir().join(format!(
            "pyytdl_extra_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let pl_dir = base.join("playlists");
        std::fs::create_dir_all(&base).unwrap();
        let track = base.join("track.opus");
        std::fs::write(&track, b"opusdata").unwrap();
        let archive = base.join("download_history.json");
        std::fs::write(
            &archive,
            serde_json::json!({
                "schema_version": 2,
                "entries": {
                    "e1": {
                        "title": "Test Track",
                        "media_kind": "audio",
                        "primary_file": track.display().to_string(),
                        "downloaded_at": "2026-12-16T00:00:00Z",
                        "webpage_url": "https://youtu.be/e1"
                    }
                }
            })
            .to_string(),
        )
        .unwrap();

        let pl_msg = backend::ops::generate_playlists(&archive, &base, &pl_dir, false).unwrap();
        assert!(pl_msg.contains("Generated 1 playlist"), "{pl_msg}");
        assert!(pl_dir.join("Recent.m3u").is_file());

        let st = backend::ops::compute_library_stats(&archive).unwrap();
        assert_eq!(st.total_entries, 1);
        assert_eq!(st.present_count, 1);
        assert_eq!(st.total_media_bytes, 8);

        let csv = backend::ops::export_catalog(&archive, "csv").unwrap();
        assert!(csv.contains("video_id,title,media_kind") && csv.contains("Test Track"));
        let md = backend::ops::export_catalog(&archive, "markdown").unwrap();
        assert!(md.contains("| e1 | Test Track | audio | present |"));

        let norm_dry = backend::ops::normalize_loudness(&archive, Some("e1"), None, None, true)
            .await
            .unwrap();
        assert!(norm_dry.contains("[dry-run] Would normalize loudness"));

        // Windows-style tilde backslash expansion
        let win_exp = backend::download::expand_tilde("~\\Music");
        assert!(win_exp.ends_with("Music"));
        assert!(!config::user_home_dir().as_os_str().is_empty());

        let _ = std::fs::remove_dir_all(&base);
    }
}
