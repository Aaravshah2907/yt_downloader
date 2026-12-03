# YouTube Downloader

A python-based YouTube downloader leveraging `yt-dlp` to download single videos, single tracks, or full playlists in high-quality video or MP3 audio formats with automatic cover art and metadata embedding, history tracking, atomic json archiving, and cleanup tools.

## Features

- **Single Audio Download**: Defaults to `128k` Opus + `600×600` square-cropped cover art (`--compact` default) for ~55% smaller files without audible loss; supports `--no-compact` (320k MP3 + full-res square art), `--codec {mp3,m4a,opus}`, and `-q {320k,256k,192k,128k}`.
- **MPD / `rmpc` Integration**: Automatically writes `.m3u` playlists to `~/Documents/Personal/mpd/playlists/`, refreshes MPD via `rmpc update`, resolves metadata via a 3-tier pipeline (`yt-dlp` structured fields → MusicBrainz API → regex fallback, with `--review-metadata` for unresolved tracks and `--no-musicbrainz` for offline runs), and saves `.lrc` lyrics (`lrclib.net` `<= 2s` duration match → YouTube official/auto subtitles → plain lyrics) into `~/Documents/Personal/mpd/lyrics/`.
- **Single Video Download**: Downloads high quality MP4 (default 1080p, configurable to 720p or best) with embedded cover art metadata.
- **Playlist Downloads**: Supports downloading full playlists for both audio (`-a -p`) and video (`-v -p`) into dedicated playlist folders.
- **Channel & User Downloads**: Supports downloading full channels or user pages (`-a -c` or `-v -c`) organized by channel name.
- **Batch Processing**: Download a list of URLs from a text file using `-b / --batch-file`.
- **Configurable Output Directory**: Save downloads to any folder using `-o / --output-dir` (or `YT_DOWNLOAD_DIR` env variable).
- **Metadata Preview**: Inspect video or playlist details without downloading using `--info` (supports `--json`).
- **Cover Art Embedding**: Embeds thumbnail cover art directly into output media files for all formats.
- **History Tracking & Pruning**: Records downloads in `download_history.json` and supports listing, filtering (`--filter`), searching (`--search-history`), JSON export (`--json`), pruning stale/invalid entries, and deleting entries from disk.
- **Proof-of-Origin (PO) Token**: Supports `--po-token` and `--auto-po-token` (fetching Android client token) for bot-detection bypass when required.
- **UNIX Standard CLI**: Compliant exit codes (`0` on success, `1` on error, `2` on invalid usage) and error routing to `stderr`.
- **System Doctor & Reliability Check**: Run `--doctor / --check` to self-test dependencies (`ffmpeg`, `ffprobe`, `yt-dlp`), storage permissions, and archive integrity.
- **Interactive Web Interface & GUI**: Built-in zero-dependency browser GUI (`--web` or `--gui`) with dark mode, live download progress, metadata inspection, and history management.

## Installation & Requirements

Ensure `ffmpeg` and `yt-dlp` are available on your system:

```bash
pip install -r requirements.txt
```

## Usage

### Command Line Flags

```
usage: Songs.Downloader.Youtube.py [-h] [-a | -v] [-p] [-c] [-b BATCH_FILE] [-o OUTPUT_DIR]
                                   [-q {1080p,720p,best,1080,720,320k,256k,192k,128k,320,256,192,128}]
                                   [--codec {mp3,m4a,opus}] [--compact] [--no-compact]
                                   [--po-token PO_TOKEN] [--auto-po-token] [--no-musicbrainz]
                                   [--dry-run] [--quiet | --verbose]
                                   [-d | --list-history | --prune-history | --review-metadata |
                                    --edit-metadata | --backfill-tags | --redownload-cover |
                                    --optimize-library | --doctor]
                                   [--timestamp TIMESTAMP] [--id DEL_ID] [--url DEL_URL] [--path DEL_PATH]
                                   [--prune-min-kb PRUNE_MIN_KB] [--json] [--search-history SEARCH_HISTORY]
                                   [--filter {audio,video,present,missing}] [--info]
                                   [--web] [--port PORT] [--no-browser]
                                   [url]
```

### Examples

1. **Download Single Video (MP4)**:
   ```bash
   python3 Songs.Downloader.Youtube.py -v "https://www.youtube.com/watch?v=EXAMPLE"
   ```

2. **Download Single Audio (MP3 with Cover Art & Custom Bitrate)**:
   ```bash
   python3 Songs.Downloader.Youtube.py -a "https://www.youtube.com/watch?v=EXAMPLE"
   python3 Songs.Downloader.Youtube.py -a -q 192k "https://www.youtube.com/watch?v=EXAMPLE"
   ```

3. **Download Audio Playlist to a Custom Folder**:
   ```bash
   python3 Songs.Downloader.Youtube.py -a -p -o ~/Music/Albums "https://www.youtube.com/playlist?list=EXAMPLE"
   ```

4. **Download All Videos from a Channel / User**:
   ```bash
   python3 Songs.Downloader.Youtube.py -v -c "https://www.youtube.com/@ChannelHandle"
   ```

5. **Batch Download from File**:
   ```bash
   python3 Songs.Downloader.Youtube.py -a -b urls.txt
   ```

6. **Preview Video or Playlist Metadata (without downloading)**:
   ```bash
   python3 Songs.Downloader.Youtube.py --info "https://www.youtube.com/watch?v=EXAMPLE"
   python3 Songs.Downloader.Youtube.py --info --json "https://www.youtube.com/watch?v=EXAMPLE"
   ```

7. **History & Maintenance**:
   - Run system reliability check (doctor):
     ```bash
     python3 Songs.Downloader.Youtube.py --doctor
     ```
   - List history:
     ```bash
     python3 Songs.Downloader.Youtube.py --list-history
     ```
   - Search history by title or ID:
     ```bash
     python3 Songs.Downloader.Youtube.py --search-history "song name"
     ```
   - Filter history (e.g. show missing files, or only audio):
     ```bash
     python3 Songs.Downloader.Youtube.py --list-history --filter missing
     python3 Songs.Downloader.Youtube.py --list-history --filter audio
     ```
   - Output history as JSON (for `jq` or piping):
     ```bash
     python3 Songs.Downloader.Youtube.py --list-history --json
     ```
   - Prune missing or tiny files (<64KB default):
     ```bash
     python3 Songs.Downloader.Youtube.py --prune-history
     ```
   - Delete entry by ID:
     ```bash
     python3 Songs.Downloader.Youtube.py -d --id EXAMPLE_ID
     ```

   - Review and fix unresolved MusicBrainz metadata (`metadata_review.json`):
     ```bash
     python3 Songs.Downloader.Youtube.py --review-metadata
     ```
   - Edit any track's metadata interactively (`yazi` picker → `nvim` with original reference → `ffmpeg -c copy`):
     ```bash
     python3 Songs.Downloader.Youtube.py --edit-metadata
     ./edit_metadata.sh /path/to/song.mp3
     ```
   - Backfill missing `genre` and `comment` tags for existing tracks:
     ```bash
     python3 Songs.Downloader.Youtube.py --backfill-tags
     python3 backfill_tags.py --dry-run
     ```
   - Backfill `.lrc` lyrics for existing tracks in `~/Documents/Personal/Yt-Music`:
     ```bash
     python3 sync_lyrics.py --dry-run
     python3 sync_lyrics.py
     ```
   - Re-download cover art for a tracked file (thumbnail default, or capture a video frame at `--timestamp`):
     ```bash
     python3.14 Songs.Downloader.Youtube.py --redownload-cover
     python3.14 Songs.Downloader.Youtube.py --redownload-cover --timestamp 01:23 /path/to/track.opus
     ```
   - Shrink existing MP3s to `128k` Opus + `600×600` cover art (updates `download_history.json`, MPD, and `.m3u` playlists; prompts `[y/N]` before deleting MP3s):
     ```bash
     python3.14 Songs.Downloader.Youtube.py --optimize-library --dry-run
     python3.14 Songs.Downloader.Youtube.py --optimize-library
     ```

8. **Launch Web Interface & GUI**:
   ```bash
   python3 Songs.Downloader.Youtube.py --web
   ```
   Or without opening a browser automatically on custom port:
   ```bash
   python3 Songs.Downloader.Youtube.py --web --port 8080 --no-browser
   ```

## Running Tests

Run the test suite using `./run_tests.sh` or `pytest`:

```bash
./run_tests.sh
```
