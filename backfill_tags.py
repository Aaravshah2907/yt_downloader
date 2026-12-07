#!/usr/bin/env python3
"""Backfill missing genre and comment tags for existing tracks in ~/Documents/Personal/Yt-Music."""
import argparse
import importlib.util
import json
import os
import subprocess

from backup_utils import prune_backup_dirs

SCRIPT_PATH = os.path.join(os.path.dirname(os.path.abspath(__file__)), "Songs.Downloader.Youtube.py")


def load_ytdl():
    spec = importlib.util.spec_from_file_location("ytdl", SCRIPT_PATH)
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


def infer_genre(rel_path, tags):
    existing = (tags.get("genre") or "").strip()
    if existing:
        return existing
    low = rel_path.lower()
    alb = (tags.get("album") or "").lower()
    if "acoustic covers" in low or alb == "cover song":
        return "Acoustic Cover"
    if any(k in low or k in alb for k in ("cosmere", "kaladin", "stormlight", "mistborn", "hedwig", "imperial march", "daredevil", "test drive")):
        return "Soundtrack"
    if any(k in low for k in ("shangri-la", "zoltraak", "slime", "lumos")):
        return "Anime"
    if any(k in low or k in alb for k in ("one direction", "midnight memories", "girl of your dreams", "rasputin", "never gonna give you up")):
        return "Pop"
    return "Music"


def main(argv=None):
    parser = argparse.ArgumentParser(description="Backfill missing genre and comment tags in Yt-Music.")
    parser.add_argument("--dry-run", action="store_true", help="Preview changes without modifying files")
    parser.add_argument("--limit", type=int, default=0, help="Max files to update (0 = all)")
    args = parser.parse_args(argv)

    ytdl = load_ytdl()
    root = ytdl.AUDIO_DIR
    url_by_file = {}
    if os.path.exists(ytdl.ARCHIVE_JSON):
        with open(ytdl.ARCHIVE_JSON, "r", encoding="utf-8") as f:
            for e in (json.load(f).get("entries") or {}).values():
                url = e.get("webpage_url")
                if not url:
                    continue
                for fp in ([e.get("primary_file")] + (e.get("files") or [])):
                    if fp:
                        url_by_file[os.path.normpath(fp)] = url

    updated = skipped = 0
    for dp, dirs, fns in os.walk(root):
        prune_backup_dirs(dirs)
        for fn in sorted(fns):
            if not fn.lower().endswith((".mp3", ".m4a", ".opus")):
                continue
            fp = os.path.normpath(os.path.join(dp, fn))
            rel = os.path.relpath(fp, root)
            res = subprocess.run(["ffprobe", "-v", "quiet", "-print_format", "json", "-show_format", fp], capture_output=True, text=True)
            tags = {k.lower(): v for k, v in (json.loads(res.stdout).get("format", {}).get("tags") or {}).items()} if res.returncode == 0 and res.stdout.strip() else {}

            new_genre = infer_genre(rel, tags)
            new_comment = (tags.get("comment") or "").strip() or url_by_file.get(fp, "")
            updates = {}
            if not (tags.get("genre") or "").strip() and new_genre:
                updates["genre"] = new_genre
            if not (tags.get("comment") or "").strip() and new_comment:
                updates["comment"] = new_comment
            if not updates:
                skipped += 1
                continue
            if args.limit and updated >= args.limit:
                break
            if args.dry_run:
                print(f"[dry-run] {rel}: {updates}")
                updated += 1
                continue
            backup = ytdl.create_timestamped_backup(fp, operation="backfill-tags")
            if ytdl._write_audio_tags(fp, updates):
                updated += 1
            elif backup:
                import shutil
                shutil.copy2(backup, fp)
        if args.limit and updated >= args.limit:
            break

    if not args.dry_run and updated > 0:
        ytdl._refresh_mpd_database()
        ytdl.send_alert_notification(f"pyytdl Tags Backfilled: updated={updated}, skipped={skipped}")
    print(f"Done. updated={updated}, skipped={skipped}")


if __name__ == "__main__":
    main()
