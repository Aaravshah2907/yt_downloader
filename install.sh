#!/usr/bin/env bash
set -euo pipefail

REPO_DIR="$(cd "$(dirname "$0")" && pwd)"
ENV_FILE="${PYYTDL_ENV_FILE:-$HOME/.config/pyytdl/env}"
AUTO_YES=0
SKIP_CARGO=0

for arg in "$@"; do
  case "$arg" in
    -y|--yes|--defaults) AUTO_YES=1 ;;
    --skip-cargo) SKIP_CARGO=1 ;;
    -h|--help)
      echo "Usage: ./install.sh [--yes] [--skip-cargo]"
      echo "  --yes         Accept default/existing directory paths without prompting"
      echo "  --skip-cargo  Only write ~/.config/pyytdl/env and check dependencies"
      exit 0
      ;;
    *)
      echo "Unknown option: $arg" >&2
      exit 1
      ;;
  esac
done

echo "==> Checking dependencies..."
for cmd in cargo yt-dlp ffmpeg ffprobe python3; do
  if command -v "$cmd" >/dev/null 2>&1; then
    printf "  [ok] %-8s -> %s\n" "$cmd" "$(command -v "$cmd")"
  else
    printf "  [!!] %-8s -> missing (install before running)\n" "$cmd"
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
cat > "$ENV_FILE" <<EOF
# Shared pyytdl / ruytdl directory configuration
YT_DOWNLOAD_DIR="$AUDIO_DIR"
YT_VIDEO_DIR="$VIDEO_DIR"
MPD_LYRICS_DIR="$LYRICS_DIR"
MPD_PLAYLIST_DIR="$PLAYLIST_DIR"
EOF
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
fi

echo ""
echo "==> Done!"
echo "Make sure ~/.cargo/bin is on your PATH, or add aliases to your shell:"
echo "  ruytdl --doctor"
echo "  ruytdl-tui"
echo "  python3 \"$REPO_DIR/Songs.Downloader.Youtube.py\" --help"
