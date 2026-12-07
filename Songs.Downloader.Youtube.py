"""YouTube media downloader and local MPD/rmpc library manager.

Sections: path/argument helpers, history, metadata and lyrics, download
pipeline, embedded Web GUI/API, and CLI dispatch. Keep both `primary_file` and
`files` in history synchronized when media is moved or converted.
"""

import yt_dlp
import os
import sys
import subprocess
import json
import argparse
import shlex
import tempfile
import re
import shutil
import threading
import http.server
import webbrowser
import time
import queue
import urllib.request
import urllib.error
import importlib.util
import contextlib
import io
import unicodedata
import uuid
from datetime import datetime, timezone
from urllib.parse import urlparse, parse_qs, quote
from backup_utils import (
    BACKUP_DIR_NAME,
    build_backup_path,
    create_timestamped_backup as _create_backup,
    prune_backup_dirs,
    restore_backups,
)

def sanitize_filename(name):
    if not name: return "Unknown"
    invalid_chars = ['\\', '|', '*', '?', '"', '<', '>', ':', '/']
    for char in invalid_chars:
        name = name.replace(char, '.')
    return name.strip()

def expand_path(path):
    return os.path.expanduser(path)

def _load_shared_env():
    env_file = expand_path(os.environ.get('PYYTDL_ENV_FILE') or '~/.config/pyytdl/env')
    if not os.path.isfile(env_file):
        return
    try:
        with open(env_file, 'r', encoding='utf-8') as f:
            for line in f:
                s = line.strip()
                if not s or s.startswith('#') or '=' not in s:
                    continue
                k, v = s.split('=', 1)
                k, v = k.strip(), v.strip().strip('"').strip("'")
                if k:
                    os.environ.setdefault(k, v)
    except OSError:
        pass

_load_shared_env()
VIDEO_DIR = expand_path(os.environ.get('YT_VIDEO_DIR') or '~/Documents/Personal/Yt-Videos/')
AUDIO_DIR = expand_path(os.environ.get('YT_DOWNLOAD_DIR') or '~/Documents/Personal/Yt-Music/')
MPD_PLAYLIST_DIR = expand_path('~/Documents/Personal/mpd/playlists/')
MPD_LYRICS_DIR = expand_path(os.environ.get('MPD_LYRICS_DIR') or '~/Documents/Personal/mpd/lyrics/')
METADATA_REVIEW_JSON = os.path.join(AUDIO_DIR, 'metadata_review.json')
AUDIO_CODECS = ('mp3', 'm4a', 'opus')
MUSICBRAINZ_USER_AGENT = 'yt-downloader/1.0 (https://github.com/Aaravshah2907)'
_MB_RATE_LOCK = threading.Lock()
_LAST_MB_CALL_TS = 0.0
ARCHIVE_JSON = os.path.join(AUDIO_DIR, 'download_history.json')
DELETED_HISTORY_JSON = os.path.join(AUDIO_DIR, 'deleted_history.json')
ARCHIVE_TXT_AUDIO = os.path.join(AUDIO_DIR, 'archive_audio.txt')
ARCHIVE_TXT_VIDEO = os.path.join(VIDEO_DIR, 'archive_video.txt')
LEGACY_ARCHIVE_TXT = os.path.join(AUDIO_DIR, 'archive.txt')
HISTORY_SCHEMA_VERSION = 2
MEDIA_EXTENSIONS = ('.mp3', '.mp4', '.m4a', '.webm', '.mkv', '.opus', '.wav', '.mov', '.avi', '.m4v')
VIDEO_EXTENSIONS = ('.mp4', '.webm', '.mkv', '.mov', '.avi', '.m4v')
SIDECAR_EXTENSIONS = ('.info.json', '.jpg', '.webp', '.png', '.jpeg', '.description', '.srt', '.vtt', '.ass', '.lrc')
MIN_VALID_MEDIA_BYTES = 64 * 1024

VERBOSITY_QUIET = 0
VERBOSITY_NORMAL = 1
VERBOSITY_VERBOSE = 2
BASE64URL_TOKEN_RE = re.compile(r'^[A-Za-z0-9_-]+$')
PO_TOKEN_SPEC_RE = re.compile(r'^[a-z0-9_]+\.(gvs|player|subs)\+[A-Za-z0-9_-]+$')

MEDIA_TYPE_VIDEO = "1"
MEDIA_TYPE_AUDIO = "2"
MEDIA_TYPE_PLAYLIST_VIDEO = "3"
MEDIA_TYPE_PLAYLIST_AUDIO = "4"
MEDIA_TYPE_CHANNEL_VIDEO = "5"
MEDIA_TYPE_CHANNEL_AUDIO = "6"

def is_channel_url(url):
    """Return True for YouTube channel/user/handle URLs (not individual videos or playlists)."""
    if not isinstance(url, str):
        return False
    try:
        parsed = urlparse(url.strip())
        if 'youtube.com' not in parsed.netloc:
            return False
        parts = [p for p in parsed.path.split('/') if p]
        return bool(parts and (parts[0] in ('channel', 'user', 'c') or parts[0].startswith('@')))
    except Exception:
        return False

def resolve_media_type(audio=False, video=False, playlist=False, channel=False):
    if channel:
        return MEDIA_TYPE_CHANNEL_AUDIO if audio else MEDIA_TYPE_CHANNEL_VIDEO
    if audio and not playlist:
        return MEDIA_TYPE_AUDIO
    if audio and playlist:
        return MEDIA_TYPE_PLAYLIST_AUDIO
    if video and not playlist:
        return MEDIA_TYPE_VIDEO
    if video and playlist:
        return MEDIA_TYPE_PLAYLIST_VIDEO
    return None

def prompt_interactive_download(default_url=None):
    url = default_url or input("Enter URL:\n>> ").strip()
    media_type = input("\n1: Video | 2: Audio | 3: Playlist Video | 4: Playlist Audio | 5: Channel Video | 6: Channel Audio\n>> ").strip()
    return url, media_type

def validate_args(args):
    if getattr(args, 'channel', False) and getattr(args, 'playlist', False):
        return False, "Cannot specify both --playlist and --channel."
    if getattr(args, 'delete', False):
        if not any([getattr(args, 'del_id', None), getattr(args, 'del_url', None), getattr(args, 'del_path', None)]):
            return False, "Provide one of --id, --url, or --path with --delete."
    if getattr(args, 'download_subs', False) and not any([getattr(args, 'del_id', None), getattr(args, 'del_path', None), getattr(args, 'url', None)]):
        return False, "Provide --id or --path with --download-subs."
    if getattr(args, 'redownload_cover', False) and not any([getattr(args, 'del_id', None), getattr(args, 'del_path', None), getattr(args, 'url', None)]):
        return False, "Provide --id or --path with --redownload-cover."
    if getattr(args, 'prune_min_kb', None) is not None and not getattr(args, 'prune_history', False):
        return False, "--prune-min-kb requires --prune-history."
    if getattr(args, 'batch_file', None):
        expanded = expand_path(args.batch_file)
        if not os.path.isfile(expanded):
            return False, f"Batch file does not exist: {args.batch_file}"
        if getattr(args, 'url', None):
            return False, "Cannot specify both a positional URL and --batch-file."
    return True, ""

def load_batch_urls(file_path):
    if not file_path:
        return []
    expanded = expand_path(file_path)
    if not os.path.isfile(expanded):
        return []
    urls = []
    with open(expanded, 'r', encoding='utf-8') as f:
        for line in f:
            stripped = line.strip()
            if stripped and not stripped.startswith('#'):
                urls.append(stripped)
    return urls

def resolve_output_dir(media_kind, custom_dir=None):
    if custom_dir:
        return expand_path(custom_dir)
    env_dir = os.environ.get('YT_DOWNLOAD_DIR')
    if env_dir:
        return expand_path(env_dir)
    if media_kind == 'video':
        return VIDEO_DIR
    return AUDIO_DIR

def is_media_path(path):
    if not isinstance(path, str) or not path.strip():
        return False
    return os.path.splitext(path)[1].lower() in MEDIA_EXTENSIONS

def extract_video_id_from_url(url):
    try:
        parsed = urlparse(url.strip())
        if parsed.netloc.endswith('youtu.be'):
            return parsed.path.strip('/').split('/')[0] or None
        if 'youtube.com' in parsed.netloc:
            if parsed.path == '/watch':
                return parse_qs(parsed.query).get('v', [None])[0]
            parts = [p for p in parsed.path.split('/') if p]
            if len(parts) >= 2 and parts[0] in ('shorts', 'live', 'embed'):
                return parts[1]
    except Exception:
        return None
    return None

def build_video_format_selector(quality):
    quality = normalize_quality_choice(quality) or '1080p'
    if quality == '720p':
        return (
            'bv*[height<=720][ext=mp4]+ba[ext=m4a]/'
            'b[height<=720][ext=mp4]/'
            'bv*[height<=720]+ba/b[height<=720]/best'
        )
    if quality == 'best':
        return 'bv*[ext=mp4]+ba[ext=m4a]/b[ext=mp4]/bv*+ba/best'
    # default: prefer 1080p and gracefully fall back
    return (
        'bv*[height<=1080][ext=mp4]+ba[ext=m4a]/'
        'b[height<=1080][ext=mp4]/'
        'bv*[height<=1080]+ba/b[height<=1080]/'
        'bv*[height<=720]+ba/b[height<=720]/best'
    )

def collect_delete_targets(paths):
    targets = set()
    if not paths:
        return targets

    if isinstance(paths, str):
        paths = [paths]

    for path in paths:
        if not path:
            continue
        expanded = expand_path(path)
        targets.add(expanded)
        base, _ = os.path.splitext(expanded)
        for ext in MEDIA_EXTENSIONS:
            targets.add(base + ext)
        if os.path.splitext(expanded)[1].lower() in MEDIA_EXTENSIONS:
            targets.update(find_media_subtitle_sidecars(expanded, include_legacy_video_layout=os.path.splitext(expanded)[1].lower() in VIDEO_EXTENSIONS))

    for media in list(targets):
        media_base, _ = os.path.splitext(media)
        for ext in SIDECAR_EXTENSIONS:
            targets.add(media_base + ext)
    return {p for p in targets if os.path.exists(p)}

def find_media_subtitle_sidecars(media_path, include_legacy_video_layout=False):
    """Find subtitle sidecars beside media, including the previous video layout."""
    media_path = os.path.abspath(os.path.expanduser(media_path))
    stem = os.path.splitext(os.path.basename(media_path))[0]
    media_dir = os.path.dirname(media_path)
    subtitle_dirs = [os.path.join(media_dir, 'Subtitles')]

    # Older builds put every subtitle under <output>/Subtitles/<playlist-or-channel>/.
    if include_legacy_video_layout:
        video_root = os.path.abspath(os.path.expanduser(VIDEO_DIR))
        try:
            if os.path.commonpath((media_path, video_root)) == video_root:
                relative_dir = os.path.relpath(media_dir, video_root)
                subtitle_dirs.append(os.path.join(video_root, 'Subtitles', relative_dir))
            else:
                parent = media_dir
                for _ in range(8):
                    relative_dir = os.path.relpath(media_dir, parent)
                    subtitle_dirs.append(os.path.join(parent, 'Subtitles', relative_dir))
                    next_parent = os.path.dirname(parent)
                    if next_parent == parent:
                        break
                    parent = next_parent
        except ValueError:
            pass

    matches = set()
    for subtitle_dir in dict.fromkeys(subtitle_dirs):
        if not os.path.isdir(subtitle_dir):
            continue
        matches.update(
            os.path.join(subtitle_dir, name) for name in os.listdir(subtitle_dir)
            if name.startswith(stem + '.') and os.path.splitext(name)[1].lower() in ('.srt', '.vtt', '.ass', '.lrc')
        )
    return matches

def _normalize_entry(video_id, entry):
    if not isinstance(entry, dict):
        entry = {}

    files = []
    for candidate in entry.get('files', []):
        if isinstance(candidate, str) and candidate.strip():
            expanded = expand_path(candidate.strip())
            if is_media_path(expanded):
                files.append(expanded)
    if isinstance(entry.get('file'), str) and entry.get('file').strip():
        expanded = expand_path(entry['file'].strip())
        if is_media_path(expanded):
            files.append(expanded)
    files = sorted(set(files))
    primary_file = entry.get('primary_file') or entry.get('file') or (files[0] if files else None)
    if isinstance(primary_file, str):
        primary_file = expand_path(primary_file)
    if not is_media_path(primary_file):
        primary_file = None
    if not primary_file and files:
        primary_file = files[0]

    return {
        'video_id': str(video_id),
        'title': entry.get('title'),
        'files': files,
        'primary_file': primary_file,
        'media_kind': entry.get('media_kind'),
        'extractor': entry.get('extractor'),
        'uploaded_at': entry.get('uploaded_at') or entry.get('date_downloaded'),
        'downloaded_at': entry.get('downloaded_at'),
        'webpage_url': entry.get('webpage_url'),
    }

def normalize_history_schema(data):
    normalized = {
        'schema_version': HISTORY_SCHEMA_VERSION,
        'entries': {}
    }

    if not isinstance(data, dict):
        return normalized

    if isinstance(data.get('entries'), dict):
        source_entries = data.get('entries', {})
    else:
        source_entries = {k: v for k, v in data.items() if k != 'schema_version'}

    for video_id, entry in source_entries.items():
        normalized['entries'][str(video_id)] = _normalize_entry(video_id, entry)

    return normalized

def infer_output_files(info):
    files = []
    if isinstance(info.get('filepath'), str) and info.get('filepath').strip():
        files.append(expand_path(info['filepath'].strip()))
    if isinstance(info.get('_filename'), str) and info.get('_filename').strip():
        files.append(expand_path(info['_filename'].strip()))
    for item in info.get('requested_downloads') or []:
        if isinstance(item, dict):
            candidate = item.get('filepath')
            if isinstance(candidate, str) and candidate.strip():
                files.append(expand_path(candidate.strip()))
    return sorted({path for path in files if is_media_path(path)})

def normalize_quality_choice(quality):
    if not quality:
        return None
    val = str(quality).strip().lower()
    mapping = {
        '720': '720p',
        '1080': '1080p',
        '320': '320k',
        '256': '256k',
        '192': '192k',
        '128': '128k',
    }
    return mapping.get(val, val)

def normalize_audio_quality_choice(quality):
    if not quality:
        return '320'
    q = str(quality).strip().lower()
    if q in ('best', '0'):
        return '320'
    q = q.rstrip('k')
    if q in ('320', '256', '192', '128'):
        return q
    return '320'

def normalize_po_token(po_token):
    if not po_token:
        return None
    token = po_token.strip()
    if not token:
        return None
    if token.lower() in {'na', 'none', 'null'}:
        return None
    # Preferred format from yt-dlp docs: CLIENT.CONTEXT+PO_TOKEN
    if PO_TOKEN_SPEC_RE.fullmatch(token):
        return token
    # Backward-compatible shorthand: raw token -> default to web.gvs
    if BASE64URL_TOKEN_RE.fullmatch(token):
        return f'web.gvs+{token}'
    return None

def resolve_verbosity(args):
    if getattr(args, 'quiet', False):
        return VERBOSITY_QUIET
    if getattr(args, 'verbose', False):
        return VERBOSITY_VERBOSE
    return VERBOSITY_NORMAL

def get_download_archive_path(media_kind):
    if media_kind == 'video':
        return ARCHIVE_TXT_VIDEO
    return ARCHIVE_TXT_AUDIO

def get_archive_cleanup_paths(media_kind=None):
    paths = {LEGACY_ARCHIVE_TXT}
    if media_kind == 'audio':
        paths.add(ARCHIVE_TXT_AUDIO)
    elif media_kind == 'video':
        paths.add(ARCHIVE_TXT_VIDEO)
    else:
        paths.add(ARCHIVE_TXT_AUDIO)
        paths.add(ARCHIVE_TXT_VIDEO)
    return sorted(paths)

def fetch_android_po_token(verbosity=VERBOSITY_NORMAL):
    """Fetch a GVS PO token for the Android client using yt-dlp.
    Returns the token string or None on failure.
    """
    dummy_id = "dQw4w9WgXcQ"  # public video ID used only to get the token
    cmd = (
        f'yt-dlp --quiet --print "po_token" '
        f'--extractor-args "youtube:player_client=android" '
        f'"https://www.youtube.com/watch?v={dummy_id}"'
    )
    try:
        result = subprocess.run(shlex.split(cmd), capture_output=True, text=True, check=True)
        token = normalize_po_token(result.stdout.strip())
        if token:
            return token
        if verbosity >= VERBOSITY_NORMAL:
            print("[!] Auto-fetched PO token was invalid/empty. Continuing without PO token.")
        return None
    except Exception as e:
        if verbosity >= VERBOSITY_NORMAL:
            print(f"[!] Could not obtain PO token: {e}")
        return None

def resolve_po_token(user_token=None, auto_fetch=False, verbosity=VERBOSITY_NORMAL):
    """Resolve PO token from user-provided token or auto-fetch Android PO token."""
    if user_token:
        token = normalize_po_token(user_token)
        if token:
            return token
        if verbosity >= VERBOSITY_NORMAL:
            print("[!] Ignoring invalid --po-token. Expected CLIENT.CONTEXT+TOKEN (e.g. web.gvs+...).", file=sys.stderr)
    if auto_fetch:
        if verbosity >= VERBOSITY_NORMAL:
            print("[*] Automatically fetching Android PO token...")
        return fetch_android_po_token(verbosity=verbosity)
    return None

def inspect_media_info(url, as_json=False, verbosity=VERBOSITY_NORMAL):
    """Fetch and display metadata for a URL without downloading media."""
    ydl_opts = {
        'quiet': True,
        'skip_download': True,
    }
    try:
        with yt_dlp.YoutubeDL(ydl_opts) as ydl:
            info = ydl.extract_info(url, download=False)
        if not info:
            print("[!] Could not retrieve metadata.", file=sys.stderr)
            return False

        if as_json:
            clean_info = {
                'id': info.get('id'),
                'title': info.get('title'),
                'uploader': info.get('uploader') or info.get('channel'),
                'duration': info.get('duration'),
                'view_count': info.get('view_count'),
                'upload_date': info.get('upload_date'),
                'webpage_url': info.get('webpage_url') or url,
                '_type': info.get('_type', 'video'),
            }
            if info.get('_type') == 'playlist':
                clean_info['playlist_count'] = len(info.get('entries') or [])
            print(json.dumps(clean_info, indent=2, ensure_ascii=False))
            return True

        is_playlist = info.get('_type') == 'playlist'
        print(f"\n[*] Metadata for {'Playlist' if is_playlist else 'Video'}:")
        print(f"  Title:       {info.get('title')}")
        print(f"  ID:          {info.get('id')}")
        print(f"  Uploader:    {info.get('uploader') or info.get('channel') or 'Unknown'}")
        if is_playlist:
            entries = info.get('entries') or []
            print(f"  Total Items: {len(entries)}")
        else:
            duration = info.get('duration')
            if duration:
                mins, secs = divmod(int(duration), 60)
                hours, mins = divmod(mins, 60)
                dur_str = f"{hours:02d}:{mins:02d}:{secs:02d}" if hours else f"{mins:02d}:{secs:02d}"
                print(f"  Duration:    {dur_str} ({duration}s)")
            if info.get('view_count'):
                print(f"  Views:       {info.get('view_count'):,}")
            if info.get('upload_date'):
                print(f"  Uploaded:    {info.get('upload_date')}")
        return True
    except Exception as e:
        print(f"[!] Error fetching metadata: {e}", file=sys.stderr)
        return False

def check_ffmpeg_available():
    return shutil.which('ffmpeg') is not None

def run_doctor():
    """Perform system reliability and dependency health checks."""
    all_ok = True
    print("\n🔍 Running System Reliability Check (Doctor)...")

    py_ver = sys.version.split()[0]
    print(f"  [✓] Python Runtime:  {py_ver} ({sys.executable})")

    try:
        ytdlp_ver = yt_dlp.version.__version__
        print(f"  [✓] yt-dlp Engine:   {ytdlp_ver}")
    except Exception as e:
        print(f"  [✗] yt-dlp Engine:   Error retrieving version ({e})", file=sys.stderr)
        all_ok = False

    ffmpeg_path = shutil.which('ffmpeg')
    if ffmpeg_path:
        print(f"  [✓] ffmpeg:          Installed ({ffmpeg_path})")
    else:
        print("  [✗] ffmpeg:          Missing from PATH! Audio extraction and video merging will fail.", file=sys.stderr)
        print("      Fix: run 'brew install ffmpeg'", file=sys.stderr)
        all_ok = False

    ffprobe_path = shutil.which('ffprobe')
    if ffprobe_path:
        print(f"  [✓] ffprobe:         Installed ({ffprobe_path})")
    else:
        print("  [!] ffprobe:         Missing from PATH (recommended alongside ffmpeg).", file=sys.stderr)

    for tool, label in [('rsgain', 'rsgain'), ('rmpc', 'rmpc')]:
        tpath = shutil.which(tool)
        if tpath:
            print(f"  [✓] {label:<15} Installed ({tpath})")
        else:
            print(f"  [!] {label:<15} Not found in PATH (optional).", file=sys.stderr)

    try:
        import mutagen
        print(f"  [✓] mutagen:         Installed ({getattr(mutagen, 'version_string', 'ok')})")
    except Exception:
        print("  [!] mutagen:         Not installed (needed for Opus cover embedding).", file=sys.stderr)

    for name, path in [("Audio Directory", AUDIO_DIR), ("Video Directory", VIDEO_DIR)]:
        try:
            os.makedirs(path, exist_ok=True)
            test_file = os.path.join(path, f".write_test_{os.getpid()}")
            with open(test_file, 'w') as f:
                f.write('ok')
            os.remove(test_file)
            print(f"  [✓] {name}:  Writable ({path})")
        except Exception as e:
            print(f"  [✗] {name}:  Cannot write to {path} ({e})", file=sys.stderr)
            all_ok = False

    if os.path.exists(ARCHIVE_JSON):
        try:
            with open(ARCHIVE_JSON, 'r', encoding='utf-8') as f:
                data = json.load(f)
            entries = data.get('entries', {}) if isinstance(data, dict) else {}
            print(f"  [✓] History Archive: Valid JSON ({len(entries)} entries in {ARCHIVE_JSON})")
        except Exception as e:
            print(f"  [!] History Archive: Corrupted or invalid JSON ({e})", file=sys.stderr)
            all_ok = False
    else:
        print(f"  [i] History Archive: Not yet initialized ({ARCHIVE_JSON})")

    if all_ok:
        print("\n✨ All systems operational and reliable!\n")
        return True
    else:
        print("\n⚠️ Reliability check found issues that may cause download or conversion failures.\n", file=sys.stderr)
        return False

def load_archive(archive_path):
    if os.path.exists(archive_path):
        try:
            with open(archive_path, 'r', encoding='utf-8') as f:
                data = json.load(f)
            return normalize_history_schema(data)
        except Exception as e:
            try:
                backup = build_backup_path(archive_path, operation='load-archive', suffix='corrupted')
                shutil.copy2(archive_path, backup)
                print(f"[!] Warning: Corrupted archive detected at {archive_path}; backed up to {backup}", file=sys.stderr)
            except Exception:
                pass
            return normalize_history_schema({})
    return normalize_history_schema({})

def save_archive(archive_path, data):
    """Normalize and atomically replace the versioned download-history JSON."""
    normalized = normalize_history_schema(data)
    os.makedirs(os.path.dirname(archive_path), exist_ok=True)
    fd, temp_path = tempfile.mkstemp(prefix='.history-', suffix='.tmp', dir=os.path.dirname(archive_path))
    try:
        with os.fdopen(fd, 'w', encoding='utf-8') as f:
            json.dump(normalized, f, indent=4, ensure_ascii=False)
            f.flush()
            os.fsync(f.fileno())
        os.replace(temp_path, archive_path)
    finally:
        if os.path.exists(temp_path):
            os.remove(temp_path)

def canonical_media_path(path):
    """Return a stable comparison key for stored paths and selected files."""
    return os.path.normcase(os.path.abspath(os.path.expanduser(path)))

def create_timestamped_backup(path, operation=None):
    """Copy a mutable file into its directory's hidden backup folder before editing."""
    return _create_backup(path, operation=operation)

def write_text_atomically(path, contents):
    """Atomically replace a text index while retaining its mode bits."""
    directory = os.path.dirname(path)
    os.makedirs(directory, exist_ok=True)
    fd, temp_path = tempfile.mkstemp(prefix='.index-', suffix='.tmp', dir=directory)
    try:
        if os.path.exists(path):
            os.fchmod(fd, os.stat(path).st_mode & 0o777)
        with os.fdopen(fd, 'w', encoding='utf-8') as f:
            f.write(contents)
            f.flush()
            os.fsync(f.fileno())
        os.replace(temp_path, path)
    finally:
        if os.path.exists(temp_path):
            os.remove(temp_path)

def load_deleted_history(path=None):
    """Load the append-only tombstone list for intentionally deleted entries."""
    path = path or DELETED_HISTORY_JSON
    if not os.path.isfile(path):
        return {'schema_version': 1, 'entries': []}
    with open(path, 'r', encoding='utf-8') as f:
        data = json.load(f)
    if not isinstance(data, dict) or not isinstance(data.get('entries'), list):
        raise ValueError(f'Invalid deleted-history archive: {path}')
    data.setdefault('schema_version', 1)
    return data

def save_deleted_history(data, path=None):
    """Atomically store tombstones without re-normalizing their entry snapshots."""
    path = path or DELETED_HISTORY_JSON
    directory = os.path.dirname(path)
    os.makedirs(directory, exist_ok=True)
    fd, temp_path = tempfile.mkstemp(prefix='.deleted-history-', suffix='.tmp', dir=directory)
    try:
        if os.path.exists(path):
            os.fchmod(fd, os.stat(path).st_mode & 0o777)
        with os.fdopen(fd, 'w', encoding='utf-8') as f:
            json.dump(data, f, indent=4, ensure_ascii=False)
            f.write('\n')
            f.flush()
            os.fsync(f.fileno())
        os.replace(temp_path, path)
    finally:
        if os.path.exists(temp_path):
            os.remove(temp_path)

def update_mpd_playlists_for_deleted_files(file_paths, dry_run=False):
    """Remove deleted tracks from MPD playlists and remove playlists left empty."""
    if not os.path.isdir(MPD_PLAYLIST_DIR):
        return []
    targets = {canonical_media_path(p) for p in file_paths if p}
    uri_targets = set()
    for path in file_paths:
        if not path:
            continue
        try:
            rel = os.path.relpath(os.path.expanduser(path), AUDIO_DIR)
        except ValueError:
            continue
        if rel != os.pardir and not rel.startswith(os.pardir + os.sep):
            uri_targets.add(('Yt-Music/' + rel).replace(os.sep, '/'))

    changed = []
    mpd_music_root = os.path.expanduser('~/Documents/Personal/mpd/music')
    for filename in os.listdir(MPD_PLAYLIST_DIR):
        if not filename.lower().endswith('.m3u'):
            continue
        playlist_path = os.path.join(MPD_PLAYLIST_DIR, filename)
        try:
            with open(playlist_path, 'r', encoding='utf-8') as f:
                lines = f.readlines()
        except OSError:
            continue
        kept = []
        removed = False
        for line in lines:
            token = line.strip()
            candidate = token
            if token and not os.path.isabs(token):
                candidate = os.path.join(mpd_music_root, token)
            matches = token.replace('\\', '/') in uri_targets or (token and canonical_media_path(candidate) in targets)
            if matches:
                removed = True
            else:
                kept.append(line)
        if not removed:
            continue
        changed.append(playlist_path)
        if dry_run:
            continue
        if any(line.strip() for line in kept):
            write_text_atomically(playlist_path, ''.join(kept))
        else:
            os.remove(playlist_path)
    return changed

def remove_video_ids_from_archive_files(video_ids, media_kind=None, dry_run=False, raise_errors=False):
    archive_paths = get_archive_cleanup_paths(media_kind)
    if not video_ids:
        return
    for archive_path in archive_paths:
        if not os.path.exists(archive_path):
            continue
        try:
            with open(archive_path, 'r', encoding='utf-8') as f:
                lines = f.readlines()
            kept_lines = []
            for line in lines:
                token = line.strip().split()[-1] if line.strip() else ''
                if token not in video_ids:
                    kept_lines.append(line)
            if dry_run:
                continue
            write_text_atomically(archive_path, ''.join(kept_lines))
        except Exception as e:
            print(f'Error updating {archive_path}: {e}')
            if raise_errors:
                raise

def list_history(args=None):
    ensure_history_paths_repaired()
    history = load_archive(ARCHIVE_JSON)
    entries = history.get('entries', {})
    as_json = (getattr(args, 'as_json', False) or getattr(args, 'json', False)) if args else False
    if not entries:
        if as_json:
            print("[]")
        else:
            print('History is empty.')
        return

    sorted_entries = sorted(
        entries.items(),
        key=lambda item: item[1].get('downloaded_at') or '',
        reverse=True,
    )
    items = []
    for video_id, entry in sorted_entries:
        files = [p for p in entry.get('files', []) if isinstance(p, str)]
        primary_file = entry.get('primary_file') or (files[0] if files else None)
        known_paths = sorted(set(([primary_file] if primary_file else []) + files))
        present = any(os.path.exists(p) for p in known_paths)
        status = 'present' if present else 'missing'
        media_kind = entry.get('media_kind') or 'unknown'
        title = entry.get('title') or '(untitled)'
        items.append({
            'video_id': video_id,
            'title': title,
            'media_kind': media_kind,
            'status': status,
            'primary_file': primary_file,
            'files': files,
            'downloaded_at': entry.get('downloaded_at'),
            'webpage_url': entry.get('webpage_url'),
        })

    search_query = (getattr(args, 'search_history', None) or '').strip().lower() if args else ''
    filter_choice = getattr(args, 'filter_kind', None) if args else None

    filtered_items = []
    for item in items:
        if search_query:
            title_match = search_query in (item['title'] or '').lower()
            id_match = search_query in (item['video_id'] or '').lower()
            if not (title_match or id_match):
                continue
        if filter_choice:
            if filter_choice in ('audio', 'video') and item['media_kind'] != filter_choice:
                continue
            if filter_choice in ('present', 'missing') and item['status'] != filter_choice:
                continue
        filtered_items.append(item)

    if as_json:
        print(json.dumps(filtered_items, indent=2, ensure_ascii=False))
        return

    if not filtered_items:
        print('No matching history entries found.')
        return

    label = 'Matching history entries' if (search_query or filter_choice) else 'History entries'
    print(f'{label}: {len(filtered_items)}')
    for item in filtered_items:
        print(f"- {item['video_id']} [{item['media_kind']}] [{item['status']}] {item['title']}")
        if item['primary_file']:
            print(f"  primary: {item['primary_file']}")

def list_deleted_history():
    """Show deleted entries and history records auto-moved when media is missing."""
    try:
        deleted = load_deleted_history()
    except Exception as exc:
        print(f'Could not read deleted history: {exc}', file=sys.stderr)
        return False
    records = deleted.get('entries', [])
    if not records:
        print('Deleted history is empty.')
        return True
    print(f'Deleted history: {len(records)} entr(y/ies)')
    for record in reversed(records):
        entry = record.get('entry') or {}
        reason = record.get('reason') or 'deleted'
        print(f"- {record.get('video_id') or '(no ID)'} [{reason}] [{record.get('deleted_at', '')}] {entry.get('title') or '(untitled)'}")
        print(f"  removed files: {len(record.get('files_deleted', []))}; shared files retained: {len(record.get('shared_files', []))}")
    return True

def ensure_history_paths_repaired():
    """Repair only provably stale audio paths before workflows consume history."""
    optimizer_path = os.path.join(os.path.dirname(os.path.abspath(__file__)), 'optimize_library.py')
    spec = importlib.util.spec_from_file_location('pyytdl_optimize_library', optimizer_path)
    if not spec or not spec.loader:
        raise RuntimeError('Could not load history repair helper')
    optimizer = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(optimizer)
    # Keep machine-readable history output valid; repair diagnostics are not part
    # of the listing payload. The repair function raises on failed verification.
    with contextlib.redirect_stdout(io.StringIO()):
        result = optimizer.repair_history_archive(ARCHIVE_JSON, AUDIO_DIR)
    reconcile_unknown_history_entries()
    return result

def _history_match_key(value):
    value = unicodedata.normalize('NFKC', str(value or '')).casefold()
    return ''.join(char for char in value if char.isalnum())

def reconcile_unknown_history_entries():
    """Classify unknown entries, repair stale paths, and audit missing files."""
    history = load_archive(ARCHIVE_JSON)
    entries = history.get('entries', {})
    to_check = []
    for vid, entry in entries.items():
        paths = [entry.get('primary_file')] + list(entry.get('files') or [])
        has_present_path = any(
            isinstance(path, str) and os.path.isfile(os.path.expanduser(path))
            for path in paths
        )
        if entry.get('media_kind') not in ('audio', 'video') or not has_present_path:
            to_check.append((vid, entry))
    if not to_check:
        return {'classified': 0, 'moved': 0}

    media_files = []
    for root in (VIDEO_DIR, AUDIO_DIR):
        if not os.path.isdir(root):
            continue
        for parent, dirs, names in os.walk(root):
            prune_backup_dirs(dirs)
            for name in names:
                if os.path.splitext(name)[1].lower() in MEDIA_EXTENSIONS:
                    media_files.append(os.path.join(parent, name))
    by_key = {}
    for path in media_files:
        stem = os.path.splitext(os.path.basename(path))[0]
        stem = re.sub(r'^\s*\d+\s*[-_. ]+\s*', '', stem)
        by_key.setdefault(_history_match_key(stem), []).append(path)

    classified = 0
    moved = []
    for video_id, entry in to_check:
        needs_classification = entry.get('media_kind') not in ('audio', 'video')
        candidates = [entry.get('primary_file')] + list(entry.get('files') or [])
        existing = list(dict.fromkeys(
            os.path.abspath(os.path.expanduser(path)) for path in candidates
            if isinstance(path, str) and os.path.isfile(os.path.expanduser(path))
        ))
        if not existing:
            matches = by_key.get(_history_match_key(entry.get('title')), [])
            if len(matches) == 1:
                existing = matches
        if existing:
            selected = existing[0]
            kind = 'video' if os.path.splitext(selected)[1].lower() in VIDEO_EXTENSIONS else 'audio'
            if needs_classification or not any(os.path.isfile(os.path.expanduser(path)) for path in candidates if isinstance(path, str)):
                entry['media_kind'] = kind
                entry['files'] = existing
                entry['primary_file'] = selected
                classified += 1
        else:
            moved.append(video_id)

    if not classified and not moved:
        return {'classified': 0, 'moved': 0}

    # Back up every mutable index before changing active or audit history.
    metadata_paths = [ARCHIVE_JSON, DELETED_HISTORY_JSON, *get_archive_cleanup_paths(None)]
    backups = {}
    existed_before = {}
    for path in dict.fromkeys(metadata_paths):
        existed_before[path] = os.path.isfile(path)
        backup = create_timestamped_backup(path, operation='reconcile-history')
        if backup:
            backups[path] = backup
    try:
        deleted = load_deleted_history()
        now = datetime.now(timezone.utc).isoformat()
        for video_id in moved:
            entry = entries.pop(video_id)
            deleted['entries'].append({
                'video_id': video_id,
                'deleted_at': now,
                'reason': 'missing_media_during_history_reconciliation',
                'entry': entry,
                'files_deleted': [],
                'shared_files': [],
            })
        save_archive(ARCHIVE_JSON, history)
        if moved:
            save_deleted_history(deleted)
            remove_video_ids_from_archive_files(set(moved), media_kind=None, raise_errors=True)
    except Exception:
        restore_backups(backups, label='reconcile backup')
        for path, existed in existed_before.items():
            if not existed and os.path.exists(path):
                os.remove(path)
        raise
    return {'classified': classified, 'moved': len(moved)}

def prune_history(args):
    if not getattr(args, 'dry_run', False) and not getattr(args, '_backups_ready', False):
        preview = io.StringIO()
        preview_args = type('PruneArgs', (), {
            'prune_min_kb': getattr(args, 'prune_min_kb', None), 'dry_run': True,
        })()
        with contextlib.redirect_stdout(preview):
            prune_history(preview_args)
        preview_text = preview.getvalue()
        backups = {}
        try:
            for path in dict.fromkeys([ARCHIVE_JSON, *get_archive_cleanup_paths(None)]):
                backup = create_timestamped_backup(path, operation='prune-history')
                if backup:
                    backups[path] = backup
            for line in preview_text.splitlines():
                prefix = '[dry-run] Would delete tiny invalid file: '
                if line.startswith(prefix):
                    backup = create_timestamped_backup(line[len(prefix):], operation='prune-history')
                    if backup:
                        backups[line[len(prefix):]] = backup
        except OSError as exc:
            print(f'Could not back up prune targets; no changes were applied: {exc}', file=sys.stderr)
            return False
        if preview_text:
            print(preview_text, end='')
        print('Retained prune backups: ' + (', '.join(backups.values()) if backups else '(no existing targets)'))
        actual_args = type('PruneArgs', (), {
            'prune_min_kb': getattr(args, 'prune_min_kb', None), 'dry_run': False,
            '_backups_ready': True, '_backup_map': backups,
        })()
        return prune_history(actual_args)

    history = load_archive(ARCHIVE_JSON)
    entries = history['entries']
    if not entries:
        print('History is empty. Nothing to prune.')
        return True
    min_valid_media_bytes = MIN_VALID_MEDIA_BYTES
    user_min_kb = getattr(args, 'prune_min_kb', None)
    if user_min_kb is not None:
        min_valid_media_bytes = max(int(user_min_kb), 0) * 1024

    removed_by_media = {'audio': set(), 'video': set(), 'unknown': set()}
    normalized_updates = 0
    deleted_files = 0
    cleanup_errors = 0
    for video_id in list(entries.keys()):
        original_entry = entries[video_id]
        normalized = _normalize_entry(video_id, entries[video_id])
        original_paths = sorted(set(([normalized.get('primary_file')] if normalized.get('primary_file') else []) + normalized.get('files', [])))
        existing_files = []
        tiny_files = []
        for path in normalized.get('files', []):
            if not (os.path.exists(path) and is_media_path(path)):
                continue
            try:
                if os.path.getsize(path) < min_valid_media_bytes:
                    tiny_files.append(path)
                else:
                    existing_files.append(path)
            except OSError:
                continue
        primary_file = normalized.get('primary_file')
        if primary_file and os.path.exists(primary_file) and is_media_path(primary_file):
            try:
                if os.path.getsize(primary_file) < min_valid_media_bytes:
                    tiny_files.append(primary_file)
                    primary_file = None
            except OSError:
                primary_file = None
        if primary_file and (not os.path.exists(primary_file) or not is_media_path(primary_file)):
            primary_file = None
        if not primary_file and existing_files:
            primary_file = existing_files[0]
        if primary_file and primary_file not in existing_files:
            existing_files.append(primary_file)
        existing_files = sorted(set(existing_files))
        tiny_files = sorted(set(tiny_files))
        cleanup_failed = False

        if tiny_files:
            targets = collect_delete_targets(tiny_files)
            if args.dry_run:
                deleted_files += len(targets)
                for target in sorted(targets):
                    print(f'[dry-run] Would delete tiny invalid file: {target}')
            else:
                for target in sorted(targets):
                    try:
                        os.remove(target)
                        deleted_files += 1
                    except Exception as e:
                        print(f'Error deleting tiny invalid file {target}: {e}')
                        cleanup_failed = True

        if cleanup_failed:
            cleanup_errors += 1
            print(f'Retaining history entry {video_id} because file cleanup failed.')
            entries[video_id] = original_entry
            continue

        if not existing_files and not primary_file:
            media_kind = normalized.get('media_kind') if normalized.get('media_kind') in ('audio', 'video') else 'unknown'
            if not args.dry_run:
                for target in sorted(collect_delete_targets(original_paths)):
                    try:
                        os.remove(target)
                        deleted_files += 1
                    except Exception as e:
                        print(f'Error deleting orphaned file {target}: {e}')
                        cleanup_failed = True
            if cleanup_failed:
                cleanup_errors += 1
                print(f'Retaining history entry {video_id} because orphan cleanup failed.')
                entries[video_id] = original_entry
                continue
            removed_by_media[media_kind].add(video_id)
            del entries[video_id]
            continue

        normalized['files'] = existing_files
        normalized['primary_file'] = primary_file
        if entries[video_id] != normalized:
            entries[video_id] = normalized
            normalized_updates += 1

    removed_count = sum(len(v) for v in removed_by_media.values())
    if args.dry_run:
        print(f'[dry-run] Prune would remove {removed_count} stale entries, normalize {normalized_updates} entries, and delete {deleted_files} files (min-size={min_valid_media_bytes} bytes).')
        return True

    try:
        if removed_count or normalized_updates:
            save_archive(ARCHIVE_JSON, history)
        if removed_by_media['audio']:
            remove_video_ids_from_archive_files(removed_by_media['audio'], media_kind='audio', raise_errors=True)
        if removed_by_media['video']:
            remove_video_ids_from_archive_files(removed_by_media['video'], media_kind='video', raise_errors=True)
        if removed_by_media['unknown']:
            remove_video_ids_from_archive_files(removed_by_media['unknown'], media_kind=None, raise_errors=True)
    except Exception as exc:
        restore_backups(getattr(args, '_backup_map', {}), label='prune target')
        print(f'Prune rolled back after history/index update failure: {exc}', file=sys.stderr)
        return False

    print(f'Pruned history: removed={removed_count}, normalized={normalized_updates}, deleted_files={deleted_files}, remaining={len(entries)}, min_size={min_valid_media_bytes} bytes')
    if removed_count or deleted_files:
        send_alert_notification(f'pyytdl Pruned: removed={removed_count}, deleted={deleted_files}, remaining={len(entries)}')
    return cleanup_errors == 0

def convert_remaining_files(directory, target_ext):
    if not os.path.exists(directory): return
    codec_map = {
        'mp3': ['-vn', '-ab', '320k', '-ar', '44100', '-f', 'mp3'],
        'mp4': ['-c:v', 'libx264', '-preset', 'fast', '-crf', '22', '-c:a', 'aac', '-b:a', '192k']
    }
    for filename in os.listdir(directory):
        name, ext = os.path.splitext(filename)
        ext = ext.lower()
        if ext in ['.webp', '.webm', '.mkv', '.m4a']:
            input_path = os.path.join(directory, filename)
            output_path = os.path.join(directory, f"{name}.{target_ext}")
            if os.path.exists(output_path):
                try: os.remove(input_path)
                except: pass
                continue
            ffmpeg_cmd = ['ffmpeg', '-i', input_path] + codec_map.get(target_ext, []) + [output_path, '-y']
            try:
                res = subprocess.run(ffmpeg_cmd, capture_output=True, text=True)
                if res.returncode == 0: os.remove(input_path)
            except: pass

NOISE_SUFFIX_RE = re.compile(
    r'\s*(?:[\(\[]\s*(?:Official\s+(?:Music\s+)?(?:Video|Visualizer|Audio|Lyric\s+Video)|Lyrics?|Lyric|Audio|Music\s+Video|Visualizer|HD|HQ|4K(?:\s+Remaster)?|Full|Explicit|Clean|AMV|Remaster(?:ed)?(?:\s+\d{4})?)\s*[\)\]]|【[^】]*】|「AMV」|[|｜]\s*(?:Lyrics?|Official\s+(?:Video|Audio|Visualizer))(?=\s*(?:[|｜]|$)))',
    re.IGNORECASE,
)
ALBUM_EDITION_RE = re.compile(
    r'\s*(?:[\(\[]\s*(?:Full\s+Album|Official\s+Playlist|(?:Super\s+|Expanded\s+|Collector\'?s\s+|Complete\s+|Special\s+|Platinum\s+|International\s+|Anniversary\s+|Ultimate\s+)?Deluxe(?:\s+(?:Edition|Version))?|(?:Ultimate|Expanded|Complete|Collector\'?s|Special|\d+(?:th|st|nd|rd)\s+Anniversary)\s+(?:Edition|Version)|Remaster(?:ed)?(?:\s+\d{4})?)\s*[\)\]]|[:\-]\s*(?:The\s+)?(?:Ultimate|Deluxe|Expanded|Complete|Special|Collector\'?s|Anniversary)\s+(?:Edition|Version))',
    re.IGNORECASE,
)
TOPIC_SUFFIX_RE = re.compile(r'\s*-\s*Topic$', re.IGNORECASE)
LEADING_TRACK_RE = re.compile(r'^\d{1,3}\s*[-.]\s+')
GENERIC_UPLOADERS = frozenset({
    '7clouds', 'crunchyroll', 'onegai amv', 'jamong', 'l', 'vibe music', 'latinhype',
})
BY_STOPWORDS = frozenset({'step', 'day', 'night', 'side', 'hand', 'heart', 'one', 'far', 'little'})
COVER_BY_RE = re.compile(
    r'^(?P<title>.+?)\s+by\s+(?P<orig>.+?)\s*[|｜]\s*cover\s+by\s+(?P<cover>.+?)$',
    re.IGNORECASE,
)
COVER_PAREN_RE = re.compile(
    r'^(?P<left>.+?)\s*[\(\[]\s*(?:Acoustic\s+)?Cover(?:\s+by\s+(?P<cover>[^\)\]]+))?\s*[\)\]]\s*(?:by\s+(?P<cover_after>.+))?$',
    re.IGNORECASE,
)
MASHUP_RE = re.compile(
    r'^(?P<core>.+?)\s*[\(\[]\s*(?P<kind>(?:Acoustic\s+)?(?:Mashup|Medley))\s*[\)\]]\s*(?:by\s+(?P<composer>.+))?$',
    re.IGNORECASE,
)
SERIES_OST_RE = re.compile(
    r'\s*[|｜]\s*(?P<series>(?:The\s+)?(?:Stormlight\s+Archive|Mistborn|Tress\s+of\s+the\s+Emerald\s+Sea|Elantris|Warbreaker|Cosmere)[^|｜]*?)\s*(?:\(OST\))?(?=\s*(?:[|｜]|$))',
    re.IGNORECASE,
)
ANIME_OPED_RE = re.compile(
    r'^(?P<show>.+?)\s+(?:Season\s+\d+\s+)?(?:-\s*)?(?:Opening|Ending|OP|ED)\s*\d*\s*[|｜:-]\s*(?P<rest>.+)$',
    re.IGNORECASE,
)
TITLE_BY_ARTIST_RE = re.compile(
    r'^(?P<title>.{3,}?)\s+by\s+(?P<artist>[A-Z][^\(\[\|]+?)\s*$'
)


def clean_album_title(raw_album, artist_hint=None):
    """Strip edition/playlist noise (Full Album, Deluxe Edition, etc.) and matching leading artist prefix."""
    alb = ALBUM_EDITION_RE.sub('', (raw_album or '').replace('｜', '|').replace('：', ':')).strip(' -|')
    if ' - ' in alb:
        left, right = alb.split(' - ', 1)
        if artist_hint and left.strip().lower() == artist_hint.strip().lower():
            alb = right.strip()
    return alb


def parse_music_metadata(raw_title, uploader=None, playlist_title=None, playlist_index=None):
    """Infer clean rmpc-standard tags (title, artist, album, album_artist, composer, track) from YouTube metadata."""
    title = NOISE_SUFFIX_RE.sub(' ', (raw_title or '').replace('｜', '|').replace('：', ':')).strip()
    title = LEADING_TRACK_RE.sub('', title).strip()
    raw_uploader = TOPIC_SUFFIX_RE.sub('', (uploader or '').strip()).strip()
    artist = '' if raw_uploader.lower() in GENERIC_UPLOADERS else raw_uploader
    raw_playlist = (playlist_title or '').strip()
    album = clean_album_title(raw_playlist, artist_hint=artist)
    album_artist = ''
    composer = ''
    track = f"{int(playlist_index):02d}" if isinstance(playlist_index, int) and playlist_index > 0 else ''

    cover_m = COVER_BY_RE.match(title)
    if cover_m:
        orig = cover_m.group('orig').strip()
        song_t = cover_m.group('title').strip()
        return {
            'title': f"{song_t} ({orig})" if orig else song_t,
            'artist': 'Cover Song',
            'album': album or 'Cover Song',
            'album_artist': 'Cover Song',
            'composer': cover_m.group('cover').strip(),
            'track': track,
        }

    cover_pm = COVER_PAREN_RE.match(title)
    if cover_pm:
        core = cover_pm.group('left').strip()
        composer = (cover_pm.group('cover') or cover_pm.group('cover_after') or '').strip()
        if ' - ' in core:
            left, right = core.split(' - ', 1)
            orig, song_t = left.strip(), right.strip()
        else:
            orig, song_t = '', core
        return {
            'title': f"{song_t} ({orig})" if orig else song_t,
            'artist': 'Cover Song',
            'album': album or 'Cover Song',
            'album_artist': 'Cover Song',
            'composer': composer,
            'track': track,
        }

    mashup_m = MASHUP_RE.match(title)
    if mashup_m:
        core = mashup_m.group('core').replace('⧸', '/').strip()
        kind = mashup_m.group('kind').strip()
        composer = (mashup_m.group('composer') or '').strip()
        if ' - ' in core:
            left, right = core.split(' - ', 1)
            artist, core = left.strip(), right.strip()
        is_acoustic = 'acoustic' in kind.lower()
        return {
            'title': f"{core} ({kind})",
            'artist': 'Cover Song' if is_acoustic else (artist or 'Various Artists'),
            'album': album or ('Cover Song' if is_acoustic else 'Mashup'),
            'album_artist': 'Cover Song' if is_acoustic else 'Various Artists',
            'composer': composer,
            'track': track,
        }

    series_m = SERIES_OST_RE.search(title)
    if series_m:
        raw_series = re.sub(r'\s*\(OST\)\s*$', '', series_m.group('series'), flags=re.IGNORECASE).strip()
        title = SERIES_OST_RE.sub('', title).strip(' |:-')
        if not album:
            album = raw_series

    oped_m = ANIME_OPED_RE.match(title)
    if oped_m:
        show = oped_m.group('show').strip(' -')
        rest = oped_m.group('rest').strip()
        by_m = TITLE_BY_ARTIST_RE.match(rest)
        if by_m and by_m.group('artist').strip().lower() not in BY_STOPWORDS:
            title, artist = by_m.group('title').strip(), by_m.group('artist').strip()
        else:
            title = rest
        return {
            'title': title,
            'artist': artist or 'Various Artists',
            'album': album or f"{show} Openings & Endings",
            'album_artist': 'Various Artists',
            'composer': '',
        }

    if ' - ' in title:
        left, right = title.split(' - ', 1)
        if left.strip() and right.strip():
            artist = left.strip()
            title = right.strip()
    else:
        by_m = TITLE_BY_ARTIST_RE.match(title)
        if by_m and by_m.group('artist').strip().lower() not in BY_STOPWORDS:
            title = by_m.group('title').strip()
            artist = by_m.group('artist').strip()

    if raw_playlist:
        album = clean_album_title(raw_playlist, artist_hint=artist)

    artist = artist or 'Various Artists'
    if not album:
        album = 'Singles'
    if not album_artist:
        album_artist = 'Various Artists' if album in ('Singles', 'Cover Song') else artist

    return {'title': title, 'artist': artist, 'album': album, 'album_artist': album_artist, 'composer': composer, 'track': track}


def _write_audio_tags(filepath, meta):
    """Losslessly write ID3/container tags to an audio file via ffmpeg -c copy."""
    if not filepath or not os.path.exists(filepath) or not check_ffmpeg_available():
        return False
    ext = os.path.splitext(filepath)[1]
    tmp_path = f"{filepath}.tagtmp{ext}"
    cmd = ['ffmpeg', '-y', '-i', filepath, '-c', 'copy', '-map_metadata', '0']
    for key in ('title', 'artist', 'album', 'album_artist', 'composer', 'genre', 'comment', 'track', 'date'):
        val = meta.get(key)
        if val:
            cmd.extend(['-metadata', f'{key}={val}'])
    cmd.append(tmp_path)
    try:
        res = subprocess.run(cmd, capture_output=True, text=True)
        if res.returncode == 0 and os.path.exists(tmp_path):
            os.replace(tmp_path, filepath)
            return True
    except Exception:
        pass
    if os.path.exists(tmp_path):
        try: os.remove(tmp_path)
        except Exception: pass
    return False


def lookup_musicbrainz_metadata(title, artist=None, timeout=5):
    """Query MusicBrainz API v2 recording search (1 req/sec limit) and return best match or None."""
    global _LAST_MB_CALL_TS
    if not title:
        return None
    parts = [f'recording:"{title.replace(chr(34), "")}"']
    if artist:
        parts.append(f'artist:"{artist.replace(chr(34), "")}"')
    lucide_q = " AND ".join(parts)
    url = f"https://musicbrainz.org/ws/2/recording/?query={quote(lucide_q)}&fmt=json&limit=3"

    with _MB_RATE_LOCK:
        elapsed = time.monotonic() - _LAST_MB_CALL_TS
        if elapsed < 1.1:
            time.sleep(1.1 - elapsed)
        _LAST_MB_CALL_TS = time.monotonic()

    req = urllib.request.Request(
        url,
        headers={'User-Agent': MUSICBRAINZ_USER_AGENT, 'Accept': 'application/json'},
    )
    data = None
    for attempt in range(2):
        try:
            with urllib.request.urlopen(req, timeout=timeout) as resp:
                data = json.loads(resp.read().decode('utf-8'))
            break
        except urllib.error.HTTPError as e:
            if e.code == 503 and attempt == 0:
                time.sleep(2.0)
                continue
            return None
        except Exception:
            return None
    if not data:
        return None

    recordings = data.get('recordings') or []
    if not recordings:
        return None
    best = recordings[0]
    if int(best.get('score') or 0) < 85:
        return None

    credits = best.get('artist-credit') or []
    mb_artist = credits[0].get('name') if credits and isinstance(credits[0], dict) else (artist or '')
    releases = best.get('releases') or []
    # Prefer official Album releases over singles/compilations
    chosen_rel = None
    for rel in releases:
        rg = rel.get('release-group') or {}
        if rel.get('status') == 'Official' and rg.get('primary-type') == 'Album':
            chosen_rel = rel
            break
    if not chosen_rel and releases:
        chosen_rel = releases[0]

    mb_album = chosen_rel.get('title', '') if chosen_rel else ''
    mb_date = (chosen_rel.get('date') or '')[:4] if chosen_rel else ''
    if not mb_album:
        return None
    return {
        'title': best.get('title') or title,
        'artist': mb_artist,
        'album': mb_album,
        'album_artist': mb_artist or 'Various Artists',
        'composer': '',
        'date': mb_date,
    }


def resolve_music_metadata(info, filepath=None, use_musicbrainz=True):
    """Resolve audio metadata via (1) yt-dlp structured fields, (2) MusicBrainz, (3) regex fallback."""
    raw_title = (info or {}).get('title') or (os.path.splitext(os.path.basename(filepath))[0] if filepath else '')
    raw_uploader = (info or {}).get('artist') or (info or {}).get('channel') or (info or {}).get('uploader')
    uploader = TOPIC_SUFFIX_RE.sub('', str(raw_uploader or '')).strip()
    playlist_title = (info or {}).get('playlist_title')
    playlist_index = (info or {}).get('playlist_index')
    track_str = f"{int(playlist_index):02d}" if isinstance(playlist_index, int) and playlist_index > 0 else ''
    yt_genre = (info or {}).get('genre') or (((info or {}).get('categories') or [None])[0] if isinstance((info or {}).get('categories'), list) else '') or ''
    if isinstance(yt_genre, list):
        yt_genre = str(yt_genre[0]) if yt_genre else ''
    yt_genre = str(yt_genre).strip()
    yt_url = str((info or {}).get('webpage_url') or '').strip()

    def _enrich(m, fallback_genre=''):
        if not m.get('genre'):
            m['genre'] = yt_genre or fallback_genre
        if not m.get('comment') and yt_url:
            m['comment'] = yt_url
        return m

    # Tier 1: yt-dlp structured music fields (e.g. YouTube Music)
    if (info or {}).get('track') and (info or {}).get('album'):
        clean_t = NOISE_SUFFIX_RE.sub(' ', str(info['track'])).strip()
        art = str((info or {}).get('artist') or uploader or '').strip()
        alb = clean_album_title(str(info['album']), artist_hint=art)
        return _enrich({
            'title': clean_t,
            'artist': art,
            'album': alb,
            'album_artist': art or 'Various Artists',
            'composer': '',
            'track': track_str,
        }), 'yt_dlp'

    fallback = parse_music_metadata(raw_title, uploader=uploader, playlist_title=playlist_title, playlist_index=playlist_index)
    fb_genre = 'Acoustic Cover' if fallback.get('album') == 'Cover Song' else ('Soundtrack' if fallback.get('album') in ('The Stormlight Archive', 'Mistborn', 'Tress of the Emerald Sea', 'Cosmere') else '')
    # Tier 2: MusicBrainz lookup (skip obvious covers / fan-made Cosmere OSTs)
    if use_musicbrainz and fallback.get('album') not in ('Cover Song',):
        mb = lookup_musicbrainz_metadata(fallback.get('title'), artist=fallback.get('artist'))
        if mb:
            if track_str and not mb.get('track'):
                mb['track'] = track_str
            return _enrich(mb, fb_genre), 'musicbrainz'

    return _enrich(fallback, fb_genre), 'regex'


def _load_metadata_review(review_path=None):
    path = review_path or METADATA_REVIEW_JSON
    if not os.path.exists(path):
        return []
    try:
        with open(path, 'r', encoding='utf-8') as f:
            data = json.load(f)
            return data if isinstance(data, list) else []
    except Exception:
        return []


def _save_metadata_review(items, review_path=None):
    path = review_path or METADATA_REVIEW_JSON
    os.makedirs(os.path.dirname(path), exist_ok=True)
    tmp = f"{path}.tmp"
    with open(tmp, 'w', encoding='utf-8') as f:
        json.dump(items, f, indent=2, ensure_ascii=False)
    os.replace(tmp, path)


def _record_metadata_review(filepath, info, meta, reason="musicbrainz_not_found", review_path=None):
    items = _load_metadata_review(review_path)
    norm_fp = os.path.normpath(filepath)
    entry = {
        'file': norm_fp,
        'title': meta.get('title', ''),
        'artist': meta.get('artist', ''),
        'album': meta.get('album', ''),
        'album_artist': meta.get('album_artist', ''),
        'composer': meta.get('composer', ''),
        'raw_title': (info or {}).get('title', ''),
        'yt_url': (info or {}).get('webpage_url', ''),
        'reason': reason,
        'added_at': datetime.now(timezone.utc).isoformat(),
    }
    items = [it for it in items if os.path.normpath(it.get('file', '')) != norm_fp]
    items.append(entry)
    _save_metadata_review(items, review_path)


_SUB_TS_RE = re.compile(
    r'(?:(?P<h>\d+):)?(?P<m>\d{1,2}):(?P<s>\d{1,2})[.,](?P<ms>\d{1,3})\s*-->'
)
_SUB_TAG_RE = re.compile(r'<[^>]+>')


def convert_subtitles_to_lrc(sub_path):
    """Convert a .vtt or .srt subtitle file into deduplicated [mm:ss.xx] LRC lines."""
    if not sub_path or not os.path.exists(sub_path):
        return ''
    try:
        with open(sub_path, 'r', encoding='utf-8', errors='replace') as f:
            lines = f.read().splitlines()
    except Exception:
        return ''

    out = []
    cur_ts = None
    buf = []
    last_text = ''

    def flush():
        nonlocal last_text
        if cur_ts and buf:
            text = _SUB_TAG_RE.sub('', ' '.join(buf)).strip()
            text = re.sub(r'\s+', ' ', text)
            if text and text != last_text:
                out.append(f"[{cur_ts}] {text}")
                last_text = text
        buf.clear()

    for line in lines:
        s = line.strip()
        if not s or s.upper().startswith('WEBVTT') or s.startswith('Kind:') or s.startswith('Language:') or s.isdigit():
            if not s:
                flush()
                cur_ts = None
            continue
        m = _SUB_TS_RE.search(s)
        if m:
            flush()
            h = int(m.group('h') or 0)
            mins = h * 60 + int(m.group('m'))
            secs = int(m.group('s'))
            cs = int(m.group('ms')[:2].ljust(2, '0'))
            cur_ts = f"{mins:02d}:{secs:02d}.{cs:02d}"
        elif cur_ts is not None:
            buf.append(s)
    flush()
    return '\n'.join(out)


def _find_subtitle_sidecars(filepath, info=None):
    """Return ordered list of subtitle files: manual/official first, then auto-generated."""
    if not filepath:
        return []
    base = os.path.splitext(filepath)[0]
    found = []
    auto_subs = set((info or {}).get('automatic_captions') or {})
    req_subs = (info or {}).get('requested_subtitles') or {}
    for lang, sub_meta in req_subs.items():
        fp = sub_meta.get('filepath')
        if fp and os.path.exists(fp):
            is_auto = lang in auto_subs and not ((info or {}).get('subtitles') or {}).get(lang)
            found.append((1 if is_auto else 0, fp))
    # Fallback glob next to audio file
    parent = os.path.dirname(filepath) or '.'
    stem = os.path.basename(base)
    if os.path.isdir(parent):
        for fn in sorted(os.listdir(parent)):
            if fn.startswith(stem + '.') and fn.lower().endswith(('.vtt', '.srt')):
                full = os.path.join(parent, fn)
                if not any(p == full for _, p in found):
                    found.append((1, full))
    found.sort(key=lambda x: x[0])
    return [p for _, p in found]


def fetch_and_save_lyrics(filepath, meta, lyrics_dir=MPD_LYRICS_DIR, audio_root=AUDIO_DIR, duration=None, info=None, timeout=5):
    """Fetch .lrc lyrics: (1) lrclib synced if duration within 2s, (2) YT official subs, (3) YT auto subs, (4) lrclib plain."""
    if not filepath or not lyrics_dir or not os.path.isdir(lyrics_dir):
        return None
    title = (meta or {}).get('title') or ''
    artist = (meta or {}).get('artist') or ''
    sidecars = _find_subtitle_sidecars(filepath, info=info)

    try:
        rel = os.path.relpath(os.path.splitext(filepath)[0], audio_root)
        if not rel.startswith('..'):
            rel_lrc = os.path.join('Yt-Music', f"{rel}.lrc")
        else:
            mpd_music_root = expand_path('~/Documents/Personal/mpd/music')
            mpd_rel = os.path.relpath(os.path.splitext(filepath)[0], mpd_music_root)
            rel_lrc = f"{mpd_rel}.lrc" if not mpd_rel.startswith('..') else f"{os.path.splitext(os.path.basename(filepath))[0]}.lrc"
    except ValueError:
        rel_lrc = f"{os.path.splitext(os.path.basename(filepath))[0]}.lrc"
    out_path = os.path.join(lyrics_dir, rel_lrc)

    def _cleanup_subs():
        for sp in sidecars:
            if os.path.exists(sp):
                try: os.remove(sp)
                except Exception: pass

    if os.path.exists(out_path):
        _cleanup_subs()
        return out_path

    data = {}
    q_title, q_artist = title, artist
    if q_artist == 'Cover Song':
        cm = re.match(r'^(?P<t>.+?)\s*\((?P<orig>[^)]+)\)\s*$', title)
        if cm:
            q_title, q_artist = cm.group('t').strip(), cm.group('orig').strip()

    if q_title and q_artist not in ('', 'Various Artists', 'Cover Song'):
        url = f"https://lrclib.net/api/get?artist_name={quote(q_artist)}&track_name={quote(q_title)}"
        if meta.get('album') and meta['album'] not in ('Singles', 'Cover Song', 'Mashup'):
            url += f"&album_name={quote(meta['album'])}"
        req = urllib.request.Request(url, headers={'User-Agent': MUSICBRAINZ_USER_AGENT, 'Accept': 'application/json'})
        try:
            with urllib.request.urlopen(req, timeout=timeout) as resp:
                data = json.loads(resp.read().decode('utf-8'))
        except Exception:
            data = {}
        # Fallback to lrclib fuzzy search when exact /api/get misses
        if not data:
            s_url = f"https://lrclib.net/api/search?q={quote(f'{q_artist} {q_title}')}"
            s_req = urllib.request.Request(s_url, headers={'User-Agent': MUSICBRAINZ_USER_AGENT, 'Accept': 'application/json'})
            try:
                with urllib.request.urlopen(s_req, timeout=timeout) as resp:
                    results = json.loads(resp.read().decode('utf-8'))
                if isinstance(results, list) and results:
                    if duration is not None:
                        matched = [r for r in results if r.get('duration') is not None and abs(float(r['duration']) - float(duration)) <= 2.0]
                        data = matched[0] if matched else results[0]
                    else:
                        data = results[0]
            except Exception:
                data = {}

    lrc_text = ''
    synced = (data.get('syncedLyrics') or '').strip()
    mb_dur = data.get('duration')
    dur_ok = (duration is None or mb_dur is None or abs(float(mb_dur) - float(duration)) <= 2.0)

    # Tier 1: lrclib synced lyrics when duration matches within 2s
    if synced and dur_ok:
        lrc_text = synced
    else:
        # Tier 2 & 3: YT official subtitles, then YT auto-generated subtitles
        for sp in sidecars:
            converted = convert_subtitles_to_lrc(sp)
            if converted.strip():
                lrc_text = converted
                break
        # Tier 4: lrclib plain lyrics fallback
        if not lrc_text:
            lrc_text = (data.get('plainLyrics') or '').strip()

    _cleanup_subs()
    if not lrc_text.strip():
        return None
    os.makedirs(os.path.dirname(out_path), exist_ok=True)
    with open(out_path, 'w', encoding='utf-8') as f:
        f.write(lrc_text.strip() + '\n')
    return out_path


def _apply_replaygain(filepath):
    """Apply ReplayGain 2.0 tags via rsgain if installed (non-fatal)."""
    if filepath and os.path.exists(filepath) and shutil.which('rsgain'):
        try:
            subprocess.run(['rsgain', 'custom', '-s', 'i', filepath], check=False, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        except Exception:
            pass


def find_duplicate_audio_entry(raw_title, history_entries):
    """Return an existing audio history entry if a normalized title already exists on disk."""
    if not raw_title or not history_entries:
        return None
    norm_new = re.sub(r'[^a-z0-9]+', '', parse_music_metadata(raw_title).get('title', '').lower())
    if len(norm_new) < 4:
        return None
    for entry in history_entries.values():
        if entry.get('media_kind') != 'audio':
            continue
        pf = entry.get('primary_file')
        if not pf or not os.path.exists(pf):
            continue
        norm_old = re.sub(r'[^a-z0-9]+', '', parse_music_metadata(entry.get('title', '')).get('title', '').lower())
        if norm_old == norm_new:
            return entry
    return None


def _refresh_genre_playlists():
    """Regenerate genre/Cosmere .m3u playlists via generate_playlists.py if present."""
    script_file = os.path.join(os.path.dirname(os.path.abspath(__file__)), 'generate_playlists.py')
    if os.path.isfile(script_file):
        try:
            subprocess.run([sys.executable, script_file], check=False, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        except Exception:
            pass


def confirm_downloaded_metadata(tagged_items, input_fn=input, web=False):
    """Display resolved tags for downloaded tracks and offer [y] Accept or [e] Edit in nvim."""
    if not tagged_items:
        return True
    print("\n[*] Metadata summary for downloaded audio:")
    for idx, (fpath, meta, source) in enumerate(tagged_items, 1):
        print(
            f"  {idx:02d}. {os.path.basename(fpath)} [{source}]\n"
            f"      Title={meta.get('title', '')!r} | Artist={meta.get('artist', '')!r} | "
            f"Album={meta.get('album', '')!r} | Genre={meta.get('genre', '')!r}"
            + (f" | Cover={meta['composer']!r}" if meta.get('composer') else "")
        )
    prompt = "\nAccept metadata? [Y/e (edit in nvim)] > "
    if web:
        prompt = "\nAccept metadata? [y] Accept / [e] Edit later in the GUI > "
    choice = input_fn(prompt).strip().lower()
    if choice == 'e' and not web:
        editor_script = os.path.join(os.path.dirname(os.path.abspath(__file__)), 'edit_metadata.sh')
        if os.path.isfile(editor_script):
            subprocess.run([editor_script] + [fp for fp, _, _ in tagged_items])
    return True


def _apply_standard_audio_tags(filepath, info, use_musicbrainz=True, review_path=None):
    """Normalize audio tags, apply ReplayGain, fetch .lrc lyrics, and queue unresolved tracks."""
    if not filepath or not os.path.exists(filepath) or not check_ffmpeg_available():
        return None
    meta, source = resolve_music_metadata(info, filepath=filepath, use_musicbrainz=use_musicbrainz)
    ok = _write_audio_tags(filepath, meta)
    _apply_replaygain(filepath)
    fetch_and_save_lyrics(filepath, meta, duration=(info or {}).get('duration'), info=info)
    if use_musicbrainz and source == 'regex':
        _record_metadata_review(filepath, info, meta, reason="musicbrainz_no_match", review_path=review_path)
    return (meta, source) if ok else None


def review_metadata(review_path=None, input_fn=input, dry_run=False, cancel_event=None):
    """Re-run MusicBrainz lookups on pending metadata_review.json entries and prompt for remaining failures."""
    items = _load_metadata_review(review_path)
    if not items:
        print("[*] No tracks pending metadata review.")
        return True

    remaining = []
    updated_any = False
    still_failed = []

    print(f"[*] Re-checking {len(items)} track(s) against MusicBrainz...")
    for item_index, item in enumerate(items):
        if cancel_event and cancel_event.is_set():
            still_failed.extend(items[item_index:])
            break
        fpath = item.get('file', '')
        if not fpath or not os.path.exists(fpath):
            continue
        mb = lookup_musicbrainz_metadata(item.get('title'), artist=item.get('artist'))
        if mb:
            if dry_run:
                print(f"[dry-run] Would update {os.path.basename(fpath)}: {mb['artist']} - {mb['title']} [{mb['album']}]")
                still_failed.append(item)
                continue
            backup = create_timestamped_backup(fpath, operation='review-metadata')
            if _write_audio_tags(fpath, mb):
                print(f"  [✓] Resolved: {os.path.basename(fpath)} -> {mb['artist']} - {mb['title']} [{mb['album']}]")
                updated_any = True
                continue
            if backup:
                shutil.copy2(backup, fpath)
        still_failed.append(item)

    if dry_run:
        for item in still_failed:
            print(f"[dry-run] Unresolved and would remain in review queue: {os.path.basename(item.get('file') or '')}")
        print(f"[dry-run] Review preview complete. Would keep {len(still_failed)} unresolved item(s).")
        return True

    for idx, item in enumerate(still_failed):
        if cancel_event and cancel_event.is_set():
            remaining.extend(still_failed[idx:])
            break
        fpath = item.get('file', '')
        print(f"\n[{idx + 1}/{len(still_failed)}] Unresolved: {os.path.basename(fpath)}")
        print(f"  Title:  {item.get('title') or ''}")
        print(f"  Artist: {item.get('artist') or ''}")
        print(f"  Album:  {item.get('album') or ''}")
        if item.get('yt_url'):
            print(f"  YT URL: {item['yt_url']}")
        choice = input_fn("  Action: [m] Manual entry, [k] Keep in list, [d] Dismiss, [q] Quit > ").strip().lower()
        if choice == 'q':
            remaining.extend(still_failed[idx:])
            break
        if choice == 'd':
            print("  [-] Dismissed from review list.")
            continue
        if choice == 'm':
            new_title = input_fn(f"  Title [{item.get('title', '')}]: ").strip() or item.get('title', '')
            new_artist = input_fn(f"  Artist [{item.get('artist', '')}]: ").strip() or item.get('artist', '')
            new_album = input_fn(f"  Album [{item.get('album', '')}]: ").strip() or item.get('album', '')
            default_aa = item.get('album_artist') or ('Various Artists' if new_album in ('Singles', 'Cover Song') else new_artist)
            new_aa = input_fn(f"  Album Artist [{default_aa}]: ").strip() or default_aa
            new_comp = input_fn(f"  Composer [{item.get('composer', '')}]: ").strip() or item.get('composer', '')
            if cancel_event and cancel_event.is_set():
                remaining.extend(still_failed[idx:])
                break
            meta = {
                'title': new_title,
                'artist': new_artist,
                'album': new_album,
                'album_artist': new_aa,
                'composer': new_comp,
            }
            backup = create_timestamped_backup(fpath, operation='review-metadata')
            if not backup:
                print("  [!] Could not create a backup; keeping the item in the review list.")
                remaining.append(item)
                continue
            if _write_audio_tags(fpath, meta):
                print("  [✓] Updated tags and removed from review list.")
                print(f"  Backup retained: {backup}")
                updated_any = True
                continue
            shutil.copy2(backup, fpath)
            print("  [!] Failed to write tags; keeping in list.")
        remaining.append(item)

    review_file = review_path or METADATA_REVIEW_JSON
    if remaining != items and os.path.isfile(review_file):
        create_timestamped_backup(review_file, operation='review-metadata')
    _save_metadata_review(remaining, review_path)
    if updated_any:
        _refresh_mpd_database()
    print(f"\n[*] Review complete. Remaining in queue: {len(remaining)}")
    if updated_any:
        send_alert_notification(f'pyytdl Metadata Reviewed: remaining={len(remaining)}')
    return True


def _write_mpd_playlist(playlist_title, file_paths, audio_root=AUDIO_DIR, playlist_dir=MPD_PLAYLIST_DIR):
    """Write an .m3u playlist for MPD/rmpc when tracks are downloaded into a playlist."""
    if not playlist_title or not file_paths or not playlist_dir or not os.path.isdir(playlist_dir):
        return None
    safe_name = sanitize_filename(playlist_title)
    m3u_path = os.path.join(playlist_dir, f"{safe_name}.m3u")
    lines = []
    for fpath in file_paths:
        if not fpath:
            continue
        try:
            rel = os.path.relpath(fpath, audio_root)
            lines.append(os.path.join("Yt-Music", rel) if not rel.startswith("..") else fpath)
        except ValueError:
            lines.append(fpath)
    if not lines:
        return None
    with open(m3u_path, "w", encoding="utf-8") as f:
        f.write("\n".join(lines) + "\n")
    return m3u_path


def send_alert_notification(message):
    if os.environ.get('YTDL_NO_ALERTS') == '1':
        return False
    functions_sh = os.path.expanduser('~/.config/shell/functions.sh')
    if not os.path.exists(functions_sh):
        return False
    try:
        subprocess.run(
            ['zsh', '-c', 'source "$1" >/dev/null 2>&1 && alert "$2"', '_', functions_sh, str(message)],
            check=False,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
            timeout=10,
        )
        return True
    except Exception:
        return False


def _refresh_mpd_database():
    """Trigger an MPD database update via rmpc if installed (non-fatal)."""
    if shutil.which("rmpc"):
        try:
            subprocess.run(["rmpc", "update"], check=False, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        except Exception:
            pass


def download_youtube(url, media_type, options=None):
    """Download media, then update history, tags, playlists, lyrics, and alerts.

    `options` can override quality, codec, output directory, PO token, metadata
    lookup, verbosity, and compact audio/cover settings.
    """
    if not check_ffmpeg_available():
        print("[!] Error: ffmpeg is not installed or not found in PATH.", file=sys.stderr)
        print("[!] Install it with 'brew install ffmpeg' to enable audio/video conversion.", file=sys.stderr)
        return False

    custom_dir = (options or {}).get('output_dir')
    path_video = resolve_output_dir('video', custom_dir)
    path_audio = resolve_output_dir('audio', custom_dir)
    os.makedirs(path_video, exist_ok=True)
    os.makedirs(path_audio, exist_ok=True)

    archive_json = ARCHIVE_JSON
    history = load_archive(archive_json)
    history_entries = history['entries']
    media_kind = 'audio' if media_type in [MEDIA_TYPE_AUDIO, MEDIA_TYPE_PLAYLIST_AUDIO, MEDIA_TYPE_CHANNEL_AUDIO, "2", "4", "6"] else 'video'
    verbosity = (options or {}).get('verbosity', VERBOSITY_NORMAL)
    force_redownload = bool((options or {}).get('force_redownload'))

    def progress_hook(d):
        cancel_event = (options or {}).get('cancel_event')
        if cancel_event and cancel_event.is_set():
            raise InterruptedError('Download cancelled from the web GUI.')
        status = d.get('status')
        if status == 'downloading':
            title = (d.get('info_dict') or {}).get('title', '')
            downloaded = d.get('downloaded_bytes') or 0
            total = d.get('total_bytes') or d.get('total_bytes_estimate') or 0
            speed = d.get('speed') or 0
            eta = d.get('eta') or 0
            pct = min(downloaded / total * 100, 100) if total else None
            update_progress_state('downloading', title=title, downloaded=downloaded,
                                  total=total, speed=speed, eta=eta, percent=pct)
            if verbosity == VERBOSITY_QUIET:
                return
            title_part = f" {title[:40]}" if title else ''
            if total:
                filled = int(pct / 5)   # 20-char bar
                bar = '█' * filled + '░' * (20 - filled)
                speed_str = f"{speed/1024/1024:.1f}MB/s" if speed >= 1024*1024 else (f"{speed/1024:.0f}KB/s" if speed else "?")
                eta_str = f"{eta//60}m{eta%60:02d}s" if eta >= 60 else (f"{eta}s" if eta else "?")
                print(f"\r  [{bar}] {pct:5.1f}%  {speed_str}  ETA {eta_str}{title_part}   ", end='', flush=True)
            else:
                mb = downloaded / 1024 / 1024
                print(f"\r  Downloading{title_part}… {mb:.1f}MB   ", end='', flush=True)
        elif status == 'finished':
            title = (d.get('info_dict') or {}).get('title', '')
            update_progress_state('processing', title=title, downloaded=0, total=0,
                                  speed=0, eta=None, percent=None)
            if verbosity == VERBOSITY_QUIET:
                return
            # Clear the progress line; cleanup_hook will print the final message
            print(f"\r  {' ' * 70}\r", end='', flush=True)
        elif status == 'error':
            print()  # newline after interrupted progress

    playlist_tracks = []
    playlist_title_ref = [None]
    tagged_items = []
    use_musicbrainz = not bool((options or {}).get('no_musicbrainz', False))
    tag_queue = queue.Queue() if media_kind == 'audio' else None

    if media_type == MEDIA_TYPE_AUDIO and sys.stdin.isatty() and not (options or {}).get('no_confirm_metadata'):
        try:
            with yt_dlp.YoutubeDL({'quiet': True, 'no_warnings': True, 'skip_download': True}) as probe_ydl:
                probe_info = probe_ydl.extract_info(url, download=False) or {}
            dup = find_duplicate_audio_entry(probe_info.get('title'), history_entries)
            if dup:
                ans = input(f"[!] Possible duplicate on disk: {dup.get('primary_file')}\n    Continue anyway? [y/N] > ").strip().lower()
                if ans not in ('y', 'yes'):
                    return False
        except Exception:
            pass

    def _tag_worker():
        while True:
            item = tag_queue.get()
            if item is None:
                tag_queue.task_done()
                break
            fpath, item_info = item
            try:
                res = _apply_standard_audio_tags(fpath, item_info, use_musicbrainz=use_musicbrainz)
                if res:
                    tagged_items.append((fpath, res[0], res[1]))
            finally:
                tag_queue.task_done()

    tag_thread = None
    if tag_queue is not None:
        tag_thread = threading.Thread(target=_tag_worker, daemon=True)
        tag_thread.start()

    def cleanup_hook(d):
        if d['status'] == 'finished':
            # Update JSON history once finished
            info = d.get('info_dict', {})
            video_id = info.get('id')
            if video_id:
                existing = _normalize_entry(video_id, history_entries.get(video_id, {}))
                inferred_files = infer_output_files(info)
                merged_files = sorted(set(existing.get('files', []) + inferred_files))
                primary_file = info.get('filepath') or info.get('_filename') or existing.get('primary_file')
                if isinstance(primary_file, str):
                    primary_file = expand_path(primary_file)
                if not is_media_path(primary_file):
                    primary_file = None
                if not primary_file and merged_files:
                    primary_file = merged_files[0]
                if not merged_files and not primary_file:
                    return
                history_entries[video_id] = {
                    'video_id': str(video_id),
                    'title': info.get('title') or existing.get('title'),
                    'files': merged_files,
                    'primary_file': primary_file,
                    'media_kind': media_kind,
                    'extractor': info.get('extractor_key') or existing.get('extractor'),
                    'uploaded_at': info.get('upload_date') or existing.get('uploaded_at'),
                    'downloaded_at': datetime.now(timezone.utc).isoformat(),
                    'webpage_url': info.get('webpage_url') or existing.get('webpage_url'),
                }
                save_archive(archive_json, history)
                if media_type == MEDIA_TYPE_PLAYLIST_AUDIO and primary_file:
                    if info.get('playlist_title') and not playlist_title_ref[0]:
                        playlist_title_ref[0] = info.get('playlist_title')
                    if primary_file not in playlist_tracks:
                        playlist_tracks.append(primary_file)

            if d.get('postprocessor') == 'EmbedThumbnail':
                filename = info.get('filepath') or info.get('_filename')
                if filename:
                    if tag_queue is not None:
                        tag_queue.put((filename, dict(info)))
                    base = os.path.splitext(filename)[0]
                    for ext in ['.info.json', '.jpg', '.webp', '.png', '.jpeg', '.description']:
                        f_path = base + ext
                        if os.path.exists(f_path):
                            try: os.remove(f_path)
                            except: pass

    ydl_opts = {
        # For single-item downloads, fail loudly instead of silently keeping partial outputs.
        # For playlists and channels, continue with remaining entries.
        'ignoreerrors': media_type in [MEDIA_TYPE_PLAYLIST_VIDEO, MEDIA_TYPE_PLAYLIST_AUDIO, MEDIA_TYPE_CHANNEL_VIDEO, MEDIA_TYPE_CHANNEL_AUDIO, "3", "4", "5", "6"],
        'writethumbnail': True,
        'overwrites': force_redownload,
        # We still use the internal archive for speed, but our JSON will store the readable details
        'download_archive': None if force_redownload else get_download_archive_path(media_kind),
        'ignoreconfig': True,
        'user_agent': 'Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36',
        'referer': 'https://www.google.com/',
        'extractor_args': {'youtube': {'player_client': ['mweb', 'android', 'ios', 'web']}},
        'postprocessor_hooks': [cleanup_hook],
        'progress_hooks': [progress_hook],
        'nocheckcertificate': True,
        # For audio downloads, fetch YT subtitles (official/auto) as fallback for .lrc lyrics
        'writesubtitles': media_kind == 'video',
        'writeautomaticsub': media_kind == 'video',
        'subtitleslangs': ['en'],
        'subtitlesformat': 'srt/vtt/best',
        'postprocessors': [
            {'key': 'FFmpegMetadata', 'add_metadata': True},
            {'key': 'EmbedThumbnail', 'already_have_thumbnail': False},
        ],
        'retries': 10,
        'fragment_retries': 10,
    }
    if verbosity == VERBOSITY_QUIET:
        ydl_opts.update({'quiet': True, 'no_warnings': True})
    elif verbosity >= VERBOSITY_VERBOSE:
        ydl_opts.update({'verbose': True})
    po_token_arg = normalize_po_token((options or {}).get('po_token'))
    if po_token_arg:
        token_client = po_token_arg.split('.', 1)[0]
        ydl_opts['extractor_args']['youtube']['player_client'] = [token_client, 'web'] if token_client != 'web' else ['web']
        ydl_opts['extractor_args']['youtube']['po_token'] = [po_token_arg]

    # Determine format based on media_type and optional quality flag
    if media_type in [MEDIA_TYPE_VIDEO, MEDIA_TYPE_PLAYLIST_VIDEO]:
        # Video download
        quality = normalize_quality_choice((options or {}).get('quality')) or '1080p'
        fmt = build_video_format_selector(quality)
        video_template = os.path.join(
            path_video,
            '%(playlist_title)s/%(playlist_index)03d - %(title)s.%(ext)s' if media_type == MEDIA_TYPE_PLAYLIST_VIDEO else '%(title)s.%(ext)s'
        )
        subtitle_template = '%(playlist_title)s/Subtitles/%(playlist_index)03d - %(title)s.%(language)s.%(ext)s' if media_type == MEDIA_TYPE_PLAYLIST_VIDEO else '%(title)s.%(language)s.%(ext)s'
        subtitle_root = path_video if media_type == MEDIA_TYPE_PLAYLIST_VIDEO else os.path.join(path_video, 'Subtitles')
        ydl_opts.update({
            'format': fmt,
            'outtmpl': {'default': video_template, 'subtitle': subtitle_template},
            'paths': {'subtitle': subtitle_root},
            'merge_output_format': 'mp4',
            'noplaylist': media_type == MEDIA_TYPE_VIDEO,
        })
    elif media_type == MEDIA_TYPE_CHANNEL_VIDEO:
        # Channel/user video download — group by channel name
        quality = normalize_quality_choice((options or {}).get('quality')) or '1080p'
        fmt = build_video_format_selector(quality)
        ydl_opts.update({
            'format': fmt,
            'outtmpl': {
                'default': os.path.join(path_video, '%(channel)s/%(title)s.%(ext)s'),
                'subtitle': '%(channel)s/Subtitles/%(title)s.%(language)s.%(ext)s',
            },
            'paths': {'subtitle': path_video},
            'merge_output_format': 'mp4',
            'noplaylist': False,
        })
    elif media_type in [MEDIA_TYPE_AUDIO, MEDIA_TYPE_PLAYLIST_AUDIO, MEDIA_TYPE_CHANNEL_AUDIO]:
        compact_mode = bool((options or {}).get('compact', True))
        audio_quality = normalize_audio_quality_choice((options or {}).get('quality'))
        audio_codec = (options or {}).get('codec') or ('opus' if compact_mode else 'mp3')
        if compact_mode and not (options or {}).get('quality'):
            audio_quality = '128'
        if audio_codec not in AUDIO_CODECS:
            audio_codec = 'opus' if compact_mode else 'mp3'
        cover_filter = "scale=600:600:force_original_aspect_ratio=decrease,pad=600:600:(ow-iw)/2:(oh-ih)/2:black" if compact_mode else "pad=max(iw\\,ih):max(iw\\,ih):(ow-iw)/2:(oh-ih)/2:black"
        if media_type == MEDIA_TYPE_CHANNEL_AUDIO:
            outtmpl = os.path.join(path_audio, '%(channel)s/%(title)s.%(ext)s')
            noplaylist = False
        else:
            outtmpl = os.path.join(
                path_audio,
                '%(playlist_title)s/%(playlist_index)03d - %(title)s.%(ext)s' if media_type == MEDIA_TYPE_PLAYLIST_AUDIO else '%(title)s.%(ext)s'
            )
            noplaylist = (media_type == MEDIA_TYPE_AUDIO)
        ydl_opts.update({
            'format': 'bestaudio/best',
            'outtmpl': outtmpl,
            'noplaylist': noplaylist,
            # Square-crop 16:9 YouTube thumbnails so rmpc's AlbumArt pane renders 1:1 covers cleanly.
            'postprocessor_args': {
                'EmbedThumbnail+ffmpeg_o': ['-vf', cover_filter],
            },
        })
        ydl_opts['postprocessors'].insert(0, {
            'key': 'FFmpegExtractAudio',
            'preferredcodec': audio_codec,
            'preferredquality': audio_quality,
        })
        # Populate album/track/album_artist tags for rmpc's Albums and Album Artists tabs.
        ydl_opts['postprocessors'].append({
            'key': 'MetadataParser',
            'when': 'pre_process',
            'actions': [
                (yt_dlp.postprocessor.metadataparser.MetadataParserPP.Actions.INTERPRET, 'playlist_title', '%(album)s'),
                (yt_dlp.postprocessor.metadataparser.MetadataParserPP.Actions.INTERPRET, 'playlist_index', '%(track_number)s'),
                (yt_dlp.postprocessor.metadataparser.MetadataParserPP.Actions.INTERPRET, 'channel', '%(album_artist)s'),
            ],
        })

    try:
        with yt_dlp.YoutubeDL(ydl_opts) as ydl:
            ydl.download([url])
        if tag_queue is not None and tag_thread is not None:
            tag_queue.put(None)
            tag_thread.join()
        web_prompt = bool((options or {}).get('web_prompt'))
        if tagged_items and (sys.stdin.isatty() or web_prompt) and not (options or {}).get('no_confirm_metadata') and verbosity >= VERBOSITY_NORMAL:
            confirm_downloaded_metadata(tagged_items, input_fn=gui_prompt_input if web_prompt else input, web=web_prompt)
        if media_type == MEDIA_TYPE_PLAYLIST_AUDIO and not custom_dir:
            _write_mpd_playlist(playlist_title_ref[0], playlist_tracks, audio_root=path_audio)
        if media_kind == 'audio':
            if not custom_dir:
                _refresh_genre_playlists()
            _refresh_mpd_database()
        if verbosity >= VERBOSITY_NORMAL:
            print('\n[*] Download sequence completed.')
        tracks_done = playlist_tracks or []
        if len(tracks_done) == 1:
            summary = f"Downloaded: {os.path.basename(tracks_done[0])}"
        elif len(tracks_done) > 1:
            summary = f"Downloaded {len(tracks_done)} {media_kind} file(s)"
        elif tagged_items:
            summary = f"Downloaded {len(tagged_items)} audio track(s)"
        else:
            summary = f"Finished {media_kind} download"
        send_alert_notification(f'pyytdl: {summary}')
        return True
    except Exception as e:
        if tag_queue is not None and tag_thread is not None:
            tag_queue.put(None)
            tag_thread.join(timeout=2)
        print(f"\n[!] Error: {e}", file=sys.stderr)
        send_alert_notification(f'pyytdl Download Failed: {e}')
        return False

GLOBAL_DOWNLOAD_STATE = {
    'status': 'idle',
    'message': 'Ready',
    'operation': None,
    'title': None,
    'percent': None,
    'downloaded_bytes': 0,
    'total_bytes': 0,
    'speed': None,
    'eta': None,
    'output': '',
    'started_at': None,
    'items_completed': None,
    'items_total': None,
    'can_cancel': False,
    'cancel_requested': False,
    'prompt': None,
}
GLOBAL_DOWNLOAD_LOCK = threading.Lock()
WEB_CANCEL_EVENT = threading.Event()
WEB_PROCESS_LOCK = threading.Lock()
WEB_ACTIVE_PROCESS = None
GUI_TASK_HISTORY = []
GUI_TASK_HISTORY_LOCK = threading.Lock()
GUI_TASK_HISTORY_LIMIT = 40
GUI_PROMPT_LOCK = threading.Lock()
GUI_PENDING_PROMPTS = {}


class WebLiveOutput:
    """Capture task output while exposing its recent tail to the polling GUI."""
    def __init__(self, limit=30000):
        self.limit = limit
        self.contents = ''

    def write(self, value):
        self.contents = (self.contents + value)[-self.limit:]
        count = len(value)
        current = self.contents
        GLOBAL_DOWNLOAD_STATE['output'] = current[-30000:]
        lines = [line.strip() for line in value.replace('\r', '\n').splitlines() if line.strip()]
        if lines and GLOBAL_DOWNLOAD_STATE.get('status') == 'downloading':
            line = lines[-1]
            GLOBAL_DOWNLOAD_STATE['message'] = line[:500]
            GLOBAL_DOWNLOAD_STATE['phase'] = 'processing'
            item_match = re.search(r'\b(\d+)\s*/\s*(\d+)\b', line)
            if item_match:
                GLOBAL_DOWNLOAD_STATE['items_completed'] = int(item_match.group(1))
                GLOBAL_DOWNLOAD_STATE['items_total'] = int(item_match.group(2))
            percent_match = re.search(r'\b(\d{1,3}(?:\.\d+)?)\s*%', line)
            if percent_match:
                GLOBAL_DOWNLOAD_STATE['percent'] = min(100.0, float(percent_match.group(1)))
        return count

    def getvalue(self):
        return self.contents

    def flush(self):
        return None

    def isatty(self):
        return False


def run_gui_subprocess(command, timeout, input_data=None):
    """Stream a maintenance child process into the GUI output and support cancellation."""
    global WEB_ACTIVE_PROCESS
    env = os.environ.copy()
    env['PYTHONUNBUFFERED'] = '1'
    start = time.monotonic()
    output_queue = queue.Queue()
    output_done = object()
    proc = subprocess.Popen(
        command, stdin=subprocess.PIPE if input_data is not None else subprocess.DEVNULL,
        stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, bufsize=1,
        env=env, start_new_session=(os.name == 'posix'),
    )
    with WEB_PROCESS_LOCK:
        WEB_ACTIVE_PROCESS = proc
    try:
        if WEB_CANCEL_EVENT.is_set():
            terminate_web_process(proc)
        if input_data is not None and proc.stdin and not WEB_CANCEL_EVENT.is_set():
            proc.stdin.write(input_data)
            proc.stdin.close()
        elif proc.stdin:
            proc.stdin.close()
        def read_output():
            try:
                for line in iter(proc.stdout.readline, ''):
                    output_queue.put(line)
            finally:
                output_queue.put(output_done)
        reader = threading.Thread(target=read_output, daemon=True)
        reader.start()
        terminated_for_timeout = False
        terminated_for_cancel = False
        output_finished = False
        while not output_finished:
            elapsed = time.monotonic() - start
            if elapsed > timeout and not terminated_for_timeout and proc.poll() is None:
                terminate_web_process(proc)
                print(f'\n[!] Command timed out after {timeout} seconds.\n', end='', flush=True)
                terminated_for_timeout = True
            if WEB_CANCEL_EVENT.is_set() and not terminated_for_cancel and proc.poll() is None:
                terminate_web_process(proc)
                terminated_for_cancel = True
            try:
                line = output_queue.get(timeout=0.2)
            except queue.Empty:
                if proc.poll() is not None and not reader.is_alive():
                    break
                continue
            if line is output_done:
                output_finished = True
            else:
                print(line, end='', flush=True)
        reader.join(timeout=1)
        return type('WebProcessResult', (), {
            'returncode': proc.wait(), 'stdout': '', 'stderr': '',
        })()
    finally:
        with WEB_PROCESS_LOCK:
            if WEB_ACTIVE_PROCESS is proc:
                WEB_ACTIVE_PROCESS = None
        if proc.stdout:
            proc.stdout.close()


def terminate_web_process(proc):
    """Terminate a maintenance process and its descendants where supported."""
    if proc.poll() is not None:
        return
    try:
        if os.name == 'posix':
            os.killpg(proc.pid, 15)
        else:
            proc.terminate()
        try:
            proc.wait(timeout=3)
        except subprocess.TimeoutExpired:
            if os.name == 'posix':
                os.killpg(proc.pid, 9)
            else:
                proc.kill()
    except (OSError, ProcessLookupError):
        pass


def gui_prompt_input(prompt_text):
    """Pause a GUI worker for an answer shown in the browser, with a safe timeout."""
    if WEB_CANCEL_EVENT.is_set():
        return 'q' if 'Action:' in prompt_text else ''
    prompt_id = str(uuid.uuid4())
    event = threading.Event()
    choices = [{'value': key.lower(), 'label': label.strip()} for key, label in
               re.findall(r'\[([a-zA-Z])\]\s*([^,>]+)', prompt_text)]
    prompt = {'id': prompt_id, 'text': prompt_text.strip(), 'choices': choices,
              'free_text': not bool(choices), 'answered': False}
    with GUI_PROMPT_LOCK:
        GUI_PENDING_PROMPTS[prompt_id] = {'event': event, 'answer': None}
        GLOBAL_DOWNLOAD_STATE['prompt'] = prompt
        GLOBAL_DOWNLOAD_STATE['phase'] = 'attention-required'
        GLOBAL_DOWNLOAD_STATE['message'] = 'Waiting for your answer in the browser.'
    notice_stream = getattr(sys, '__stdout__', None) or sys.stderr
    print(f'[!] Browser input required: {prompt_text.strip()}', file=notice_stream)
    if not event.wait(1800):
        with GUI_PROMPT_LOCK:
            GUI_PENDING_PROMPTS.pop(prompt_id, None)
            current = GLOBAL_DOWNLOAD_STATE.get('prompt') or {}
            if current.get('id') == prompt_id:
                GLOBAL_DOWNLOAD_STATE['prompt'] = None
        print(f'[!] Browser response timed out for prompt: {prompt_text}. Continuing safely.')
        return 'k' if 'Action:' in prompt_text else ''
    with GUI_PROMPT_LOCK:
        pending = GUI_PENDING_PROMPTS.pop(prompt_id, {})
        current = GLOBAL_DOWNLOAD_STATE.get('prompt') or {}
        if current.get('id') == prompt_id:
            GLOBAL_DOWNLOAD_STATE['prompt'] = None
    return pending.get('answer') or ''

def update_progress_state(status=None, title=None, downloaded=None, total=None,
                          speed=None, eta=None, percent=None, message=None):
    if GLOBAL_DOWNLOAD_STATE.get('status') != 'downloading':
        return
    if status:
        GLOBAL_DOWNLOAD_STATE['phase'] = status
    if title is not None:
        GLOBAL_DOWNLOAD_STATE['title'] = title
    if downloaded is not None:
        GLOBAL_DOWNLOAD_STATE['downloaded_bytes'] = downloaded
    if total is not None:
        GLOBAL_DOWNLOAD_STATE['total_bytes'] = total
    if speed is not None:
        GLOBAL_DOWNLOAD_STATE['speed'] = speed
    if eta is not None or status == 'processing':
        GLOBAL_DOWNLOAD_STATE['eta'] = eta
    if percent is not None or status == 'processing':
        GLOBAL_DOWNLOAD_STATE['percent'] = round(percent, 1) if percent is not None else None
    if status == 'processing':
        GLOBAL_DOWNLOAD_STATE['speed'] = None
    if message:
        GLOBAL_DOWNLOAD_STATE['message'] = message

def finish_web_operation(status, message, output=None):
    finished_at = datetime.now(timezone.utc).isoformat()
    GLOBAL_DOWNLOAD_STATE.update({
        'status': status, 'message': message, 'phase': status,
        'percent': None, 'speed': None, 'eta': None,
        'finished_at': finished_at,
    })
    if output is not None:
        GLOBAL_DOWNLOAD_STATE['output'] = output
    GLOBAL_DOWNLOAD_STATE['prompt'] = None
    GLOBAL_DOWNLOAD_STATE['can_cancel'] = False
    with GUI_TASK_HISTORY_LOCK:
        GUI_TASK_HISTORY.insert(0, {
            'id': str(uuid.uuid4()), 'operation': GLOBAL_DOWNLOAD_STATE.get('operation') or 'task',
            'message': message, 'status': status,
            'started_at': GLOBAL_DOWNLOAD_STATE.get('started_at'), 'finished_at': finished_at,
            'output': (output if output is not None else GLOBAL_DOWNLOAD_STATE.get('output', ''))[-30000:],
        })
        del GUI_TASK_HISTORY[GUI_TASK_HISTORY_LIMIT:]

def cli_progress(label, completed, total, final=False):
    total = max(1, total)
    percent = min(100, completed * 100 / total)
    width = 24
    filled = round(width * percent / 100)
    line = f"{label}: [{'█' * filled}{'░' * (width - filled)}] {percent:5.1f}% ({completed}/{total})"
    if sys.stdout.isatty():
        print('\r' + line + ('\n' if final else ''), end='', flush=True)
    else:
        print(line)

def begin_web_download(message, can_cancel=True):
    with GLOBAL_DOWNLOAD_LOCK:
        if GLOBAL_DOWNLOAD_STATE['status'] == 'downloading':
            return False
        WEB_CANCEL_EVENT.clear()
        GLOBAL_DOWNLOAD_STATE['status'] = 'downloading'
        GLOBAL_DOWNLOAD_STATE['message'] = message
        GLOBAL_DOWNLOAD_STATE.update({
            'operation': message.split(' ', 1)[0].rstrip('…'),
            'phase': 'starting', 'title': None, 'percent': None,
            'downloaded_bytes': 0, 'total_bytes': 0, 'speed': None, 'eta': None,
            'output': '', 'started_at': datetime.now(timezone.utc).isoformat(),
            'finished_at': None, 'items_completed': None, 'items_total': None, 'prompt': None,
            'can_cancel': bool(can_cancel), 'cancel_requested': False,
        })
        return True

INDEX_HTML = """<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>YouTube Downloader</title>
<style>
:root {
  --bg: #0b0f19;
  --card: #151d30;
  --card-border: #222f4c;
  --accent: #38bdf8;
  --accent-hover: #0284c7;
  --text: #f1f5f9;
  --muted: #94a3b8;
  --danger: #f87171;
}
* { box-sizing: border-box; margin: 0; padding: 0; }
body { font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, sans-serif; background: var(--bg); color: var(--text); min-height: 100vh; padding: 24px; }
.container { max-width: 860px; margin: 0 auto; }
header { display: flex; justify-content: space-between; align-items: center; margin-bottom: 24px; padding-bottom: 16px; border-bottom: 1px solid var(--card-border); }
h1 { font-size: 1.4rem; font-weight: 700; color: var(--text); }
.badge { background: #0369a1; color: #e0f2fe; padding: 4px 10px; border-radius: 9999px; font-size: 0.75rem; font-weight: 600; }
.tabs { display: flex; flex-wrap: wrap; gap: 8px; margin-bottom: 20px; }
.tab-btn { background: var(--card); border: 1px solid var(--card-border); color: var(--muted); padding: 8px 16px; border-radius: 8px; cursor: pointer; font-size: 0.9rem; font-weight: 500; }
.tab-btn:hover { color: var(--text); border-color: var(--accent); }
.tab-btn.active { background: #0284c7; color: #fff; border-color: #0284c7; }
.card { background: var(--card); border: 1px solid var(--card-border); border-radius: 12px; padding: 24px; margin-bottom: 20px; }
label { display: block; font-size: 0.85rem; font-weight: 600; color: var(--muted); margin-bottom: 6px; }
input, select { width: 100%; padding: 10px 14px; background: #0a0f1d; border: 1px solid var(--card-border); border-radius: 8px; color: var(--text); font-size: 0.95rem; margin-bottom: 16px; }
input:focus, select:focus { outline: none; border-color: var(--accent); }
.row { display: grid; grid-template-columns: 1fr 1fr; gap: 16px; }
button.btn { width: 100%; padding: 12px; background: var(--accent); border: none; border-radius: 8px; color: #0b0f19; font-weight: 700; font-size: 1rem; cursor: pointer; }
button.btn:hover { background: var(--accent-hover); color: #fff; }
button.btn:disabled { opacity: 0.6; cursor: not-allowed; }
.status-box { margin-top: 16px; padding: 12px 16px; border-radius: 8px; font-size: 0.9rem; display: none; }
.status-box.show { display: block; }
.status-box.downloading { background: #075985; color: #e0f2fe; }
.status-box.completed { background: #065f46; color: #d1fae5; }
.status-box.error { background: #7f1d1d; color: #fee2e2; }
.operation-progress { width: 100%; height: 8px; margin-top: 10px; accent-color: #38bdf8; }
.history-view-btn { width: auto; padding: 7px 12px; margin: 0 8px 12px 0; }
.history-view-btn.active { background: #0284c7; border-color: #0284c7; }
.preview-card { display: flex; gap: 16px; background: #0a0f1d; padding: 16px; border-radius: 8px; border: 1px solid var(--card-border); margin-top: 16px; }
.preview-thumb { width: 140px; height: 80px; object-fit: cover; border-radius: 6px; background: #1e293b; }
.preview-info h3 { font-size: 1rem; margin-bottom: 6px; }
.preview-info p { font-size: 0.85rem; color: var(--muted); }
.table-wrap { overflow-x: auto; }
table { width: 100%; border-collapse: collapse; font-size: 0.85rem; }
th, td { padding: 10px 12px; text-align: left; border-bottom: 1px solid var(--card-border); }
th { color: var(--muted); font-weight: 600; }
.tag { padding: 2px 8px; border-radius: 4px; font-size: 0.75rem; font-weight: 600; }
.tag.present { background: #065f46; color: #a7f3d0; }
.tag.missing { background: #831843; color: #fbcfe8; }
.tag.audio { background: #3730a3; color: #c7d2fe; }
.tag.video { background: #0e7490; color: #cffafe; }
.flag-grid { display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); gap: 8px 16px; margin: 4px 0 16px; }
.check-label { display: flex; align-items: center; gap: 8px; margin: 0; color: var(--text); font-weight: 500; }
.check-label input { width: auto; margin: 0; accent-color: var(--accent); }
.hint { color: var(--muted); font-size: .82rem; line-height: 1.5; margin: -6px 0 14px; }
.command-list { display: grid; gap: 10px; }
.command-item { background: #0a0f1d; border: 1px solid var(--card-border); padding: 12px 14px; border-radius: 8px; }
.command-item code { color: #7dd3fc; display: block; overflow-wrap: anywhere; margin-bottom: 4px; }
.command-item span { color: var(--muted); font-size: .82rem; }
.action-group { display: flex; gap: 6px; }
.action-group .btn { white-space: nowrap; }
.action-group .danger-btn { background: #ef4444; color: #fff; }
.action-group .danger-btn:hover { background: #b91c1c; }
.maintenance-panel { display:none; padding:14px 0; }
.tag-comparison { margin:14px 0; padding:14px; border:1px solid var(--card-border); border-radius:8px; }
.tag-row { display:grid; grid-template-columns:130px 1fr 1fr; gap:10px; padding:6px 0; border-bottom:1px solid var(--card-border); overflow-wrap:anywhere; }
.tag-row.changed { color:#fbbf24; }
.task-history-item { border:1px solid var(--card-border); border-radius:8px; padding:10px; margin-top:8px; display:flex; justify-content:space-between; gap:10px; align-items:center; }
.artwork-preview { display:flex; gap:14px; align-items:center; margin:10px 0; }
.artwork-preview img { max-width:220px; max-height:150px; object-fit:contain; border-radius:8px; }
.history-filters { display:grid; grid-template-columns:repeat(4,1fr); gap:10px; margin:12px 0; }
@media (max-width: 640px) { body { padding: 14px; } .card { padding: 16px; } .row, .flag-grid { grid-template-columns: 1fr; } header { gap: 12px; } }
</style>
</head>
<body>
<div class="container">
  <header>
    <h1>🎬 YouTube Downloader</h1>
    <span class="badge">Web GUI</span>
  </header>

  <div class="tabs">
    <button class="tab-btn active" onclick="showTab('download', this)">📥 Download</button>
    <button class="tab-btn" onclick="showTab('inspect', this)">🔍 Inspect</button>
    <button class="tab-btn" onclick="showTab('history', this)">📜 History</button>
    <button class="tab-btn" onclick="showTab('doctor', this)">🩺 Doctor</button>
    <button class="tab-btn" onclick="showTab('maintenance', this)">🛠 Maintenance</button>
    <button class="tab-btn" onclick="showTab('commands', this)">⌘ Commands</button>
  </div>

  <div id="tab-download" class="card">
    <label for="dl-url">YouTube URL (Video, Playlist, or Channel):</label>
    <input type="text" id="dl-url" placeholder="https://www.youtube.com/watch?v=... or @Channel">

    <div class="row">
      <div>
        <label for="dl-type">Media Format:</label>
        <select id="dl-type" onchange="updateQualityOptions()">
          <option value="2">Audio (Opus + Cover Art)</option>
          <option value="1" selected>Video (MP4)</option>
          <option value="4">Playlist Audio</option>
          <option value="3">Playlist Video (MP4s)</option>
          <option value="6">Channel Audio</option>
          <option value="5">Channel Video (MP4s)</option>
        </select>
      </div>
      <div>
        <label for="dl-quality">Quality:</label>
        <select id="dl-quality">
          <option value="1080p" selected>1080p (FHD)</option>
          <option value="720p">720p (HD)</option>
          <option value="best">Best Available</option>
        </select>
      </div>
    </div>

    <label for="dl-outdir">Custom Output Directory (optional):</label>
    <input type="text" id="dl-outdir" placeholder="Default: ~/Documents/Personal/...">

    <div class="row">
      <div>
        <label for="dl-codec">Audio Codec:</label>
        <select id="dl-codec"><option value="opus">Opus (compact default)</option><option value="mp3">MP3</option><option value="m4a">M4A</option></select>
      </div>
      <div>
        <label for="dl-po-token">PO Token (optional):</label>
        <input type="text" id="dl-po-token" placeholder="client.context+token" style="margin-bottom:0">
      </div>
    </div>
    <div class="flag-grid">
      <label class="check-label"><input id="dl-compact" type="checkbox" checked> Compact audio (128k + 600px cover)</label>
      <label class="check-label"><input id="dl-no-mb" type="checkbox"> Skip MusicBrainz lookups</label>
      <label class="check-label"><input id="dl-auto-token" type="checkbox"> Fetch PO token automatically</label>
      <label class="check-label"><input id="dl-no-alerts" type="checkbox"> Suppress alert notifications</label>
    </div>

    <button class="btn" id="dl-btn" onclick="startDownload()">Start Download</button>
    <p class="hint">Video subtitles (English when available) are saved under the video folder’s <code>Subtitles</code> directory as VLC-compatible SRT/VTT sidecars.</p>
    <div id="dl-status" class="status-box"></div>
  </div>

  <div id="tab-inspect" class="card" style="display:none">
    <label for="insp-url">YouTube URL to inspect:</label>
    <input type="text" id="insp-url" placeholder="https://www.youtube.com/watch?v=...">
    <button class="btn" id="insp-btn" onclick="inspectUrl()">Inspect Metadata</button>
    <div id="insp-result" style="display:none" class="preview-card">
      <img id="insp-thumb" class="preview-thumb" src="" alt="Thumbnail">
      <div class="preview-info">
        <h3 id="insp-title">-</h3>
        <p><strong>Channel:</strong> <span id="insp-uploader">-</span></p>
        <p><strong>Duration:</strong> <span id="insp-duration">-</span> &nbsp;|&nbsp; <strong>Views:</strong> <span id="insp-views">-</span></p>
      </div>
    </div>
  </div>

  <div id="tab-history" class="card" style="display:none">
    <button class="btn active history-view-btn" id="active-history-btn" onclick="showHistoryView('active')">Active history</button>
    <button class="btn history-view-btn" id="deleted-history-btn" onclick="showHistoryView('deleted')">Deleted</button>
    <div class="row">
      <div><label for="hist-codec">Redownload codec:</label><select id="hist-codec"><option value="opus">Opus</option><option value="mp3">MP3</option><option value="m4a">M4A</option></select></div>
      <div><label for="hist-quality">Redownload bitrate:</label><select id="hist-quality"><option>128k</option><option>192k</option><option>256k</option><option>320k</option></select></div>
      <div><label for="hist-video-quality">Video quality:</label><select id="hist-video-quality"><option>1080p</option><option>720p</option><option>best</option></select></div>
    </div>
    <label class="check-label" style="margin-bottom:14px"><input id="hist-compact" type="checkbox" checked> Compact audio and cover art</label>
    <div class="row"><div><label for="hist-subtitle-lang">Subtitle language:</label><select id="hist-subtitle-lang"><option value="en">English</option><option value="all">All available</option></select></div></div>
    <input type="text" id="hist-search" oninput="filterHistory()" placeholder="Search history by title or ID...">
    <div class="history-filters">
      <div><label for="hist-kind">Media type</label><select id="hist-kind" onchange="filterHistory()"><option value="all">All types</option><option value="audio">Audio</option><option value="video">Video</option><option value="unknown">Unknown</option></select></div>
      <div><label for="hist-status-filter">File status</label><select id="hist-status-filter" onchange="filterHistory()"><option value="all">All files</option><option value="present">Present</option><option value="missing">Missing</option></select></div>
      <div><label for="hist-from">Downloaded from</label><input id="hist-from" type="date" onchange="filterHistory()"></div>
      <div><label for="hist-to">Downloaded through</label><input id="hist-to" type="date" onchange="filterHistory()"></div>
    </div>
    <div id="artwork-preview" class="artwork-preview" style="display:none"></div>
    <div class="table-wrap">
      <table>
        <thead>
          <tr>
            <th>ID</th>
            <th>Type</th>
            <th>Status</th>
            <th>Title</th>
            <th>Date</th>
            <th>Actions</th>
          </tr>
        </thead>
        <tbody id="hist-tbody">
          <tr><td colspan="6" style="text-align:center; color:var(--muted)">Loading...</td></tr>
        </tbody>
      </table>
    </div>
    <div id="hist-status" class="status-box"></div>
  </div>

  <div id="tab-doctor" class="card" style="display:none">
    <h3 style="margin-bottom:16px">System Reliability Health Check</h3>
    <div id="doc-content" style="font-size:0.9rem; line-height:1.8">Loading...</div>
  </div>

  <div id="tab-maintenance" class="card" style="display:none">
    <h3>Library maintenance</h3>
    <p class="hint">Preview first with dry-run checked. Results and progress appear below. Apply actions keep backups where they change existing files.</p>
    <label class="check-label"><input id="maint-dry-run" type="checkbox" checked> Dry-run / preview only</label>
    <label for="maint-task">Choose a task</label>
    <select id="maint-task" onchange="showMaintenanceTask()">
      <option value="batch">Batch download</option><option value="prune">Prune history</option>
      <option value="repair">Repair history paths</option><option value="optimize">Optimize audio library</option>
      <option value="lyrics">Sync lyrics</option><option value="review">Review metadata matches</option>
      <option value="backfill">Backfill missing tags</option><option value="edit">Edit audio tags</option>
    </select>
    <section class="maintenance-panel" data-task="batch">
      <h4>Batch download</h4><label for="maint-urls">One URL per line</label>
      <textarea id="maint-urls" rows="4" placeholder="https://www.youtube.com/watch?v=..." style="width:100%;padding:10px 14px;background:#0a0f1d;border:1px solid var(--card-border);border-radius:8px;color:var(--text);margin-bottom:12px"></textarea>
      <div class="row"><div><label for="maint-media-type">Media type</label><select id="maint-media-type"><option value="2">Audio</option><option value="1">Video</option></select></div><div><label for="maint-codec">Audio codec</label><select id="maint-codec"><option>opus</option><option>mp3</option><option>m4a</option></select></div></div>
      <button class="btn" onclick="runMaintenance('batch')">Run batch download</button>
    </section>
    <section class="maintenance-panel" data-task="prune"><h4>Prune history</h4><p class="hint">Remove stale or invalid active history entries. Preview first with dry-run enabled.</p><button class="btn" onclick="runMaintenance('prune')">Prune history</button></section>
    <section class="maintenance-panel" data-task="repair"><h4>Repair history paths</h4><p class="hint">Match changed audio extensions against files that are present on disk.</p><button class="btn" onclick="runMaintenance('repair')">Repair history paths</button></section>
    <section class="maintenance-panel" data-task="optimize"><h4>Optimize audio library</h4><p class="hint">Convert eligible MP3 and M4A files to Opus with backups.</p><button class="btn" onclick="runMaintenance('optimize')">Optimize library</button></section>
    <section class="maintenance-panel" data-task="lyrics"><h4>Sync lyrics</h4><p class="hint">Find and write missing synced lyrics for tracked audio.</p><button class="btn" onclick="runMaintenance('lyrics')">Sync lyrics</button></section>
    <section class="maintenance-panel" data-task="review"><h4>Review metadata matches</h4><p class="hint">Recheck unresolved metadata matches.</p><button class="btn" onclick="runMaintenance('review')">Review metadata</button></section>
    <section class="maintenance-panel" data-task="backfill"><h4>Backfill missing tags</h4><p class="hint">Fill supported missing genre and comment tags.</p><button class="btn" onclick="runMaintenance('backfill')">Backfill tags</button></section>
    <section class="maintenance-panel" data-task="edit">
      <h4>Edit audio tags</h4><label for="maint-track">Tracked audio file</label><select id="maint-track"><option value="">Loading audio history...</option></select>
      <button class="btn" style="margin-bottom:12px" onclick="loadSelectedTags()">Load current tags</button>
      <div class="row"><div><label for="maint-title">Title</label><input id="maint-title"></div><div><label for="maint-artist">Artist</label><input id="maint-artist"></div>
      <div><label for="maint-album">Album</label><input id="maint-album"></div><div><label for="maint-album-artist">Album artist</label><input id="maint-album-artist"></div>
      <div><label for="maint-genre">Genre</label><input id="maint-genre"></div><div><label for="maint-composer">Composer</label><input id="maint-composer"></div><div><label for="maint-comment">Comment</label><input id="maint-comment"></div></div>
      <div id="maint-tag-comparison" class="tag-comparison" style="display:none"></div>
      <button class="btn" onclick="runMaintenance('edit')">Preview / apply tag edits</button>
    </section>
    <div id="maint-status" class="status-box"></div>
    <pre id="maint-output" style="white-space:pre-wrap;overflow-wrap:anywhere;max-height:360px;overflow:auto;background:#0a0f1d;border:1px solid var(--card-border);border-radius:8px;padding:14px;margin-top:14px;color:#cbd5e1">Task output will appear here.</pre>
    <h4 style="margin-top:22px">Recent task history</h4><div id="task-history" class="task-history">Loading tasks…</div>
  </div>

  <div id="tab-commands" class="card" style="display:none">
    <h3 style="margin-bottom:8px">CLI flags and commands</h3>
    <p class="hint">Run these in Terminal. Replace values in angle brackets with your own paths, URLs, IDs, or search text.</p>
    <div class="command-list">
      <div class="command-item"><code>pyytdl -a &lt;url&gt; [--codec opus|mp3|m4a] [-q 128k|192k|256k|320k]</code><span>Download audio. Opus compact mode is the default.</span></div>
      <div class="command-item"><code>pyytdl -a --no-compact &lt;url&gt; [--codec mp3|m4a]</code><span>Disable compact cover scaling and choose a larger audio format.</span></div>
      <div class="command-item"><code>pyytdl -v [-q 720p|1080p|best] &lt;url&gt;</code><span>Download a video and English subtitles when available; subtitles go under the Subtitles folder.</span></div>
      <div class="command-item"><code>pyytdl -a &lt;url&gt; [--po-token &lt;client.context+token&gt; | --auto-po-token] [--no-musicbrainz] [--no-alerts]</code><span>Use YouTube PO tokens, skip online tag lookup, or suppress alerts.</span></div>
      <div class="command-item"><code>pyytdl --redownload [--path &lt;file&gt; | --id &lt;id&gt;] [--codec opus|mp3|m4a] [-q &lt;bitrate|720p|1080p|best&gt;] [--no-compact]</code><span>Retry a tracked audio or video file. Existing files are backed up before overwrite.</span></div>
      <div class="command-item"><code>pyytdl --list-history [--filter audio|video|present|missing] [--search-history &lt;text&gt;] [--json]</code><span>Inspect active tracked files and find missing or problematic entries.</span></div>
      <div class="command-item"><code>pyytdl --list-deleted</code><span>Review deletion audit records retained separately from active history.</span></div>
      <div class="command-item"><code>pyytdl --redownload-cover [--timestamp 01:23] --id &lt;id&gt;</code><span>Refresh embedded audio cover art or save a video poster image.</span></div>
      <div class="command-item"><code>pyytdl --download-subs --id &lt;id&gt; [--subtitle-lang en|all]</code><span>Fetch subtitles for tracked audio or video into its Subtitles folder.</span></div>
      <div class="command-item"><code>pyytdl --optimize-library [--dry-run]</code><span>Convert MP3/M4A library files to Opus after a confirmation and backup.</span></div>
      <div class="command-item"><code>pyytdl --repair-history [--dry-run]</code><span>Fix stale MP3/M4A paths only when matching Opus files are present; keeps a backup.</span></div>
      <div class="command-item"><code>pyytdl --sync-lyrics [--dry-run]</code><span>Backfill missing synced lyrics.</span></div>
      <div class="command-item"><code>pyytdl --doctor</code><span>Check dependencies, directories, and archive integrity.</span></div>
      <div class="command-item"><code>pyytdl --delete --id &lt;id&gt; [--dry-run]</code><span>Delete a tracked download and preview changes safely first.</span></div>
      <div class="command-item"><code>pyytdl --prune-history [--prune-min-kb &lt;kb&gt;] [--dry-run]</code><span>Remove stale or invalid history entries.</span></div>
      <div class="command-item"><code>pyytdl --review-metadata</code><span>Retry MusicBrainz matches and review unresolved metadata.</span></div>
      <div class="command-item"><code>pyytdl --edit-metadata</code><span>Pick a track and edit its embedded tags.</span></div>
      <div class="command-item"><code>pyytdl --backfill-tags</code><span>Backfill missing genre and comment tags.</span></div>
      <div class="command-item"><code>pyytdl --batch-file &lt;file&gt; -a [--codec opus|mp3|m4a] [--no-alerts]</code><span>Download a list of URLs with the selected audio options.</span></div>
    </div>
  </div>
</div>

<script>
const VIDEO_QUALITIES = [
  { value: '1080p', label: '1080p (FHD)' },
  { value: '720p', label: '720p (HD)' },
  { value: 'best', label: 'Best Available' }
];

const AUDIO_QUALITIES = [
  { value: '128k', label: '128 kbps (Economy)' },
  { value: '192k', label: '192 kbps (Standard)' },
  { value: '256k', label: '256 kbps (High Quality)' },
  { value: '320k', label: '320 kbps (Best Quality)' },
  { value: 'best', label: 'Best Available' }
];

function updateQualityOptions() {
  const type = document.getElementById('dl-type').value;
  const isAudio = ['2', '4', '6'].includes(type);
  document.getElementById('dl-codec').disabled = !isAudio;
  document.getElementById('dl-compact').disabled = !isAudio;
  document.getElementById('dl-codec').title = isAudio ? '' : 'Audio codec applies to audio downloads only';
  document.getElementById('dl-compact').title = isAudio ? '' : 'Compact mode applies to audio downloads only';
  const qSelect = document.getElementById('dl-quality');
  const currentVal = qSelect.value;
  const list = isAudio ? AUDIO_QUALITIES : VIDEO_QUALITIES;

  qSelect.innerHTML = list.map(q =>
    `<option value="${q.value}">${q.label}</option>`
  ).join('');

  if (list.some(q => q.value === currentVal)) {
    qSelect.value = currentVal;
  } else {
    qSelect.value = list[0].value;
  }
}
updateQualityOptions();

function showTab(tab, btn) {
  document.querySelectorAll('.tab-btn').forEach(b => b.classList.remove('active'));
  ['download', 'inspect', 'history', 'doctor', 'maintenance', 'commands'].forEach(t => {
    document.getElementById('tab-' + t).style.display = (t === tab) ? 'block' : 'none';
  });
  if (btn) btn.classList.add('active');
  if (tab === 'history') loadHistory();
  if (tab === 'doctor') loadDoctor();
  if (tab === 'maintenance') { loadMaintenanceAudio(); loadTaskHistory(); }
}

async function startDownload() {
  const url = document.getElementById('dl-url').value.trim();
  if (!url) return alert('Please enter a YouTube URL');
  const type = document.getElementById('dl-type').value;
  const quality = document.getElementById('dl-quality').value;
  const outdir = document.getElementById('dl-outdir').value.trim();
  const options = {
    codec: document.getElementById('dl-codec').value,
    compact: document.getElementById('dl-compact').checked,
    no_musicbrainz: document.getElementById('dl-no-mb').checked,
    auto_po_token: document.getElementById('dl-auto-token').checked,
    po_token: document.getElementById('dl-po-token').value.trim() || null,
    no_alerts: document.getElementById('dl-no-alerts').checked
  };
  const btn = document.getElementById('dl-btn');
  const status = document.getElementById('dl-status');

  btn.disabled = true;
  status.className = 'status-box show downloading';
  status.textContent = 'Initiating download...';

  try {
    const res = await fetch('/api/download', {
      method: 'POST',
      headers: {'Content-Type': 'application/json'},
      body: JSON.stringify({ url, media_type: type, quality, output_dir: outdir || null, ...options })
    });
    const data = await res.json();
    if (!res.ok) throw new Error(data.error || 'Failed to start download');
    pollStatus('dl-status', 'dl-btn');
  } catch (err) {
    status.className = 'status-box show error';
    status.textContent = err.message;
    btn.disabled = false;
  }
}

function pollStatus(statusId, buttonId) {
  const status = document.getElementById(statusId);
  const btn = buttonId ? document.getElementById(buttonId) : null;
  const interval = setInterval(async () => {
    try {
      const res = await fetch('/api/status');
      const data = await res.json();
      if (data.status === 'downloading') {
        renderOperationStatus(status, data);
        if (statusId === 'maint-status') updateMaintenanceOutput(data.output || 'Working…');
      } else if (data.status === 'completed') {
        renderOperationStatus(status, {...data, message: '✓ ' + data.message});
        if (btn) btn.disabled = false;
        clearInterval(interval);
        loadTaskHistory();
        if (statusId === 'hist-status') loadHistory();
        if (statusId === 'maint-status') document.getElementById('maint-output').textContent = data.output || data.message;
      } else if (data.status === 'error' || data.status === 'cancelled') {
        renderOperationStatus(status, {...data, message: '✗ ' + data.message});
        if (btn) btn.disabled = false;
        clearInterval(interval);
        loadTaskHistory();
        if (statusId === 'maint-status') updateMaintenanceOutput(data.output || data.message);
      }
    } catch (_) {}
  }, 1000);
}

function updateMaintenanceOutput(value) {
  const output = document.getElementById('maint-output');
  const atBottom = output.scrollHeight - output.scrollTop - output.clientHeight < 32;
  output.textContent = value;
  if (atBottom) output.scrollTop = output.scrollHeight;
}

async function cancelActiveTask() {
  const button = document.getElementById('cancel-task-btn');
  if (button) { button.disabled = true; button.textContent = 'Cancelling…'; }
  try {
    const res = await fetch('/api/cancel', {method:'POST'}); const data = await res.json();
    if (!res.ok) throw new Error(data.error || 'Could not cancel task');
  } catch (err) {
    if (button) { button.disabled = false; button.textContent = 'Cancel task'; }
    alert(err.message);
  }
}

async function loadMaintenanceAudio() {
  const select = document.getElementById('maint-track');
  try {
    const res = await fetch('/api/audio'); const items = await res.json();
    select.replaceChildren(new Option('Choose a tracked audio file', ''));
    items.forEach(i => select.add(new Option(`${i.title} — ${i.primary_file}`, i.video_id)));
  } catch (_) { select.replaceChildren(new Option('Could not load audio history', '')); }
}

async function loadSelectedTags() {
  const videoId = document.getElementById('maint-track').value;
  if (!videoId) return;
  const res = await fetch('/api/metadata', {method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify({video_id:videoId})});
  const data = await res.json();
  if (!res.ok) { document.getElementById('maint-output').textContent = data.error || 'Could not load tags'; return; }
  for (const key of ['title','artist','album','album_artist','composer','genre','comment']) {
    document.getElementById('maint-' + key.replace('_','-')).value = data.tags[key] || '';
  }
  originalMetadataTags = {...data.tags};
  document.getElementById('maint-tag-comparison').style.display = 'none';
  document.getElementById('maint-output').textContent = `Loaded current tags for ${data.path}`;
}

async function runMaintenance(operation) {
  const status = document.getElementById('maint-status');
  const output = document.getElementById('maint-output');
  const dryRun = document.getElementById('maint-dry-run').checked;
  if (!dryRun && !confirm(`Apply ${operation.replace(/-/g, ' ')} now? The task may change files or download media.`)) return;
  const payload = {operation, dry_run:dryRun};
  if (operation === 'batch') {
    payload.urls = document.getElementById('maint-urls').value.split(/\\r?\\n/).map(x => x.trim()).filter(Boolean);
    payload.media_type = document.getElementById('maint-media-type').value;
    payload.codec = document.getElementById('maint-codec').value;
  }
  if (operation === 'edit') {
    payload.video_id = document.getElementById('maint-track').value;
    payload.tags = Object.fromEntries(['title','artist','album','album_artist','genre','composer','comment'].map(k => [k, document.getElementById('maint-' + k.replace('_','-')).value]));
    renderTagComparison(payload.tags);
  }
  status.className = 'status-box show downloading'; status.textContent = dryRun ? 'Preparing dry-run preview...' : 'Starting task...';
  output.textContent = 'Working...';
  try {
    const res = await fetch('/api/maintenance', {method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify(payload)});
    const data = await res.json(); if (!res.ok) throw new Error(data.error || 'Could not start task');
    status.textContent = data.message || 'Task started'; pollStatus('maint-status', null);
  } catch (err) { status.className = 'status-box show error'; status.textContent = err.message; output.textContent = err.message; }
}

function renderTagComparison(proposed) {
  const panel = document.getElementById('maint-tag-comparison');
  const keys = ['title','artist','album','album_artist','composer','genre','comment'];
  panel.replaceChildren();
  const heading = document.createElement('strong'); heading.textContent = 'Current and proposed tags'; panel.append(heading);
  for (const key of keys) {
    const next = String(proposed[key] || '').trim(); if (!next) continue;
    const previous = String(originalMetadataTags[key] || originalMetadataTags[key.toUpperCase()] || '');
    const row = document.createElement('div'); row.className = 'tag-row' + (previous !== next ? ' changed' : '');
    for (const value of [key.replace('_',' '), previous || '(empty)', next]) { const cell = document.createElement('span'); cell.textContent = value; row.append(cell); }
    panel.append(row);
  }
  panel.style.display = 'block';
}

async function loadTaskHistory() {
  const el = document.getElementById('task-history'); if (!el) return;
  try {
    const res = await fetch('/api/task-history'); const tasks = await res.json();
    el.replaceChildren();
    if (!tasks.length) { el.textContent = 'No tasks recorded in this GUI session.'; return; }
    tasks.forEach(task => {
      const row = document.createElement('div'); row.className = 'task-history-item';
      const summary = document.createElement('span');
      summary.textContent = `${task.operation} · ${task.status} · ${task.finished_at ? new Date(task.finished_at).toLocaleString() : ''} · ${task.message}`;
      const button = document.createElement('button'); button.className = 'btn'; button.style.cssText = 'width:auto;padding:6px 10px;font-size:.8rem'; button.textContent = 'View output';
      button.addEventListener('click', async () => {
        const detail = await fetch('/api/task-history?id=' + encodeURIComponent(task.id)); const data = await detail.json();
        document.getElementById('maint-output').textContent = data.output || data.message || 'No output captured.';
        document.getElementById('maint-output').scrollIntoView({behavior:'smooth', block:'nearest'});
      });
      row.append(summary, button); el.append(row);
    });
  } catch (_) { el.textContent = 'Could not load task history.'; }
}

async function inspectUrl() {
  const url = document.getElementById('insp-url').value.trim();
  if (!url) return alert('Please enter a YouTube URL');
  const btn = document.getElementById('insp-btn');
  const result = document.getElementById('insp-result');
  btn.disabled = true;
  btn.textContent = 'Inspecting...';

  try {
    const res = await fetch('/api/info', {
      method: 'POST',
      headers: {'Content-Type': 'application/json'},
      body: JSON.stringify({ url })
    });
    const d = await res.json();
    if (!res.ok) throw new Error(d.error || 'Inspection failed');

    document.getElementById('insp-thumb').src = d.thumbnail || '';
    document.getElementById('insp-title').textContent = d.title || 'Untitled';
    document.getElementById('insp-uploader').textContent = d.uploader || 'Unknown';
    const mins = Math.floor((d.duration || 0) / 60);
    const secs = (d.duration || 0) % 60;
    document.getElementById('insp-duration').textContent = d._type === 'playlist' ? (d.playlist_count + ' items') : (mins + 'm ' + secs + 's');
    document.getElementById('insp-views').textContent = (d.view_count || 0).toLocaleString();
    result.style.display = 'flex';
  } catch (err) {
    alert(err.message);
  } finally {
    btn.disabled = false;
    btn.textContent = 'Inspect Metadata';
  }
}

let historyCache = [];
let historyView = 'active';
let originalMetadataTags = {};
function showMaintenanceTask() {
  const selected = document.getElementById('maint-task').value;
  document.querySelectorAll('.maintenance-panel').forEach(panel => panel.style.display = panel.dataset.task === selected ? 'block' : 'none');
}
showMaintenanceTask();

async function loadHistory() {
  const tbody = document.getElementById('hist-tbody');
  try {
    const res = await fetch(historyView === 'deleted' ? '/api/deleted' : '/api/history');
    historyCache = await res.json();
    filterHistory();
  } catch (err) {
    tbody.innerHTML = '<tr><td colspan="6" style="color:var(--danger)">Failed to load history</td></tr>';
  }
}

function showHistoryView(view) {
  historyView = view;
  document.getElementById('active-history-btn').classList.toggle('active', view === 'active');
  document.getElementById('deleted-history-btn').classList.toggle('active', view === 'deleted');
  document.getElementById('hist-search').placeholder = view === 'deleted' ? 'Search deleted entries by title or ID...' : 'Search history by title or ID...';
  document.getElementById('hist-status-filter').disabled = view === 'deleted';
  document.querySelector('label[for=hist-from]').textContent = view === 'deleted' ? 'Deleted from' : 'Downloaded from';
  document.querySelector('label[for=hist-to]').textContent = view === 'deleted' ? 'Deleted through' : 'Downloaded through';
  loadHistory();
}

function renderDeletedHistory(items) {
  const tbody = document.getElementById('hist-tbody');
  if (!items.length) {
    tbody.innerHTML = '<tr><td colspan="6" style="text-align:center;color:var(--muted)">No deleted entries</td></tr>';
    return;
  }
  tbody.replaceChildren(...items.map(i => {
    const row = document.createElement('tr');
    const values = [i.video_id, i.media_kind || 'unknown', i.reason || 'deleted', i.title || '(untitled)', (i.deleted_at || '').slice(0, 10)];
    for (const value of values) { const cell = document.createElement('td'); cell.textContent = value || ''; row.append(cell); }
    const actionCell = document.createElement('td'); actionCell.textContent = 'Kept in deleted history'; row.append(actionCell);
    return row;
  }));
}

function renderHistory(items) {
  const tbody = document.getElementById('hist-tbody');
  if (!items.length) {
    tbody.innerHTML = '<tr><td colspan="6" style="text-align:center; color:var(--muted)">No history entries found</td></tr>';
    return;
  }
  tbody.replaceChildren(...items.map(i => {
    const row = document.createElement('tr');
    const id = document.createElement('code'); id.textContent = i.video_id || '';
    const kind = document.createElement('span'); kind.className = `tag ${i.media_kind || 'unknown'}`; kind.textContent = i.media_kind || 'unknown';
    const status = document.createElement('span'); status.className = `tag ${i.status || 'unknown'}`; status.textContent = i.status || 'unknown';
    const title = document.createElement('span'); title.textContent = i.title || '(untitled)';
    const date = document.createElement('span'); date.textContent = (i.downloaded_at || '').substring(0, 10);
    const action = document.createElement('button'); action.className = 'btn'; action.style.cssText = 'width:auto;padding:6px 10px;font-size:.8rem';
    action.textContent = 'Redownload'; action.disabled = false;
    action.title = `Redownload ${i.media_kind || 'unknown'} entry`;
    action.addEventListener('click', () => redownloadHistory(i.video_id, i.media_kind));
    const remove = document.createElement('button'); remove.className = 'btn danger-btn'; remove.style.cssText = 'width:auto;padding:6px 10px;font-size:.8rem';
    remove.textContent = 'Delete'; remove.title = 'Delete media and remove it from active history';
    remove.addEventListener('click', () => deleteHistory(i.video_id, i.title));
    const subs = document.createElement('button'); subs.className = 'btn'; subs.style.cssText = 'width:auto;padding:6px 10px;font-size:.8rem';
    subs.textContent = 'Subtitles'; subs.title = 'Download the selected subtitle language';
    subs.addEventListener('click', () => downloadHistorySubtitles(i.video_id, i.title));
    const artwork = document.createElement('button'); artwork.className = 'btn'; artwork.style.cssText = 'width:auto;padding:6px 10px;font-size:.8rem';
    artwork.textContent = i.media_kind === 'video' ? 'Poster' : 'Cover'; artwork.title = i.media_kind === 'video' ? 'Refresh video poster thumbnail' : 'Refresh embedded cover art';
    artwork.addEventListener('click', () => refreshHistoryArtwork(i.video_id, i.title, i.media_kind));
    const actions = document.createElement('div'); actions.className = 'action-group'; actions.append(action, subs, artwork, remove);
    for (const value of [id, kind, status, title, date, actions]) { const cell = document.createElement('td'); cell.append(value); row.append(cell); }
    return row;
  }));
}

async function historyMediaAction(endpoint, videoId, title, actionLabel, extra = {}) {
  if (!confirm(`${actionLabel} for “${title || videoId}”?`)) return;
  const status = document.getElementById('hist-status');
  status.className = 'status-box show downloading'; status.textContent = `Starting ${actionLabel.toLowerCase()}...`;
  try {
    const res = await fetch(endpoint, {method:'POST', headers:{'Content-Type':'application/json'}, body:JSON.stringify({video_id:videoId, ...extra})});
    const data = await res.json();
    if (!res.ok) throw new Error(data.error || `Could not ${actionLabel.toLowerCase()}`);
    status.className = 'status-box show downloading'; status.textContent = data.message || `${actionLabel} started`;
    pollStatus('hist-status', null);
  } catch (err) { status.className = 'status-box show error'; status.textContent = err.message; }
}
function downloadHistorySubtitles(videoId, title) {
  return historyMediaAction('/api/subtitles', videoId, title, 'Download subtitles', {language:document.getElementById('hist-subtitle-lang').value});
}
async function refreshHistoryArtwork(videoId, title, mediaKind) {
  const preview = document.getElementById('artwork-preview'); preview.style.display = 'flex'; preview.textContent = 'Loading artwork preview…';
  try {
    const res = await fetch('/api/artwork-preview', {method:'POST', headers:{'Content-Type':'application/json'}, body:JSON.stringify({video_id:videoId})});
    const data = await res.json(); if (!res.ok) throw new Error(data.error || 'Could not preview artwork');
    preview.replaceChildren();
    const img = document.createElement('img'); img.src = data.thumbnail; img.alt = 'Artwork preview';
    const caption = document.createElement('span'); caption.textContent = `${mediaKind === 'video' ? 'Poster' : 'Cover art'} preview for ${title || videoId}`;
    const apply = document.createElement('button'); apply.className = 'btn'; apply.style.cssText = 'width:auto;padding:8px 12px'; apply.textContent = 'Apply artwork';
    apply.addEventListener('click', () => historyMediaAction('/api/artwork', videoId, title, mediaKind === 'video' ? 'Apply poster' : 'Apply cover art'));
    preview.append(img, caption, apply);
  } catch (err) { preview.textContent = err.message; }
}

async function redownloadHistory(videoId, mediaKind) {
  if (!confirm(`Redownload this tracked ${mediaKind || 'media'} file?`)) return;
  const status = document.getElementById('hist-status');
  status.className = 'status-box show downloading'; status.textContent = 'Starting redownload...';
  try {
    const isVideo = mediaKind === 'video';
    const res = await fetch('/api/redownload', { method: 'POST', headers: {'Content-Type': 'application/json'}, body: JSON.stringify({video_id: videoId, codec: document.getElementById('hist-codec').value, quality: isVideo ? document.getElementById('hist-video-quality').value : document.getElementById('hist-quality').value, compact: document.getElementById('hist-compact').checked}) });
    const data = await res.json();
    if (!res.ok) throw new Error(data.error || 'Could not start redownload');
    status.className = 'status-box show downloading'; status.textContent = data.message || 'Redownload started';
    pollStatus('hist-status', null);
  } catch (err) {
    status.className = 'status-box show error'; status.textContent = err.message;
  }
}

async function deleteHistory(videoId, title) {
  if (!confirm(`Delete “${title || videoId}” and its related media? The entry will move to deleted history.`)) return;
  const status = document.getElementById('hist-status');
  status.className = 'status-box show downloading'; status.textContent = 'Starting deletion...';
  try {
    const res = await fetch('/api/delete', { method: 'POST', headers: {'Content-Type': 'application/json'}, body: JSON.stringify({video_id: videoId}) });
    const data = await res.json();
    if (!res.ok) throw new Error(data.error || 'Could not start deletion');
    status.className = 'status-box show downloading'; status.textContent = data.message || 'Deletion started';
    pollStatus('hist-status', null);
  } catch (err) {
    status.className = 'status-box show error'; status.textContent = err.message;
  }
}

function filterHistory() {
  const q = document.getElementById('hist-search').value.toLowerCase();
  const kind = document.getElementById('hist-kind').value;
  const status = document.getElementById('hist-status-filter').value;
  const from = document.getElementById('hist-from').value;
  const to = document.getElementById('hist-to').value;
  const filtered = historyCache.filter(i => {
    const date = (historyView === 'deleted' ? i.deleted_at : i.downloaded_at || '').slice(0, 10);
    return ((i.title || '').toLowerCase().includes(q) || (i.video_id || '').toLowerCase().includes(q)) &&
      (kind === 'all' || (i.media_kind || 'unknown') === kind) &&
      (historyView === 'deleted' || status === 'all' || i.status === status) &&
      (!from || !date || date >= from) && (!to || !date || date <= to);
  });
  if (historyView === 'deleted') renderDeletedHistory(filtered);
  else renderHistory(filtered);
}

let activeWebPromptId = null;
let webPromptPanel = null;
function submitWebPrompt(promptId, answer) {
  fetch('/api/answer', {method:'POST', headers:{'Content-Type':'application/json'}, body:JSON.stringify({prompt_id:promptId, answer})})
    .then(async res => { const data = await res.json(); if (!res.ok) throw new Error(data.error || 'Could not send response'); })
    .catch(err => alert(err.message));
}

function renderWebPrompt(prompt) {
  if (!prompt) { activeWebPromptId = null; webPromptPanel = null; return null; }
  if (activeWebPromptId !== prompt.id) {
    activeWebPromptId = prompt.id;
    webPromptPanel = document.createElement('div'); webPromptPanel.className = 'web-prompt-panel';
    const label = document.createElement('p'); label.textContent = `Attention required: ${prompt.text}`; webPromptPanel.append(label);
    if (prompt.choices && prompt.choices.length) {
      prompt.choices.forEach(choice => {
        const button = document.createElement('button'); button.className = 'btn'; button.style.cssText = 'width:auto;padding:8px 12px;margin:8px 8px 0 0';
        button.textContent = `${choice.value.toUpperCase()} · ${choice.label}`;
        button.addEventListener('click', () => { button.disabled = true; submitWebPrompt(prompt.id, choice.value); }); webPromptPanel.append(button);
      });
    } else {
      const input = document.createElement('input'); input.type = 'text'; input.placeholder = 'Type your response'; input.style.marginTop = '8px'; webPromptPanel.append(input);
      const button = document.createElement('button'); button.className = 'btn'; button.style.cssText = 'width:auto;padding:8px 12px'; button.textContent = 'Send response';
      button.addEventListener('click', () => { button.disabled = true; submitWebPrompt(prompt.id, input.value); }); webPromptPanel.append(button);
    }
  }
  if (prompt.answered) { webPromptPanel.replaceChildren(); const note = document.createElement('p'); note.textContent = 'Response received. Continuing…'; webPromptPanel.append(note); }
  return webPromptPanel;
}

function renderOperationStatus(status, data) {
  status.className = `status-box show ${data.status === 'error' ? 'error' : ['completed','cancelled'].includes(data.status) ? 'completed' : 'downloading'}`;
  const message = document.createElement('div');
  const details = [];
  if (data.phase && !['downloading', 'processing', 'completed', 'error'].includes(data.phase)) details.push(data.phase);
  if (data.percent !== null && data.percent !== undefined) details.push(`${Number(data.percent).toFixed(1)}%`);
  if (data.downloaded_bytes) {
    const downloaded = (data.downloaded_bytes / 1024 / 1024).toFixed(1);
    const total = data.total_bytes ? ` / ${(data.total_bytes / 1024 / 1024).toFixed(1)} MB` : ' MB';
    details.push(`${downloaded}${total}`);
  }
  if (data.title) details.push(data.title);
  if (data.items_total) details.push(`${data.items_completed || 0}/${data.items_total} items`);
  if (data.speed) details.push(`${(data.speed / 1024 / 1024).toFixed(1)} MB/s`);
  if (data.eta) details.push(`ETA ${data.eta}s`);
  message.textContent = [data.message || 'Working...', ...details].join(' · ');
  status.replaceChildren(message);
  if (data.status === 'downloading') {
    const progress = document.createElement('progress');
    progress.className = 'operation-progress'; progress.max = 100;
    if (data.percent !== null && data.percent !== undefined) progress.value = data.percent;
    status.append(progress);
  }
  const promptPanel = renderWebPrompt(data.prompt);
  if (promptPanel) status.append(promptPanel);
  if (data.status === 'downloading' && data.can_cancel) {
    const cancel = document.createElement('button'); cancel.id = 'cancel-task-btn'; cancel.className = 'btn danger-btn';
    cancel.style.cssText = 'width:auto;padding:7px 12px;margin-top:10px'; cancel.textContent = data.cancel_requested ? 'Cancellation requested…' : 'Cancel task';
    cancel.disabled = Boolean(data.cancel_requested); cancel.addEventListener('click', cancelActiveTask); status.append(cancel);
  }
}

async function loadDoctor() {
  const el = document.getElementById('doc-content');
  try {
    const res = await fetch('/api/doctor');
    const d = await res.json();
    el.innerHTML = `
      <p>✓ <strong>Python Runtime:</strong> ${d.python}</p>
      <p>✓ <strong>yt-dlp Engine:</strong> ${d.ytdlp}</p>
      <p>${d.ffmpeg ? '✓' : '✗'} <strong>ffmpeg:</strong> ${d.ffmpeg || '<span style="color:var(--danger)">Missing</span>'}</p>
      <p>${d.ffprobe ? '✓' : '!'} <strong>ffprobe:</strong> ${d.ffprobe || 'Missing'}</p>
      <p>✓ <strong>Audio Folder:</strong> ${d.audio_dir} (${d.audio_writable ? 'Writable' : 'Read-only'})</p>
      <p>✓ <strong>Video Folder:</strong> ${d.video_dir} (${d.video_writable ? 'Writable' : 'Read-only'})</p>
    `;
  } catch (err) {
    el.innerHTML = '<span style="color:var(--danger)">Failed to run doctor checks</span>';
  }
}
</script>
</body>
</html>
"""

GUI_MAINTENANCE_OPS = {'batch', 'prune', 'repair', 'optimize', 'lyrics', 'review', 'edit', 'backfill'}


def run_gui_maintenance(operation, payload):
    """Run one allow-listed GUI task and return its captured, viewer-ready output."""
    output = WebLiveOutput()
    dry_run = bool(payload.get('dry_run'))
    success = True
    with contextlib.redirect_stdout(output), contextlib.redirect_stderr(output):
        if operation == 'batch':
            urls = payload.get('urls')
            media_type = payload.get('media_type')
            if not isinstance(urls, list) or not urls or len(urls) > 100:
                raise ValueError('Enter between 1 and 100 URLs.')
            if media_type not in (MEDIA_TYPE_AUDIO, MEDIA_TYPE_VIDEO):
                raise ValueError('Choose audio or video downloads.')
            clean_urls = []
            for raw in urls:
                if not isinstance(raw, str):
                    raise ValueError('Every URL must be text.')
                url = raw.strip()
                if not url.startswith(('https://www.youtube.com/', 'https://youtube.com/', 'https://youtu.be/', 'https://m.youtube.com/')):
                    raise ValueError(f'Unsupported URL: {url}')
                clean_urls.append(url)
            if dry_run:
                print(f'[dry-run] Would download {len(clean_urls)} {"audio" if media_type == MEDIA_TYPE_AUDIO else "video"} item(s):')
                for url in clean_urls:
                    print(f'  {url}')
            else:
                codec = payload.get('codec', 'opus')
                if codec not in AUDIO_CODECS:
                    raise ValueError('Unsupported audio codec.')
                quality = payload.get('quality') or ('320k' if media_type == MEDIA_TYPE_AUDIO else '1080p')
                allowed_quality = {'128k', '192k', '256k', '320k', '128', '192', '256', '320'} if media_type == MEDIA_TYPE_AUDIO else {'720p', '1080p', 'best', '720', '1080'}
                if quality not in allowed_quality:
                    raise ValueError('Unsupported quality for the selected media type.')
                options = {'codec': codec, 'quality': quality, 'verbosity': VERBOSITY_NORMAL,
                           'web_prompt': True, 'cancel_event': WEB_CANCEL_EVENT}
                for index, url in enumerate(clean_urls, 1):
                    if WEB_CANCEL_EVENT.is_set():
                        print('[!] Batch cancelled before starting the next URL.')
                        break
                    update_progress_state(status='processing', percent=(index - 1) * 100 / len(clean_urls),
                                          message=f'Downloading {index}/{len(clean_urls)}: {url}')
                    GLOBAL_DOWNLOAD_STATE['items_completed'] = index - 1
                    GLOBAL_DOWNLOAD_STATE['items_total'] = len(clean_urls)
                    print(f'[{index}/{len(clean_urls)}] {url}')
                    if download_youtube(url, media_type, options) is False:
                        success = False
                        print(f'[!] Failed: {url}')
                    GLOBAL_DOWNLOAD_STATE['items_completed'] = index
        elif operation == 'prune':
            args = type('PruneArgs', (), {'prune_min_kb': payload.get('prune_min_kb'), 'dry_run': dry_run})()
            success = prune_history(args) is not False
        elif operation == 'repair':
            script = os.path.join(os.path.dirname(os.path.abspath(__file__)), 'optimize_library.py')
            cmd = [sys.executable, script, '--repair-history'] + (['--dry-run'] if dry_run else [])
            res = run_gui_subprocess(cmd, timeout=600)
            success = res.returncode == 0
        elif operation == 'optimize':
            script = os.path.join(os.path.dirname(os.path.abspath(__file__)), 'optimize_library.py')
            cmd = [sys.executable, script, '--to-opus']
            if dry_run:
                cmd.append('--dry-run')
            else:
                cmd.append('--yes')
            # The optimizer's final prompt asks whether to delete its backup.
            # Answer no so the full library backup remains available.
            res = run_gui_subprocess(cmd, input_data='' if dry_run else 'n\n', timeout=7200)
            success = res.returncode == 0
        elif operation == 'lyrics':
            script = os.path.join(os.path.dirname(os.path.abspath(__file__)), 'sync_lyrics.py')
            cmd = [sys.executable, script] + (['--dry-run'] if dry_run else [])
            res = run_gui_subprocess(cmd, timeout=7200)
            success = res.returncode == 0
        elif operation == 'backfill':
            script = os.path.join(os.path.dirname(os.path.abspath(__file__)), 'backfill_tags.py')
            cmd = [sys.executable, script] + (['--dry-run'] if dry_run else [])
            res = run_gui_subprocess(cmd, timeout=7200)
            success = res.returncode == 0
        elif operation == 'review':
            success = review_metadata(dry_run=dry_run, input_fn=gui_prompt_input, cancel_event=WEB_CANCEL_EVENT)
        elif operation == 'edit':
            video_id = str(payload.get('video_id') or '')
            entry = load_archive(ARCHIVE_JSON).get('entries', {}).get(video_id)
            if not entry or infer_entry_media_kind(entry) != 'audio':
                raise ValueError('Choose a tracked audio file from the list.')
            path = entry.get('primary_file')
            if not isinstance(path, str) or not os.path.isfile(expand_path(path)):
                raise ValueError('The selected audio file is missing.')
            allowed = {'title', 'artist', 'album', 'album_artist', 'composer', 'genre', 'comment'}
            raw_tags = payload.get('tags')
            if not isinstance(raw_tags, dict):
                raise ValueError('Tag values are missing.')
            tags = {key: value.strip() for key, value in raw_tags.items() if key in allowed and isinstance(value, str) and value.strip()}
            if not tags:
                raise ValueError('Enter at least one tag value.')
            if any(len(value) > 4096 for value in tags.values()):
                raise ValueError('Tag values must be 4096 characters or shorter.')
            path = expand_path(path)
            if dry_run:
                print(f'[dry-run] Would update {path}:')
                for key, value in tags.items():
                    print(f'  {key}={value}')
            else:
                backup = create_timestamped_backup(path, operation='edit-tags')
                if not backup:
                    raise RuntimeError('Could not create an audio backup; no tags were changed.')
                if not _write_audio_tags(path, tags):
                    shutil.copy2(backup, path)
                    success = False
                    print(f'Failed to write tags. Restored backup: {backup}')
                else:
                    print(f'Updated tags for {path}')
                    print(f'Backup retained: {backup}')
                    _refresh_mpd_database()
        else:
            raise ValueError('Unknown maintenance task.')
    return success, output.getvalue()

class WebUIHandler(http.server.BaseHTTPRequestHandler):
    """Serve the local GUI and validate API requests before workers start."""
    def log_message(self, format, *args):
        pass  # Quiet web logs

    def send_json(self, data, status=200):
        body = json.dumps(data, ensure_ascii=False).encode('utf-8')
        self.send_response(status)
        self.send_header('Content-Type', 'application/json; charset=utf-8')
        self.send_header('Content-Length', str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_GET(self):
        parsed = urlparse(self.path)
        if parsed.path in ('/', '/index.html'):
            body = INDEX_HTML.encode('utf-8')
            self.send_response(200)
            self.send_header('Content-Type', 'text/html; charset=utf-8')
            self.send_header('Content-Length', str(len(body)))
            self.end_headers()
            self.wfile.write(body)
            return

        if parsed.path == '/api/history':
            ensure_history_paths_repaired()
            history = load_archive(ARCHIVE_JSON)
            entries = history.get('entries', {})
            items = []
            for video_id, entry in sorted(entries.items(), key=lambda i: i[1].get('downloaded_at') or '', reverse=True):
                primary_file = entry.get('primary_file')
                present = os.path.exists(primary_file) if primary_file else False
                items.append({
                    'video_id': video_id,
                    'title': entry.get('title') or '(untitled)',
                    'media_kind': entry.get('media_kind') or 'unknown',
                    'status': 'present' if present else 'missing',
                    'primary_file': primary_file,
                    'downloaded_at': entry.get('downloaded_at'),
                    'webpage_url': entry.get('webpage_url'),
                })
            self.send_json(items)
            return

        if parsed.path == '/api/deleted':
            deleted = load_deleted_history().get('entries', [])
            items = []
            for record in reversed(deleted):
                entry = record.get('entry') or {}
                items.append({
                    'video_id': record.get('video_id'),
                    'title': entry.get('title') or '(untitled)',
                    'media_kind': entry.get('media_kind') or infer_entry_media_kind(entry) or 'unknown',
                    'deleted_at': record.get('deleted_at'),
                    'reason': record.get('reason') or 'deleted',
                    'primary_file': entry.get('primary_file'),
                })
            self.send_json(items)
            return

        if parsed.path == '/api/audio':
            ensure_history_paths_repaired()
            entries = load_archive(ARCHIVE_JSON).get('entries', {})
            items = []
            for video_id, entry in entries.items():
                if (entry.get('media_kind') or infer_entry_media_kind(entry)) != 'audio':
                    continue
                path = entry.get('primary_file')
                if isinstance(path, str) and os.path.isfile(expand_path(path)):
                    items.append({'video_id': video_id, 'title': str(entry.get('title') or os.path.basename(path)), 'primary_file': path})
            self.send_json(sorted(items, key=lambda item: item['title'].casefold()))
            return

        if parsed.path == '/api/doctor':
            res = {
                'python': sys.version.split()[0],
                'ytdlp': getattr(yt_dlp, 'version', None) and getattr(yt_dlp.version, '__version__', 'installed'),
                'ffmpeg': shutil.which('ffmpeg'),
                'ffprobe': shutil.which('ffprobe'),
                'audio_dir': AUDIO_DIR,
                'video_dir': VIDEO_DIR,
                'audio_writable': os.access(AUDIO_DIR, os.W_OK) if os.path.exists(AUDIO_DIR) else True,
                'video_writable': os.access(VIDEO_DIR, os.W_OK) if os.path.exists(VIDEO_DIR) else True,
            }
            self.send_json(res)
            return

        if parsed.path == '/api/status':
            self.send_json(GLOBAL_DOWNLOAD_STATE)
            return

        if parsed.path == '/api/backups':
            roots = {AUDIO_DIR, VIDEO_DIR, os.path.dirname(os.path.abspath(ARCHIVE_JSON))}
            backups = []
            for root in sorted(r for r in roots if r and os.path.isdir(r)):
                for dp, dirs, fns in os.walk(root):
                    if os.path.basename(dp) == BACKUP_DIR_NAME:
                        for fn in sorted(fns):
                            full = os.path.join(dp, fn)
                            try:
                                size = os.path.getsize(full)
                            except OSError:
                                size = 0
                            backups.append({'dir': dp, 'name': fn, 'path': full, 'size': size})
                        dirs[:] = []
            self.send_json(backups)
            return

        if parsed.path == '/api/task-history':
            task_id = parse_qs(parsed.query).get('id', [None])[0]
            with GUI_TASK_HISTORY_LOCK:
                tasks = list(GUI_TASK_HISTORY)
            if task_id:
                task = next((item for item in tasks if item['id'] == task_id), None)
                self.send_json(task or {'error': 'Task not found'}, status=200 if task else 404)
            else:
                self.send_json([{key: value for key, value in item.items() if key != 'output'} for item in tasks])
            return

        self.send_response(404)
        self.end_headers()

    def do_POST(self):
        parsed = urlparse(self.path)
        content_len = int(self.headers.get('Content-Length', 0))
        raw_body = self.rfile.read(content_len).decode('utf-8') if content_len else '{}'
        try:
            payload = json.loads(raw_body)
        except Exception:
            payload = {}
        if not isinstance(payload, dict):
            payload = {}

        if parsed.path == '/api/info':
            url = payload.get('url', '').strip()
            if not url:
                self.send_json({'error': 'Missing URL'}, status=400)
                return
            try:
                with yt_dlp.YoutubeDL({'quiet': True, 'skip_download': True}) as ydl:
                    info = ydl.extract_info(url, download=False)
                clean_info = {
                    'id': info.get('id'),
                    'title': info.get('title'),
                    'uploader': info.get('uploader') or info.get('channel'),
                    'duration': info.get('duration'),
                    'view_count': info.get('view_count'),
                    'thumbnail': info.get('thumbnail'),
                    '_type': info.get('_type', 'video'),
                    'playlist_count': len(info.get('entries') or []) if info.get('_type') == 'playlist' else None,
                }
                self.send_json(clean_info)
            except Exception as e:
                self.send_json({'error': str(e)}, status=500)
            return

        if parsed.path == '/api/artwork-preview':
            video_id = str(payload.get('video_id') or '').strip()
            entry = load_archive(ARCHIVE_JSON).get('entries', {}).get(video_id)
            if not video_id or not entry:
                self.send_json({'error': 'History entry not found'}, status=404)
                return
            source_url = entry.get('webpage_url') or entry.get('url') or f'https://www.youtube.com/watch?v={video_id}'
            try:
                with yt_dlp.YoutubeDL({'quiet': True, 'skip_download': True}) as ydl:
                    info = ydl.extract_info(source_url, download=False)
                thumbnail = info.get('thumbnail')
                if not isinstance(thumbnail, str) or not thumbnail.startswith(('https://', 'http://')):
                    raise ValueError('No artwork thumbnail is available for this entry.')
                self.send_json({'thumbnail': thumbnail, 'title': entry.get('title') or info.get('title'),
                                'media_kind': entry.get('media_kind') or infer_entry_media_kind(entry)})
            except Exception as exc:
                self.send_json({'error': f'Could not load artwork preview: {exc}'}, status=502)
            return

        if parsed.path == '/api/answer':
            prompt_id = payload.get('prompt_id')
            answer = payload.get('answer')
            if not isinstance(prompt_id, str) or not isinstance(answer, str) or len(answer) > 4096:
                self.send_json({'error': 'A valid prompt_id and response are required'}, status=400)
                return
            with GUI_PROMPT_LOCK:
                pending = GUI_PENDING_PROMPTS.get(prompt_id)
                if not pending:
                    self.send_json({'error': 'This prompt is no longer waiting for a response'}, status=404)
                    return
                pending['answer'] = answer.strip()
                current = GLOBAL_DOWNLOAD_STATE.get('prompt') or {}
                if current.get('id') == prompt_id:
                    current['answered'] = True
                pending['event'].set()
            self.send_json({'message': 'Response received'})
            return

        if parsed.path == '/api/cancel':
            if GLOBAL_DOWNLOAD_STATE.get('status') != 'downloading':
                self.send_json({'error': 'There is no active task to cancel'}, status=409)
                return
            if not GLOBAL_DOWNLOAD_STATE.get('can_cancel'):
                self.send_json({'error': 'This task is finishing a file-safe step and cannot be interrupted safely'}, status=409)
                return
            WEB_CANCEL_EVENT.set()
            GLOBAL_DOWNLOAD_STATE['cancel_requested'] = True
            GLOBAL_DOWNLOAD_STATE['can_cancel'] = False
            GLOBAL_DOWNLOAD_STATE['phase'] = 'cancelling'
            GLOBAL_DOWNLOAD_STATE['message'] = 'Cancellation requested; cleaning up safely…'
            with GUI_PROMPT_LOCK:
                prompt = GLOBAL_DOWNLOAD_STATE.get('prompt') or {}
                pending = GUI_PENDING_PROMPTS.get(prompt.get('id'))
                if pending:
                    pending['answer'] = 'q' if 'Action:' in prompt.get('text', '') else ''
                    pending['event'].set()
            with WEB_PROCESS_LOCK:
                process = WEB_ACTIVE_PROCESS
            if process is not None:
                terminate_web_process(process)
            self.send_json({'message': 'Cancellation requested'})
            return

        if parsed.path == '/api/download':
            raw_url = payload.get('url')
            if not isinstance(raw_url, str):
                self.send_json({'error': 'URL must be a string'}, status=400)
                return
            url = raw_url.strip()
            if not url:
                self.send_json({'error': 'Missing URL'}, status=400)
                return
            media_type = str(payload.get('media_type', '1'))
            if media_type not in (MEDIA_TYPE_VIDEO, MEDIA_TYPE_AUDIO, MEDIA_TYPE_PLAYLIST_VIDEO, MEDIA_TYPE_PLAYLIST_AUDIO, MEDIA_TYPE_CHANNEL_VIDEO, MEDIA_TYPE_CHANNEL_AUDIO):
                self.send_json({'error': 'Unsupported media_type'}, status=400)
                return
            quality = payload.get('quality') or ('320k' if media_type in (MEDIA_TYPE_AUDIO, MEDIA_TYPE_PLAYLIST_AUDIO, MEDIA_TYPE_CHANNEL_AUDIO) else '1080p')
            if not isinstance(quality, str):
                self.send_json({'error': 'Quality must be a string'}, status=400)
                return
            is_audio = media_type in (MEDIA_TYPE_AUDIO, MEDIA_TYPE_PLAYLIST_AUDIO, MEDIA_TYPE_CHANNEL_AUDIO)
            allowed_quality = {'320k', '256k', '192k', '128k', '320', '256', '192', '128', 'best'} if is_audio else {'1080p', '720p', '1080', '720', 'best'}
            if quality not in allowed_quality:
                self.send_json({'error': 'Unsupported quality'}, status=400)
                return
            codec = payload.get('codec', 'opus')
            if codec not in AUDIO_CODECS:
                self.send_json({'error': 'Unsupported audio codec'}, status=400)
                return
            output_dir = payload.get('output_dir')
            if output_dir is not None and not isinstance(output_dir, str):
                self.send_json({'error': 'output_dir must be a string'}, status=400)
                return
            for flag in ('compact', 'no_musicbrainz', 'auto_po_token', 'no_alerts'):
                if flag in payload and not isinstance(payload[flag], bool):
                    self.send_json({'error': f'{flag} must be a boolean'}, status=400)
                    return
            if payload.get('po_token') is not None and not isinstance(payload['po_token'], str):
                self.send_json({'error': 'po_token must be a string'}, status=400)
                return

            if not begin_web_download(f'Downloading {url}...'):
                self.send_json({'error': 'Another download is already in progress'}, status=409)
                return

            def worker():
                try:
                    options = {'quality': quality, 'verbosity': VERBOSITY_NORMAL,
                               'web_prompt': True, 'cancel_event': WEB_CANCEL_EVENT}
                    for key in ('codec', 'compact', 'no_musicbrainz', 'po_token', 'auto_po_token'):
                        if key in payload:
                            options[key] = payload[key]
                    if output_dir:
                        options['output_dir'] = output_dir
                    options['po_token'] = resolve_po_token(
                        user_token=options.get('po_token'),
                        auto_fetch=bool(options.get('auto_po_token')),
                        verbosity=VERBOSITY_NORMAL,
                    )
                    old_no_alerts = os.environ.get('YTDL_NO_ALERTS')
                    try:
                        if payload.get('no_alerts'):
                            os.environ['YTDL_NO_ALERTS'] = '1'
                        success = download_youtube(url, media_type, options)
                    finally:
                        if old_no_alerts is None:
                            os.environ.pop('YTDL_NO_ALERTS', None)
                        else:
                            os.environ['YTDL_NO_ALERTS'] = old_no_alerts
                    if WEB_CANCEL_EVENT.is_set():
                        finish_web_operation('cancelled', 'Download cancelled by user.')
                    elif success is not False:
                        finish_web_operation('completed', 'Download finished successfully!')
                    else:
                        finish_web_operation('error', 'Download failed.')
                except Exception as e:
                    finish_web_operation('error', f'Error: {e}')

            t = threading.Thread(target=worker, daemon=True)
            t.start()
            self.send_json({'message': 'Download started', 'url': url})
            return

        if parsed.path == '/api/redownload':
            video_id = str(payload.get('video_id') or '').strip()
            if not video_id:
                self.send_json({'error': 'Missing video_id'}, status=400)
                return
            entry = load_archive(ARCHIVE_JSON).get('entries', {}).get(video_id)
            if not entry:
                self.send_json({'error': 'History entry not found'}, status=404)
                return
            media_kind = entry.get('media_kind') or infer_entry_media_kind(entry) or 'audio'
            if media_kind == 'video':
                quality = normalize_quality_choice(payload.get('quality') or '1080p')
                codec = 'opus'
                compact = False
            else:
                codec = payload.get('codec', 'opus')
                if codec not in AUDIO_CODECS:
                    self.send_json({'error': 'Unsupported audio codec'}, status=400)
                    return
                quality = normalize_audio_quality_choice(payload.get('quality') or '128k')
                compact = bool(payload.get('compact', True))
            if quality not in ('720p', '1080p', 'best', '128', '192', '256', '320'):
                self.send_json({'error': 'Unsupported quality'}, status=400)
                return
            if not begin_web_download(f'Redownloading {video_id}...'):
                self.send_json({'error': 'Another download is already in progress'}, status=409)
                return

            def worker():
                try:
                    success = redownload_tracked(video_id=video_id, options={'quality': quality, 'codec': codec, 'compact': compact, 'verbosity': VERBOSITY_NORMAL, 'web_prompt': True, 'cancel_event': WEB_CANCEL_EVENT})
                    if WEB_CANCEL_EVENT.is_set():
                        finish_web_operation('cancelled', 'Redownload cancelled. Existing files were restored from backup if needed.')
                    else:
                        finish_web_operation('completed' if success else 'error', 'Redownload finished successfully!' if success else 'Redownload failed.')
                except Exception as e:
                    finish_web_operation('error', f'Error: {e}')

            threading.Thread(target=worker, daemon=True).start()
            self.send_json({'message': 'Redownload started', 'video_id': video_id})
            return

        if parsed.path in ('/api/subtitles', '/api/artwork'):
            video_id = str(payload.get('video_id') or '').strip()
            if not video_id:
                self.send_json({'error': 'Missing video_id'}, status=400)
                return
            if parsed.path == '/api/artwork':
                ensure_history_paths_repaired()
            entry = load_archive(ARCHIVE_JSON).get('entries', {}).get(video_id)
            if not entry:
                self.send_json({'error': 'History entry not found'}, status=404)
                return
            language = payload.get('language', 'en')
            if parsed.path == '/api/subtitles' and (not isinstance(language, str) or (language.lower() != 'all' and not re.fullmatch(r'[A-Za-z0-9_-]+', language))):
                self.send_json({'error': 'Invalid subtitle language'}, status=400)
                return
            operation = 'Downloading subtitles' if parsed.path == '/api/subtitles' else 'Refreshing artwork'
            if not begin_web_download(f'{operation} for {video_id}...', can_cancel=parsed.path == '/api/subtitles'):
                self.send_json({'error': 'Another task is already in progress'}, status=409)
                return
            def worker():
                try:
                    if parsed.path == '/api/subtitles':
                        success = download_subtitles_tracked(video_id=video_id, language=language)
                        label = 'Subtitle download'
                    else:
                        success = redownload_cover_art(video_id=video_id)
                        label = 'Artwork refresh'
                    if WEB_CANCEL_EVENT.is_set() and parsed.path == '/api/subtitles':
                        finish_web_operation('cancelled', f'{label} cancelled.')
                    else:
                        finish_web_operation('completed' if success else 'error', f'{label} completed.' if success else f'{label} failed.')
                except Exception as exc:
                    finish_web_operation('error', f'Error: {exc}')
            threading.Thread(target=worker, daemon=True).start()
            self.send_json({'message': f'{operation} started', 'video_id': video_id})
            return

        if parsed.path == '/api/delete':
            video_id = str(payload.get('video_id') or '').strip()
            if not video_id:
                self.send_json({'error': 'Missing video_id'}, status=400)
                return
            if video_id not in load_archive(ARCHIVE_JSON).get('entries', {}):
                self.send_json({'error': 'History entry not found'}, status=404)
                return
            if not begin_web_download(f'Deleting {video_id}...', can_cancel=False):
                self.send_json({'error': 'Another task is already in progress'}, status=409)
                return

            def worker():
                try:
                    args = type('DeleteArgs', (), {
                        'del_id': video_id, 'del_url': None, 'del_path': None,
                        'dry_run': False,
                    })()
                    success = delete_entry(args)
                    finish_web_operation('completed' if success else 'error', 'Deletion completed.' if success else 'Deletion failed.')
                except Exception as exc:
                    finish_web_operation('error', f'Error: {exc}')

            threading.Thread(target=worker, daemon=True).start()
            self.send_json({'message': 'Deletion started', 'video_id': video_id})
            return

        if parsed.path == '/api/metadata':
            video_id = str(payload.get('video_id') or '').strip()
            entry = load_archive(ARCHIVE_JSON).get('entries', {}).get(video_id)
            if not entry or (entry.get('media_kind') or infer_entry_media_kind(entry)) != 'audio':
                self.send_json({'error': 'Tracked audio entry not found'}, status=404)
                return
            stored_path = entry.get('primary_file')
            if not isinstance(stored_path, str) or not stored_path:
                self.send_json({'error': 'Audio file path is missing'}, status=404)
                return
            path = expand_path(stored_path)
            if not os.path.isfile(path):
                self.send_json({'error': 'Audio file is missing'}, status=404)
                return
            probe = subprocess.run(['ffprobe', '-v', 'quiet', '-print_format', 'json', '-show_format', '-show_streams', path], capture_output=True, text=True)
            try:
                probe_data = json.loads(probe.stdout) if probe.returncode == 0 else {}
                raw_tags = {}
                # FFmpeg stores Opus/MP3 metadata on the audio stream for some
                # containers; format.tags alone therefore returned an empty map.
                for stream in probe_data.get('streams', []):
                    if stream.get('codec_type') == 'audio':
                        raw_tags.update(stream.get('tags') or {})
                raw_tags.update(probe_data.get('format', {}).get('tags') or {})
                tags = {str(key).strip().lower(): str(value) for key, value in raw_tags.items()}
                for alias, canonical in (('albumartist', 'album_artist'), ('album artist', 'album_artist'),
                                         ('tracknumber', 'track'), ('description', 'comment')):
                    if canonical not in tags and alias in tags:
                        tags[canonical] = tags[alias]
                entry_tags = entry.get('tags') or entry.get('metadata') or {}
                if isinstance(entry_tags, dict):
                    for key, value in entry_tags.items():
                        tags.setdefault(str(key).lower(), str(value))
                tags.setdefault('title', str(entry.get('title') or ''))
            except (ValueError, AttributeError):
                tags = {}
            self.send_json({'path': path, 'tags': tags})
            return

        if parsed.path == '/api/maintenance':
            operation = payload.get('operation')
            dry_run = payload.get('dry_run', True)
            if not isinstance(operation, str):
                self.send_json({'error': 'Maintenance task must be a string'}, status=400)
                return
            if operation not in GUI_MAINTENANCE_OPS:
                self.send_json({'error': 'Unsupported maintenance task'}, status=400)
                return
            if not isinstance(dry_run, bool):
                self.send_json({'error': 'dry_run must be a boolean'}, status=400)
                return
            if not begin_web_download(f'Running {operation}...', can_cancel=operation not in ('prune', 'edit')):
                self.send_json({'error': 'Another task is already in progress'}, status=409)
                return
            GLOBAL_DOWNLOAD_STATE['operation'] = operation
            if operation == 'batch':
                urls = payload.get('urls')
                GLOBAL_DOWNLOAD_STATE['items_total'] = len(urls) if isinstance(urls, list) else None
                GLOBAL_DOWNLOAD_STATE['items_completed'] = 0

            def worker():
                captured = ''
                try:
                    success, captured = run_gui_maintenance(operation, payload)
                    status = 'cancelled' if WEB_CANCEL_EVENT.is_set() else ('completed' if success else 'error')
                    message = f'{operation.title()} cancelled.' if status == 'cancelled' else (f'{operation.title()} finished.' if success else f'{operation.title()} failed.')
                    finish_web_operation(status, message,
                                         output=captured)
                except Exception as exc:
                    captured = (captured + '\n' if captured else '') + str(exc)
                    finish_web_operation('error', f'{operation.title()} failed: {exc}', output=captured)

            threading.Thread(target=worker, daemon=True).start()
            self.send_json({'message': f'{operation.title()} started', 'operation': operation})
            return

        self.send_response(404)
        self.end_headers()

def launch_tui(theme=None):
    """Launch the Rust Ratatui dashboard, preferring a compiled binary over cargo run."""
    script_path = os.path.abspath(__file__)
    repo_dir = os.path.dirname(script_path)
    candidates = [
        os.path.join(repo_dir, 'tui', 'target', 'release', 'pyytdl-tui'),
        os.path.join(repo_dir, 'tui', 'target', 'debug', 'pyytdl-tui'),
    ]
    binary = next((p for p in candidates if os.path.isfile(p)), None) or shutil.which('pyytdl-tui')
    extra_args = ['--script', script_path, '--python', sys.executable]
    if theme:
        extra_args.extend(['--theme', str(theme)])
    if binary:
        cmd = [binary, *extra_args]
    else:
        manifest = os.path.join(repo_dir, 'tui', 'Cargo.toml')
        if not os.path.isfile(manifest) or not shutil.which('cargo'):
            print('Error: pyytdl-tui binary not found and cargo is unavailable.', file=sys.stderr)
            return 1
        cmd = ['cargo', 'run', '--quiet', '--manifest-path', manifest, '--', *extra_args]
    return subprocess.run(cmd).returncode


def start_web_server(port=8080, open_browser=True):
    addr = ('127.0.0.1', port)
    try:
        httpd = http.server.ThreadingHTTPServer(addr, WebUIHandler)
    except OSError:
        addr = ('127.0.0.1', 0)
        httpd = http.server.ThreadingHTTPServer(addr, WebUIHandler)
    port = httpd.server_address[1]

    url = f"http://127.0.0.1:{port}"
    print(f"\n🚀 YouTube Downloader Web GUI running at: {url}", flush=True)
    print("Press Ctrl+C to stop the server.\n", flush=True)
    if open_browser:
        try:
            webbrowser.open(url)
        except Exception:
            pass
    try:
        httpd.serve_forever()
    except KeyboardInterrupt:
        print("\n[*] Stopping web server...")
    finally:
        httpd.server_close()

def parse_args(args=None):
    parser = argparse.ArgumentParser(
        description="YouTube audio/video and playlist downloader with embedded cover art metadata and history tracking.",
        formatter_class=argparse.RawDescriptionHelpFormatter,
        epilog=(
            "Examples & shortcuts:\n"
            "  pyytdl -a <url>                                  Download 128k Opus + 600x600 art (default)\n"
            "  pyytdl -a --no-compact <url>                     Download 320k MP3 + full-res square art\n"
            "  pyytdl --redownload [--path <file> | --id <id>]  Redownload tracked audio or video (with backup)\n"
            "  pyytdl --list-deleted                           List removed entries kept in deleted_history.json\n"
            "  pyytdl --download-subs --id <id> [--subtitle-lang en|all] Fetch captions for tracked audio/video\n"
            "  pyytdl --redownload-cover --id <id> [--timestamp 01:23] Refresh audio cover or video poster\n"
            "  pyytdl --edit-metadata                           Pick track in yazi and edit tags in nvim\n"
            "  pyytdl --review-metadata                         Retry MusicBrainz / fix unresolved tags\n"
            "  pyytdl --optimize-library [--dry-run]            Shrink existing MP3s to 128k Opus\n"
            "  pyytdl --repair-history [--dry-run]              Fix stale MP3/M4A paths when matching Opus exists\n"
            "  pyytdl --sync-lyrics [--dry-run]                 Backfill missing .lrc lyrics"
        ),
    )
    group = parser.add_mutually_exclusive_group()
    group.add_argument('-a', '--audio', action='store_true', help='Download single track audio (MP3 with embedded cover art)')
    group.add_argument('-v', '--video', action='store_true', help='Download single video (MP4 with English subtitles when available)')
    parser.add_argument('-p', '--playlist', action='store_true', help='Treat URL as a playlist (downloads all tracks/videos into a playlist folder)')
    parser.add_argument('-c', '--channel', action='store_true', help='Treat URL as a channel or user page (downloads all videos/audio into a channel-named folder)')
    parser.add_argument('-b', '--batch-file', help='Path to a text file containing YouTube URLs (one per line) for batch download')
    parser.add_argument('-o', '--output-dir', help='Custom directory to save downloaded media files (overrides default folders)')
    parser.add_argument(
        '-q', '--quality',
        choices=['1080p', '720p', 'best', '1080', '720', '320k', '256k', '192k', '128k', '320', '256', '192', '128'],
        help='Preferred video resolution (1080p, 720p, best) or audio bitrate (320k, 256k, 192k, 128k)'
    )
    parser.add_argument(
        '--codec',
        choices=list(AUDIO_CODECS),
        default='opus',
        help='Preferred audio codec for audio downloads (default: opus)'
    )
    parser.add_argument(
        '--compact',
        dest='compact',
        action='store_true',
        default=True,
        help='Optimize file size without audible loss (128k Opus + 600x600 square cover art, default)'
    )
    parser.add_argument(
        '--no-compact',
        dest='compact',
        action='store_false',
        help='Disable compact mode (use 320k MP3 and unscaled square cover art unless --codec/-q given)'
    )
    parser.add_argument('--po-token', help='PO token as CLIENT.CONTEXT+TOKEN (e.g. web.gvs+... or android.gvs+...)')
    parser.add_argument('--auto-po-token', action='store_true', help='Automatically fetch an Android PO token using yt-dlp to bypass bot detection')
    parser.add_argument('--no-musicbrainz', action='store_true', help='Skip online MusicBrainz lookup and use local regex metadata rules only')
    parser.add_argument('--no-alerts', dest='no_alerts', action='store_true', help='Suppress alert notifications on completion/failure (also suppressed by --quiet)')
    parser.add_argument('--dry-run', action='store_true', help='Preview supported downloads, maintenance, metadata, conversion, and deletion operations without applying changes')
    parser.add_argument('--force', action='store_true', help='Force overwrite (e.g. re-download all cover art with --backfill-covers)')
    verbosity_group = parser.add_mutually_exclusive_group()
    verbosity_group.add_argument('--quiet', action='store_true', help='Reduce console output to errors only')
    verbosity_group.add_argument('--verbose', action='store_true', help='Enable detailed verbose yt-dlp logging output')
    maintenance_group = parser.add_mutually_exclusive_group()
    maintenance_group.add_argument('-d', '--delete', action='store_true', help='Delete a previously downloaded entry from disk and archive history')
    maintenance_group.add_argument('--list-history', action='store_true', help='List all tracked download history entries and their disk status')
    maintenance_group.add_argument('--list-deleted', dest='list_deleted', action='store_true', help='List deleted entries from deleted_history.json')
    maintenance_group.add_argument('--prune-history', action='store_true', help='Clean up missing or invalid files from history tracking')
    maintenance_group.add_argument('--review-metadata', '--fix-metadata', dest='review_metadata', action='store_true', help='Retry MusicBrainz lookups on unresolved tracks and manually fix remaining tags')
    maintenance_group.add_argument('--edit-metadata', dest='edit_metadata', action='store_true', help='Pick a file with yazi, edit metadata in nvim with original reference, and apply via ffmpeg')
    maintenance_group.add_argument('--backfill-tags', dest='backfill_tags', action='store_true', help='Backfill missing genre and comment tags for existing Yt-Music files')
    maintenance_group.add_argument('--redownload', dest='redownload', action='store_true', help='Redownload tracked audio or video via history (supports audio codec/bitrate or video resolution)')
    maintenance_group.add_argument('--redownload-all', dest='redownload_all', action='store_true', help='Redownload all tracked entries via ruytdl (supports --dry-run)')
    maintenance_group.add_argument('--redownload-cover', dest='redownload_cover', action='store_true', help='Redownload cover art for a tracked file (thumbnail default, or frame at --timestamp)')
    maintenance_group.add_argument('--backfill-covers', dest='backfill_covers', action='store_true', help='Fetch & embed missing cover art for all tracked audio files via ruytdl (supports --dry-run)')
    maintenance_group.add_argument('--track-untracked', dest='track_untracked', action='store_true', help='Add untracked audio/video files on disk into download_history.json via ruytdl (supports --dry-run)')
    maintenance_group.add_argument('--download-subs', dest='download_subs', action='store_true', help='Download subtitles for a tracked audio or video file into a Subtitles folder')
    maintenance_group.add_argument('--optimize-library', dest='optimize_library', action='store_true', help='Shrink existing MP3s to 128k Opus + 600x600 cover art (supports --dry-run)')
    maintenance_group.add_argument('--repair-history', dest='repair_history', action='store_true', help='Repair stale MP3/M4A history paths when the matching Opus file exists (supports --dry-run)')
    maintenance_group.add_argument('--sync-lyrics', dest='sync_lyrics', action='store_true', help='Backfill missing .lrc lyrics for existing Yt-Music tracks (supports --dry-run)')
    maintenance_group.add_argument('--doctor', '--check', dest='doctor', action='store_true', help='Run a system reliability check on dependencies, permissions, and archive integrity')
    parser.add_argument('--timestamp', help='Video timestamp (e.g. 01:23 or 83) to capture frame as cover art with --redownload-cover')
    parser.add_argument('--subtitle-lang', default='en', help='Subtitle language code for --download-subs (default: en; use all for all available languages)')
    parser.add_argument('--id', dest='del_id', help='Tracked video ID for --delete, --redownload, --download-subs, or --redownload-cover')
    parser.add_argument('--url', dest='del_url', help='Video URL to delete with --delete')
    parser.add_argument('--path', dest='del_path', help='Exact tracked media path for --delete, --redownload, --download-subs, or --redownload-cover')
    parser.add_argument('--prune-min-kb', type=int, help='For --prune-history, minimum file size in KB (smaller files are treated as invalid)')
    parser.add_argument('--json', dest='as_json', action='store_true', help='Output history in machine-readable JSON format')
    parser.add_argument('--search-history', dest='search_history', help='Search history entries by title or video ID (case-insensitive)')
    parser.add_argument('--filter', dest='filter_kind', choices=['audio', 'video', 'present', 'missing'], help='Filter history by media kind or disk presence')
    parser.add_argument('--info', action='store_true', help='Preview metadata for the given video or playlist URL without downloading')
    parser.add_argument('--web', '--gui', dest='web_gui', action='store_true', help='Launch the interactive web interface GUI in your browser')
    parser.add_argument('--tui', dest='tui', action='store_true', help='Launch the interactive Rust TUI dashboard')
    parser.add_argument('--theme', help='Theme name for --tui (e.g. sylphrena, cosmere, ansi16, tokyo-night, catppuccin-mocha)')
    parser.add_argument('--port', type=int, default=8080, help='Port to run the web interface on (default: 8080)')
    parser.add_argument('--no-browser', action='store_true', help='Do not automatically open the browser when launching the web interface')
    parser.add_argument('url', nargs='?', help='YouTube video or playlist URL to download')
    return parser.parse_args(args)

def _find_history_entry_for_file(file_path, history=None):
    history = history if history is not None else load_archive(ARCHIVE_JSON)
    entries = history.get('entries', {})
    target = canonical_media_path(file_path)
    target_stem = (os.path.dirname(target), os.path.splitext(os.path.basename(target))[0])
    stem_match = None
    for vid, entry in entries.items():
        candidates = [entry.get('primary_file')] + list(entry.get('files', []))
        for cand in candidates:
            if not isinstance(cand, str) or not cand:
                continue
            norm = canonical_media_path(cand)
            if norm == target:
                return vid, entry
            if stem_match is None and (os.path.dirname(norm), os.path.splitext(os.path.basename(norm))[0]) == target_stem:
                stem_match = (vid, entry)
    return stem_match or (None, None)


def _embed_cover_art(file_path, cover_jpg):
    ext = os.path.splitext(file_path)[1].lower()
    if ext in ('.opus', '.ogg', '.flac'):
        from yt_dlp.postprocessor.embedthumbnail import EmbedThumbnailPP
        pp = EmbedThumbnailPP(yt_dlp.YoutubeDL({'quiet': True}))
        pp.run({'filepath': file_path, 'ext': ext.lstrip('.'), 'thumbnails': [{'filepath': cover_jpg}]})
        return True
    tmp_out = f"{file_path}.covertmp{ext}"
    cmd = [
        'ffmpeg', '-y', '-i', file_path, '-i', cover_jpg,
        '-map', '0:a', '-map', '1:v', '-c:a', 'copy', '-c:v', 'mjpeg',
        '-disposition:v:0', 'attached_pic', '-map_metadata', '0', tmp_out,
    ]
    res = subprocess.run(cmd, capture_output=True, text=True)
    if res.returncode != 0 or not os.path.exists(tmp_out):
        if os.path.exists(tmp_out):
            os.remove(tmp_out)
        return False
    os.replace(tmp_out, file_path)
    return True


def download_subtitles_tracked(target=None, video_id=None, language='en'):
    """Download subtitles without redownloading media; retain prior sidecars on failure."""
    try:
        ensure_history_paths_repaired()
    except Exception as exc:
        print(f'Could not reconcile history before subtitle download: {exc}', file=sys.stderr)
        return False
    history = load_archive(ARCHIVE_JSON)
    entry = None
    vid = str(video_id) if video_id else None
    if vid:
        entry = history.get('entries', {}).get(vid)
    elif target:
        vid, entry = _find_history_entry_for_file(expand_path(target), history=history)
    if not vid or not entry:
        print('Tracked media not found in download_history.json.', file=sys.stderr)
        return False
    media_path = entry.get('primary_file')
    if not isinstance(media_path, str) or not os.path.isfile(expand_path(media_path)):
        print('The tracked media file is missing; restore or redownload it before fetching subtitles.', file=sys.stderr)
        return False
    media_path = expand_path(media_path)
    source_url = entry.get('webpage_url') or entry.get('url') or f'https://www.youtube.com/watch?v={vid}'
    language = str(language or 'en').strip()
    langs = ['all'] if language.lower() == 'all' else [language]
    if any(not re.fullmatch(r'[A-Za-z0-9_-]+', item) for item in langs):
        print('Invalid subtitle language. Use a language code such as en or all.', file=sys.stderr)
        return False
    subtitle_dir = os.path.join(os.path.dirname(media_path), 'Subtitles')
    try:
        os.makedirs(subtitle_dir, exist_ok=True)
    except OSError as exc:
        print(f'Could not create subtitle folder {subtitle_dir}: {exc}', file=sys.stderr)
        return False
    stem = os.path.splitext(os.path.basename(media_path))[0]
    pattern = os.path.join(subtitle_dir, stem + '.%(language)s.%(ext)s')
    backups = []
    try:
        before = {}
        for name in os.listdir(subtitle_dir):
            if name.startswith(stem + '.') and name.lower().endswith(('.srt', '.vtt', '.ass', '.lrc')):
                existing = os.path.join(subtitle_dir, name)
                stat = os.stat(existing)
                before[name] = (stat.st_mtime_ns, stat.st_size)
                backup = create_timestamped_backup(existing, operation='download-subs')
                if not backup:
                    raise RuntimeError(f'Could not back up existing subtitle before overwrite: {existing}')
                backups.append((existing, backup))
        update_progress_state(status='subtitles', message=f'Fetching subtitles ({language}) for {os.path.basename(media_path)}')
        def subtitle_progress(data):
            if WEB_CANCEL_EVENT.is_set():
                raise InterruptedError('Subtitle download cancelled from the web GUI.')
            status = data.get('status')
            if status == 'downloading':
                total = data.get('total_bytes') or data.get('total_bytes_estimate')
                done = data.get('downloaded_bytes')
                pct = done * 100 / total if done is not None and total else None
                if done is not None and total:
                    cli_progress('Subtitles', done, total)
                update_progress_state(status='downloading', title=data.get('info_dict', {}).get('title'),
                                      downloaded=done, total=total, speed=data.get('speed'),
                                      eta=data.get('eta'), percent=pct, message='Downloading subtitle file')
        options = {
            'quiet': True, 'no_warnings': True, 'ignoreconfig': True,
            'skip_download': True, 'writesubtitles': True, 'writeautomaticsub': True,
            'subtitleslangs': langs, 'subtitlesformat': 'srt/vtt/best',
            'outtmpl': {'subtitle': pattern}, 'paths': {'subtitle': subtitle_dir},
            'overwrites': True, 'progress_hooks': [subtitle_progress],
        }
        with yt_dlp.YoutubeDL(options) as ydl:
            ydl.download([source_url])
        candidates = [name for name in os.listdir(subtitle_dir) if name.startswith(stem + '.') and name.lower().endswith(('.srt', '.vtt', '.ass', '.lrc'))]
        created = []
        for name in candidates:
            stat = os.stat(os.path.join(subtitle_dir, name))
            if name not in before or before[name] != (stat.st_mtime_ns, stat.st_size):
                created.append(name)
        if not created:
            print('No new or changed subtitles were available for this media.', file=sys.stderr)
            return False
        print(f'Downloaded subtitles: {os.path.join(subtitle_dir, created[0])}')
        return True
    except Exception as exc:
        restore_backups(backups, label='subtitle backup')
        if WEB_CANCEL_EVENT.is_set():
            for name in os.listdir(subtitle_dir):
                if name.startswith(stem + '.') and name not in before and (name.lower().endswith(('.srt', '.vtt', '.ass', '.lrc')) or name.endswith('.part')):
                    try:
                        os.remove(os.path.join(subtitle_dir, name))
                    except OSError:
                        pass
        print(f'Could not download subtitles: {exc}', file=sys.stderr)
        return False


def _pick_audio_file():
    target = ''
    if shutil.which('yazi'):
        with tempfile.NamedTemporaryFile(prefix='yt_pick_', suffix='.txt', delete=False) as tf:
            chooser = tf.name
        try:
            subprocess.run(['yazi', f'--chooser-file={chooser}', AUDIO_DIR], check=False)
            if os.path.exists(chooser):
                with open(chooser, 'r', encoding='utf-8') as f:
                    lines = f.read().strip().splitlines()
                    target = lines[0] if lines else ''
        finally:
            if os.path.exists(chooser):
                os.remove(chooser)
    if not target:
        target = input('Enter audio file path:\n>> ').strip()
    return target


def infer_entry_media_kind(entry):
    if not isinstance(entry, dict):
        return None
    kind = entry.get('media_kind')
    if kind in ('audio', 'video'):
        return kind
    paths = [entry.get('primary_file')] + list(entry.get('files') or [])
    for path in paths:
        if isinstance(path, str):
            ext = os.path.splitext(path)[1].lower()
            if ext in VIDEO_EXTENSIONS:
                return 'video'
            if ext in MEDIA_EXTENSIONS:
                return 'audio'
    return None

def redownload_tracked(target=None, video_id=None, options=None):
    ensure_history_paths_repaired()
    history = load_archive(ARCHIVE_JSON)
    entries = history.get('entries', {})
    vid = video_id
    entry = entries.get(vid) if vid else None
    if not entry:
        if not target:
            target = _pick_audio_file()
        if not target:
            print('No file selected.', file=sys.stderr)
            return False
        file_path = expand_path(target)
        vid, entry = _find_history_entry_for_file(file_path, history=history)
    if not vid or not entry:
        print('Track not found in download_history.json; only files downloaded by pyytdl are supported.', file=sys.stderr)
        return False
    media_kind = infer_entry_media_kind(entry) or 'audio'
    media_type = MEDIA_TYPE_VIDEO if media_kind == 'video' else MEDIA_TYPE_AUDIO
    source_url = entry.get('webpage_url') or entry.get('url') or f'https://www.youtube.com/watch?v={vid}'
    redownload_options = dict(options or {})
    redownload_options['force_redownload'] = True
    primary_file = entry.get('primary_file')
    if not redownload_options.get('output_dir') and isinstance(primary_file, str):
        redownload_options['output_dir'] = os.path.dirname(os.path.expanduser(primary_file))
    backups = []
    update_progress_state(status='backup', message='Backing up existing media before redownload')
    print('Backing up existing media before redownload...')
    paths = [primary_file] + list(entry.get('files') or [])
    media_backups = {os.path.expanduser(path) for path in paths if isinstance(path, str)}
    sidecar_backups = {
        path for path in collect_delete_targets(paths)
        if os.path.splitext(path)[1].lower() in SIDECAR_EXTENSIONS
    }
    try:
        for path in sorted(media_backups | sidecar_backups):
            backup = create_timestamped_backup(path, operation='redownload')
            if backup:
                backups.append((os.path.expanduser(path), backup))
    except OSError as exc:
        print(f'Could not back up existing media before redownload: {exc}', file=sys.stderr)
        return False
    if backups:
        print('Redownload backups retained: ' + ', '.join(backup for _, backup in backups))
    try:
        success = bool(download_youtube(source_url, media_type, redownload_options))
    except Exception:
        success = False
        raise
    finally:
        if 'success' in locals() and not success:
            restore_backups(backups, label='media backup')
    return success


def redownload_cover_art(target=None, timestamp=None, confirm=None, input_fn=input, video_id=None):
    if not check_ffmpeg_available():
        return False
    if video_id:
        tracked = load_archive(ARCHIVE_JSON).get('entries', {}).get(str(video_id)) or {}
        target = tracked.get('primary_file')
        if not target:
            print(f'No active history entry found for {video_id}.', file=sys.stderr)
            return False
    if not target:
        target = _pick_audio_file()
    if not target:
        print('No file selected.', file=sys.stderr)
        return False

    file_path = expand_path(target)
    if not os.path.exists(file_path):
        print(f'File not found: {file_path}', file=sys.stderr)
        return False

    vid, entry = _find_history_entry_for_file(file_path)
    if not vid or not entry:
        print('Track not found in download_history.json; only files downloaded by pyytdl are supported.', file=sys.stderr)
        return False

    source_url = entry.get('webpage_url') or entry.get('url') or f'https://www.youtube.com/watch?v={vid}'
    is_video = infer_entry_media_kind(entry) == 'video'
    update_progress_state(status='processing', title=entry.get('title'), percent=None,
                          message='Refreshing video poster' if is_video else 'Refreshing embedded audio cover')
    image_filter = 'scale=min(1280\\,iw):-2' if is_video else "scale=600:600:force_original_aspect_ratio=decrease,pad=600:600:(ow-iw)/2:(oh-ih)/2:black"

    with tempfile.TemporaryDirectory(prefix='yt_cover_') as tmp:
        cover_jpg = os.path.join(tmp, 'cover.jpg')
        if timestamp:
            info = yt_dlp.YoutubeDL({
                'quiet': True,
                'format': 'bestvideo[height<=1080]/best[height<=1080]/best',
            }).extract_info(source_url, download=False)
            stream_url = info.get('url') or (info.get('requested_formats') or [{}])[0].get('url')
            if not stream_url:
                print('Could not resolve video stream URL for frame capture.', file=sys.stderr)
                return False
            res = subprocess.run(
                ['ffmpeg', '-y', '-ss', str(timestamp), '-i', stream_url, '-frames:v', '1', '-vf', image_filter, '-q:v', '2', cover_jpg],
                capture_output=True, text=True,
            )
            if res.returncode != 0 or not os.path.exists(cover_jpg):
                print('Failed to capture frame at given timestamp.', file=sys.stderr)
                return False
        else:
            yt_dlp.YoutubeDL({
                'quiet': True,
                'skip_download': True,
                'writethumbnail': True,
                'outtmpl': os.path.join(tmp, 'thumb.%(ext)s'),
            }).download([source_url])
            thumbs = [
                os.path.join(tmp, fn) for fn in sorted(os.listdir(tmp))
                if fn.startswith('thumb.') and not fn.endswith('.part')
            ]
            if not thumbs:
                print('Failed to download video thumbnail.', file=sys.stderr)
                return False
            res = subprocess.run(
                ['ffmpeg', '-y', '-i', thumbs[0], '-vf', image_filter, '-q:v', '2', cover_jpg],
                capture_output=True, text=True,
            )
            if res.returncode != 0 or not os.path.exists(cover_jpg):
                print('Failed to process thumbnail image.', file=sys.stderr)
                return False

        should_confirm = (sys.stdin.isatty() and timestamp is not None) if confirm is None else bool(confirm)
        if should_confirm:
            if shutil.which('chafa'):
                subprocess.run(['chafa', '--size=40x20', cover_jpg], check=False)
            elif shutil.which('viu'):
                subprocess.run(['viu', '-w', '40', cover_jpg], check=False)
            elif sys.platform == 'darwin':
                subprocess.run(['open', cover_jpg], check=False)
            ans = input_fn('Apply this cover art? [Y/n]: ').strip().lower()
            if ans in ('n', 'no'):
                print('Cancelled; original cover art kept.')
                return False

        if is_video:
            poster_path = os.path.splitext(file_path)[0] + '.jpg'
            backup = create_timestamped_backup(poster_path, operation='redownload-cover') if os.path.exists(poster_path) else None
            try:
                shutil.copy2(cover_jpg, poster_path)
            except OSError as exc:
                if backup:
                    shutil.copy2(backup, poster_path)
                print(f'Failed to save video poster: {exc}', file=sys.stderr)
                return False
            result_path = poster_path
        else:
            try:
                backup = create_timestamped_backup(file_path, operation='redownload-cover')
            except OSError as exc:
                print(f'Could not back up audio before changing cover art: {exc}', file=sys.stderr)
                return False
            if not _embed_cover_art(file_path, cover_jpg):
                if backup:
                    shutil.copy2(backup, file_path)
                print('Failed to embed cover art.', file=sys.stderr)
                return False
            result_path = file_path

    _refresh_mpd_database()
    mode = f'frame@{timestamp}' if timestamp else 'thumbnail'
    action = 'poster' if is_video else 'cover art'
    print(f'[✓] Updated {action} ({mode}): {result_path}')
    send_alert_notification(f'pyytdl {action.title()} Updated ({mode}): {os.path.basename(file_path)}')
    return True


def delete_entry(args):
    """Delete a tracked entry as one transaction and append a deleted-history record.

    Media files are first moved to same-directory staging folders. Metadata and
    indexes are backed up and updated before staged files are permanently removed;
    if an update fails, both metadata and media are restored.
    """
    ensure_history_paths_repaired()
    history = load_archive(ARCHIVE_JSON)
    entries = history['entries']
    video_id = None
    if args.del_id:
        video_id = str(args.del_id)
    elif args.del_url:
        video_id = extract_video_id_from_url(args.del_url)
        if not video_id:
            try:
                info = yt_dlp.YoutubeDL({'quiet': True}).extract_info(args.del_url, download=False)
                video_id = info.get('id')
            except Exception:
                print('Failed to extract video ID from URL.', file=sys.stderr)
                return False
    elif args.del_path:
        selected_key = canonical_media_path(args.del_path)
        for vid, entry in entries.items():
            paths = [entry.get('primary_file')] + list(entry.get('files') or [])
            if any(isinstance(p, str) and canonical_media_path(p) == selected_key for p in paths):
                video_id = vid
                break
    if not video_id:
        print('No matching video ID found for deletion.', file=sys.stderr)
        return False
    entry = entries.get(video_id)
    if not isinstance(entry, dict):
        print(f'No active history entry found for {video_id}.', file=sys.stderr)
        return False

    file_paths = [entry.get('primary_file')] + list(entry.get('files') or [])
    file_paths.append(entry.get('file'))
    file_paths = list(dict.fromkeys(p for p in file_paths if isinstance(p, str) and p.strip()))
    targets = collect_delete_targets(file_paths)
    other_paths = []
    for other_id, other_entry in entries.items():
        if other_id == video_id or not isinstance(other_entry, dict):
            continue
        other_paths.extend([other_entry.get('primary_file')] + list(other_entry.get('files') or []))
    shared_targets = targets & collect_delete_targets([p for p in other_paths if isinstance(p, str)])
    files_to_stage = sorted(targets - shared_targets)
    playlist_changes = update_mpd_playlists_for_deleted_files(file_paths, dry_run=True)

    if args.dry_run:
        for target in files_to_stage:
            print(f'[dry-run] Would delete file: {target}')
        for target in sorted(shared_targets):
            print(f'[dry-run] Would retain file referenced by another history entry: {target}')
        print(f'[dry-run] Would remove entry {video_id} from active history and append it to deleted history.')
        remove_video_ids_from_archive_files({video_id}, media_kind=None, dry_run=True)
        for playlist in playlist_changes:
            print(f'[dry-run] Would update playlist: {playlist}')
        return True

    deleted_history = load_deleted_history()
    record = {
        'video_id': video_id,
        'deleted_at': datetime.now(timezone.utc).isoformat(),
        'reason': 'user_delete',
        'entry': entry,
        'files_deleted': files_to_stage,
        'shared_files': sorted(shared_targets),
    }
    deleted_history['entries'].append(record)

    metadata_paths = list(dict.fromkeys([
        ARCHIVE_JSON,
        DELETED_HISTORY_JSON,
        *get_archive_cleanup_paths(None),
        *playlist_changes,
    ]))
    existed_before = {path: os.path.isfile(path) for path in metadata_paths}
    backups = {}
    staging = []
    try:
        update_progress_state(status='backup', message='Backing up history and indexes')
        for path in metadata_paths:
            backup = create_timestamped_backup(path, operation='delete')
            if backup:
                backups[path] = backup

        # Stage media in same-directory temp folders so a failed metadata update can roll it back.
        update_progress_state(status='staging', message='Staging files for deletion')
        total_steps = max(1, len(files_to_stage) + 3)
        cli_progress('Delete', 0, total_steps)
        for index, target in enumerate(files_to_stage, 1):
            parent = os.path.dirname(target) or '.'
            stage_dir = tempfile.mkdtemp(prefix='.pyytdl-delete-', dir=parent)
            staged_path = os.path.join(stage_dir, os.path.basename(target))
            staging.append((target, staged_path, stage_dir))
            os.replace(target, staged_path)
            cli_progress('Delete', index, total_steps)
            update_progress_state(status='staging', percent=index * 100 / total_steps,
                                  message=f'Staged {index} of {len(files_to_stage)} files')

        update_progress_state(status='history', percent=(len(files_to_stage) + 1) * 100 / total_steps,
                              message='Updating active and deleted history')
        save_deleted_history(deleted_history)
        del entries[video_id]
        save_archive(ARCHIVE_JSON, history)
        remove_video_ids_from_archive_files({video_id}, media_kind=None, raise_errors=True)
        update_mpd_playlists_for_deleted_files(file_paths)
        cli_progress('Delete', total_steps, total_steps, final=True)
        update_progress_state(status='complete', percent=100, message='Deletion metadata updated')
    except Exception as exc:
        restore_backups(backups, label='metadata backup')
        for path in metadata_paths:
            if not existed_before[path] and os.path.exists(path):
                try:
                    os.remove(path)
                except OSError:
                    pass
        for target, staged_path, stage_dir in reversed(staging):
            try:
                if os.path.exists(staged_path):
                    os.replace(staged_path, target)
                os.rmdir(stage_dir)
            except OSError as restore_error:
                print(f'Failed to restore deleted file {target}: {restore_error}', file=sys.stderr)
        print(f'Deletion rolled back after error: {exc}', file=sys.stderr)
        return False

    cleanup_failures = []
    for target, staged_path, stage_dir in staging:
        try:
            os.remove(staged_path)
            os.rmdir(stage_dir)
        except OSError as exc:
            cleanup_failures.append((target, stage_dir, str(exc)))
    print(f'Removed {video_id} from active history; audit record saved to {DELETED_HISTORY_JSON}.')
    print(f'Deleted media/sidecars: {len(files_to_stage)}; shared files retained: {len(shared_targets)}.')
    print('Updated JSON history, download archives, and MPD playlists.')
    if cleanup_failures:
        for target, stage_dir, message in cleanup_failures:
            print(f'Cleanup pending for {target} in {stage_dir}: {message}', file=sys.stderr)
    _refresh_mpd_database()
    return not cleanup_failures

def main(argv=None):
    if argv is None or isinstance(argv, list):
        args = parse_args(argv)
    else:
        args = argv

    is_valid, err_msg = validate_args(args)
    if not is_valid:
        print(f"Error: {err_msg}", file=sys.stderr)
        return 2

    if getattr(args, 'no_alerts', False) or getattr(args, 'quiet', False):
        os.environ['YTDL_NO_ALERTS'] = '1'

    if getattr(args, 'delete', False):
        success = delete_entry(args)
        return 0 if success else 1
    if getattr(args, 'list_history', False) or getattr(args, 'search_history', None) or getattr(args, 'filter_kind', None):
        list_history(args)
        return 0
    if getattr(args, 'list_deleted', False):
        return 0 if list_deleted_history() else 1
    if getattr(args, 'prune_history', False):
        ok = prune_history(args)
        return 1 if ok is False else 0
    if getattr(args, 'review_metadata', False):
        ok = review_metadata(dry_run=getattr(args, 'dry_run', False))
        return 0 if ok else 1
    if getattr(args, 'edit_metadata', False):
        script_file = os.path.join(os.path.dirname(os.path.abspath(__file__)), 'edit_metadata.sh')
        target = getattr(args, 'url', None)
        cmd = [script_file] + ([target] if target else [])
        if getattr(args, 'dry_run', False):
            cmd.append('--dry-run')
        if getattr(args, 'force', False):
            cmd.append('--force')
        res = subprocess.run(cmd)
        return res.returncode
    if getattr(args, 'backfill_tags', False):
        script_file = os.path.join(os.path.dirname(os.path.abspath(__file__)), 'backfill_tags.py')
        cmd = [sys.executable, script_file]
        if getattr(args, 'dry_run', False):
            cmd.append('--dry-run')
        if getattr(args, 'force', False):
            cmd.append('--force')
        res = subprocess.run(cmd)
        return res.returncode
    if getattr(args, 'backfill_covers', False) or getattr(args, 'redownload_all', False) or getattr(args, 'track_untracked', False):
        repo_dir = os.path.dirname(os.path.abspath(__file__))
        ruytdl_bin = os.path.join(repo_dir, 'tui', 'target', 'release', 'ruytdl')
        if not os.path.isfile(ruytdl_bin):
            ruytdl_bin = os.path.join(repo_dir, 'tui', 'target', 'debug', 'ruytdl')
        if not os.path.isfile(ruytdl_bin):
            print('Error: ruytdl binary not found; build tui/ first.', file=sys.stderr)
            return 1
        flag = '--backfill-covers' if getattr(args, 'backfill_covers', False) else ('--track-untracked' if getattr(args, 'track_untracked', False) else '--redownload-all')
        cmd = [ruytdl_bin, flag]
        if getattr(args, 'dry_run', False):
            cmd.append('--dry-run')
        if getattr(args, 'force', False):
            cmd.append('--force')
        return subprocess.run(cmd).returncode
    if getattr(args, 'redownload', False):
        opts = {}
        if getattr(args, 'output_dir', None):
            opts['output_dir'] = args.output_dir
        if getattr(args, 'quality', None):
            opts['quality'] = normalize_quality_choice(args.quality)
        if getattr(args, 'codec', None) and args.codec != 'opus':
            opts['codec'] = args.codec
        if not getattr(args, 'compact', True):
            opts['compact'] = False
        if getattr(args, 'no_musicbrainz', False):
            opts['no_musicbrainz'] = True
        opts['verbosity'] = resolve_verbosity(args)
        target = getattr(args, 'del_path', None) or getattr(args, 'url', None)
        if getattr(args, 'dry_run', False):
            ensure_history_paths_repaired()
            history = load_archive(ARCHIVE_JSON)
            video_id = getattr(args, 'del_id', None)
            entry = history.get('entries', {}).get(str(video_id)) if video_id else None
            if not entry and target:
                video_id, entry = _find_history_entry_for_file(expand_path(target), history=history)
            if not entry:
                print('Tracked history entry not found; cannot preview redownload.', file=sys.stderr)
                return 1
            print(f"[dry-run] Would redownload {infer_entry_media_kind(entry) or 'audio'}: {entry.get('title') or video_id}")
            print(f"[dry-run] Current file: {entry.get('primary_file') or '(not recorded)'}")
            print(f"[dry-run] Requested options: {opts}")
            return 0
        ok = redownload_tracked(target=target, video_id=getattr(args, 'del_id', None), options=opts)
        return 0 if ok else 1
    if getattr(args, 'redownload_cover', False):
        target = getattr(args, 'del_path', None) or getattr(args, 'url', None)
        if getattr(args, 'del_id', None):
            ensure_history_paths_repaired()
        if getattr(args, 'dry_run', False):
            history = load_archive(ARCHIVE_JSON)
            video_id = getattr(args, 'del_id', None)
            entry = history.get('entries', {}).get(str(video_id)) if video_id else None
            if not entry and target:
                video_id, entry = _find_history_entry_for_file(expand_path(target), history=history)
            if not entry:
                print('Tracked history entry not found; cannot preview artwork refresh.', file=sys.stderr)
                return 1
            video = infer_entry_media_kind(entry) == 'video'
            primary = entry.get('primary_file') or target
            if not isinstance(primary, str):
                print('Tracked media path is missing; cannot preview artwork destination.', file=sys.stderr)
                return 1
            output_path = os.path.splitext(primary)[0] + '.jpg' if video else primary
            action = 'video poster' if video else 'embedded audio cover'
            print(f'[dry-run] Would refresh {action} from ' + (f'frame at {args.timestamp}' if getattr(args, 'timestamp', None) else 'YouTube thumbnail'))
            print(f'[dry-run] Output: {output_path}')
            return 0
        ok = redownload_cover_art(target=target, timestamp=getattr(args, 'timestamp', None),
                                  video_id=getattr(args, 'del_id', None))
        return 0 if ok else 1
    if getattr(args, 'download_subs', False):
        target = getattr(args, 'del_path', None) or getattr(args, 'url', None)
        if getattr(args, 'dry_run', False):
            ensure_history_paths_repaired()
            history = load_archive(ARCHIVE_JSON)
            video_id = getattr(args, 'del_id', None)
            entry = history.get('entries', {}).get(str(video_id)) if video_id else None
            if not entry and target:
                video_id, entry = _find_history_entry_for_file(expand_path(target), history=history)
            if not entry:
                print('Tracked history entry not found; cannot preview subtitle download.', file=sys.stderr)
                return 1
            primary = entry.get('primary_file')
            if not isinstance(primary, str):
                print('Tracked media path is missing; cannot preview subtitle destination.', file=sys.stderr)
                return 1
            subtitle_dir = os.path.join(os.path.dirname(expand_path(primary)), 'Subtitles')
            print(f"[dry-run] Would fetch {getattr(args, 'subtitle_lang', 'en')} subtitles for {entry.get('title') or video_id}")
            print(f'[dry-run] Output folder: {subtitle_dir}')
            return 0
        ok = download_subtitles_tracked(target=target, video_id=getattr(args, 'del_id', None),
                                        language=getattr(args, 'subtitle_lang', 'en'))
        return 0 if ok else 1
    if getattr(args, 'optimize_library', False):
        script_file = os.path.join(os.path.dirname(os.path.abspath(__file__)), 'optimize_library.py')
        cmd = [sys.executable, script_file, '--to-opus']
        if getattr(args, 'dry_run', False):
            cmd.append('--dry-run')
        if getattr(args, 'force', False):
            cmd.append('--force')
        res = subprocess.run(cmd)
        if res.returncode == 0 and not getattr(args, 'dry_run', False):
            ensure_history_paths_repaired()
        return res.returncode
    if getattr(args, 'repair_history', False):
        script_file = os.path.join(os.path.dirname(os.path.abspath(__file__)), 'optimize_library.py')
        cmd = [sys.executable, script_file, '--repair-history']
        if getattr(args, 'dry_run', False):
            cmd.append('--dry-run')
        if getattr(args, 'force', False):
            cmd.append('--force')
        res = subprocess.run(cmd)
        if res.returncode == 0 and not getattr(args, 'dry_run', False):
            ensure_history_paths_repaired()
        return res.returncode
    if getattr(args, 'sync_lyrics', False):
        script_file = os.path.join(os.path.dirname(os.path.abspath(__file__)), 'sync_lyrics.py')
        cmd = [sys.executable, script_file]
        if getattr(args, 'dry_run', False):
            cmd.append('--dry-run')
        if getattr(args, 'force', False):
            cmd.append('--force')
        res = subprocess.run(cmd)
        return res.returncode
    if getattr(args, 'doctor', False):
        ok = run_doctor()
        return 0 if ok else 1
    if getattr(args, 'tui', False):
        return launch_tui(theme=getattr(args, 'theme', None))
    if getattr(args, 'web_gui', False):
        port = getattr(args, 'port', 8080)
        open_browser = not getattr(args, 'no_browser', False)
        start_web_server(port=port, open_browser=open_browser)
        return 0
    if getattr(args, 'info', False):
        url = getattr(args, 'url', None) or input("Enter URL:\n>> ").strip()
        as_json = getattr(args, 'as_json', False)
        verbosity = resolve_verbosity(args)
        success = inspect_media_info(url, as_json=as_json, verbosity=verbosity)
        return 0 if success else 1

    verbosity = resolve_verbosity(args)
    po_token = resolve_po_token(
        user_token=getattr(args, 'po_token', None),
        auto_fetch=getattr(args, 'auto_po_token', False),
        verbosity=verbosity
    )

    media_type = resolve_media_type(
        getattr(args, 'audio', False),
        getattr(args, 'video', False),
        getattr(args, 'playlist', False),
        getattr(args, 'channel', False),
    )

    batch_file = getattr(args, 'batch_file', None)

    if not media_type:
        if batch_file:
            _, media_type = prompt_interactive_download(default_url="batch")
            url = None
        else:
            url, media_type = prompt_interactive_download(getattr(args, 'url', None))
    else:
        url = None if batch_file else (getattr(args, 'url', None) or input("Enter URL:\n>> ").strip())

    options = {}
    if getattr(args, 'output_dir', None):
        options["output_dir"] = args.output_dir
    if getattr(args, 'quality', None):
        options["quality"] = normalize_quality_choice(args.quality)
    if getattr(args, 'codec', None) and args.codec != 'opus':
        options["codec"] = args.codec
    if not getattr(args, 'compact', True):
        options["compact"] = False
    if getattr(args, 'no_musicbrainz', False):
        options["no_musicbrainz"] = True
    if po_token:
        options["po_token"] = po_token
    options["verbosity"] = verbosity

    if batch_file:
        urls = load_batch_urls(batch_file)
        if not urls:
            print(f"No valid URLs found in batch file: {batch_file}", file=sys.stderr)
            return 1
        if getattr(args, 'dry_run', False):
            batch_kind = 'audio' if media_type in (MEDIA_TYPE_AUDIO, MEDIA_TYPE_PLAYLIST_AUDIO, MEDIA_TYPE_CHANNEL_AUDIO) else 'video'
            print(f'[dry-run] Would download {len(urls)} {batch_kind} item(s):')
            for u in urls:
                print(f'  {u}')
            print(f'[dry-run] Options: {options}')
            return 0
        if verbosity >= VERBOSITY_NORMAL:
            print(f"[*] Found {len(urls)} URLs in batch file: {batch_file}")
        failed = 0
        for idx, u in enumerate(urls, 1):
            if verbosity >= VERBOSITY_NORMAL:
                print(f"\n[*] [{idx}/{len(urls)}] Processing batch item: {u}")
            success = download_youtube(u, media_type, options if options else None)
            if success is False:
                failed += 1
        if failed > 0:
            print(f"\n[!] Batch download completed with {failed} failure(s).", file=sys.stderr)
            send_alert_notification(f'pyytdl Batch Complete: {len(urls) - failed}/{len(urls)} succeeded ({failed} failed)')
            return 1
        if verbosity >= VERBOSITY_NORMAL:
            print(f"\n[*] Successfully processed all {len(urls)} batch URLs.")
        send_alert_notification(f'pyytdl Batch Complete: {len(urls)}/{len(urls)} succeeded')
        return 0

    if getattr(args, 'dry_run', False):
        kind = 'audio' if media_type in (MEDIA_TYPE_AUDIO, MEDIA_TYPE_PLAYLIST_AUDIO, MEDIA_TYPE_CHANNEL_AUDIO) else 'video'
        print(f'[dry-run] Would download {kind}: {url}')
        print(f'[dry-run] Options: {options}')
        return 0

    success = download_youtube(url, media_type, options if options else None)
    return 0 if success is not False else 1

if __name__ == "__main__":
    sys.exit(main())
