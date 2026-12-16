# TODO (Rust `ruytdl` + `pyytdl-tui`)

> Python scripts are kept as a read-only backup; all new work targets `ruytdl` and `pyytdl-tui`.

## Up Next (Recommended Order)

1. **6.2–6.5 Remaining Rust & Web GUI tests**

---

## Milestone 6: Remaining Rust Test Coverage

- [ ] **6.2 Native Backend & Config Precedence Tests** `[P4 · ~1h]`
  - Test concurrent-safe job tracking and full CLI subcommand precedence checks.
- [ ] **6.3 Media Pipeline & Metadata Tests** `[P3 · ~45m]`
  - Test `optimize_library` artwork preservation, `sync_lyrics` `.lrc` matching, `ffmpeg`/`ffprobe` command-builder & `backfill-covers --force` skip-vs-overwrite behavior.
- [ ] **6.4 TUI State, Key/Mouse Event & Snapshot Render Tests** `[P4 · ~1h]`
  - Test `80x24` & `120x40` layout snapshots, every modal (`Help`, `ThemePicker`, `EditTags`, `ConfirmDelete`, `ConfirmRestore`, `TextInput`/`MoveEntry`), mouse hitboxes, and hot-reload behavior.
- [ ] **6.5 Web Server & API Endpoint Tests (`tui/src/backend/web.rs`)** `[P2 · ~30m]`
  - Test native Rust Web GUI routes (`/`, `/api/history`, `/api/deleted`, `/api/doctor`, `/api/status`, `/api/download`, `/api/maintenance`) against an isolated temp library directory.
