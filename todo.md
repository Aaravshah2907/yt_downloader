# TODO

## Functional & Parity (`ruytdl`)

- [ ] **Zero-Python parity for `ruytdl` (`--review-metadata` & `--web`)**
  - Port MusicBrainz lookup/review queue (`--review-metadata`) using `reqwest` and embed a lightweight Rust HTTP server (`--web` / `--gui`) so `ruytdl` has zero Python fallback.

## Maybe / Backlog

- [ ] **Modularize `Songs.Downloader.Youtube.py` into a `pyytdl/` package**
  - Split the 4.6k-line script into `history.py`, `metadata.py`, `downloader.py`, `web.py`, and `cli.py`. Low priority since the Python version is in maintenance-only mode in favor of `ruytdl` / `ruytdl-tui`.
