# YouTube Downloader

A python-based YouTube downloader leveraging `yt-dlp` to download single videos, single tracks, or full playlists in high-quality video or MP3 audio formats with automatic cover art and metadata embedding, history tracking, atomic json archiving, and cleanup tools.

## Features

- **Single Audio Download**: Downloads best audio and converts to 320kbps MP3 with embedded cover art thumbnail and metadata.
- **Single Video Download**: Downloads high quality MP4 (default 1080p, configurable to 720p or best) with embedded cover art metadata.
- **Playlist Downloads**: Supports downloading full playlists for both audio (`-a -p`) and video (`-v -p`) into dedicated playlist folders.
- **Cover Art Embedding**: Embeds thumbnail cover art directly into output media files for all formats.
- **History Tracking & Pruning**: Records downloads in `download_history.json` and supports listing, pruning stale/invalid entries, and deleting entries from disk.
- **Proof-of-Origin (PO) Token**: Supports `--po-token` for bot-detection bypass when required.

## Installation & Requirements

Ensure `ffmpeg` and `yt-dlp` are available on your system:

```bash
pip install -r requirements.txt
```

## Usage

### Command Line Flags

```
usage: Songs.Downloader.Youtube.py [-h] [-a | -v] [-p] [-q {1080p,720p,best,1080,720}]
                                   [--po-token PO_TOKEN] [--dry-run] [--quiet | --verbose]
                                   [-d | --list-history | --prune-history] [--id DEL_ID]
                                   [--url DEL_URL] [--path DEL_PATH] [--prune-min-kb PRUNE_MIN_KB]
                                   [url]
```

### Examples

1. **Download Single Video (MP4)**:
   ```bash
   python3 Songs.Downloader.Youtube.py -v "https://www.youtube.com/watch?v=EXAMPLE"
   ```

2. **Download Single Audio (MP3 with Cover Art)**:
   ```bash
   python3 Songs.Downloader.Youtube.py -a "https://www.youtube.com/watch?v=EXAMPLE"
   ```

3. **Download Audio Playlist**:
   ```bash
   python3 Songs.Downloader.Youtube.py -a -p "https://www.youtube.com/playlist?list=EXAMPLE"
   ```

4. **Download Video Playlist (720p)**:
   ```bash
   python3 Songs.Downloader.Youtube.py -v -p -q 720p "https://www.youtube.com/playlist?list=EXAMPLE"
   ```

5. **History & Maintenance**:
   - List history:
     ```bash
     python3 Songs.Downloader.Youtube.py --list-history
     ```
   - Prune missing or tiny files (<64KB default):
     ```bash
     python3 Songs.Downloader.Youtube.py --prune-history
     ```
   - Delete entry by ID:
     ```bash
     python3 Songs.Downloader.Youtube.py -d --id EXAMPLE_ID
     ```

## Running Tests

Run the test suite using pytest:

```bash
pytest
```
