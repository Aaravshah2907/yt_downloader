#!/usr/bin/env python3
"""Optimize a Yt-Music library and repair paths in its download history.

Conversion keeps source files until the JSON path update succeeds. The
standalone repair mode only rewrites a missing MP3/M4A reference when its
same-name Opus file exists, and always retains a timestamped JSON backup.
"""
import argparse
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import time

from backup_utils import (
    BACKUP_DIR_NAME,
    build_backup_path,
    create_timestamped_backup,
    load_shared_env,
    prune_backup_dirs,
)

load_shared_env()
MUSIC_DIR = os.path.expanduser(os.environ.get("YT_DOWNLOAD_DIR") or "~/Documents/Personal/Yt-Music")


def canonical_path(path):
    """Normalize stored paths and on-disk paths for reliable history matching."""
    return os.path.normcase(os.path.abspath(os.path.expanduser(path)))


def _path_is_inside(path, root):
    try:
        return os.path.commonpath((canonical_path(path), canonical_path(root))) == canonical_path(root)
    except ValueError:
        return False


def rewrite_history_audio_paths(entries, converted_map, music_dir):
    """Point history at converted Opus files, including conversions from older runs."""
    converted_by_source = {canonical_path(src): os.path.abspath(dst) for src, dst in converted_map.items()}
    changed = 0

    def replacement(stored_path):
        source_key = canonical_path(stored_path)
        if source_key in converted_by_source and os.path.isfile(converted_by_source[source_key]):
            return converted_by_source[source_key]
        expanded = os.path.expanduser(stored_path)
        if os.path.splitext(expanded)[1].lower() not in (".mp3", ".m4a"):
            return None
        opus_path = os.path.splitext(expanded)[0] + ".opus"
        if not _path_is_inside(expanded, music_dir) or os.path.exists(expanded) or not os.path.isfile(opus_path):
            return None
        return os.path.abspath(opus_path)

    for entry in entries.values():
        if not isinstance(entry, dict):
            continue
        primary = entry.get("primary_file")
        if isinstance(primary, str):
            new_path = replacement(primary)
            if new_path and new_path != primary:
                entry["primary_file"] = new_path
                changed += 1
        paths = entry.get("files")
        if isinstance(paths, list):
            new_paths = []
            for stored_path in paths:
                new_path = replacement(stored_path) if isinstance(stored_path, str) else None
                new_paths.append(new_path or stored_path)
                changed += bool(new_path and new_path != stored_path)
            entry["files"] = new_paths
    return changed


def count_stale_audio_paths(entries, music_dir):
    """Count history path references that still target a missing MP3/M4A with an Opus replacement."""
    stale = 0
    for entry in entries.values():
        if not isinstance(entry, dict):
            continue
        paths = [entry.get("primary_file")]
        paths.extend(entry.get("files") or [])
        for path in paths:
            if not isinstance(path, str) or os.path.splitext(path)[1].lower() not in (".mp3", ".m4a"):
                continue
            expanded = os.path.expanduser(path)
            if _path_is_inside(expanded, music_dir) and not os.path.exists(expanded) and os.path.isfile(os.path.splitext(expanded)[0] + ".opus"):
                stale += 1
    return stale


def write_json_atomically(path, data):
    """Replace JSON atomically, syncing bytes and retaining existing permissions."""
    directory = os.path.dirname(path)
    fd, temp_path = tempfile.mkstemp(prefix=".history-repair-", suffix=".tmp", dir=directory)
    try:
        if os.path.exists(path):
            os.fchmod(fd, os.stat(path).st_mode & 0o777)
        with os.fdopen(fd, "w", encoding="utf-8") as f:
            json.dump(data, f, indent=4, ensure_ascii=False)
            f.write("\n")
            f.flush()
            os.fsync(f.fileno())
        os.replace(temp_path, path)
    finally:
        if os.path.exists(temp_path):
            os.remove(temp_path)


def _iter_convertible_audio(music_dir):
    """Yield MP3/M4A paths under music_dir while skipping hidden backup folders."""
    for dp, dirs, fns in os.walk(music_dir):
        prune_backup_dirs(dirs)
        for fn in fns:
            if fn.lower().endswith((".mp3", ".m4a")):
                yield os.path.join(dp, fn)


def repair_history_archive(history_path, music_dir, dry_run=False):
    """Repair stale MP3/M4A references after verifying a sibling Opus file exists."""
    if not os.path.isfile(history_path):
        print(f"History archive not found: {history_path}", file=sys.stderr)
        return 0, None
    with open(history_path, "r", encoding="utf-8") as f:
        data = json.load(f)
    entries = data.get("entries", {}) if isinstance(data, dict) else {}
    if not isinstance(entries, dict):
        raise ValueError("History archive has an invalid entries object")
    stale_before = count_stale_audio_paths(entries, music_dir)
    changes = rewrite_history_audio_paths(entries, {}, music_dir)
    remaining = count_stale_audio_paths(entries, music_dir)
    if dry_run:
        print(f"[dry-run] Would repair {changes} of {stale_before} stale history path reference(s); {remaining} would remain.")
        return changes, None
    if not changes:
        print("No stale history paths with matching Opus files were found.")
        return 0, None

    backup_path = create_timestamped_backup(history_path, operation="repair-history")
    try:
        write_json_atomically(history_path, data)
        with open(history_path, "r", encoding="utf-8") as f:
            verified = json.load(f)
        remaining = count_stale_audio_paths(verified.get("entries", {}), music_dir)
        if remaining:
            raise RuntimeError(f"Cross-check found {remaining} stale history reference(s) after repair")
    except Exception:
        shutil.copy2(backup_path, history_path)
        raise
    print(f"Repaired {changes} history path reference(s). Verified all matching Opus paths.")
    print(f"Backup retained at: {backup_path}")
    return changes, backup_path


def probe_streams(path):
    res = subprocess.run(
        ["ffprobe", "-v", "quiet", "-print_format", "json", "-show_streams", path],
        capture_output=True, text=True,
    )
    if res.returncode != 0 or not res.stdout.strip():
        return []
    return json.loads(res.stdout).get("streams", [])


def read_confirm_char(prompt):
    import builtins
    # Respect mocked builtins.input (e.g. unittest) even when running under a PTY.
    if not sys.stdin.isatty() or getattr(builtins.input, "__module__", "builtins") != "builtins":
        return input(prompt).strip().lower()
    import termios
    import tty
    sys.stdout.write(prompt)
    sys.stdout.flush()
    fd = sys.stdin.fileno()
    old = termios.tcgetattr(fd)
    try:
        tty.setraw(fd)
        ch = sys.stdin.read(1)
    finally:
        termios.tcsetattr(fd, termios.TCSADRAIN, old)
    sys.stdout.write(ch + "\n")
    sys.stdout.flush()
    return ch.strip().lower()


def verify_opus_file(opus_path):
    if not os.path.exists(opus_path) or os.path.getsize(opus_path) == 0:
        return False
    streams = probe_streams(opus_path)
    return any(s.get("codec_type") == "audio" for s in streams)


def preserve_mp3_cover_to_opus(mp3_path, opus_path):
    """Extract embedded cover art from MP3 (cropped/scaled to 600x600) and embed into Opus."""
    with tempfile.TemporaryDirectory(prefix="opt_cover_") as tmp:
        cover_jpg = os.path.join(tmp, "cover.jpg")
        r = subprocess.run(
            [
                "ffmpeg", "-y", "-i", mp3_path, "-an", "-vframes", "1",
                "-vf", "scale=600:600:force_original_aspect_ratio=decrease,pad=600:600:(ow-iw)/2:(oh-ih)/2:black",
                "-q:v", "3", cover_jpg,
            ],
            capture_output=True, text=True,
        )
        if r.returncode != 0 or not os.path.exists(cover_jpg) or os.path.getsize(cover_jpg) == 0:
            return False
        try:
            import yt_dlp
            from yt_dlp.postprocessor.embedthumbnail import EmbedThumbnailPP
            pp = EmbedThumbnailPP(yt_dlp.YoutubeDL({"quiet": True}))
            pp.run({"filepath": opus_path, "ext": "opus", "thumbnails": [{"filepath": cover_jpg}]})
            return True
        except Exception:
            return False


def verify_embedded_cover(path):
    streams = probe_streams(path)
    return any(s.get("codec_type") == "video" and s.get("disposition", {}).get("attached_pic") for s in streams)


def render_progress(idx, total, name, saved_bytes, is_tty=None):
    if total <= 0:
        return ""
    width = 24
    ratio = min(1.0, max(0.0, idx / total))
    filled = int(width * ratio)
    bar = "\u2588" * filled + "\u2591" * (width - filled)
    pct = int(ratio * 100)
    saved_mb = saved_bytes / (1024 * 1024)
    short = (name[:28] + "...") if len(name) > 31 else name
    line = f"[{bar}] {idx:>{len(str(total))}}/{total} ({pct:3d}%) | saved {saved_mb:6.1f} MB | {short}"
    tty = sys.stdout.isatty() if is_tty is None else is_tty
    if tty:
        sys.stdout.write("\r\033[K" + line)
        sys.stdout.flush()
    else:
        print(line, flush=True)
    return line


def main():
    parser = argparse.ArgumentParser(description="Optimize Yt-Music files and reconcile their download history.")
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--to-opus", action="store_true", help="Convert MP3/M4A files to 128k Opus (~55% smaller)")
    mode.add_argument("--repair-history", action="store_true", help="Repair stale MP3/M4A history paths when a sibling Opus file exists")
    parser.add_argument("--dry-run", action="store_true", help="Preview changes without modifying files")
    parser.add_argument("-y", "--yes", action="store_true", help="Skip confirmation prompt before converting and deleting original MP3s")
    args = parser.parse_args()

    if args.repair_history:
        try:
            repair_history_archive(os.path.join(MUSIC_DIR, "download_history.json"), MUSIC_DIR, dry_run=args.dry_run)
            return 0
        except Exception as exc:
            print(f"History repair failed: {exc}", file=sys.stderr)
            return 1

    mp3s = list(_iter_convertible_audio(MUSIC_DIR))
    bak_dir = None
    if args.to_opus and not args.dry_run and mp3s:
        if not args.yes:
            mp3_mb = sum(os.path.getsize(p) for p in mp3s) / (1024 * 1024)
            est_saved = mp3_mb * 0.55
            ans = read_confirm_char(
                f"Convert {len(mp3s)} MP3/M4A file(s) ({mp3_mb:.1f} MB, est. saved {est_saved:.1f} MB) to Opus (with full backup first)? [y/N]: "
            )
            if ans not in ("y", "yes"):
                print("Cancelled.")
                return
        bak_dir = build_backup_path(os.path.join(os.path.normpath(MUSIC_DIR), "library"), operation="optimize-library")
        print(f"Creating backup: {bak_dir} ...")
        shutil.copytree(MUSIC_DIR, bak_dir, ignore=shutil.ignore_patterns(BACKUP_DIR_NAME))
        print(f"[✓] Backup created: {bak_dir}")

    files = sorted(_iter_convertible_audio(MUSIC_DIR))
    mode_tag = "128k Opus + 600x600 art" if args.to_opus else "lossless 600x600 cover shrink"
    dry_tag = " [dry-run]" if args.dry_run else ""
    print(f"=== Library Optimizer ({mode_tag}){dry_tag} | {len(files)} file(s) ===")

    total_before = 0
    total_after = 0
    changed = 0
    converted_map = {}
    failed_files = []

    for idx, fp in enumerate(files, 1):
        fn = os.path.basename(fp)
        render_progress(idx, len(files), fn, total_before - total_after)
        size_before = os.path.getsize(fp)
        total_before += size_before

        if args.to_opus and fn.lower().endswith((".mp3", ".m4a")):
            out_opus = os.path.splitext(fp)[0] + ".opus"
            if args.dry_run:
                print(f"[dry-run] ->opus: {os.path.relpath(fp, MUSIC_DIR)}")
                changed += 1
                total_after += int(size_before * 0.45)
                continue
            cmd = [
                "ffmpeg", "-y", "-i", fp, "-map", "0:a", "-c:a", "libopus", "-b:a", "128k",
                "-map_metadata", "0", out_opus,
            ]
            r = subprocess.run(cmd, capture_output=True, text=True)
            if r.returncode == 0 and os.path.exists(out_opus) and verify_opus_file(out_opus):
                had_cover = any(s.get("codec_type") == "video" and s.get("disposition", {}).get("attached_pic") for s in probe_streams(fp))
                cover_ok = preserve_mp3_cover_to_opus(fp, out_opus) if had_cover else True
                if not cover_ok or (had_cover and not verify_embedded_cover(out_opus)):
                    print(f"[!] Cover art preservation failed; keeping original: {fp}", file=sys.stderr)
                    if os.path.exists(out_opus):
                        os.remove(out_opus)
                    failed_files.append(fp)
                    total_after += size_before
                    continue
                if shutil.which("rsgain"):
                    subprocess.run(["rsgain", "custom", "-s", "i", out_opus], check=False, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
                converted_map[os.path.normpath(fp)] = os.path.normpath(out_opus)
                total_after += os.path.getsize(out_opus)
                changed += 1
            else:
                if os.path.exists(out_opus):
                    os.remove(out_opus)
                failed_files.append(fp)
                total_after += size_before
            continue

        # Default lossless mode: downscale >600px embedded cover art with -c:a copy
        streams = probe_streams(fp)
        vstreams = [s for s in streams if s.get("codec_type") == "video"]
        oversized = any((s.get("width") or 0) > 600 or (s.get("height") or 0) > 600 for s in vstreams)
        if not oversized:
            total_after += size_before
            continue
        if args.dry_run:
            print(f"[dry-run] shrink cover: {os.path.relpath(fp, MUSIC_DIR)}")
            changed += 1
            total_after += size_before
            continue
        ext = os.path.splitext(fp)[1]
        tmp = f"{fp}.opttmp{ext}"
        cmd = [
            "ffmpeg", "-y", "-i", fp, "-c:a", "copy", "-c:v", "mjpeg",
            "-vf", "scale=600:600:force_original_aspect_ratio=decrease,pad=600:600:(ow-iw)/2:(oh-ih)/2:black",
            "-q:v", "4", "-map_metadata", "0", tmp,
        ]
        r = subprocess.run(cmd, capture_output=True, text=True)
        if r.returncode == 0 and os.path.exists(tmp) and os.path.getsize(tmp) < size_before:
            os.replace(tmp, fp)
            total_after += os.path.getsize(fp)
            changed += 1
        else:
            if os.path.exists(tmp):
                os.remove(tmp)
            total_after += size_before

    if sys.stdout.isatty() and files:
        sys.stdout.write("\r\033[K")
        sys.stdout.flush()

    before_mb = total_before / (1024 * 1024)
    after_mb = total_after / (1024 * 1024)
    saved_mb = before_mb - after_mb
    pct = (saved_mb / before_mb * 100) if before_mb > 0 else 0.0
    label = "projected_saved" if args.dry_run else "saved"
    print(f"Done. optimized={changed}, before={before_mb:.1f} MB, after={after_mb:.1f} MB, {label}={saved_mb:.1f} MB ({pct:.1f}%)")

    history_update_failed = False
    if converted_map:
        hist_path = os.path.join(MUSIC_DIR, "download_history.json")
        if os.path.exists(hist_path):
            try:
                with open(hist_path, "r", encoding="utf-8") as f:
                    data = json.load(f)
                entries = data.get("entries", {})
                updated_hist = rewrite_history_audio_paths(entries, converted_map, MUSIC_DIR)
                if updated_hist:
                    history_backup = create_timestamped_backup(hist_path, operation="optimize-library")
                    write_json_atomically(hist_path, data)
                    print(f"History backup retained at: {history_backup}")
                if count_stale_audio_paths(entries, MUSIC_DIR):
                    raise RuntimeError("History still contains stale media paths after conversion")
            except Exception as e:
                history_update_failed = True
                print(f"Warning: could not update download_history.json: {e}", file=sys.stderr)

    # History must point at verified Opus outputs before original sources are removed.
    for source, converted in list(converted_map.items()):
        if history_update_failed:
            print(f"[!] History update failed; retaining original and removing converted file: {source}", file=sys.stderr)
            converted_size = os.path.getsize(converted) if os.path.exists(converted) else 0
            if os.path.exists(converted):
                os.remove(converted)
            total_after += os.path.getsize(source) - converted_size
            failed_files.append(source)
            changed -= 1
        else:
            os.remove(source)

    # Catch older or unrelated stale paths after every optimization run too.
    history_path = os.path.join(MUSIC_DIR, "download_history.json")
    try:
        repair_history_archive(history_path, MUSIC_DIR, dry_run=args.dry_run)
    except Exception as exc:
        print(f"Warning: automatic post-optimization history repair failed: {exc}", file=sys.stderr)

    if not args.dry_run and changed > 0 and args.to_opus:
        subprocess.run(["rmpc", "update"], check=False)
        gen = Path(__file__).with_name("generate_playlists.py")
        if gen.exists():
            subprocess.run([sys.executable, str(gen)], check=False)

    if bak_dir and os.path.exists(bak_dir):
        all_verified = (not failed_files) and all(verify_opus_file(p) for p in converted_map.values())
        if all_verified:
            del_ans = read_confirm_char(
                f"[✓] All {len(converted_map)} converted Opus file(s) verified. Delete backup {bak_dir}? [y/N]: "
            )
            if del_ans in ("y", "yes"):
                shutil.rmtree(bak_dir)
                print(f"[✓] Backup deleted: {bak_dir}")
            else:
                print(f"[i] Backup kept at: {bak_dir}")
        else:
            print(f"[!] {len(failed_files)} file(s) failed conversion/verification; keeping backup: {bak_dir}")

    if not args.dry_run and changed > 0:
        try:
            import importlib.util
            ytdl_path = Path(__file__).with_name("Songs.Downloader.Youtube.py")
            spec = importlib.util.spec_from_file_location("songs_downloader_youtube", ytdl_path)
            ytdl = importlib.util.module_from_spec(spec)
            spec.loader.exec_module(ytdl)
            ytdl.send_alert_notification(
                f"pyytdl Library Optimized: {changed} file(s), {before_mb:.1f} MB -> {after_mb:.1f} MB (saved {saved_mb:.1f} MB / {pct:.1f}%)"
            )
        except Exception:
            pass


if __name__ == "__main__":
    main()
