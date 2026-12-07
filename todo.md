# TODO

## Pending Tasks

- [ ] Convert the entire thing from python3 -> rust if possible.
- [x] Build a Rust-based TUI dashboard (`pyytdl-tui` / `ruytdl-tui`) and standalone `ruytdl` CLI.
- [ ] **TUI UI/UX**: Persist selected theme & settings (`~/.config/pyytdl-tui/config.toml`).
- [ ] **TUI UI/UX**: Expand `[e]` tag editor modal to multi-field (`title`, `artist`, `album`, `album_artist`, `composer`, `genre`, `comment`).
- [ ] **TUI UI/UX**: Add in-TUI `tui.out.log` / `tui.err.log` tailer and one-key `[R]estore` from `.pyytdl_backups` in `[4] Doctor & Backups`.
- [ ] **TUI UI/UX**: Add scrollable output panes (`PgUp`/`PgDn`) for long Download & Maintenance logs.
- [ ] **Functional**: Port MusicBrainz lookup (`--review-metadata`) and embedded Web UI (`--web`) to native Rust so `ruytdl` has zero Python fallback.
- [ ] **Functional**: Add backup retention/cleanup command (`--clean-backups --keep N` / `--older-than Nd`) for `.pyytdl_backups`.
- [ ] **Functional**: Fix `optimize_library.read_confirm_char()` PTY hang when `builtins.input` is mocked in tests.
- [ ] **Config**: Add a shared `.pyytdl_config` / env file for `audio_dir`, `video_dir`, and `lyrics_dir` across `pyytdl` and `ruytdl`.

## Maybe / Backlog

- [ ] Modularize `Songs.Downloader.Youtube.py` into a `pyytdl/` package (low priority; Python version is not actively maintained).
- [x] Check for realibility of the whole thing.
- [x] Add a GUI.
- [x] Add a CLI.
- [x] Add a web interface?
- [x] Playlist Download in audio and video formats.
- [x] Downloading from a playlist.
- [x] Downloading from a channel.
- [x] Downloading from a user.
- [x] Keeping track of the progress.
- [x] Keeping track of the download history and file location.
