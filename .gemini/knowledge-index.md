# Codebase Knowledge Index & Map (`ruytdl` + `pyytdl-tui`)

## 1. Architecture Overview
- **Type**: Rust CLI, Ratatui TUI, and Native Web GUI for YouTube Audio/Video Downloading & Library Management (`tui/` crate `pyytdl-tui`)
- **Binaries** (`tui/Cargo.toml`):
  - `pyytdl-tui` (`tui/src/main.rs`): Interactive 5-tab Ratatui TUI (`Download`, `Library`, `Maintenance`, `Doctor`, `About`)
  - `ruytdl` (`tui/src/bin/ruytdl.rs`): Native CLI entrypoint supporting direct downloads, maintenance subcommands, `--tui`, and `--web`
- **Library Root**: `tui/src/lib.rs` exports `app`, `backend`, `config`, `theme`, `ui`
- **Legacy Python**: `Songs.Downloader.Youtube.py` & helper scripts are kept as an unused standalone backup only; Rust code has zero Python runtime dependencies.

## 2. Directory & Module Map

- `tui/src/bin/ruytdl.rs`
  - Native CLI argument parser & subcommand dispatcher (`--move --to`, `--doctor`, `--web`, `--tui`, downloads, maintenance); delegates to `NativeRustBackend`, `download`, `media`, `ops`, `review`, `backup`, `web::serve_web_ui`, or launches `pyytdl-tui`

- `tui/src/main.rs`
  - TUI async event loop (`run_app`), `handle_key`, `handle_about_key`, `handle_about_text_key`, `handle_mouse`, `handle_modal_key`, `complete_dir_path`, `run_yazi_dir_picker`, URL cleaning/clipboard helpers, and unit/integration tests

- `tui/src/app.rs`
  - `AppState`, `Tab` (`Download`, `Library`, `Maintenance`, `Doctor`, `About`), `DownloadField`, `DownloadForm`, `LibraryFilter`, `MaintenanceOp` (`MAINTENANCE_OPS`), `Modal`, `TextInputAction` (`MoveEntry`, `Subtitles`, `ArtworkTimestamp`, `BatchUrls`), `YaziTarget`

- `tui/src/config.rs`
  - `TuiConfig` (`~/.config/pyytdl-tui/config.json`: `load_config`, `save_config`, `from_app`, `apply_to_app`)
  - Shared env loader/saver (`ENV_PATH_KEYS`, `default_env_path`, `load_shared_env_paths`, `save_shared_env_paths`)
  - Data-driven settings registry (`ConfigKind`, `ConfigField`, `CONFIG_FIELDS`, `step_config_field`)

- `tui/src/theme.rs`
  - `ThemeId` (14 themes including `Sylphrena`, `Cosmere`, `Ansi16`, `TokyoNight`, `Catppuccin*`, `Solarized*`, `Gruvbox*`, `Nord`, `Dracula`, `RosePine`) and `Theme` color structs

- `tui/src/ui/`
  - `mod.rs`: Top-level `render()` layout (tab bar `[1-5]`, active tab pane, footer `[1-5] Tabs`, modal overlays)
  - `download.rs`: `[1] Download` form & info preview
  - `library.rs`: `[2] Library` searchable/filterable track list, inspector, and `ratatui_image` cover-art preview
  - `maintenance.rs`: `[3] Maintenance` operations list & dry-run toggle
  - `doctor.rs`: `[4] Doctor` dependency checks, `.pyytdl_backups` list, task history, and log tail
  - `about.rs`: `[5] About` overview, library/backup stats, theme swatches, interactive `CONFIG_FIELDS` editor, and scrollable CLI/TUI cheat-sheet

- `tui/src/backend/`
  - `mod.rs`: `BackendClient` async trait (`move_entry`, `delete_entry`, `start_download`, etc.) & shared DTOs (`HistoryItem`, `DeletedItem`, `DoctorInfo` with `deno`/`yazi`/`yt-dlp`/`ffmpeg`/`ffprobe`, `TaskStatus`, `TaskSummary`, `BackupEntry`, `DownloadRequest`, `RedownloadRequest`)
  - `native.rs`: `NativeRustBackend` implementing `BackendClient` over `download_history.json`, `deleted_history.json`, and native Rust pipelines
  - `download.rs`: `yt-dlp` arg builder (`build_ytdlp_args_ex`), `run_download_job_ex`, `embed_downloaded_thumbnail` (native `lofty` JPEG cover embed without `mutagen`), `preview_info`, `delete_entry`, `move_entry_file`, `expand_tilde`, `redownload_entry`, `download_subtitles`, `refresh_artwork`, `embed_cover_art_bytes`, `backfill_covers`, `redownload_all`, `record_downloaded_entry`
  - `ops.rs`: `repair_history`, `prune_history`, `track_untracked`, `backfill_tags`, `edit_entry_tags`, `write_audio_tags`, `probe_track_summary`, `extract_cover_art_bytes`, `refresh_mpd_database`, `send_alert_notification`
  - `media.rs`: `sync_lyrics` (`lrclib.net`), `optimize_library` (MP3/M4A -> 128k Opus preserving cover art), `pick_lyrics_text`
  - `review.rs`: `lookup_musicbrainz`, `review_metadata`, `ReviewItem`
  - `backup.rs`: `.pyytdl_backups` management (`create_timestamped_backup`, `restore_single_backup`, `restore_backups`, `clean_backups`, `atomic_write_json`)
  - `web.rs`: Native HTTP Web GUI (`serve_web_ui`, `dispatch_request`)
  - `logger.rs`: `TuiLogger` stdout/stderr file logging

## 3. Dependency & Event Call Graph

```mermaid
graph TD
  CLI[bin/ruytdl.rs] --> Native[backend/native.rs]
  CLI --> Web[backend/web.rs]
  CLI -->|launches| TUI[main.rs]

  TUI --> App[app.rs]
  TUI --> Cfg[config.rs]
  TUI --> UI[ui/mod.rs]
  TUI -->|BackendClient| Native

  UI --> UI1[ui/download.rs]
  UI --> UI2[ui/library.rs]
  UI --> UI3[ui/maintenance.rs]
  UI --> UI4[ui/doctor.rs]
  UI --> UI5[ui/about.rs]
  UI5 --> Cfg

  Native --> DL[backend/download.rs]
  Native --> Ops[backend/ops.rs]
  Native --> Media[backend/media.rs]
  Native --> Rev[backend/review.rs]
  Native --> Bak[backend/backup.rs]
  Web --> Native

  DL --> Bak
  Ops --> Bak
  Media --> Bak
```

## 4. Key Global State & Config Files
- `~/.config/pyytdl/env` (or `$PYYTDL_ENV_FILE`): `YT_DOWNLOAD_DIR`, `YT_VIDEO_DIR`, `MPD_LYRICS_DIR`, `MPD_PLAYLIST_DIR`
- `~/.config/pyytdl-tui/config.json`: Serialized `TuiConfig` (theme, backend mode, dry-run flags, download form defaults, library filter)
- `<YT_DOWNLOAD_DIR>/download_history.json`: Tracked library metadata (`schema_version: 2`)
- `<YT_DOWNLOAD_DIR>/deleted_history.json`: Audit log of deleted entries
- `<YT_DOWNLOAD_DIR>/.pyytdl_backups/`: Timestamped file backups (`*.bak.*`) managed by `backend/backup.rs`
