#!/usr/bin/env bash
# Interactive audio metadata editor: yazi (file picker) -> nvim (edit with original reference) -> ffmpeg -c copy -> rmpc update
set -euo pipefail
export PATH="/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:$PATH"

MUSIC_DIR="${YT_DOWNLOAD_DIR:-$HOME/Documents/Personal/Yt-Music}"
MPD_MUSIC_DIR="$HOME/Documents/Personal/mpd/music"
FILE="${1:-}"

if [ "$FILE" = "--selected" ]; then
  REL_FILE="${2:-}"
  if [ -z "$REL_FILE" ]; then
    REL_FILE="$(rmpc song 2>/dev/null | jq -r '.file // empty' || true)"
  fi
  if [ -n "$REL_FILE" ] && [ -f "$MPD_MUSIC_DIR/$REL_FILE" ]; then
    FILE="$(readlink -f "$MPD_MUSIC_DIR/$REL_FILE" 2>/dev/null || echo "$MPD_MUSIC_DIR/$REL_FILE")"
  else
    FILE=""
  fi
elif [ "$FILE" = "--current" ]; then
  REL_FILE="$(rmpc song 2>/dev/null | jq -r '.file // empty' || true)"
  if [ -n "$REL_FILE" ] && [ -f "$MPD_MUSIC_DIR/$REL_FILE" ]; then
    FILE="$(readlink -f "$MPD_MUSIC_DIR/$REL_FILE" 2>/dev/null || echo "$MPD_MUSIC_DIR/$REL_FILE")"
  else
    FILE=""
  fi
fi

if [ -z "$FILE" ]; then
  if ! command -v yazi >/dev/null 2>&1; then
    echo "Error: yazi is not installed." >&2
    exit 1
  fi
  CHOOSER_TMP="$(mktemp)"
  trap 'rm -f "$CHOOSER_TMP"' EXIT
  yazi --chooser-file="$CHOOSER_TMP" "$MUSIC_DIR"
  FILE="$(head -n 1 "$CHOOSER_TMP" || true)"
fi

if [ -z "$FILE" ] || [ ! -f "$FILE" ]; then
  echo "No file selected."
  exit 0
fi

META_TMP="$(mktemp "${TMPDIR:-/tmp}/ytdl_meta_XXXXXX.conf")"
trap 'rm -f "$META_TMP" "${CHOOSER_TMP:-}"' EXIT

python3 - "$FILE" "$META_TMP" "$MUSIC_DIR/download_history.json" <<'PY'
import json, os, subprocess, sys

audio_file, out_tmp, hist_path = sys.argv[1], sys.argv[2], sys.argv[3]
res = subprocess.run(
    ["ffprobe", "-v", "quiet", "-print_format", "json", "-show_format", audio_file],
    capture_output=True, text=True,
)
tags = {}
if res.returncode == 0 and res.stdout.strip():
    tags = {k.lower(): v for k, v in (json.loads(res.stdout).get("format", {}).get("tags") or {}).items()}

yt_url = ""
raw_yt_title = ""
if os.path.exists(hist_path):
    try:
        with open(hist_path, "r", encoding="utf-8") as f:
            norm = os.path.normpath(audio_file)
            for e in (json.load(f).get("entries") or {}).values():
                files = [os.path.normpath(p) for p in ([e.get("primary_file")] + (e.get("files") or [])) if p]
                if norm in files:
                    yt_url = e.get("webpage_url", "")
                    raw_yt_title = e.get("title", "")
                    break
    except Exception:
        pass

fields = ("title", "artist", "album", "album_artist", "composer", "genre", "comment", "track", "date")
lines = [
    "# ── Original Reference Metadata (read-only) ─────────────────────────",
    f"# File:         {audio_file}",
]
if raw_yt_title:
    lines.append(f"# YT Title:     {raw_yt_title}")
if yt_url:
    lines.append(f"# YT URL:       {yt_url}")
for k in fields:
    lines.append(f"# {k:<12}: {tags.get(k, '')}")
lines.append("#")
lines.append("# Edit values below, save (:wq), and quit. Clear all lines to cancel.")
lines.append("# ──────────────────────────────────────────────────────────────────")
for k in fields:
    lines.append(f"{k}={tags.get(k, '')}")

with open(out_tmp, "w", encoding="utf-8") as f:
    f.write("\n".join(lines) + "\n")
PY

BEFORE_HASH="$(shasum -a 256 "$META_TMP" | awk '{print $1}')"
"${EDITOR:-nvim}" "$META_TMP"
AFTER_HASH="$(shasum -a 256 "$META_TMP" | awk '{print $1}')"

if [ "$BEFORE_HASH" = "$AFTER_HASH" ]; then
  echo "No changes made."
  exit 0
fi

python3 - "$FILE" "$META_TMP" <<'PY'
import os, subprocess, sys

audio_file, meta_tmp = sys.argv[1], sys.argv[2]
updates = {}
with open(meta_tmp, "r", encoding="utf-8") as f:
    for line in f:
        s = line.strip()
        if not s or s.startswith("#") or "=" not in s:
            continue
        k, v = s.split("=", 1)
        k = k.strip().lower()
        if k in ("title", "artist", "album", "album_artist", "composer", "genre", "comment", "track", "date"):
            updates[k] = v.strip()

if not updates:
    print("Aborted: no metadata keys found.")
    sys.exit(0)

ext = os.path.splitext(audio_file)[1]
tmp_out = f"{audio_file}.tagtmp{ext}"
cmd = ["ffmpeg", "-y", "-i", audio_file, "-c", "copy", "-map_metadata", "0"]
for k, v in updates.items():
    cmd.extend(["-metadata", f"{k}={v}"])
cmd.append(tmp_out)

res = subprocess.run(cmd, capture_output=True, text=True)
if res.returncode == 0 and os.path.exists(tmp_out):
    os.replace(tmp_out, audio_file)
    print(f"Updated metadata: {os.path.basename(audio_file)}")
else:
    if os.path.exists(tmp_out):
        os.remove(tmp_out)
    print(f"ffmpeg failed: {res.stderr[-200:]}", file=sys.stderr)
    sys.exit(1)
PY

if command -v rmpc >/dev/null 2>&1; then
  rmpc update >/dev/null 2>&1 || true
fi
