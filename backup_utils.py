"""Shared backup helpers for pyytdl CLI, GUI, and maintenance scripts."""
from datetime import datetime
import os
import re
import shutil
import sys

BACKUP_DIR_NAME = ".pyytdl_backups"


def load_shared_env(env_file=None):
    """Load KEY=VALUE defaults from ~/.config/pyytdl/env (or PYYTDL_ENV_FILE) into os.environ."""
    path = os.path.expanduser(env_file or os.environ.get("PYYTDL_ENV_FILE") or "~/.config/pyytdl/env")
    if not os.path.isfile(path):
        return
    try:
        with open(path, "r", encoding="utf-8") as f:
            for line in f:
                s = line.strip()
                if not s or s.startswith("#") or "=" not in s:
                    continue
                k, v = s.split("=", 1)
                k, v = k.strip(), v.strip().strip('"').strip("'")
                if k:
                    os.environ.setdefault(k, v)
    except OSError:
        pass


def format_backup_timestamp(dt=None):
    """Return a filesystem-safe local timestamp in YYYY-MM-DD--HH-MM-SS format."""
    return (dt or datetime.now()).strftime("%Y-%m-%d--%H-%M-%S")


def sanitize_operation(operation):
    """Normalize an operation label into a lowercase kebab-case filename token."""
    if not operation:
        return ""
    cleaned = re.sub(r"[^a-z0-9-]+", "-", str(operation).strip().lower())
    return cleaned.strip("-")


def build_backup_path(target_path, operation=None, suffix="bak", timestamp=None):
    """Return a collision-safe backup path inside the target directory's hidden backup folder."""
    abs_target = os.path.abspath(os.path.expanduser(target_path))
    parent_dir = os.path.dirname(abs_target) or "."
    backup_dir = os.path.join(parent_dir, BACKUP_DIR_NAME)
    os.makedirs(backup_dir, exist_ok=True)

    basename = os.path.basename(abs_target)
    op_token = sanitize_operation(operation)
    ts = timestamp or format_backup_timestamp()
    parts = [basename]
    if op_token:
        parts.append(op_token)
    if suffix:
        parts.append(suffix)
    parts.append(ts)
    stem = ".".join(parts)

    candidate = os.path.join(backup_dir, stem)
    counter = 1
    while os.path.exists(candidate):
        candidate = os.path.join(backup_dir, f"{stem}.{counter}")
        counter += 1
    return candidate


def create_timestamped_backup(path, operation=None):
    """Copy a file into its directory's hidden backup folder with an operation-tagged name."""
    if not os.path.isfile(path):
        return None
    backup_path = build_backup_path(path, operation=operation)
    shutil.copy2(path, backup_path)
    return backup_path


def restore_backups(backups, label="backup"):
    """Restore files from a dict {original: backup} or iterable of (original, backup) pairs."""
    pairs = backups.items() if isinstance(backups, dict) else backups
    for original, backup in pairs:
        if not backup:
            continue
        try:
            shutil.copy2(backup, original)
        except OSError as exc:
            print(f"Could not restore {label} {backup} -> {original}: {exc}", file=sys.stderr)


def prune_backup_dirs(dirs):
    """Remove the hidden backup folder from an os.walk dirnames list in place."""
    dirs[:] = [d for d in dirs if d != BACKUP_DIR_NAME]
