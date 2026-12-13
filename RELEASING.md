# Releasing `ruytdl` / `pyytdl-tui`

## Quick Release

Run a dry-run first to verify tests, lints, release builds, and binary smoke tests without creating any commits or tags:

```bash
./scripts/release.sh --dry-run 0.2.0
```

Then run the actual release:

```bash
./scripts/release.sh 0.2.0
```

## Verification Gates

Every release must pass before tagging or updating `Formula/ruytdl.rb`:
1. `cargo test -q` in `tui/`
2. `cargo clippy --all-targets` in `tui/`
3. `cargo build --release` in `tui/`
4. Smoke tests: `ruytdl --version`, `ruytdl --help`, `pyytdl-tui --version`, and `pyytdl-tui --help`

## Local-Only vs GitHub Releases

- **GitHub-hosted (`origin` remote present):** pushes the commit and `v<version>` tag, downloads the GitHub tag archive tarball, computes its SHA256, and updates `Formula/ruytdl.rb`.
- **Local-only (no `origin` remote):** generates `.releases/ruytdl-v<version>.tar.gz` via `git archive` (gitignored) and points `Formula/ruytdl.rb` at the `file://` tarball.

## Publishing to Homebrew

1. Ensure the repo is pushed to GitHub (`https://github.com/Aaravshah2907/yt_downloader`).
2. Create a public `homebrew-ruytdl` repository on GitHub and tap it locally:
   ```bash
   brew tap Aaravshah2907/ruytdl https://github.com/Aaravshah2907/homebrew-ruytdl
   ```
3. Run `./scripts/release.sh --dry-run <version>` and then `./scripts/release.sh <version>`.
4. Verify as a user:
   ```bash
   brew update
   brew install Aaravshah2907/ruytdl/ruytdl
   brew test ruytdl
   brew audit --strict ruytdl
   ```
   Or install directly from the local formula before setting up a tap:
   ```bash
   brew install --formula ./Formula/ruytdl.rb
   ```
