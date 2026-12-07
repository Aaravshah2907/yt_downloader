# TODO

## Onboarding, Config & Installation

- [ ] **Unified path configuration (`~/.config/pyytdl/env` & `config.json`)**
  - Store `audio_dir`, `video_dir`, `lyrics_dir`, and `mpd_playlist_dir` in the config file and read them from there across all Rust (`ruytdl`, `ruytdl-tui`) and Python (`Songs.Downloader.Youtube.py`, `optimize_library.py`, `sync_lyrics.py`, `generate_playlists.py`) scripts instead of hardcoded `~/Documents/Personal/...` paths.
- [ ] **Single-command installer (`install.sh`) + `cargo install --path tui`**
  - Create one `./install.sh` command that:
    1. Prompts for `audio_dir`, `video_dir`, and `lyrics_dir` (with sensible defaults) and writes `~/.config/pyytdl/env`.
    2. Runs `cargo install --path tui` (installing `ruytdl` and `pyytdl-tui` onto `~/.cargo/bin`) and checks `yt-dlp` / `ffmpeg` / `ffprobe` dependencies.
    3. Optionally configures shell aliases (`ruytdl`, `ruytdl-tui`, `pyytdl`).

## Cross-Platform & TUI Features

- [ ] **Cross-platform OS adapters**
  - Replace macOS-only `pbpaste`, `open -R`, and `osascript` with cross-platform Rust crates (`arboard` for clipboard, `open` / `opener` for file reveal) so Linux and Windows users get the same UX.
- [ ] **Audio preview / playback inside TUI**
  - Play/pause audio previews directly from `[2] Library` (via `ffplay` or `rodio`) without requiring `mpc`/`mpd`.
- [ ] **SponsorBlock integration (`--sponsorblock` & existing-file strip)**
  - Add `--sponsorblock` toggle on downloads (`yt-dlp --sponsorblock-remove music_offtopic,intro,outro,sponsor`) to strip non-music segments automatically.
  - Add `--strip-sponsorblock --id <id> | --path <file>` to strip non-music segments from an *already-downloaded* file (querying the SponsorBlock API by video ID + cutting/concatenating with `ffmpeg`, retaining a `.pyytdl_backups` backup).
- [ ] **Concurrent download queue**
  - Download multiple URLs in parallel (bounded worker pool via `tokio::sync::Semaphore`) for `--batch-file`, `--redownload-all`, and TUI batch downloads instead of strictly sequentially.

## Planned Feature: `[5] About` Page (`ruytdl-tui` & Web UI)

- [ ] **Add `[5] About` tab (`tui/src/ui/about.rs`)**
  - **1. App & Environment Overview**
    - Display `pyytdl-tui` / `ruytdl` version (`env!("CARGO_PKG_VERSION")`), active backend mode (`rust` / `hybrid` / `python`), active theme name, config path (`~/.config/pyytdl-tui/config.json`), shared env path (`~/.config/pyytdl/env`), and log paths (`tui.out.log` / `tui.err.log`).
  - **2. Live Library & Backup Stats**
    - Summarize tracked entries from `app.history` (total, audio vs video, present vs missing), deleted audit count (`app.deleted.len()`), and `.pyytdl_backups` count + total disk size (`app.backups`).
  - **3. Active Theme Palette Preview**
    - Render color swatches for the current theme's `accent`, `secondary`, `success`, `warning`, `danger`, `text_primary`, and `text_muted` tokens.
  - **4. Scrollable CLI & TUI Cheat-Sheet**
    - List all `ruytdl` CLI flags/subcommands (`--tui`, `--web`, `--clean-backups`, `--review-metadata`, `--optimize-library`, `--sync-lyrics`, `--backfill-tags`, `--backfill-covers`, `--track-untracked`, `--redownload-all`, `--repair-history`, `--prune-history`, `--doctor`) and TUI keybindings (`[1-5]`, `[a]` Cover Art, `[o]` Finder, `[P]` mpc, `[Space]` Mark, `[T]` Theme, `[C]`/`[D]`/`[b]` Backups, `[u]` Update `yt-dlp`), scrollable with `↑`/`↓`/`PgUp`/`PgDn` and mouse wheel.
  - **5. Wiring & Tests**
    - Add `Tab::About` to `Tab::ALL` (`tui/src/app.rs`), bind `KeyCode::Char('5')`, update footer hint to `[1-5] Tabs`, adjust `handle_mouse()` tab-click ranges (`tui/src/main.rs`), and add a `TestBackend` render test.

## Maybe / Backlog

- [ ] **Modularize `Songs.Downloader.Youtube.py` into a `pyytdl/` package**
  - Split the 4.6k-line script into `history.py`, `metadata.py`, `downloader.py`, `web.py`, and `cli.py`. Low priority since the Python version is in maintenance-only mode in favor of `ruytdl` / `ruytdl-tui`.
