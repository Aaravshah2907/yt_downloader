#!/usr/bin/env bash
#
# strip_sponsorblock_all.sh — Strip SponsorBlock segments from already-downloaded
# tracks while keeping .lrc lyric timestamps in sync and within final duration.
#
# Usage:
#   ./scripts/strip_sponsorblock_all.sh [--dry-run] [--force]
#
set -euo pipefail

if command -v ruytdl >/dev/null 2>&1; then
  exec ruytdl --strip-sponsorblock-all "$@"
fi

REPO_ROOT="$(cd "$(dirname "$0")/.." && pwd)"
exec cargo run --manifest-path "$REPO_ROOT/tui/Cargo.toml" --bin ruytdl -- --strip-sponsorblock-all "$@"
