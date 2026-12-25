# YouTube Downloader (`ruytdl` + `pyytdl-tui`)

Fast, pure-Rust YouTube audio/video downloader, 5-tab Ratatui TUI, and local Web GUI powered by `yt-dlp`, `ffmpeg`, `ffprobe`, and `lofty`.

> Legacy Python scripts (`Songs.Downloader.Youtube.py`, etc.) are kept in the repository as an unused standalone backup only; `ruytdl` and `pyytdl-tui` have zero Python runtime dependencies.

## Quick start

Install via Homebrew (recommended):

```sh
brew tap Aaravshah2907/ruytdl https://github.com/Aaravshah2907/homebrew-ruytdl
brew install Aaravshah2907/ruytdl/ruytdl
./install.sh --skip-cargo            # optional: interactive path setup (~/.config/pyytdl/env)
```

Or build from source with Cargo:

```sh
brew install yt-dlp ffmpeg deno yazi   # deno & yazi are optional (JS solver / directory picker)
./install.sh                         # interactive path setup (~/.config/pyytdl/env) + cargo install
# or non-interactive:
./install.sh --yes
```

Verify your environment:

```sh
ruytdl --doctor
```

Download one track or video:

```sh
ruytdl -a "https://www.youtube.com/watch?v=VIDEO_ID"   # 320k Opus + embedded JPEG cover art
ruytdl -v "https://www.youtube.com/watch?v=VIDEO_ID"   # 1080p MP4 + English subtitles
```

Launch the interactive TUI or Web GUI:

```sh
pyytdl-tui   # or ruytdl --tui / ruytdl-tui
ruytdl --web # local Web GUI (default port 8080)
```

## Download & Library CLI (`ruytdl`)

| Task | Command |
| --- | --- |
| Audio download (codec & bitrate) | `ruytdl -a --codec opus -q 320k <url>` |
| Video download (`720p`/`1080p`/`best`) | `ruytdl -v -q 1080p <url>` |
| Playlist / channel | `ruytdl -a -p <url>` / `ruytdl -v -c <url>` |
| Batch file | `ruytdl -a --batch-file <file> [--dry-run]` |
| Custom output directory | `ruytdl -o <directory> -a <url>` |
| Inspect metadata without downloading | `ruytdl --info <url>` |
| Move tracked file & update history | `ruytdl --move --id <id> --to <dir_or_path> [--dry-run]` |
| List / search history | `ruytdl --list-history [--filter audio\|video\|present\|missing] [--search-history <text>] [--json]` |
| List deleted audit records | `ruytdl --list-deleted` |
| Redownload tracked entry | `ruytdl --redownload --id <id> [--codec opus\|mp3\|m4a] [-q <quality>] [--dry-run]` |
| Fetch subtitles for tracked entry | `ruytdl --download-subs --id <id> [--subtitle-lang en\|all]` |
| Refresh cover art / poster | `ruytdl --redownload-cover --id <id> [--timestamp 01:23]` |
| Delete entry & tracked file | `ruytdl --delete --id <id> [--dry-run]` |
| Shell completions | `ruytdl --completions zsh` (`zsh`, `bash`, `fish`, `powershell`, `elvish`) |

### Maintenance & Recovery

```sh
ruytdl --repair-history [--dry-run]
ruytdl --prune-history [--prune-min-kb N] [--dry-run]
ruytdl --track-untracked [--dry-run]
ruytdl --optimize-library [--dry-run]
ruytdl --sync-lyrics [--dry-run]
ruytdl --backfill-tags [--dry-run]
ruytdl --backfill-covers [--force] [--dry-run]
ruytdl --review-metadata [--dry-run]
ruytdl --clean-backups [--keep 2] [--dry-run]
ruytdl --strip-sponsorblock --id <id> [--dry-run]      # cut SponsorBlock segments + sync .lrc
ruytdl --strip-sponsorblock-all [--dry-run] [--force] # scan all tracked files
ruytdl --normalize-loudness --id <id> [--dry-run]     # EBU R128 -14 LUFS normalization
ruytdl --generate-playlists [--dry-run]               # Recent.m3u + genre .m3u playlists
ruytdl --stats [--json]                               # library & storage breakdown
ruytdl --export csv|markdown|json                     # export tracked catalog
```

## Interactive TUI (`pyytdl-tui`)

Five tabs (`[1]`–`[5]`, or `Tab` / `BackTab` / mouse click):

- **`[1] Download`**: Form with URL paste (`v`), `--info` preview (`i`), start (`s`), and `Output Dir (-o)` with **`Tab` / `BackTab`** directory cycling and **`y`** / **`Ctrl+Y`** `yazi` directory picker.
- **`[2] Library`**: Search (`/`), filter (`f`), multi-mark (`Space`), cover art preview (`a`), redownload (`r`), subtitles (`s`), cover (`c`), multi-field tag editor (`e`), **move file & update history (`m`, with `Tab`/`BackTab` + `Ctrl+Y` `yazi`)**, reveal in Finder (`o`), `mpc` play (`P`), delete (`d`), and deleted audit toggle (`t`).
- **`[3] Maintenance`**: Dry-run toggle (`Space`) and one-key execution (`Enter`) for repair, prune, track-untracked, optimize, sync-lyrics, backfill-tags, backfill-covers, review-metadata, redownload-all, batch URLs, and refresh-cookies.
- **`[4] Doctor`**: Tool availability (`yt-dlp`, `ffmpeg`, `ffprobe`, `deno`, `yazi`), writable directory checks, `.pyytdl_backups` list + single-file restore (`b`) / cleanup (`C`), `yt-dlp -U` (`u`), and live log tail.
- **`[5] About`**: Stats, theme swatches (`T` anywhere for 20 built-in themes + custom `~/.config/ruytdl-tui/themes/*.toml`), live sectioned **Settings** editor (`~/.config/ruytdl-tui/config.json` + `~/.config/ruytdl/env` with `Tab`/`BackTab`/`y` path completion and hot-reload), and scrollable CLI/TUI reference.

## Configuration & State Files

- `~/.config/ruytdl/env` (or `$RUYTDL_ENV_FILE` / `$PYYTDL_ENV_FILE`, auto-migrated from `~/.config/pyytdl/env`): `YT_DOWNLOAD_DIR`, `YT_VIDEO_DIR`, `MPD_LYRICS_DIR`, `MPD_PLAYLIST_DIR`, `YT_CONCURRENT_JOBS`, `YT_COOKIES_FROM_BROWSER`, `YT_COOKIES_FILE`, `YT_COOKIES_REFRESH_BROWSER`, `YT_YTDLP_REMOTE_COMPONENTS` (set `"ejs:github"` with `deno` for YouTube JS `n`-challenge solving), `YT_PO_TOKEN`, etc.
- **YouTube Cookies & Auto-Refresh**: When `YT_COOKIES_FILE` (e.g. `~/.local/share/ruytdl/cookies.txt`) is configured, `ruytdl` / `pyytdl-tui` automatically refreshes it every 15 days (or on demand via **Maintenance → Refresh Cookies**) using `YT_COOKIES_REFRESH_BROWSER` / `YT_COOKIES_FROM_BROWSER` (defaults to `safari` on macOS; Safari cookie extraction requires Full Disk Access for your terminal). `--info` also falls back to `--ignore-no-formats-error` if YouTube gates formats behind a bot check.
- `~/.config/ruytdl-tui/config.json` (auto-migrated from `~/.config/pyytdl-tui/config.json`): Saved TUI theme, audio/video format & quality defaults, TUI prefs, and library sort/filter.
- `~/.local/share/ruytdl/` (or `$RUYTDL_DATA_DIR` / `$XDG_DATA_HOME/ruytdl`): `download_history.json` (`schema_version: 2`), `deleted_history.json` (deletion audit log), and `metadata_review.json`.
- `<YT_DOWNLOAD_DIR>/.pyytdl_backups/`: Timestamped backups created before destructive/mutating operations.
- `~/.local/state/ruytdl/tui.out.log` & `tui.err.log` (or `$RUYTDL_LOG_DIR`, auto-migrated from `~/.local/state/pyytdl/`): Structured stdout/stderr logs.

> **Cross-platform (macOS / Linux / Windows):** Rust binaries resolve home directories via `HOME` / `USERPROFILE` / `HOMEDRIVE`+`HOMEPATH`, detect `.exe`/`.cmd`/`.bat` tools in `PATH`, use `taskkill` / PowerShell notifications on Windows, and handle `~\` paths.

## Tests, Build & Release

```sh
cargo test --manifest-path tui/Cargo.toml
cargo clippy --manifest-path tui/Cargo.toml --all-targets -- -D warnings
cargo build --release --manifest-path tui/Cargo.toml
./scripts/release.sh --dry-run <version>   # full verification gate (see RELEASING.md)
```
