# TODO & Ideas (`ruytdl` + `ruytdl-tui`)

> Python scripts are kept as a read-only backup; all new work targets `ruytdl` and `ruytdl-tui`.

## Suggested Next Features

### Functionality & Audio Pipeline
- [ ] **Loudness Normalization (`--normalize-loudness` / `loudnorm`)**: Two-pass EBU R128 (`ffmpeg -af loudnorm`) normalization targeting `-14 LUFS` (with `.normalize.bak.` backups) so tracks from different YouTube channels play at consistent volume.
- [ ] **Smart Filename & Folder Organizer (`--organize`)**: Auto-sort `YT_DOWNLOAD_DIR` into `<Artist>/<Album>/<Track>` or `<Year> - <Album>` using `lofty` tags, updating `download_history.json`, sidecar `.lrc` files, and MPD `.m3u` playlists atomically.
- [ ] **M3U / Smart Playlist Generator (`ruytdl --generate-playlists`)**: Native Rust replacement for `generate_playlists.py` that builds `.m3u` playlists in `MPD_PLAYLIST_DIR` by genre, artist, year, or recently added (e.g. `Recent 30 Days.m3u`, `Most Played` if MPD stickers exist).
- [ ] **Duplicate Audio Fingerprint / Fuzzy Title Detector**: Detect near-duplicate tracks in `download_history.json` (e.g. "Song (Official Video)" vs "Song (Audio)" or same title+duration within ±2s) and offer merge/prune in Maintenance.
- [ ] **Watchlist / Channel Auto-Sync (`--sync-channels`)**: Save favorite YouTube playlists/channels in `~/.config/ruytdl/watchlist.json` and pull only new uploads since the last sync.
- [ ] **Chapter Splitter (`--split-chapters`)**: For full-album or podcast YouTube videos, split into individual tagged tracks with `yt-dlp --split-chapters` / `ffmpeg` and track them cleanly.

### TUI & UX Polish
- [ ] **Interactive Queue & Per-Worker Progress Bars**: When `YT_CONCURRENT_JOBS > 1`, show a live multi-row worker table in `[1] Download` with individual progress gauges instead of a single combined pool bar.
- [ ] **In-TUI Lyrics Viewer & Offset Nudge (`[L]` in Library)**: Preview `.lrc` lyrics alongside the track in `[2] Library` and nudge timestamps by `±0.5s` (`[` / `]`) if lyrics are slightly ahead/behind.
- [ ] **Now-Playing Mini-Bar & Seek/Volume in Footer**: When `mpv`/`ffplay` preview is active (or MPD is playing via `mpc`), show track elapsed/remaining bar and `[Space]` pause/resume in the status bar.
- [ ] **Command Palette (`Ctrl+P` / `:`)**: Fuzzy-searchable action launcher across all tabs, maintenance ops, themes, and quick URLs.
- [ ] **Inline `yt-dlp` Format Picker (`[F]` on URL)**: Fetch `yt-dlp -F` formats into a selectable modal so you can pick a specific stream/codec/resolution before downloading.
- [ ] **Custom User Theme Loader (`~/.config/ruytdl-tui/themes/*.toml`)**: Load user-defined TOML theme files at startup in addition to the 20 built-in themes.

### Fun / Quality-of-Life
- [ ] **Library Wrapped / Listening & Storage Stats (`[S]` in About)**: Breakdown by codec, bitrate, total hours of audio/video, top artists, disk space saved by Opus optimization, and SponsorBlock seconds stripped.
- [ ] **Clipboard Watcher Mode (`ruytdl --watch-clipboard`)**: Background daemon/TUI toggle that watches clipboard for YouTube URLs and queues them automatically with desktop notifications.
- [ ] **Export Library Catalog (`--export csv|markdown|json`)**: Generate a clean Markdown/CSV catalog of all tracked songs/videos with links and metadata.
