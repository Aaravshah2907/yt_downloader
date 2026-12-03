#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")"
PYTHON_BIN="$(command -v python3.14 || command -v python3)"
YTDL_NO_ALERTS=1 "$PYTHON_BIN" -m unittest -v test_downloader.py test_integration.py
