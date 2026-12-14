# TODO (Rust `ruytdl` + `pyytdl-tui`)

> Python scripts are kept as a read-only backup; all new work targets `ruytdl` and `pyytdl-tui`.

## Up Next (Recommended Order)

1. **3.2 Concurrent download worker pool** `[P2 · ~30m]`
2. **2.2 Existing-file `--strip-sponsorblock`** `[P4 · ~1h]`
3. **6.2–6.5 Remaining Rust & Web GUI tests**

---

## Milestone 2: SponsorBlock Integration

- [ ] **2.2 Existing-file `--strip-sponsorblock`** `[P4 · ~1h]`
  - Add `ruytdl --strip-sponsorblock --id <id> | --path <file> [--dry-run]` to query the SponsorBlock API and cut/concat non-music segments via `ffmpeg` (retaining `.strip-sponsorblock.bak.` in `.pyytdl_backups`).

## Milestone 3: Concurrent Queue

- [ ] **3.2 Concurrent download worker pool** `[P2 · ~30m]`
  - Add `YT_CONCURRENT_JOBS` config + bounded parallel downloads (`tokio::sync::Semaphore`) for `--batch-file`, `--redownload-all`, and TUI batch downloads.

## Milestone 6: Remaining Rust Test Coverage

- [ ] **6.2 Native Backend & Config Precedence Tests** `[P4 · ~1h]`
  - *Done*: `delete_entry`, `move_entry_file`, `move_entry_file_with_playlists`, `resolve_prefs`, `track_untracked`, `repair_history`, `prune_history`, `.pyytdl_backups` retention, `migrate_db_file`, `PYYTDL_ENV_FILE` loading.
  - *Remaining*: concurrent-safe job tracking and full CLI subcommand precedence checks.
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

- [x] **5.1 Move sidecar files, playlist paths & batch move** (`.lrc`/`.srt`/`.vtt` sidecars, `.m3u`/`.m3u8` updates, `[Space]` batch move in Library)
- [x] **1.1–1.4 Unified Config, Preferences & Live Settings** (split Audio/Video format & quality, `CLI > config.json > env > defaults` precedence, `YT_COOKIES_*`/`YT_PO_TOKEN`/`YT_BACKUP_KEEP`/`YT_NO_ALERTS`/`YT_AUTO_SYNC_LYRICS`, TUI prefs `auto_paste_clipboard`/`show_cover_art`/`library_sort`/`default_hard_delete`, sectioned Settings + dir validation & hot-reload)
- [x] **Homebrew distribution & verified release pipeline** (`Formula/ruytdl.rb`, `scripts/release.sh`, `RELEASING.md`, `Aaravshah2907/homebrew-ruytdl` tap)
- [x] **Live download status tracker & output preview** (`--progress --no-quiet`, `PYTHONUNBUFFERED=1`, active job auto-scroll)
- [x] **Centralized JSON databases** in `~/.local/share/ruytdl/` (`download_history.json`, `deleted_history.json`, `metadata_review.json`) with automatic legacy migration from `YT_DOWNLOAD_DIR`
- [x] **Clean `cargo clippy --all-targets -- -D warnings` baseline** across `tui/`
- [x] **Core Rust CLI (`ruytdl`), 5-tab Ratatui TUI (`pyytdl-tui`), Web GUI (`--web`), `yazi` picker, `mpv`/`ffplay` preview, and shell completions**
