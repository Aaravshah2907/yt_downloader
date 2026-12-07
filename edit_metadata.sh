#!/usr/bin/env bash
# Interactive audio metadata editor: yazi (single or multi-select) -> nvim (with original reference) -> ffmpeg -c copy -> rmpc update
set -euo pipefail
export PATH="/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:$PATH"

DRY_RUN=0
FILTERED_ARGS=()
for arg in "$@"; do
  if [ "$arg" = "--dry-run" ]; then
    DRY_RUN=1
  else
    FILTERED_ARGS+=("$arg")
  fi
done
if [ "${#FILTERED_ARGS[@]}" -gt 0 ]; then
  set -- "${FILTERED_ARGS[@]}"
else
  set --
fi

MUSIC_DIR="${YT_DOWNLOAD_DIR:-$HOME/Documents/Personal/Yt-Music}"
MPD_MUSIC_DIR="$HOME/Documents/Personal/mpd/music"
FILES=()
CLEANUP_LIST=""

resolve_mpd_rel() {
  local rel="$1"
  if [ -n "$rel" ] && [ -f "$MPD_MUSIC_DIR/$rel" ]; then
    readlink -f "$MPD_MUSIC_DIR/$rel" 2>/dev/null || echo "$MPD_MUSIC_DIR/$rel"
  fi
}

if [ "${1:-}" = "--selected-file" ] && [ -n "${2:-}" ]; then
  CLEANUP_LIST="$2"
  while IFS= read -r rel; do
    [ -z "$rel" ] && continue
    abs="$(resolve_mpd_rel "$rel")"
    [ -n "$abs" ] && FILES+=("$abs")
  done < "$2"
  rm -f "$CLEANUP_LIST" 2>/dev/null || true
elif [ "${1:-}" = "--selected" ]; then
  rel="${2:-}"
  [ -z "$rel" ] && rel="$(rmpc song 2>/dev/null | jq -r '.file // empty' || true)"
  abs="$(resolve_mpd_rel "$rel")"
  [ -n "$abs" ] && FILES+=("$abs")
elif [ "${1:-}" = "--current" ]; then
  rel="$(rmpc song 2>/dev/null | jq -r '.file // empty' || true)"
  abs="$(resolve_mpd_rel "$rel")"
  [ -n "$abs" ] && FILES+=("$abs")
elif [ "$#" -gt 0 ]; then
  for arg in "$@"; do
    [ -f "$arg" ] && FILES+=("$arg")
  done
fi

if [ "${#FILES[@]}" -eq 0 ]; then
  if [ "${1:-}" = "--selected-file" ] || [ "${1:-}" = "--selected" ]; then
    rel="$(rmpc song 2>/dev/null | jq -r '.file // empty' || true)"
    abs="$(resolve_mpd_rel "$rel")"
    [ -n "$abs" ] && FILES+=("$abs")
  fi
fi

if [ "${#FILES[@]}" -eq 0 ]; then
  if ! command -v yazi >/dev/null 2>&1; then
    echo "Error: yazi is not installed." >&2
    exit 1
  fi
  CHOOSER_TMP="$(mktemp)"
  trap 'rm -f "$CHOOSER_TMP"' EXIT
  yazi --chooser-file="$CHOOSER_TMP" "$MUSIC_DIR"
  while IFS= read -r picked; do
    [ -f "$picked" ] && FILES+=("$picked")
  done < "$CHOOSER_TMP"
fi

if [ "${#FILES[@]}" -eq 0 ]; then
  echo "No file selected."
  exit 0
fi

META_TMP="$(mktemp "${TMPDIR:-/tmp}/ytdl_meta_XXXXXX.conf")"
trap 'rm -f "$META_TMP" "${CHOOSER_TMP:-}"' EXIT

python3 - "$META_TMP" "$MUSIC_DIR/download_history.json" "${FILES[@]}" <<'PY'
import json, os, subprocess, sys

out_tmp, hist_path, files = sys.argv[1], sys.argv[2], sys.argv[3:]

def probe(f):
    res = subprocess.run(["ffprobe", "-v", "quiet", "-print_format", "json", "-show_format", f], capture_output=True, text=True)
    if res.returncode == 0 and res.stdout.strip():
        return {k.lower(): v for k, v in (json.loads(res.stdout).get("format", {}).get("tags") or {}).items()}
    return {}

if len(files) == 1:
    audio_file = files[0]
    tags = probe(audio_file)
    yt_url, raw_yt_title = "", ""
    if os.path.exists(hist_path):
        try:
            with open(hist_path, "r", encoding="utf-8") as f:
                norm = os.path.normpath(audio_file)
                for e in (json.load(f).get("entries") or {}).values():
                    e_files = [os.path.normpath(p) for p in ([e.get("primary_file")] + (e.get("files") or [])) if p]
                    if norm in e_files:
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
    if raw_yt_title: lines.append(f"# YT Title:     {raw_yt_title}")
    if yt_url: lines.append(f"# YT URL:       {yt_url}")
    for k in fields:
        lines.append(f"# {k:<12}: {tags.get(k, '')}")
    lines.append("#")
    lines.append("# Edit values below, save (:wq), and quit.")
    lines.append("# ──────────────────────────────────────────────────────────────────")
    for k in fields:
        lines.append(f"{k}={tags.get(k, '')}")
else:
    all_tags = [probe(f) for f in files]
    fields = ("artist", "album", "album_artist", "composer", "genre", "comment", "date")
    lines = [
        f"# ── Batch Metadata Edit ({len(files)} files selected) ───────────────────",
        "# Leave a field blank to keep each file's existing value unchanged.",
    ]
    for f in files[:20]:
        lines.append(f"#   - {os.path.basename(f)}")
    if len(files) > 20:
        lines.append(f"#   ... and {len(files) - 20} more")
    lines.append("# ──────────────────────────────────────────────────────────────────")
    for k in fields:
        vals = {t.get(k, "") for t in all_tags}
        shared = next(iter(vals)) if len(vals) == 1 else ""
        lines.append(f"{k}={shared}")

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

if [ "$DRY_RUN" -eq 1 ]; then
  python3 - "$META_TMP" "${FILES[@]}" <<'PY'
import os, sys
meta_tmp, files = sys.argv[1], sys.argv[2:]
updates = {}
with open(meta_tmp, "r", encoding="utf-8") as f:
    for line in f:
        s = line.strip()
        if not s or s.startswith("#") or "=" not in s:
            continue
        k, v = s.split("=", 1)
        k, v = k.strip().lower(), v.strip()
        if k in ("title", "artist", "album", "album_artist", "composer", "genre", "comment", "track", "date") and v:
            updates[k] = v
print(f"[dry-run] Would update {len(files)} audio file(s):")
for path in files:
    print(f"  {path}")
for key, value in updates.items():
    print(f"  {key}={value}")
PY
  exit 0
fi

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
python3 - "$SCRIPT_DIR" "$META_TMP" "${FILES[@]}" <<'PY'
import os, subprocess, sys

repo_dir, meta_tmp, files = sys.argv[1], sys.argv[2], sys.argv[3:]
if repo_dir not in sys.path:
    sys.path.insert(0, repo_dir)
from backup_utils import create_timestamped_backup
batch_mode = len(files) > 1
updates = {}
with open(meta_tmp, "r", encoding="utf-8") as f:
    for line in f:
        s = line.strip()
        if not s or s.startswith("#") or "=" not in s:
            continue
        k, v = s.split("=", 1)
        k = k.strip().lower()
        v = v.strip()
        if k in ("title", "artist", "album", "album_artist", "composer", "genre", "comment", "track", "date"):
            if batch_mode and not v:
                continue
            updates[k] = v

if not updates:
    print("No non-empty updates to apply.")
    sys.exit(0)

ok = 0
for audio_file in files:
    try:
        backup = create_timestamped_backup(audio_file, operation="edit-metadata")
    except OSError as exc:
        print(f"Could not back up {os.path.basename(audio_file)}: {exc}", file=sys.stderr)
        continue
    if not backup:
        print(f"Could not back up {os.path.basename(audio_file)}: file missing.", file=sys.stderr)
        continue
    ext = os.path.splitext(audio_file)[1]
    tmp_out = f"{audio_file}.tagtmp{ext}"
    cmd = ["ffmpeg", "-y", "-i", audio_file, "-c", "copy", "-map_metadata", "0"]
    for k, v in updates.items():
        cmd.extend(["-metadata", f"{k}={v}"])
    cmd.append(tmp_out)
    res = subprocess.run(cmd, capture_output=True, text=True)
    if res.returncode == 0 and os.path.exists(tmp_out):
        os.replace(tmp_out, audio_file)
        print(f"Backup retained: {backup}")
        ok += 1
    else:
        if os.path.exists(tmp_out):
            os.remove(tmp_out)
        print(f"ffmpeg failed on {os.path.basename(audio_file)}: {res.stderr[-150:]}", file=sys.stderr)

print(f"Updated metadata on {ok}/{len(files)} file(s).")
PY

if command -v rmpc >/dev/null 2>&1; then
  rmpc update >/dev/null 2>&1 || true
fi
