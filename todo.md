# TODO (Rust `ruytdl` + `pyytdl-tui`)

> Python scripts are kept as a read-only backup; all new work targets `ruytdl` and `pyytdl-tui`.

## Milestone 1: Unified Config, Preferences & Live Settings

- [ ] **1.1 Separate Audio/Video format & quality defaults**
  - Split the single `Quality` cycle in `TuiConfig` / `CONFIG_FIELDS` into distinct **Audio Format** (`opus`/`mp3`/`m4a`), **Audio Quality** (`320k`/`256k`/`192k`/`128k`), **Video Format** (`mp4`/`mkv`/`webm`), and **Video Quality** (`best`/`1080p`/`720p`/`480p`).
  - Persist `YT_AUDIO_FORMAT`, `YT_AUDIO_QUALITY`, `YT_VIDEO_FORMAT`, and `YT_VIDEO_QUALITY` in `~/.config/pyytdl/env` so `ruytdl` CLI, Web GUI, and TUI share the same defaults.
- [ ] **1.2 Shared `env` preferences & unified precedence (`CLI > config.json > env > defaults`)**
  - Add `YT_COOKIES_FROM_BROWSER`, `YT_COOKIES_FILE`, `YT_PO_TOKEN`, `YT_AUTO_PO_TOKEN`, `YT_BACKUP_KEEP`, `YT_NO_ALERTS`, and `YT_AUTO_SYNC_LYRICS` to `~/.config/pyytdl/env` and `CONFIG_FIELDS`.
  - Ensure `ruytdl` CLI (all download, maintenance, move, backup, doctor, and web subcommands) uses prefs from `config.json` and `~/.config/pyytdl/env` whenever flags are omitted — including output/library/lyrics/playlist locations, audio/video format & quality, compact mode, cookies/PO token, `--keep N`, dry-run/no-alerts, and theme — following `CLI flags > config.json > env > built-in defaults`.
- [ ] **1.3 TUI user preferences (`~/.config/pyytdl-tui/config.json`)**
  - Add `auto_paste_clipboard` (toggle clipboard auto-fill on launch), `show_cover_art` (persist `[a]` cover-art preview state), `library_sort` (`newest`/`title`/`artist`), and `default_hard_delete` to `TuiConfig`, `AppState`, and `CONFIG_FIELDS`.
- [ ] **1.4 Settings UX, directory validation & hot-reload**
  - Group `CONFIG_FIELDS` by section (`[Paths]`, `[Download]`, `[Behavior]`, `[TUI]`) or split `[5] Settings` and `[6] About` as the list grows, and show `~/.config/pyytdl/` in **App & Environment**.
  - Validate edited directory paths on save (warn or offer to create missing dirs) and hot-reload `NativeRustBackend` directories + `refresh_all()` immediately without restarting the TUI.
- [ ] **1.5 `yt-dlp` JS solver & extra args config**
  - Add `YT_YTDLP_REMOTE_COMPONENTS` (e.g. `ejs:github`) and optional `YT_YTDLP_EXTRA_ARGS` to `~/.config/pyytdl/env` and `CONFIG_FIELDS` for handling YouTube `[jsc]` challenge updates without recompiling.
- [ ] **1.6 CLI duplicate guard (`--force`) & dry-run safety**
  - Check `download_history.json` before `ruytdl` CLI downloads (warn/skip if `video_id` already exists unless `--force` is passed, matching the TUI's duplicate modal).
  - Add a clear `[DRY-RUN]` warning badge on `[1] Download` and an option to not persist `download_dry_run` across TUI restarts so real downloads aren't silently dry-run.

## Milestone 2: SponsorBlock Integration

- [ ] **2.1 Download-time `--sponsorblock` flag**
  - Add `--sponsorblock` and `YT_SPONSORBLOCK_CATEGORIES` (default `music_offtopic,intro,outro,sponsor`) to `ruytdl` CLI, `DownloadForm`, `CONFIG_FIELDS`, and `build_ytdlp_args_ex()`.
- [ ] **2.2 Existing-file `--strip-sponsorblock`**
  - Add `ruytdl --strip-sponsorblock --id <id> | --path <file> [--dry-run]` to query the SponsorBlock API and cut/concat non-music segments via `ffmpeg` (retaining `.strip-sponsorblock.bak.` in `.pyytdl_backups`).

## Milestone 3: In-TUI Audio Preview & Concurrent Queue

- [ ] **3.1 In-TUI audio preview (`[p]` in Library)**
  - Play/stop audio previews directly from `[2] Library` via `ffplay -nodisp -autoexit` without requiring `mpc`/`mpd`.
- [ ] **3.2 Concurrent download worker pool**
  - Add `YT_CONCURRENT_JOBS` config + bounded parallel downloads (`tokio::sync::Semaphore`) for `--batch-file`, `--redownload-all`, and TUI batch downloads.

## Milestone 4: Cross-Platform Portability

- [ ] **4.1 Cross-platform clipboard & file reveal**
  - Replace macOS-only `pbpaste` and `open -R` with `arboard` and `opener` crates.
- [ ] **4.2 Cross-platform notification fallback**
  - Keep `~/.config/shell/functions.sh` `alert` primary, with portable fallback on Linux/Windows.

## Milestone 5: Library, CLI & UX Polish

- [ ] **5.1 Move sidecar files, playlist paths & batch move**
  - Extend `move_entry_file` to also move matching sidecar `.lrc` / `.srt` / `.vtt` files, update any matching paths in `MPD_PLAYLIST_DIR` `.m3u` files, and support `[Space]`-marked batch moves in `[2] Library`.
- [ ] **5.2 Shell completions & TUI `Tab`/`BackTab` directory cycling**
  - Add `ruytdl --completions <zsh|bash|fish>` (via `clap_complete`) for CLI flag/subcommand completion.
  - Upgrade `complete_dir_path` in the TUI to cycle through multiple matching subdirectories on repeated `Tab`/`BackTab` and display matching candidates.

## Milestone 6: Comprehensive Rust Test Suite (`ruytdl` + `pyytdl-tui`)

- [ ] **6.1 CLI & Argument Parsing Tests (`tui/src/bin/ruytdl.rs`)**
  - Cover all flag combinations (`-a`/`-v`, `-p`/`-c`, `--batch-file`, `--info`, `--tui`, `--web`, `--doctor`, `--move --to`, `--backfill-covers --force`, `--clean-backups --keep N`, `--list-history --search-history --filter`, `--list-deleted`, `--dry-run`), invalid/conflicting flag rejection, and exit codes.
- [ ] **6.2 Native Backend, Config Precedence & History/Backup Integrity Tests (`tui/src/backend/`, `tui/src/config.rs`)**
  - Test `CLI > config.json > env > defaults` precedence, `history.json` / `deleted_history.json` schema v2 read/write atomicity, concurrent-safe job tracking, `track_untracked`, `repair_history`, `prune_history`, `move_entry_file` (duplicate/missing/cross-dir), `delete_entry` (soft vs hard delete), `.pyytdl_backups` backup/retention/restore, and `PYYTDL_ENV_FILE` loading.
- [ ] **6.3 Media Pipeline & Metadata Tests (`tui/src/backend/media.rs`)**
  - Test `build_ytdlp_args_ex` (audio/video formats, qualities, compact mode, cookies, PO token, SponsorBlock, custom output dir), `ffmpeg` / `ffprobe` dry-run & command-builder behavior, cover-art square-pad / `backfill-covers --force` skip-vs-overwrite logic, `optimize_library` artwork preservation, and `sync_lyrics` `.lrc` matching logic.
- [ ] **6.4 TUI State, Key/Mouse Event & Snapshot Render Tests (`tui/src/ui/`, `tui/src/main.rs`)**
  - Test `TestBackend` rendering across all tabs at narrow/wide terminal sizes (`80x24`, `120x40`), every modal (`Help`, `ThemePicker`, `EditTags`, `ConfirmDelete`, `ConfirmRestore`, `TextInput`/`MoveEntry`), mouse tab-click hitboxes & scroll bounds, `Tab` path completion & URL cleaner/clipboard helper edge cases, and all `CONFIG_FIELDS` persistence & hot-reload behavior.
- [ ] **6.5 Web Server & API Endpoint Tests (`tui/src/backend/web.rs`)**
  - Test native Rust Web GUI routes (`/`, `/api/history`, `/api/deleted`, `/api/doctor`, `/api/status`, `/api/download`, `/api/maintenance`) against an isolated temp library directory.
