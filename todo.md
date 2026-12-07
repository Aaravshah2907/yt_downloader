# TODO

## Functional & Parity (`ruytdl` / `pyytdl`)

- [ ] **Zero-Python parity for `ruytdl` (`--review-metadata` & `--web`)**
  - Port MusicBrainz lookup/review queue (`--review-metadata`) using `reqwest` and embed a lightweight Rust HTTP server (`--web` / `--gui`) so `ruytdl` has zero Python fallback.
- [ ] **Backup retention & cleanup command (`--clean-backups`)**
  - Add `ruytdl --clean-backups [--keep N | --older-than Nd] [--dry-run]` to prune old files inside `.pyytdl_backups` directories using their `YYYY-MM-DD--HH-MM-SS` timestamps.
- [ ] **Fix `optimize_library.read_confirm_char()` PTY hang in tests**
  - Update `read_confirm_char()` in `optimize_library.py` so `run_tests.sh` does not hang when executed under a PTY (`isatty()` true while `builtins.input` is mocked), removing the need for `</dev/null`.

## Configuration

- [ ] **Shared config / env file for media & lyrics directories**
  - Introduce a single shared config/env file (e.g., `~/.config/pyytdl/env` or `.pyytdl_config`) for `audio_dir`, `video_dir`, and `lyrics_dir` read by both `pyytdl` and `ruytdl` so directory paths never drift.

## Maybe / Backlog

- [ ] **Modularize `Songs.Downloader.Youtube.py` into a `pyytdl/` package**
  - Split the 4.6k-line script into `history.py`, `metadata.py`, `downloader.py`, `web.py`, and `cli.py`. Low priority since the Python version is in maintenance-only mode in favor of `ruytdl` / `ruytdl-tui`.
