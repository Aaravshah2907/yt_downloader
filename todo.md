# TODO (Rust `ruytdl` + `pyytdl-tui`)

> Python scripts are kept as a read-only backup; all new work targets `ruytdl` and `pyytdl-tui`.

## Up Next (Recommended Order)

1. **5.1 Move sidecar files, playlist paths & batch move** `[P2 · ~25m]` — quick win on existing `move_entry_file`
2. **1.1 Separate Audio/Video format & quality defaults** `[P3 · ~40m]` — foundation for unified config
3. **1.2 Shared `env` preferences & unified precedence (`CLI > config.json > env > defaults`)** `[P5 · ~1.5h]`
4. **1.3 TUI user preferences (`~/.config/pyytdl-tui/config.json`)** `[P2 · ~30m]`
5. **1.4 Settings UX, directory validation & hot-reload** `[P3 · ~45m]`
6. **3.2 Concurrent download worker pool** `[P2 · ~30m]`
7. **2.2 Existing-file `--strip-sponsorblock`** `[P4 · ~1h]`
8. **6.2–6.5 Remaining Rust & Web GUI tests**

---

## Milestone 1: Unified Config, Preferences & Live Settings

- [ ] **1.1 Separate Audio/Video format & quality defaults** `[P3 · ~40m]`
  - Split the single `Quality` cycle in `TuiConfig` / `CONFIG_FIELDS` into distinct **Audio Format** (`opus`/`mp3`/`m4a`), **Audio Quality** (`320k`/`256k`/`192k`/`128k`), **Video Format** (`mp4`/`mkv`/`webm`), and **Video Quality** (`best`/`1080p`/`720p`/`480p`).
  - Persist `YT_AUDIO_FORMAT`, `YT_AUDIO_QUALITY`, `YT_VIDEO_FORMAT`, and `YT_VIDEO_QUALITY` in `~/.config/pyytdl/env` so `ruytdl` CLI, Web GUI, and TUI share the same defaults.
- [ ] **1.2 Shared `env` preferences & unified precedence (`CLI > config.json > env > defaults`)** `[P5 · ~1.5h]`
  - Add `YT_COOKIES_FROM_BROWSER`, `YT_COOKIES_FILE`, `YT_PO_TOKEN`, `YT_AUTO_PO_TOKEN`, `YT_BACKUP_KEEP`, `YT_NO_ALERTS`, and `YT_AUTO_SYNC_LYRICS` to `~/.config/pyytdl/env` and `CONFIG_FIELDS`.
  - Ensure `ruytdl` CLI (all download, maintenance, move, backup, doctor, and web subcommands) uses prefs from `config.json` and `~/.config/pyytdl/env` whenever flags are omitted — following `CLI flags > config.json > env > built-in defaults`.
- [ ] **1.3 TUI user preferences (`~/.config/pyytdl-tui/config.json`)** `[P2 · ~30m]`
  - Add `auto_paste_clipboard` (toggle clipboard auto-fill on launch), `show_cover_art` (persist `[a]` cover-art preview state), `library_sort` (`newest`/`title`/`artist`), and `default_hard_delete` to `TuiConfig`, `AppState`, and `CONFIG_FIELDS`.
- [ ] **1.4 Settings UX, directory validation & hot-reload** `[P3 · ~45m]`
  - Group `CONFIG_FIELDS` by section (`[Paths]`, `[Download]`, `[Behavior]`, `[TUI]`) or split `[5] Settings` and `[6] About` as the list grows, and show `~/.config/pyytdl/` in **App & Environment**.
  - Validate edited directory paths on save (warn or offer to create missing dirs) and hot-reload `NativeRustBackend` directories + `refresh_all()` immediately without restarting the TUI.

## Milestone 2: SponsorBlock Integration

- [ ] **2.2 Existing-file `--strip-sponsorblock`** `[P4 · ~1h]`
  - Add `ruytdl --strip-sponsorblock --id <id> | --path <file> [--dry-run]` to query the SponsorBlock API and cut/concat non-music segments via `ffmpeg` (retaining `.strip-sponsorblock.bak.` in `.pyytdl_backups`).

## Milestone 3: Concurrent Queue

- [ ] **3.2 Concurrent download worker pool** `[P2 · ~30m]`
  - Add `YT_CONCURRENT_JOBS` config + bounded parallel downloads (`tokio::sync::Semaphore`) for `--batch-file`, `--redownload-all`, and TUI batch downloads.

## Milestone 5: Library, CLI & UX Polish

- [ ] **5.1 Move sidecar files, playlist paths & batch move** `[P2 · ~25m]`
  - Extend `move_entry_file` to also move matching sidecar `.lrc` / `.srt` / `.vtt` files, update any matching paths in `MPD_PLAYLIST_DIR` `.m3u` files, and support `[Space]`-marked batch moves in `[2] Library`.

## Milestone 6: Remaining Rust Test Coverage

- [ ] **6.2 Native Backend & Config Precedence Tests** `[P4 · ~1h]`
  - *Done*: `delete_entry`, `move_entry_file`, `track_untracked`, `repair_history`, `prune_history`, `.pyytdl_backups` retention, `migrate_db_file`, `PYYTDL_ENV_FILE` loading.
  - *Remaining*: `CLI > config.json > env > defaults` precedence and concurrent-safe job tracking.
- [ ] **6.3 Media Pipeline & Metadata Tests** `[P3 · ~45m]`
  - *Done*: `build_ytdlp_args`, `parse_ytdlp_percent`, `refresh_artwork`, `backfill_covers` smoke checks.
  - *Remaining*: `optimize_library` artwork preservation, `sync_lyrics` `.lrc` matching, `ffmpeg`/`ffprobe` command-builder & `backfill-covers --force` skip-vs-overwrite tests.
- [ ] **6.4 TUI State, Key/Mouse Event & Snapshot Render Tests** `[P4 · ~1h]`
  - *Done*: `TestBackend` render smoke checks (`100x30`, `110x34`), `Tab` path completion, `CONFIG_FIELDS` persistence.
  - *Remaining*: `80x24` & `120x40` layout snapshots, every modal (`Help`, `ThemePicker`, `EditTags`, `ConfirmDelete`, `ConfirmRestore`, `TextInput`/`MoveEntry`), mouse hitboxes, and hot-reload behavior.
- [ ] **6.5 Web Server & API Endpoint Tests (`tui/src/backend/web.rs`)** `[P2 · ~30m]`
  - Test native Rust Web GUI routes (`/`, `/api/history`, `/api/deleted`, `/api/doctor`, `/api/status`, `/api/download`, `/api/maintenance`) against an isolated temp library directory.

---

## Completed

- [x] **Homebrew distribution & verified release pipeline** (`Formula/ruytdl.rb`, `scripts/release.sh`, `RELEASING.md`, `Aaravshah2907/homebrew-ruytdl` tap)
- [x] **Live download status tracker & output preview** (`--progress --no-quiet`, `PYTHONUNBUFFERED=1`, active job auto-scroll)
- [x] **Centralized JSON databases** in `~/.local/share/ruytdl/` (`download_history.json`, `deleted_history.json`, `metadata_review.json`) with automatic legacy migration from `YT_DOWNLOAD_DIR`
- [x] **Clean `cargo clippy --all-targets -- -D warnings` baseline** across `tui/`
- [x] **Core Rust CLI (`ruytdl`), 5-tab Ratatui TUI (`pyytdl-tui`), Web GUI (`--web`), `yazi` picker, `mpv`/`ffplay` preview, and shell completions**
