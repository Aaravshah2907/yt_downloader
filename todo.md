# TODO

## Planned Feature: `[5] About` Page (`ruytdl-tui` & Web UI)

- [ ] **Add `[5] About` tab (`tui/src/ui/about.rs`)**
  - **1. App & Environment Overview**
    - Display `pyytdl-tui` / `ruytdl` version (`env!("CARGO_PKG_VERSION")`), active backend mode (`rust` / `hybrid` / `python`), active theme name, config path (`~/.config/pyytdl-tui/config.json`), shared env path (`~/.config/pyytdl/env`), and log paths (`tui.out.log` / `tui.err.log`).
  - **2. Live Library & Backup Stats**
    - Summarize tracked entries from `app.history` (total, audio vs video, present vs missing), deleted audit count (`app.deleted.len()`), and `.pyytdl_backups` count + total disk size (`app.backups`).
  - **3. Active Theme Palette Preview**
    - Render color swatches for the current theme's `accent`, `secondary`, `success`, `warning`, `danger`, `text_primary`, and `text_muted` tokens.
  - **4. Scrollable CLI & TUI Cheat-Sheet**
    - List all `ruytdl` CLI flags/subcommands (`--tui`, `--web`, `--clean-backups`, `--review-metadata`, `--optimize-library`, `--sync-lyrics`, `--backfill-tags`, `--repair-history`, `--prune-history`, `--doctor`) and TUI keybindings (`[1-5]`, `[a]` Cover Art, `[o]` Finder, `[P]` mpc, `[Space]` Mark, `[T]` Theme, `[C]`/`[D]`/`[b]` Backups, `[u]` Update `yt-dlp`), scrollable with `↑`/`↓`/`PgUp`/`PgDn` and mouse wheel.
  - **5. Wiring & Tests**
    - Add `Tab::About` to `Tab::ALL` (`tui/src/app.rs`), bind `KeyCode::Char('5')`, update footer hint to `[1-5] Tabs`, adjust `handle_mouse()` tab-click ranges (`tui/src/main.rs`), and add a `TestBackend` render test.

## Maybe / Backlog

- [ ] **Modularize `Songs.Downloader.Youtube.py` into a `pyytdl/` package**
  - Split the 4.6k-line script into `history.py`, `metadata.py`, `downloader.py`, `web.py`, and `cli.py`. Low priority since the Python version is in maintenance-only mode in favor of `ruytdl` / `ruytdl-tui`.
