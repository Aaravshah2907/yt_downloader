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

The GUI includes download controls for codec, bitrate, compact mode, PO tokens, MusicBrainz lookups, and alerts. In Active History, each entry can be re-downloaded, deleted, given a subtitle download, or have its artwork refreshed. Subtitle language supports English or all available languages. Audio artwork is embedded in the audio file; video artwork is saved as a sibling `.jpg` poster. These background tasks use the same progress display as downloads and deletion. Delete removes the entry from active history and indexes, cleans up unshared media and related files, and appends an audit record to `deleted_history.json`. The Commands tab lists terminal examples.

Video subtitles are downloaded in English when available and saved as SRT/VTT
sidecars in a `Subtitles` subfolder beside each video (including playlist and
channel folders). VLC’s default subtitle autodetection paths include
`./Subtitles`, so it can find these files automatically. Subtitles remain
separate files and can also be opened through VLC’s Subtitle menu. The GUI shows
live progress for downloads, redownloads, and deletions, and its History tab has
an Active and Deleted view.

Subtitles can also be fetched later for any tracked audio or video file without
downloading the media again. The files are placed in a `Subtitles` directory
beside that media file; existing matching subtitle files are backed up before
replacement.

## Command and GUI feature matrix

| Subcommand / action | What it does | Applies to | CLI command | GUI availability |
| --- | --- | --- | --- | --- |
| Download | Download one item | Audio or video | `pyytdl -a <url>` / `pyytdl -v <url>` | Download tab |
| Playlist / channel | Download a collection | Audio or video | `pyytdl -a -p <url>` / `pyytdl -v -c <url>` | Download tab format selector |
| Batch download | Download URLs from a file | Audio or video | `pyytdl -a --batch-file <file> [--dry-run]` | Maintenance tab; dry-run previews URLs |
| Inspect | Preview metadata without saving media | Audio or video source | `pyytdl --info <url>` | Inspect tab |
| Redownload | Replace tracked media with a backup retained | Audio or video | `pyytdl --redownload --id <id> [--codec opus|mp3|m4a] [-q <bitrate|resolution>] [--dry-run]` | Active History: Redownload |
| Download subtitles | Fetch manual/automatic captions without downloading media; saves beside media in `Subtitles/` | Audio or video | `pyytdl --download-subs --id <id> [--subtitle-lang en|all] [--dry-run]` (or `--path <file>`) | Active History: Subtitles + language selector |
| Refresh artwork | Embed updated thumbnail/frame cover for audio; save thumbnail/frame as a poster `.jpg` for video | Audio or video | `pyytdl --redownload-cover --id <id> [--timestamp 01:23] [--dry-run]` (or `--path <file>`) | Active History: Cover / Poster |
| Delete | Remove tracked media and related unshared files, update indexes, append deleted audit record | Audio or video | `pyytdl --delete --id <id> [--dry-run]` | Active History: Delete; Deleted view |
| List / search history | Show active entries and their disk status | Audio or video | `pyytdl --list-history [--filter audio|video|present|missing] [--search-history <text>] [--json]` | Active History + search |
| List deleted | Review deleted audit records | Audio or video | `pyytdl --list-deleted` | Deleted History view |
| Prune history | Remove stale/invalid entries from active tracking | Audio or video | `pyytdl --prune-history [--dry-run]` | Maintenance tab; dry-run included |
| Repair history | Reconcile stale paths/media kinds and retain backups | Audio or video | `pyytdl --repair-history [--dry-run]` | Maintenance tab; dry-run included |
| Optimize library | Convert MP3/M4A to Opus and update library metadata | Audio | `pyytdl --optimize-library [--dry-run]` | Maintenance tab; dry-run included; backup retained |
| Sync lyrics | Backfill synced `.lrc` files | Audio | `pyytdl --sync-lyrics [--dry-run]` | Maintenance tab; dry-run included |
| Review metadata | Retry MusicBrainz matching and keep unresolved items queued | Audio | `pyytdl --review-metadata [--dry-run]` | Maintenance tab; preview and apply modes |
| Edit metadata | Edit selected tracked audio tags | Audio | `pyytdl --edit-metadata [<path>] [--dry-run]` | Maintenance tab; preview and apply modes |
| Backfill tags | Fill missing genre/comment tags | Audio | `pyytdl --backfill-tags [--dry-run]` | Maintenance tab; dry-run included |
| Doctor | Check dependencies, folders, and archive health | Both | `pyytdl --doctor` | Doctor tab |
| Launch GUI | Open the local browser interface | Both | `pyytdl --web [--port 8080] [--no-browser]` | N/A |

The GUI Maintenance tab now provides controls for batch downloads, history pruning/repair, library optimization, lyric sync, metadata review/editing, and tag backfill. Its shared dry-run checkbox previews operations before applying them, and the output viewer shows the task results. Editing tools make backups before changing existing audio tags; optimization retains its library backup.

Common modifiers: `-o <directory>` selects an output directory; `--codec opus|mp3|m4a` and `-q <bitrate>` select audio format; `-q 720p|1080p|best` selects video quality; `--compact` (default) or `--no-compact` controls audio size/art scaling; `--po-token <value>` / `--auto-po-token`, `--no-musicbrainz`, `--no-alerts`, `--quiet`, and `--verbose` adjust download behavior.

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
