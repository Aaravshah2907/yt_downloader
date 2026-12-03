# YouTube Downloader (`pyytdl`)

`pyytdl` uses `yt-dlp` to download YouTube videos, audio, playlists, channels, or batches. It embeds cover art and metadata, records file paths in a JSON history archive, and can maintain an MPD/rmpc music library.

## Quick start

Install the system tools and Python dependencies:

```sh
brew install ffmpeg
python3.14 -m pip install -r requirements.txt
```

Download one track or video:

```sh
pyytdl -a "https://www.youtube.com/watch?v=VIDEO_ID"  # 128k Opus and compact cover art
pyytdl -v "https://www.youtube.com/watch?v=VIDEO_ID"  # 1080p video by default
```

If the `pyytdl` shell command is not installed, run the script directly:

```sh
python3.14 Songs.Downloader.Youtube.py -a "https://www.youtube.com/watch?v=VIDEO_ID"
```

## Download options

| Task | Command |
| --- | --- |
| Choose an audio codec and bitrate | `pyytdl -a --codec opus -q 128k <url>` |
| Use MP3 with full-size cover art | `pyytdl -a --no-compact --codec mp3 <url>` |
| Download a playlist | `pyytdl -a -p <url>` or `pyytdl -v -p <url>` |
| Download a channel | `pyytdl -a -c <url>` or `pyytdl -v -c <url>` |
| Download URLs from a text file | `pyytdl -a --batch-file <file>` |
| Choose a destination | `pyytdl -o <directory> -a <url>` |
| Inspect without downloading | `pyytdl --info <url>` |
| Skip MusicBrainz lookups | `pyytdl --no-musicbrainz -a <url>` |
| Supply or fetch a YouTube PO token | `pyytdl --po-token <client.context+token> -a <url>` or `pyytdl --auto-po-token -a <url>` |
| Suppress desktop alerts | `pyytdl --no-alerts -a <url>` |

Audio codecs are `opus`, `mp3`, and `m4a`. Audio bitrates are `128k`, `192k`, `256k`, and `320k`. Compact mode is enabled by default: it selects 128k Opus and scales cover art to 600×600. `--no-compact` disables the cover scaling and defaults to MP3 unless a codec or bitrate is selected explicitly.

## History and recovery

The downloader stores history in `~/Documents/Personal/Yt-Music/download_history.json`. Entries contain a primary media path and, when applicable, a list of related files. The path fields must follow file conversions so history status checks can find the files on disk.

```sh
pyytdl --list-history
pyytdl --list-history --filter missing
pyytdl --list-history --search-history "song title"
pyytdl --list-history --json
pyytdl --redownload --id VIDEO_ID --codec mp3 -q 320k
pyytdl --redownload --path "/path/to/track.opus" --codec opus -q 128k
pyytdl --redownload --id VIDEO_ID -q 1080p
```

Tracked audio and video entries can be re-downloaded. Video entries accept
`720p`, `1080p`, or `best`; audio entries accept a codec and bitrate. The CLI
shows download progress, and the GUI reports percentage, speed, ETA, and the
current operation as it runs.

If an earlier MP3-to-Opus conversion left stale `.mp3` paths in history, repair only entries whose sibling `.opus` file exists:

```sh
pyytdl --repair-history --dry-run
pyytdl --repair-history
```

Repair mode makes a timestamped backup beside the archive before writing, updates both `primary_file` and `files`, atomically replaces the JSON file, then reopens it and checks that matching Opus files resolve. It retains the backup so you can inspect or restore it. It does not guess a replacement when the Opus file is missing.

Other history maintenance:

```sh
pyytdl --prune-history --dry-run
pyytdl --prune-history
pyytdl --delete --id VIDEO_ID --dry-run
pyytdl --delete --id VIDEO_ID
pyytdl --list-deleted
pyytdl --doctor
```

History path repair runs automatically after library conversion and before history
is listed, redownloaded, or used for deletion. It changes only paths with an
existing matching audio file and retains a timestamped archive backup before
writing. `--repair-history` remains available for an explicit check or repair.

History entries with an `unknown` media kind or stale file paths are checked
against their stored paths and the media library. Existing files are classified
from their extension; a unique exact title match can repair a stale path. Entries
with no present file or unique match move into `deleted_history.json` with the reason
`missing_media_during_history_reconciliation`. Both history files and archive
indexes are backed up before reconciliation when those files already exist.

Deletion first stages the media and related sidecars, then updates active JSON
history, yt-dlp archive indexes, and matching MPD playlists. The active history
and indexes receive timestamped backups before mutation. Successful deletions
are recorded in `~/Documents/Personal/Yt-Music/deleted_history.json`; use
`--list-deleted` to review those audit records. Files still referenced by a
different active history entry are retained.

## Library tools

Convert existing MP3/M4A files to Opus. The optimizer creates a full library backup before conversion, verifies audio and embedded cover art, updates history, refreshes MPD/playlists, and asks before removing the backup.

```sh
pyytdl --optimize-library --dry-run
pyytdl --optimize-library
```

To backfill synced lyrics or metadata:

```sh
pyytdl --sync-lyrics --dry-run
pyytdl --sync-lyrics
pyytdl --backfill-tags
pyytdl --review-metadata
pyytdl --edit-metadata
```

`sync_lyrics.py --file <path>` handles a single MPD-relative or absolute path. Lyrics are saved under the matching path in `~/Documents/Personal/mpd/lyrics/`.

To replace cover art from the YouTube thumbnail or a frame:

```sh
pyytdl --redownload-cover --path "/path/to/track.opus"
pyytdl --redownload-cover --timestamp 01:23 --path "/path/to/track.opus"
```

## Web GUI

Launch the local browser interface:

```sh
pyytdl --web
pyytdl --web --port 8080 --no-browser
```

The GUI includes download controls for codec, bitrate, compact mode, PO tokens, MusicBrainz lookups, and alerts. Its History tab can re-download or delete an entry. Delete removes the entry from active history and indexes, cleans up unshared media and related files, and appends an audit record to `deleted_history.json`. The Commands tab lists terminal examples for the current CLI options, including `--list-deleted`.

Video subtitles are downloaded in English when available and saved as SRT/VTT
sidecars in a `Subtitles` subfolder beside each video (including playlist and
channel folders). VLC’s default subtitle autodetection paths include
`./Subtitles`, so it can find these files automatically. Subtitles remain
separate files and can also be opened through VLC’s Subtitle menu. The GUI shows
live progress for downloads, redownloads, and deletions, and its History tab has
an Active and Deleted view.

## Code map

| File | Responsibility |
| --- | --- |
| `Songs.Downloader.Youtube.py` | CLI argument handling, downloads, metadata, history, and local Web GUI/API |
| `optimize_library.py` | Cover resizing, MP3/M4A-to-Opus conversion, and history path repair |
| `sync_lyrics.py` | Lyrics lookup and MPD-compatible lyric paths |
| `backfill_tags.py` | Fill missing media tags |
| `generate_playlists.py` | Build genre and Cosmere MPD playlists |
| `test_downloader.py` | Unit and local Web API regression tests |

The main script is organized around CLI setup, media/history helpers, download processing, the embedded Web GUI, and command dispatch at the end of the file. Maintenance scripts keep their file operations in small helpers so conversion and recovery behavior can be tested without downloading media.

## Tests

Run the suite with:

```sh
./run_tests.sh
```

For the focused conversion/history/API tests:

```sh
python3.14 -m unittest \
  test_downloader.DownloaderTests.test_optimizer_retains_source_when_history_update_fails \
  test_downloader.DownloaderTests.test_lyrics_output_path_mirrors_mpdmusic_and_blocks_parent_escape \
  test_downloader.DownloaderTests.test_web_redownload_accepts_videos_and_rejects_invalid_audio_codecs
```
