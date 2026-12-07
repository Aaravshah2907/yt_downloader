#!/usr/bin/env python3
"""Backfill synced lyrics and mirror media paths under the MPD lyrics root.

Lookup order is LRCLIB synced lyrics, YouTube subtitles, then LRCLIB plain
lyrics. `--file` accepts either an absolute path or an MPD-relative path.
"""
import argparse
import importlib.util
import json
import os
import subprocess
import sys
import tempfile
import time

SCRIPT_PATH = os.path.join(os.path.dirname(os.path.abspath(__file__)), "Songs.Downloader.Youtube.py")


def load_ytdl():
    spec = importlib.util.spec_from_file_location("ytdl", SCRIPT_PATH)
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


def probe_track(filepath):
    res = subprocess.run(
        ["ffprobe", "-v", "quiet", "-print_format", "json", "-show_format", filepath],
        capture_output=True, text=True,
    )
    if res.returncode != 0 or not res.stdout.strip():
        return {}, None
    fmt = json.loads(res.stdout).get("format", {})
    tags = {k.lower(): v for k, v in (fmt.get("tags") or {}).items()}
    dur = fmt.get("duration")
    return tags, float(dur) if dur is not None else None


def lyrics_output_path(filepath, audio_root, mpd_music_root, lyrics_root):
    """Mirror Yt-Music and shared MPD paths without allowing ../ escapes."""
    track = os.path.realpath(filepath)
    audio_root = os.path.realpath(audio_root)
    mpd_music_root = os.path.realpath(mpd_music_root)
    try:
        rel = os.path.relpath(track, audio_root)
        if rel != os.pardir and not rel.startswith(os.pardir + os.sep):
            return os.path.join(lyrics_root, "Yt-Music", os.path.splitext(rel)[0] + ".lrc")
    except ValueError:
        pass
    try:
        rel = os.path.relpath(track, mpd_music_root)
        if rel != os.pardir and not rel.startswith(os.pardir + os.sep):
            return os.path.join(lyrics_root, os.path.splitext(rel)[0] + ".lrc")
    except ValueError:
        pass
    return os.path.join(lyrics_root, os.path.splitext(os.path.basename(track))[0] + ".lrc")


def fetch_yt_subs_for_url(ytdl, yt_url, audio_path, lyrics_out):
    """Download official/auto YT subtitles via yt-dlp into a temp dir and convert to .lrc."""
    if not yt_url:
        return False
    with tempfile.TemporaryDirectory() as tmp:
        out_tpl = os.path.join(tmp, "sub.%(ext)s")
        opts = {
            "quiet": True,
            "no_warnings": True,
            "skip_download": True,
            "writesubtitles": True,
            "writeautomaticsub": True,
            "subtitleslangs": ["en"],
            "subtitlesformat": "vtt/srt",
            "outtmpl": out_tpl,
        }
        try:
            with ytdl.yt_dlp.YoutubeDL(opts) as ydl:
                info = ydl.extract_info(yt_url, download=True) or {}
        except Exception:
            return False
        for sp in ytdl._find_subtitle_sidecars(os.path.join(tmp, "sub.mp3"), info=info):
            lrc = ytdl.convert_subtitles_to_lrc(sp)
            if lrc.strip():
                os.makedirs(os.path.dirname(lyrics_out), exist_ok=True)
                with open(lyrics_out, "w", encoding="utf-8") as f:
                    f.write(lrc.strip() + "\n")
                return True
    return False


def main():
    parser = argparse.ArgumentParser(description="Download .lrc lyrics for Yt-Music tracks.")
    parser.add_argument("--dry-run", action="store_true", help="List missing .lrc files without downloading")
    parser.add_argument("--limit", type=int, default=0, help="Max number of tracks to process (0 = all)")
    parser.add_argument("--file", dest="single_file", default=None, help="Fetch lyrics for a single file (absolute or MPD-relative)")
    args = parser.parse_args()

    ytdl = load_ytdl()
    root = ytdl.AUDIO_DIR
    mpd_music = os.path.expanduser("~/Documents/Personal/mpd/music")
    hist_path = ytdl.ARCHIVE_JSON
    url_by_file = {}
    if os.path.exists(hist_path):
        with open(hist_path, "r", encoding="utf-8") as f:
            for e in (json.load(f).get("entries") or {}).values():
                url = e.get("webpage_url")
                if not url:
                    continue
                for fp in ([e.get("primary_file")] + (e.get("files") or [])):
                    if fp:
                        url_by_file[os.path.normcase(os.path.realpath(os.path.expanduser(fp)))] = url

    if args.single_file is not None:
        target = args.single_file.strip()
        if not target:
            res = subprocess.run(["rmpc", "song"], capture_output=True, text=True)
            if res.returncode == 0 and res.stdout.strip():
                target = json.loads(res.stdout).get("file", "")
        if target and not os.path.isabs(target):
            target = os.path.realpath(os.path.join(mpd_music, target))
        if not target or not os.path.isfile(target):
            print("No valid audio file found.", file=sys.stderr)
            sys.exit(1)
        tags, dur = probe_track(target)
        meta = {"title": tags.get("title", ""), "artist": tags.get("artist", ""), "album": tags.get("album", "")}
        lrc_out = lyrics_output_path(target, root, mpd_music, ytdl.MPD_LYRICS_DIR)
        out = ytdl.fetch_and_save_lyrics(target, meta, duration=dur, timeout=4)
        target_key = os.path.normcase(os.path.realpath(target))
        if not out and target_key in url_by_file:
            fetch_yt_subs_for_url(ytdl, url_by_file[target_key], target, lrc_out)
        return

    from backup_utils import prune_backup_dirs
    saved = skipped = missed = 0
    processed = 0
    for dp, dirs, fns in os.walk(root):
        prune_backup_dirs(dirs)
        for fn in sorted(fns):
            if not fn.lower().endswith((".mp3", ".m4a", ".opus")):
                continue
            fp = os.path.normpath(os.path.join(dp, fn))
            rel = os.path.relpath(os.path.splitext(fp)[0], root)
            lrc_out = os.path.join(ytdl.MPD_LYRICS_DIR, "Yt-Music", f"{rel}.lrc")
            if os.path.exists(lrc_out):
                skipped += 1
                continue
            if args.limit and processed >= args.limit:
                break
            processed += 1
            if args.dry_run:
                print(f"[dry-run] Missing: {rel}")
                continue

            tags, dur = probe_track(fp)
            meta = {"title": tags.get("title", ""), "artist": tags.get("artist", ""), "album": tags.get("album", "")}
            out = ytdl.fetch_and_save_lyrics(fp, meta, duration=dur, timeout=4)
            if out:
                print(f"[✓] lrclib: {rel}")
                saved += 1
            elif os.path.normcase(os.path.realpath(fp)) in url_by_file and fetch_yt_subs_for_url(ytdl, url_by_file[os.path.normcase(os.path.realpath(fp))], fp, lrc_out):
                print(f"[✓] yt-sub: {rel}")
                saved += 1
            else:
                missed += 1
            time.sleep(0.15)
        if args.limit and processed >= args.limit:
            break

    print(f"Done. saved={saved}, already_present={skipped}, not_found={missed}")
    if not args.dry_run and saved > 0:
        ytdl.send_alert_notification(f"pyytdl Lyrics Synced: saved={saved}, not_found={missed}")


if __name__ == "__main__":
    main()
