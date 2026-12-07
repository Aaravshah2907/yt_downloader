# TODO

## Milestone 1: Config & Installer Foundation

- [x] **1.1 Unified path config across all Python & Rust tools**
  - Read `YT_DOWNLOAD_DIR`, `YT_VIDEO_DIR`, `MPD_LYRICS_DIR`, and `MPD_PLAYLIST_DIR` from `~/.config/pyytdl/env` (or `PYYTDL_ENV_FILE`) in `Songs.Downloader.Youtube.py`, `optimize_library.py`, `sync_lyrics.py`, `generate_playlists.py`, and `NativeRustBackend`.
- [x] **1.2 Single-command installer (`install.sh` + `cargo install --path tui`)**
  - Prompt for `audio_dir`, `video_dir`, `lyrics_dir`, and `mpd_playlist_dir` (with defaults) and write `~/.config/pyytdl/env`.
  - Run `cargo install --path tui` (installing `ruytdl` & `pyytdl-tui`), verify `yt-dlp`/`ffmpeg`/`ffprobe`, and print/configure shell aliases.

## Milestone 2: `[5] About` Page (`ruytdl-tui`)

- [x] **2.1 Tab wiring (`Tab::About`)**
  - Add `Tab::About` (`5 About`) to `Tab::ALL` (`tui/src/app.rs`), bind `KeyCode::Char('5')`, update footer to `[1-5] Tabs`, and update `handle_mouse()` tab-click ranges.
- [x] **2.2 About UI view, interactive Settings editor & tests (`tui/src/ui/about.rs`)**
  - Display version, backend mode, theme, config/env/log paths, live library + `.pyytdl_backups` stats, theme color swatches, data-driven Settings editor for all `config.json` + `~/.config/pyytdl/env` options, and a scrollable CLI/TUI cheat-sheet, plus `TestBackend` & config/env unit tests.

## Milestone 3: SponsorBlock Integration

- [ ] **3.1 Download-time `--sponsorblock` flag**
  - Add `--sponsorblock` to `ruytdl` CLI, `DownloadForm` in TUI, and `build_ytdlp_args_ex()` (`--sponsorblock-remove music_offtopic,intro,outro,sponsor`).
- [ ] **3.2 Existing-file `--strip-sponsorblock`**
  - Add `ruytdl --strip-sponsorblock --id <id> | --path <file> [--dry-run]` to query the SponsorBlock API and cut/concat non-music segments via `ffmpeg` (retaining `.strip-sponsorblock.bak.` in `.pyytdl_backups`).
- [ ] **3.3 Separate Audio/Video format & quality defaults across `[5] About` and shared config dir**
  - Split the single `Quality` cycle in `TuiConfig` / `CONFIG_FIELDS` into distinct **Audio Format** (`opus`/`mp3`/`m4a`), **Audio Quality** (`320k`/`256k`/`192k`/`128k`), **Video Format** (`mp4`/`mkv`/`webm`), and **Video Quality** (`best`/`1080p`/`720p`/`480p`).
  - Persist `YT_AUDIO_FORMAT`, `YT_AUDIO_QUALITY`, `YT_VIDEO_FORMAT`, and `YT_VIDEO_QUALITY` in `~/.config/pyytdl/env` (shared config dir) so `ruytdl` CLI, Web GUI, Python scripts, and `pyytdl-tui` share the same defaults.
  - Display the shared config dir path (`~/.config/pyytdl/`) and active Audio/Video format + quality defaults in the `[5] About` **App & Environment** summary and editable **Settings** list.

## Milestone 4: In-TUI Audio Preview & Concurrent Queue

- [ ] **4.1 In-TUI audio preview (`[p]` in Library)**
  - Play/stop audio previews directly from `[2] Library` via `ffplay -nodisp -autoexit` without requiring `mpc`/`mpd`.
- [ ] **4.2 Concurrent download worker pool**
  - Add bounded parallel downloads (`tokio::sync::Semaphore`) for `--batch-file`, `--redownload-all`, and TUI batch downloads.

## Milestone 5: Cross-Platform Portability

- [ ] **5.1 Cross-platform clipboard & file reveal**
  - Replace macOS-only `pbpaste` and `open -R` with `arboard` and `opener` crates.
- [ ] **5.2 Cross-platform notification fallback**
  - Keep `~/.config/shell/functions.sh` `alert` primary, with portable fallback on Linux/Windows.

## Milestone 6: Comprehensive Rust Test Suite (`ruytdl` + `pyytdl-tui`)

- [ ] **6.1 CLI & Argument Parsing Tests (`tui/src/bin/ruytdl.rs`)**
  - Cover all flag combinations (`-a`/`-v`, `-p`/`-c`, `--batch-file`, `--info`, `--tui`, `--web`, `--doctor`, `--backfill-covers --force`, `--clean-backups --keep N`, `--list-history --search-history --filter`, `--list-deleted`, `--dry-run`), invalid/conflicting flag rejection, and exit codes.
- [ ] **6.2 Native Backend & History/Backup Integrity Tests (`tui/src/backend/`)**
  - Test `history.json` / `deleted_history.json` schema v2 read/write atomicity, concurrent-safe job tracking, `track_untracked`, `repair_history`, `prune_history`, `delete_entry` (soft vs hard delete), `.pyytdl_backups` timestamped backup creation/retention/restore, and `load_shared_env` / `PYYTDL_ENV_FILE` precedence.
- [ ] **6.3 Media Pipeline & Metadata Tests (`tui/src/backend/media.rs`)**
  - Test `build_ytdlp_args_ex` (audio/video codecs, qualities, compact mode, PO token, custom output dir), `ffmpeg` / `ffprobe` dry-run & command-builder behavior, cover-art square-pad / `backfill-covers --force` skip-vs-overwrite logic, `optimize_library` artwork preservation, and `sync_lyrics` `.lrc` filename/matching logic.
- [ ] **6.4 TUI State, Key/Mouse Event & Snapshot Render Tests (`tui/src/ui/`, `tui/src/main.rs`)**
  - Test `TestBackend` rendering across all 5 tabs (`Download`, `Library`, `Maintenance`, `Doctor`, `About`) at narrow/wide terminal sizes (`80x24`, `120x40`), every modal (`Help`, `ThemePicker`, `EditTags`, `ConfirmDelete`, `ConfirmRestore`), mouse tab-click hitboxes & scroll bounds, URL cleaner/clipboard helper edge cases, and all `CONFIG_FIELDS` settings persistence.
- [ ] **6.5 Web Server & API Endpoint Tests (`tui/src/web.rs`)**
  - Test native Rust Web GUI routes (`/`, `/api/history`, `/api/deleted`, `/api/doctor`, `/api/status`, `/api/download`, `/api/maintenance`) against an isolated temp library directory.

## Maybe / Backlog

- [ ] **B.1 Modularize `Songs.Downloader.Youtube.py` into a `pyytdl/` package**
  - Split the 4.6k-line script into `history.py`, `metadata.py`, `downloader.py`, `web.py`, and `cli.py` (low priority).
