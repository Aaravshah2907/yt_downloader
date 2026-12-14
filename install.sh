#!/usr/bin/env bash
set -euo pipefail

REPO_DIR="$(cd "$(dirname "$0")" && pwd)"
ENV_FILE="${RUYTDL_ENV_FILE:-${PYYTDL_ENV_FILE:-$HOME/.config/ruytdl/env}}"
AUTO_YES=0
SKIP_CARGO=0

for arg in "$@"; do
  case "$arg" in
    -y|--yes|--defaults) AUTO_YES=1 ;;
    --skip-cargo) SKIP_CARGO=1 ;;
    -h|--help)
      echo "Usage: ./install.sh [--yes] [--skip-cargo]"
      echo "  --yes         Accept default/existing directory paths without prompting"
      echo "  --skip-cargo  Only write ~/.config/ruytdl/env and check dependencies"
      exit 0
      ;;
    *)
      echo "Unknown option: $arg" >&2
      exit 1
      ;;
  esac
done

echo "==> Checking dependencies..."
for cmd in cargo yt-dlp ffmpeg ffprobe; do
  if command -v "$cmd" >/dev/null 2>&1; then
    printf "  [ok] %-8s -> %s\n" "$cmd" "$(command -v "$cmd")"
  else
    printf "  [!!] %-8s -> missing (install before running)\n" "$cmd"
  fi
done
for cmd in deno yazi ffplay; do
  if command -v "$cmd" >/dev/null 2>&1; then
    printf "  [ok] %-8s -> %s\n" "$cmd" "$(command -v "$cmd")"
  else
    printf "  [opt] %-7s -> not found (optional: JS solver / directory picker / audio preview)\n" "$cmd"
  fi
done

# Load existing env file if present for defaults
if [ -f "$ENV_FILE" ]; then
  set -a
  # shellcheck disable=SC1090
  source "$ENV_FILE" || true
  set +a
fi

default_audio="${YT_DOWNLOAD_DIR:-$([ -d "$HOME/Documents/Personal/Yt-Music" ] && echo "$HOME/Documents/Personal/Yt-Music" || echo "$HOME/Music")}"
default_video="${YT_VIDEO_DIR:-$([ -d "$HOME/Documents/Personal/Yt-Videos" ] && echo "$HOME/Documents/Personal/Yt-Videos" || echo "$HOME/Movies")}"
default_lyrics="${MPD_LYRICS_DIR:-$([ -d "$HOME/Documents/Personal/mpd/lyrics" ] && echo "$HOME/Documents/Personal/mpd/lyrics" || echo "$HOME/.local/share/mpd/lyrics")}"
default_playlists="${MPD_PLAYLIST_DIR:-$([ -d "$HOME/Documents/Personal/mpd/playlists" ] && echo "$HOME/Documents/Personal/mpd/playlists" || echo "$HOME/.local/share/mpd/playlists")}"

prompt_path() {
  local label="$1"
  local def="$2"
  if [ "$AUTO_YES" -eq 1 ]; then
    echo "$def"
    return
  fi
  read -r -p "$label [$def]: " ans
  echo "${ans:-$def}"
}

echo ""
echo "==> Configuring shared paths ($ENV_FILE)"
AUDIO_DIR="$(prompt_path "Audio directory (YT_DOWNLOAD_DIR)" "$default_audio")"
VIDEO_DIR="$(prompt_path "Video directory (YT_VIDEO_DIR)" "$default_video")"
LYRICS_DIR="$(prompt_path "Lyrics directory (MPD_LYRICS_DIR)" "$default_lyrics")"
PLAYLIST_DIR="$(prompt_path "Playlist directory (MPD_PLAYLIST_DIR)" "$default_playlists")"

mkdir -p "$(dirname "$ENV_FILE")"
TMP_ENV="$(mktemp)"
if [ -f "$ENV_FILE" ]; then
  grep -Ev '^(export[[:space:]]+)?(YT_DOWNLOAD_DIR|YT_VIDEO_DIR|MPD_LYRICS_DIR|MPD_PLAYLIST_DIR)=' "$ENV_FILE" > "$TMP_ENV" || true
else
  echo "# Shared ruytdl / pyytdl-tui directory configuration" > "$TMP_ENV"
fi
{
  echo "YT_DOWNLOAD_DIR=\"$AUDIO_DIR\""
  echo "YT_VIDEO_DIR=\"$VIDEO_DIR\""
  echo "MPD_LYRICS_DIR=\"$LYRICS_DIR\""
  echo "MPD_PLAYLIST_DIR=\"$PLAYLIST_DIR\""
} >> "$TMP_ENV"
mv "$TMP_ENV" "$ENV_FILE"
echo "  [✓] Wrote $ENV_FILE"

if [ "$SKIP_CARGO" -eq 0 ]; then
  if ! command -v cargo >/dev/null 2>&1; then
    echo "Error: cargo is required to install ruytdl and pyytdl-tui." >&2
    exit 1
  fi
  echo ""
  echo "==> Installing Rust binaries via cargo install --path tui ..."
  cargo install --path "$REPO_DIR/tui" --force
  CARGO_BIN="${CARGO_HOME:-$HOME/.cargo}/bin"
  if [ -x "$CARGO_BIN/pyytdl-tui" ]; then
    ln -sf "$CARGO_BIN/pyytdl-tui" "$CARGO_BIN/ruytdl-tui"
    echo "  [✓] Linked $CARGO_BIN/ruytdl-tui -> pyytdl-tui"
  fi
  echo "==> Cleaning intermediate build artifacts..."
  cargo clean --manifest-path "$REPO_DIR/tui/Cargo.toml"
fi

echo ""
echo "==> Done!"
echo "Make sure ~/.cargo/bin is on your PATH, then run:"
echo "  ruytdl --doctor"
echo "  ruytdl-tui"
echo "  ruytdl --help"
