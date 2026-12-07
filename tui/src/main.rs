use pyytdl_tui::{app, backend, config, theme, ui};

use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;
use clap::Parser;
use crossterm::event::{Event, EventStream, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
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
    AppState, DownloadField, Modal, Tab, TextInputAction, MAINTENANCE_OPS,
};
use backend::hybrid::HybridBackend;
use backend::logger::TuiLogger;
use backend::native::NativeRustBackend;
use backend::python::{find_python_script, PythonBackend};
use backend::{
    BackendClient, BackupEntry, DeletedItem, DoctorInfo, HistoryItem, RedownloadRequest,
    TaskStatus, TaskSummary,
};
use theme::ThemeId;

#[derive(Parser, Debug)]
#[command(name = "pyytdl-tui", about = "Ratatui TUI dashboard for pyytdl")]
struct Cli {
    /// Connect to an already-running pyytdl web server URL (e.g. http://127.0.0.1:8080)
    #[arg(long)]
    url: Option<String>,

    /// Path to Songs.Downloader.Youtube.py (auto-detected if omitted)
    #[arg(long)]
    script: Option<PathBuf>,

    /// Python executable used to launch the backend
    #[arg(long, default_value = "python3")]
    python: String,

    /// Initial theme (overrides saved ~/.config/pyytdl-tui/config.json if specified)
    #[arg(long)]
    theme: Option<String>,

    /// Backend mode: rust (standalone), hybrid (Rust + Python fallback), or python (full Python API)
    #[arg(long)]
    backend: Option<String>,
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
    Banner(String),
}

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();
    let cfg_path = config::default_config_path();
    let saved_cfg = config::load_config(&cfg_path);
    let theme_id = cli
        .theme
        .as_deref()
        .and_then(ThemeId::from_name)
        .unwrap_or(saved_cfg.theme);

    let logger = Arc::new(TuiLogger::from_default_dir());
    let log_paths = (
        logger.out_path.display().to_string(),
        logger.err_path.display().to_string(),
    );

    let backend_mode = cli
        .backend
        .clone()
        .unwrap_or_else(|| saved_cfg.default_backend.clone());

    let mut python_child: Option<Arc<PythonBackend>> = None;
    let backend: Arc<dyn BackendClient> = if backend_mode.eq_ignore_ascii_case("rust") {
        Arc::new(NativeRustBackend::from_default_dirs(logger.clone()))
    } else {
        let py = if let Some(url) = &cli.url {
            Arc::new(PythonBackend::connect(url, logger.clone())?)
        } else {
            let script = find_python_script(cli.script.as_deref())?;
            Arc::new(PythonBackend::spawn(&script, &cli.python, logger.clone()).await?)
        };
        python_child = Some(py.clone());
        if backend_mode.eq_ignore_ascii_case("python") {
            py
        } else {
            Arc::new(HybridBackend::new(
                NativeRustBackend::from_default_dirs(logger.clone()),
                py,
                logger.clone(),
            ))
        }
    };

    enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen)?;
    let mut terminal = Terminal::new(CrosstermBackend::new(stdout))?;

    let res = run_app(&mut terminal, backend, theme_id, &saved_cfg, &backend_mode, log_paths, cfg_path).await;

    disable_raw_mode()?;
    execute!(terminal.backend_mut(), LeaveAlternateScreen)?;
    terminal.show_cursor()?;
    if let Some(py) = python_child {
        py.shutdown().await;
    }

    res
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

async fn run_app(
    terminal: &mut Terminal<CrosstermBackend<io::Stdout>>,
    backend: Arc<dyn BackendClient>,
    theme_id: ThemeId,
    saved_cfg: &config::TuiConfig,
    backend_mode: &str,
    log_paths: (String, String),
    cfg_path: PathBuf,
) -> Result<()> {
    let mut app = AppState::new(theme_id, backend.backend_label().to_string());
    saved_cfg.apply_to_app(&mut app);
    app.log_paths = log_paths.clone();
    app.log_tail = read_log_tail(&log_paths.0, &log_paths.1);
    let (tx, mut rx) = mpsc::unbounded_channel::<BgEvent>();

    refresh_all(&backend, &tx);

    let mut events = EventStream::new();
    let mut tick = tokio::time::interval(Duration::from_millis(450));

    loop {
        terminal.draw(|f| ui::render(f, &app))?;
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
            }
            Some(ev) = rx.recv() => {
                apply_bg_event(&mut app, ev);
            }
            Some(Ok(Event::Key(key))) = events.next() => {
                if key.kind == KeyEventKind::Press {
                    let before = config::TuiConfig::from_app(&app, backend_mode);
                    handle_key(&mut app, key, &backend, &tx);
                    let after = config::TuiConfig::from_app(&app, backend_mode);
                    if after != before {
                        config::save_config(&cfg_path, &after);
                    }
                }
            }
        }
    }
    Ok(())
}

fn apply_bg_event(app: &mut AppState, ev: BgEvent) {
    match ev {
        BgEvent::History(Ok(items)) => app.history = items,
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
    }
}

fn handle_download_text_key(app: &mut AppState, key: KeyEvent) {
    let field = app.download.focused_field();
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
                app.download.codec = match app.download.codec {
                    "opus" => "mp3",
                    "mp3" => "m4a",
                    _ => "opus",
                };
            }
            DownloadField::Quality => {
                app.download.quality = if app.download.media_type == "audio" {
                    match app.download.quality {
                        "128k" => "192k",
                        "192k" => "256k",
                        "256k" => "320k",
                        _ => "128k",
                    }
                } else {
                    match app.download.quality {
                        "720p" => "1080p",
                        "1080p" => "best",
                        _ => "720p",
                    }
                };
            }
            DownloadField::Compact => app.download.compact = !app.download.compact,
            DownloadField::AutoPoToken => app.download.auto_po_token = !app.download.auto_po_token,
            DownloadField::NoMusicBrainz => {
                app.download.no_musicbrainz = !app.download.no_musicbrainz
            }
            DownloadField::DryRun => app.download.dry_run = !app.download.dry_run,
        },
        KeyCode::PageUp => {
            app.download_scroll = app.download_scroll.saturating_sub(5);
        }
        KeyCode::PageDown => {
            app.download_scroll = app.download_scroll.saturating_add(5);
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
            let req = app.download.to_request();
            if req.url.is_empty() {
                app.banner = Some("Enter a URL first".to_string());
                return;
            }
            app.info_preview = None;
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
        }
        KeyCode::Down | KeyCode::Char('j') => {
            if len > 0 {
                app.library_selected = (app.library_selected + 1).min(len - 1);
            }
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
        KeyCode::Char('d') if !app.show_deleted => {
            if let Some(item) = app.selected_history_item() {
                app.modal = Some(Modal::ConfirmDelete {
                    video_id: item.video_id.clone(),
                    title: item.title.clone(),
                    delete_files: true,
                });
            }
        }
        _ => {}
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
            let b = backend.clone();
            let t = tx.clone();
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
            video_id,
            title,
            mut delete_files,
        } => match key.code {
            KeyCode::Esc | KeyCode::Char('n') => {}
            KeyCode::PageUp => {
            app.maintenance_scroll = app.maintenance_scroll.saturating_sub(5);
        }
        KeyCode::PageDown => {
            app.maintenance_scroll = app.maintenance_scroll.saturating_add(5);
        }
        KeyCode::Char(' ') => {
                delete_files = !delete_files;
                app.modal = Some(Modal::ConfirmDelete {
                    video_id,
                    title,
                    delete_files,
                });
            }
            KeyCode::Enter | KeyCode::Char('y') => {
                let b = backend.clone();
                let t = tx.clone();
                tokio::spawn(async move {
                    let msg = b
                        .delete_entry(&video_id, delete_files)
                        .await
                        .unwrap_or_else(|e| format!("Delete error: {e}"));
                    let _ = t.send(BgEvent::Banner(msg));
                    let _ = t.send(BgEvent::History(b.fetch_history().await));
                    let _ = t.send(BgEvent::Deleted(b.fetch_deleted().await));
                });
            }
            _ => {
                app.modal = Some(Modal::ConfirmDelete {
                    video_id,
                    title,
                    delete_files,
                })
            }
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
            KeyCode::Esc => {}
            KeyCode::Backspace => {
                input.pop();
                app.modal = Some(Modal::TextInput { title, action, input });
            }
            KeyCode::Enter => match action {
                TextInputAction::Subtitles {} => {
                    if let Some(item) = app.selected_history_item() {
                        let vid = item.video_id.clone();
                        let lang = if input.trim().is_empty() {
                            "en".to_string()
                        } else {
                            input.trim().to_string()
                        };
                        let b = backend.clone();
                        let t = tx.clone();
                        tokio::spawn(async move {
                            let msg = b
                                .start_subtitles(&vid, &lang)
                                .await
                                .unwrap_or_else(|e| format!("Subtitle error: {e}"));
                            let _ = t.send(BgEvent::Banner(msg));
                        });
                    }
                }
                TextInputAction::ArtworkTimestamp => {
                    if let Some(item) = app.selected_history_item() {
                        let vid = item.video_id.clone();
                        let ts = input.trim().to_string();
                        let b = backend.clone();
                        let t = tx.clone();
                        tokio::spawn(async move {
                            let opt = if ts.is_empty() { None } else { Some(ts.as_str()) };
                            let msg = b
                                .start_artwork(&vid, opt)
                                .await
                                .unwrap_or_else(|e| format!("Artwork error: {e}"));
                            let _ = t.send(BgEvent::Banner(msg));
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
            terminal.draw(|f| ui::render(f, &app)).unwrap();
        }
        app.modal = Some(Modal::ThemePicker { selected: 0 });
        terminal.draw(|f| ui::render(f, &app)).unwrap();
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
            dry_run: true,
        };
        let args = download::build_ytdlp_args(&req, std::path::Path::new("/a"), std::path::Path::new("/v"));
        assert!(args.contains(&"opus".to_string()));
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
            download_dry_run: true,
            library_filter: "audio".into(),
        };
        config::save_config(&cfg_file, &cfg);
        let loaded = config::load_config(&cfg_file);
        assert_eq!(loaded, cfg);

        // Legacy 2-field config upgrades cleanly with defaults
        let legacy_file = base.join("legacy.json");
        std::fs::write(&legacy_file, r#"{"theme":"nord","maintenance_dry_run":false}"#).unwrap();
        let legacy = config::load_config(&legacy_file);
        assert_eq!(legacy.theme, ThemeId::Nord);
        assert_eq!(legacy.default_backend, "hybrid");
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
        terminal.draw(|f| ui::render(f, &app)).unwrap();
        app.modal = Some(Modal::ConfirmRestore {
            backup_path: bak.display().to_string(),
            backup_name: "track.opus.edit-tags.bak".into(),
            target_path: song.display().to_string(),
        });
        terminal.draw(|f| ui::render(f, &app)).unwrap();

        let bak2 = backup::build_backup_path(&song, Some("edit-tags"), Some("bak"), Some("2020-01-01--00-00-00")).unwrap();
        std::fs::write(&bak2, b"old").unwrap();
        let dry = backup::clean_backups(&[base.clone()], Some(1), None, true).unwrap();
        assert!(dry.contains("[dry-run] Would remove 1 backup(s)"));
        let cleaned = backup::clean_backups(&[base.clone()], Some(1), None, false).unwrap();
        assert!(cleaned.contains("Cleaned 1 backup(s)"));
        assert!(!bak2.exists());
        assert!(bak.exists());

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

        let _ = std::fs::remove_dir_all(&base);
    }
}
