# TODO

## Milestone 1: Config & Installer Foundation

- [x] **1.1 Unified path config across all Python & Rust tools**
  - Read `YT_DOWNLOAD_DIR`, `YT_VIDEO_DIR`, `MPD_LYRICS_DIR`, and `MPD_PLAYLIST_DIR` from `~/.config/pyytdl/env` (or `PYYTDL_ENV_FILE`) in `Songs.Downloader.Youtube.py`, `optimize_library.py`, `sync_lyrics.py`, `generate_playlists.py`, and `NativeRustBackend`.
- [x] **1.2 Single-command installer (`install.sh` + `cargo install --path tui`)**
  - Prompt for `audio_dir`, `video_dir`, `lyrics_dir`, and `mpd_playlist_dir` (with defaults) and write `~/.config/pyytdl/env`.
  - Run `cargo install --path tui` (installing `ruytdl` & `pyytdl-tui`), verify `yt-dlp`/`ffmpeg`/`ffprobe`, and print/configure shell aliases.

## Milestone 2: `[5] About` Page (`ruytdl-tui`)

- [ ] **2.1 Tab wiring (`Tab::About`)**
  - Add `Tab::About` (`5 About`) to `Tab::ALL` (`tui/src/app.rs`), bind `KeyCode::Char('5')`, update footer to `[1-5] Tabs`, and update `handle_mouse()` tab-click ranges.
- [ ] **2.2 About UI view & tests (`tui/src/ui/about.rs`)**
  - Display version, backend mode, theme, config/env/log paths, live library + `.pyytdl_backups` stats, theme color swatches, and a scrollable CLI/TUI cheat-sheet, plus a `TestBackend` render test.

## Milestone 3: SponsorBlock Integration

- [ ] **3.1 Download-time `--sponsorblock` flag**
  - Add `--sponsorblock` to `ruytdl` CLI, `DownloadForm` in TUI, and `build_ytdlp_args_ex()` (`--sponsorblock-remove music_offtopic,intro,outro,sponsor`).
- [ ] **3.2 Existing-file `--strip-sponsorblock`**
  - Add `ruytdl --strip-sponsorblock --id <id> | --path <file> [--dry-run]` to query the SponsorBlock API and cut/concat non-music segments via `ffmpeg` (retaining `.strip-sponsorblock.bak.` in `.pyytdl_backups`).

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

## Maybe / Backlog

- [ ] **B.1 Modularize `Songs.Downloader.Youtube.py` into a `pyytdl/` package**
  - Split the 4.6k-line script into `history.py`, `metadata.py`, `downloader.py`, `web.py`, and `cli.py` (low priority).
