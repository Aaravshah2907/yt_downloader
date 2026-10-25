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
from datetime import datetime, timezone
from urllib.parse import urlparse, parse_qs

def sanitize_filename(name):
    if not name: return "Unknown"
    invalid_chars = ['\\', '|', '*', '?', '"', '<', '>', ':', '/']
    for char in invalid_chars:
        name = name.replace(char, '.')
    return name.strip()

def expand_path(path):
    return os.path.expanduser(path)

VIDEO_DIR = expand_path('~/Documents/Personal/Yt-Videos/')
AUDIO_DIR = expand_path('~/Documents/Personal/Yt-Music/')
ARCHIVE_JSON = os.path.join(AUDIO_DIR, 'download_history.json')
ARCHIVE_TXT_AUDIO = os.path.join(AUDIO_DIR, 'archive_audio.txt')
ARCHIVE_TXT_VIDEO = os.path.join(VIDEO_DIR, 'archive_video.txt')
LEGACY_ARCHIVE_TXT = os.path.join(AUDIO_DIR, 'archive.txt')
HISTORY_SCHEMA_VERSION = 2
MEDIA_EXTENSIONS = ('.mp3', '.mp4', '.m4a', '.webm', '.mkv', '.opus', '.wav')
SIDECAR_EXTENSIONS = ('.info.json', '.jpg', '.webp', '.png', '.jpeg', '.description', '.srt', '.vtt')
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

    for media in list(targets):
        media_base, _ = os.path.splitext(media)
        for ext in SIDECAR_EXTENSIONS:
            targets.add(media_base + ext)
    return {p for p in targets if os.path.exists(p)}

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
    mapping = {
        '720': '720p',
        '1080': '1080p',
    }
    return mapping.get(quality, quality)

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
                backup = f"{archive_path}.corrupted.{int(datetime.now(timezone.utc).timestamp())}"
                shutil.copy2(archive_path, backup)
                print(f"[!] Warning: Corrupted archive detected at {archive_path}; backed up to {backup}", file=sys.stderr)
            except Exception:
                pass
            return normalize_history_schema({})
    return normalize_history_schema({})

def save_archive(archive_path, data):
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

def remove_video_ids_from_archive_files(video_ids, media_kind=None, dry_run=False):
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
            with open(archive_path, 'w', encoding='utf-8') as f:
                f.writelines(kept_lines)
        except Exception as e:
            print(f'Error updating {archive_path}: {e}')

def list_history(args=None):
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

def prune_history(args):
    history = load_archive(ARCHIVE_JSON)
    entries = history['entries']
    if not entries:
        print('History is empty. Nothing to prune.')
        return
    min_valid_media_bytes = MIN_VALID_MEDIA_BYTES
    user_min_kb = getattr(args, 'prune_min_kb', None)
    if user_min_kb is not None:
        min_valid_media_bytes = max(int(user_min_kb), 0) * 1024

    removed_by_media = {'audio': set(), 'video': set(), 'unknown': set()}
    normalized_updates = 0
    deleted_files = 0
    for video_id in list(entries.keys()):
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

        if not existing_files and not primary_file:
            media_kind = normalized.get('media_kind') if normalized.get('media_kind') in ('audio', 'video') else 'unknown'
            removed_by_media[media_kind].add(video_id)
            if not args.dry_run:
                for target in sorted(collect_delete_targets(original_paths)):
                    try:
                        os.remove(target)
                        deleted_files += 1
                    except Exception as e:
                        print(f'Error deleting orphaned file {target}: {e}')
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
        return

    if removed_count or normalized_updates:
        save_archive(ARCHIVE_JSON, history)
    if removed_by_media['audio']:
        remove_video_ids_from_archive_files(removed_by_media['audio'], media_kind='audio')
    if removed_by_media['video']:
        remove_video_ids_from_archive_files(removed_by_media['video'], media_kind='video')
    if removed_by_media['unknown']:
        remove_video_ids_from_archive_files(removed_by_media['unknown'], media_kind=None)

    print(f'Pruned history: removed={removed_count}, normalized={normalized_updates}, deleted_files={deleted_files}, remaining={len(entries)}, min_size={min_valid_media_bytes} bytes')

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

def download_youtube(url, media_type, options=None):
    """Download YouTube content.
    `options` may include {'quality': '1080p' or '720p', 'output_dir': str} to override format/destination.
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

    def progress_hook(d):
        if verbosity == VERBOSITY_QUIET:
            return
        status = d.get('status')
        if status == 'downloading':
            title = (d.get('info_dict') or {}).get('title', '')
            title_part = f" {title[:40]}" if title else ''
            downloaded = d.get('downloaded_bytes', 0)
            total = d.get('total_bytes') or d.get('total_bytes_estimate') or 0
            speed = d.get('speed') or 0
            eta = d.get('eta') or 0
            if total:
                pct = min(downloaded / total * 100, 100)
                filled = int(pct / 5)   # 20-char bar
                bar = '█' * filled + '░' * (20 - filled)
                speed_str = f"{speed/1024/1024:.1f}MB/s" if speed >= 1024*1024 else (f"{speed/1024:.0f}KB/s" if speed else "?")
                eta_str = f"{eta//60}m{eta%60:02d}s" if eta >= 60 else (f"{eta}s" if eta else "?")
                print(f"\r  [{bar}] {pct:5.1f}%  {speed_str}  ETA {eta_str}{title_part}   ", end='', flush=True)
            else:
                mb = downloaded / 1024 / 1024
                print(f"\r  Downloading{title_part}… {mb:.1f}MB   ", end='', flush=True)
        elif status == 'finished':
            # Clear the progress line; cleanup_hook will print the final message
            print(f"\r  {' ' * 70}\r", end='', flush=True)
        elif status == 'error':
            print()  # newline after interrupted progress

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

            if d.get('postprocessor') == 'FFmpegMetadata':
                filename = info.get('filepath') or info.get('_filename')
                if filename:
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
        'overwrites': False,
        # We still use the internal archive for speed, but our JSON will store the readable details
        'download_archive': get_download_archive_path(media_kind),
        'ignoreconfig': True,
        'user_agent': 'Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36',
        'referer': 'https://www.google.com/',
        'extractor_args': {'youtube': {'player_client': ['mweb', 'android', 'ios', 'web']}},
        'postprocessor_hooks': [cleanup_hook],
        'progress_hooks': [progress_hook],
        'nocheckcertificate': True,
        # Keep downloads focused on the media file itself to avoid sidecar clutter.
        'writesubtitles': False,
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
        ydl_opts.update({
            'format': fmt,
            'outtmpl': os.path.join(
                path_video,
                '%(playlist_title)s/%(playlist_index)03d - %(title)s.%(ext)s' if media_type == MEDIA_TYPE_PLAYLIST_VIDEO else '%(title)s.%(ext)s'
            ),
            'merge_output_format': 'mp4',
            'noplaylist': media_type == MEDIA_TYPE_VIDEO,
        })
    elif media_type == MEDIA_TYPE_CHANNEL_VIDEO:
        # Channel/user video download — group by channel name
        quality = normalize_quality_choice((options or {}).get('quality')) or '1080p'
        fmt = build_video_format_selector(quality)
        ydl_opts.update({
            'format': fmt,
            'outtmpl': os.path.join(path_video, '%(channel)s/%(title)s.%(ext)s'),
            'merge_output_format': 'mp4',
            'noplaylist': False,
        })
    elif media_type in [MEDIA_TYPE_AUDIO, MEDIA_TYPE_PLAYLIST_AUDIO]:
        # Audio download
        ydl_opts.update({
            'format': 'bestaudio/best',
            'outtmpl': os.path.join(
                path_audio,
                '%(playlist_title)s/%(playlist_index)03d - %(title)s.%(ext)s' if media_type == MEDIA_TYPE_PLAYLIST_AUDIO else '%(title)s.%(ext)s'
            ),
            'noplaylist': media_type == MEDIA_TYPE_AUDIO,
        })
        ydl_opts['postprocessors'].insert(0, {
            'key': 'FFmpegExtractAudio',
            'preferredcodec': 'mp3',
            'preferredquality': '320',
        })
    elif media_type == MEDIA_TYPE_CHANNEL_AUDIO:
        # Channel/user audio download — group by channel name
        ydl_opts.update({
            'format': 'bestaudio/best',
            'outtmpl': os.path.join(path_audio, '%(channel)s/%(title)s.%(ext)s'),
            'noplaylist': False,
        })
        ydl_opts['postprocessors'].insert(0, {
            'key': 'FFmpegExtractAudio',
            'preferredcodec': 'mp3',
            'preferredquality': '320',
        })

    try:
        with yt_dlp.YoutubeDL(ydl_opts) as ydl:
            ydl.download([url])
        if verbosity >= VERBOSITY_NORMAL:
            print('\n[*] Download sequence completed.')
        return True
    except Exception as e:
        print(f"\n[!] Error: {e}", file=sys.stderr)
        return False

def parse_args(args=None):
    parser = argparse.ArgumentParser(
        description="YouTube audio/video and playlist downloader with embedded cover art metadata and history tracking."
    )
    group = parser.add_mutually_exclusive_group()
    group.add_argument('-a', '--audio', action='store_true', help='Download single track audio (MP3 with embedded cover art)')
    group.add_argument('-v', '--video', action='store_true', help='Download single video (MP4 with embedded cover art metadata)')
    parser.add_argument('-p', '--playlist', action='store_true', help='Treat URL as a playlist (downloads all tracks/videos into a playlist folder)')
    parser.add_argument('-c', '--channel', action='store_true', help='Treat URL as a channel or user page (downloads all videos/audio into a channel-named folder)')
    parser.add_argument('-b', '--batch-file', help='Path to a text file containing YouTube URLs (one per line) for batch download')
    parser.add_argument('-o', '--output-dir', help='Custom directory to save downloaded media files (overrides default folders)')
    parser.add_argument('-q', '--quality', choices=['1080p', '720p', 'best', '1080', '720'], help='Preferred video quality format (default: 1080p with fallback to 720p)')
    parser.add_argument('--po-token', help='PO token as CLIENT.CONTEXT+TOKEN (e.g. web.gvs+... or android.gvs+...)')
    parser.add_argument('--auto-po-token', action='store_true', help='Automatically fetch an Android PO token using yt-dlp to bypass bot detection')
    parser.add_argument('--dry-run', action='store_true', help='Preview delete or prune history changes without deleting files or modifying history')
    verbosity_group = parser.add_mutually_exclusive_group()
    verbosity_group.add_argument('--quiet', action='store_true', help='Reduce console output to errors only')
    verbosity_group.add_argument('--verbose', action='store_true', help='Enable detailed verbose yt-dlp logging output')
    maintenance_group = parser.add_mutually_exclusive_group()
    maintenance_group.add_argument('-d', '--delete', action='store_true', help='Delete a previously downloaded entry from disk and archive history')
    maintenance_group.add_argument('--list-history', action='store_true', help='List all tracked download history entries and their disk status')
    maintenance_group.add_argument('--prune-history', action='store_true', help='Clean up missing or invalid files from history tracking')
    maintenance_group.add_argument('--doctor', '--check', dest='doctor', action='store_true', help='Run a system reliability check on dependencies, permissions, and archive integrity')
    parser.add_argument('--id', dest='del_id', help='Video ID to delete with --delete')
    parser.add_argument('--url', dest='del_url', help='Video URL to delete with --delete')
    parser.add_argument('--path', dest='del_path', help='Exact file path to delete with --delete')
    parser.add_argument('--prune-min-kb', type=int, help='For --prune-history, minimum file size in KB (smaller files are treated as invalid)')
    parser.add_argument('--json', dest='as_json', action='store_true', help='Output history in machine-readable JSON format')
    parser.add_argument('--search-history', dest='search_history', help='Search history entries by title or video ID (case-insensitive)')
    parser.add_argument('--filter', dest='filter_kind', choices=['audio', 'video', 'present', 'missing'], help='Filter history by media kind or disk presence')
    parser.add_argument('--info', action='store_true', help='Preview metadata for the given video or playlist URL without downloading')
    parser.add_argument('url', nargs='?', help='YouTube video or playlist URL to download')
    return parser.parse_args(args)

def delete_entry(args):
    # Resolve identifier to video ID and file path
    history = load_archive(ARCHIVE_JSON)
    entries = history['entries']
    video_id = None
    file_path = None
    if args.del_id:
        video_id = args.del_id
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
        # Find entry matching the path
        expanded_path = expand_path(args.del_path)
        for vid, entry in entries.items():
            if entry.get('primary_file') == expanded_path or expanded_path in entry.get('files', []):
                video_id = vid
                file_path = expanded_path
                break
    if not video_id:
        print('No matching video ID found for deletion.', file=sys.stderr)
        return False
    # Determine file path from history if not already known
    file_paths = []
    if not file_path:
        entry = entries.get(video_id)
        if entry:
            file_path = entry.get('primary_file')
            file_paths.extend(entry.get('files', []))
    if file_path:
        file_paths.append(file_path)
    media_kind = (entries.get(video_id, {}) or {}).get('media_kind')
    cleanup_kind = media_kind if media_kind in ('audio', 'video') else None
    deleted_any = False
    targets = collect_delete_targets(file_paths)
    action_word = 'Would delete' if args.dry_run else 'Deleted'
    for target in sorted(targets):
        if args.dry_run:
            print(f'{action_word} file: {target}')
            deleted_any = True
            continue
        try:
            os.remove(target)
            deleted_any = True
            print(f'{action_word} file: {target}')
        except Exception as e:
            print(f'Error deleting file: {e}', file=sys.stderr)
    if not deleted_any and file_path:
        print(f'No file found on disk for stored path: {file_path}')
    # Remove from JSON archive
    if video_id in entries:
        if args.dry_run:
            print(f'[dry-run] Would remove entry {video_id} from download_history.json')
        else:
            del entries[video_id]
            save_archive(ARCHIVE_JSON, history)
            print(f'Removed entry {video_id} from download_history.json')
    remove_video_ids_from_archive_files({video_id}, media_kind=cleanup_kind, dry_run=args.dry_run)
    if args.dry_run:
        print('[dry-run] Would update archive files')
    else:
        print('Updated archive files')
    return True

def main(argv=None):
    if argv is None or isinstance(argv, list):
        args = parse_args(argv)
    else:
        args = argv

    is_valid, err_msg = validate_args(args)
    if not is_valid:
        print(f"Error: {err_msg}", file=sys.stderr)
        return 2

    if getattr(args, 'delete', False):
        success = delete_entry(args)
        return 0 if success else 1
    if getattr(args, 'list_history', False) or getattr(args, 'search_history', None) or getattr(args, 'filter_kind', None):
        list_history(args)
        return 0
    if getattr(args, 'prune_history', False):
        prune_history(args)
        return 0
    if getattr(args, 'doctor', False):
        ok = run_doctor()
        return 0 if ok else 1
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
    if po_token:
        options["po_token"] = po_token
    options["verbosity"] = verbosity

    if batch_file:
        urls = load_batch_urls(batch_file)
        if not urls:
            print(f"No valid URLs found in batch file: {batch_file}", file=sys.stderr)
            return 1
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
            return 1
        if verbosity >= VERBOSITY_NORMAL:
            print(f"\n[*] Successfully processed all {len(urls)} batch URLs.")
        return 0

    success = download_youtube(url, media_type, options if options else None)
    return 0 if success is not False else 1

if __name__ == "__main__":
    sys.exit(main())
