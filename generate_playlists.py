#!/usr/bin/env python3
"""Generate genre-based and Cosmere .m3u playlists in ~/Documents/Personal/mpd/playlists/."""
import argparse
import json
import os
import subprocess

from backup_utils import load_shared_env, prune_backup_dirs

load_shared_env()
MUSIC_DIR = os.path.expanduser(os.environ.get("YT_DOWNLOAD_DIR") or "~/Documents/Personal/Yt-Music")
PLAYLIST_DIR = os.path.expanduser(os.environ.get("MPD_PLAYLIST_DIR") or "~/Documents/Personal/mpd/playlists")


def main():
    parser = argparse.ArgumentParser(description="Generate genre and Cosmere .m3u playlists for MPD/rmpc.")
    parser.add_argument("--dry-run", action="store_true", help="Preview playlist counts without writing files")
    args = parser.parse_args()

    buckets = {}
    for dp, dirs, fns in os.walk(MUSIC_DIR):
        prune_backup_dirs(dirs)
        for fn in sorted(fns):
            if not fn.lower().endswith((".mp3", ".m4a", ".opus")):
                continue
            fp = os.path.join(dp, fn)
            rel = os.path.relpath(fp, MUSIC_DIR)
            mpd_entry = os.path.join("Yt-Music", rel)
            res = subprocess.run(["ffprobe", "-v", "quiet", "-print_format", "json", "-show_format", fp], capture_output=True, text=True)
            tags = {k.lower(): v for k, v in (json.loads(res.stdout).get("format", {}).get("tags") or {}).items()} if res.returncode == 0 and res.stdout.strip() else {}

            genre = (tags.get("genre") or "Music").strip()
            buckets.setdefault(genre, []).append(mpd_entry)

            low = (rel + " " + (tags.get("album") or "")).lower()
            if any(k in low for k in ("cosmere", "kaladin", "stormlight", "mistborn", "tress", "radiant")):
                buckets.setdefault("Cosmere", []).append(mpd_entry)

    os.makedirs(PLAYLIST_DIR, exist_ok=True)
    for name, tracks in sorted(buckets.items()):
        if len(tracks) < 2:
            continue
        safe = "".join("." if c in '\\|*?"<>:/' else c for c in name).strip()
        out = os.path.join(PLAYLIST_DIR, f"{safe}.m3u")
        if args.dry_run:
            print(f"[dry-run] {safe}.m3u: {len(tracks)} tracks")
        else:
            with open(out, "w", encoding="utf-8") as f:
                f.write("\n".join(sorted(tracks)) + "\n")
            print(f"[✓] {safe}.m3u: {len(tracks)} tracks")


if __name__ == "__main__":
    main()
