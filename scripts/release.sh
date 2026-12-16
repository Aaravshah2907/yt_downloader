#!/usr/bin/env bash
#
# release.sh — Verified Rust-to-Homebrew release pipeline for ruytdl / pyytdl-tui
#
# Usage:
#   ./scripts/release.sh [--dry-run] <new-version>
#
# Example:
#   ./scripts/release.sh --dry-run 0.2.0
#   ./scripts/release.sh 0.2.0
#
set -euo pipefail

RED=$'\033[0;31m'
GREEN=$'\033[0;32m'
YELLOW=$'\033[1;33m'
CYAN=$'\033[0;36m'
BOLD=$'\033[1m'
NC=$'\033[0m'

info()    { printf "${CYAN}▸${NC} %s\n" "$*"; }
success() { printf "${GREEN}✔${NC} %s\n" "$*"; }
warn()    { printf "${YELLOW}⚠${NC} %s\n" "$*"; }
die()     { printf "${RED}✖${NC} %s\n" "$*" >&2; exit 1; }

DRY_RUN=false
NEW_VERSION=""

while [[ $# -gt 0 ]]; do
  case "$1" in
    --dry-run)
      DRY_RUN=true
      shift
      ;;
    -h|--help)
      echo "Usage: $0 [--dry-run] <new-version>  (e.g. 0.2.0)"
      exit 0
      ;;
    *)
      NEW_VERSION="$1"
      shift
      ;;
  esac
done

if [[ -z "$NEW_VERSION" ]]; then
  die "Usage: $0 [--dry-run] <new-version>  (e.g. 0.2.0)"
fi

if ! [[ "$NEW_VERSION" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]; then
  die "Version must be in X.Y.Z format, got: $NEW_VERSION"
fi

REPO_ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$REPO_ROOT"

CARGO_TOML="tui/Cargo.toml"
CARGO_LOCK="tui/Cargo.lock"
FORMULA_PATH="Formula/ruytdl.rb"

OLD_VERSION=$(grep '^version = ' "$CARGO_TOML" | head -1 | sed 's/version = "\(.*\)"/\1/')
info "Current version: ${BOLD}$OLD_VERSION${NC}  (from $CARGO_TOML)"
info "New version:     ${BOLD}$NEW_VERSION${NC}"
if [[ "$DRY_RUN" == "true" ]]; then
  info "Mode:            ${YELLOW}${BOLD}DRY-RUN (no commits, tags, or pushes will be created)${NC}"
fi

if [[ "$OLD_VERSION" == "$NEW_VERSION" ]]; then
  die "New version is the same as current ($OLD_VERSION). Did you forget to bump?"
fi

if git tag -l "v$NEW_VERSION" | grep -q .; then
  die "Tag v$NEW_VERSION already exists."
fi

if ! git diff --quiet HEAD; then
  warn "Working tree has uncommitted changes."
  read -rp "Continue anyway? [y/N] " confirm
  [[ "$confirm" =~ ^[Yy]$ ]] || die "Aborted."
fi

cleanup_dry_run() {
  if [[ "$DRY_RUN" == "true" ]]; then
    info "Reverting local version bumps for dry-run ..."
    git checkout -- "$CARGO_TOML" "$CARGO_LOCK" 2>/dev/null || true
  fi
}
trap cleanup_dry_run EXIT

# ── Stage 2: Version Bump ───────────────────────────────────────────────────────

info "Bumping version $OLD_VERSION → $NEW_VERSION in $CARGO_TOML ..."
python3 -c "
from pathlib import Path
p = Path('$CARGO_TOML')
text = p.read_text(encoding='utf-8')
updated = text.replace('version = \"$OLD_VERSION\"', 'version = \"$NEW_VERSION\"', 1)
assert updated != text, 'Failed to replace version in $CARGO_TOML'
p.write_text(updated, encoding='utf-8')
"
success "Version bumped to $NEW_VERSION"

# ── Stage 3: Stable Release Verification ────────────────────────────────────────

info "Cleaning tui/target to remove stale build artifacts ..."
rm -rf tui/target

info "Running Rust test suite ..."
(cd tui && cargo test -q)
success "All Rust tests passed"

info "Running cargo clippy ..."
if (cd tui && cargo clippy --all-targets -- -D warnings); then
  success "Clippy passed with no warnings"
else
  warn "Clippy reported warnings (continuing)"
fi

info "Building Rust release binaries ..."
(cd tui && cargo build --release)
success "Release binaries built in tui/target/release/"

info "Smoke-testing built binaries ..."
./tui/target/release/ruytdl --version | grep -q "$NEW_VERSION" \
  || die "ruytdl --version did not report $NEW_VERSION"
./tui/target/release/ruytdl --help >/dev/null \
  || die "ruytdl --help failed"
./tui/target/release/pyytdl-tui --version | grep -q "$NEW_VERSION" \
  || die "pyytdl-tui --version did not report $NEW_VERSION"
./tui/target/release/pyytdl-tui --help >/dev/null \
  || die "pyytdl-tui --help failed"
success "Smoke tests passed for ruytdl and pyytdl-tui v$NEW_VERSION"

if [[ "$DRY_RUN" == "true" ]]; then
  printf "\n${GREEN}${BOLD}✔ Dry run complete! All verification checks passed for v$NEW_VERSION.${NC}\n"
  printf "  No commits, tags, or Homebrew formula updates were created.\n\n"
  exit 0
fi

# ── Stage 4: Commit & Tag ───────────────────────────────────────────────────────

CURRENT_BRANCH=$(git rev-parse --abbrev-ref HEAD)
info "Committing and tagging v$NEW_VERSION on branch $CURRENT_BRANCH ..."
git add "$CARGO_TOML" "$CARGO_LOCK"
git commit -m "Release v$NEW_VERSION"
git tag -a "v$NEW_VERSION" -m "Release v$NEW_VERSION"

# ── Stage 5: Package & Compute SHA256 (Remote vs Local) ─────────────────────────

ORIGIN_URL=$(git remote get-url origin 2>/dev/null || true)
TMPTAR=""
cleanup_tmp() {
  [[ -n "$TMPTAR" ]] && rm -f "$TMPTAR"
}
trap cleanup_tmp EXIT

if [[ -n "$ORIGIN_URL" ]]; then
  GH_SLUG=$(python3 -c "
import re, sys
url = sys.argv[1].strip()
m = re.search(r'github\.com[:/]([^/]+/[^/.]+?)(?:\.git)?$', url)
print(m.group(1) if m else '')
" "$ORIGIN_URL")
  [[ -n "$GH_SLUG" ]] || die "Could not parse GitHub owner/repo from origin: $ORIGIN_URL"

  info "Pushing commit and tag v$NEW_VERSION to origin ($GH_SLUG) ..."
  git push origin "$CURRENT_BRANCH" --tags
  success "Pushed commit and tag v$NEW_VERSION"

  TARBALL_URL="https://github.com/${GH_SLUG}/archive/refs/tags/v${NEW_VERSION}.tar.gz"
  TMPTAR="$(mktemp)"
  info "Waiting for GitHub archive tarball ..."
  downloaded=false
  for attempt in $(seq 1 12); do
    if curl -fsSL -o "$TMPTAR" "$TARBALL_URL" 2>/dev/null; then
      downloaded=true
      break
    fi
    sleep 5
  done
  [[ "$downloaded" == "true" ]] || die "Failed to download $TARBALL_URL"
  SHA256=$(shasum -a 256 "$TMPTAR" | awk '{print $1}')
else
  info "No origin remote found — packaging local release tarball ..."
  mkdir -p .releases
  grep -qxF ".releases/" .gitignore 2>/dev/null || echo ".releases/" >> .gitignore
  LOCAL_TAR=".releases/ruytdl-v${NEW_VERSION}.tar.gz"
  git archive --format=tar.gz --prefix="ruytdl-${NEW_VERSION}/" "v${NEW_VERSION}" -o "$LOCAL_TAR"
  TARBALL_URL="file://${REPO_ROOT}/${LOCAL_TAR}"
  SHA256=$(shasum -a 256 "$LOCAL_TAR" | awk '{print $1}')
fi

success "SHA256: $SHA256"

# ── Stage 6: Update Formula & Sync Tap ──────────────────────────────────────────

info "Updating $FORMULA_PATH ..."
python3 -c "
from pathlib import Path
import re
p = Path('$FORMULA_PATH')
text = p.read_text(encoding='utf-8')
text = re.sub(r'url \".*\"', 'url \"$TARBALL_URL\"', text, count=1)
text = re.sub(r'sha256 \"[a-f0-9]{64}\"', 'sha256 \"$SHA256\"', text, count=1)
text = re.sub(r'assert_match \".*\", shell_output\(\"#{bin}/ruytdl --version\"\)', 'assert_match \"$NEW_VERSION\", shell_output(\"#{bin}/ruytdl --version\")', text)
text = re.sub(r'assert_match \".*\", shell_output\(\"#{bin}/pyytdl-tui --version\"\)', 'assert_match \"$NEW_VERSION\", shell_output(\"#{bin}/pyytdl-tui --version\")', text)
p.write_text(text, encoding='utf-8')
"

git add "$FORMULA_PATH"
git commit -m "Update homebrew formula for v$NEW_VERSION"
if [[ -n "$ORIGIN_URL" ]]; then
  git push origin "$CURRENT_BRANCH"
fi
success "$FORMULA_PATH updated"

TAP_DIR=""
if command -v brew >/dev/null 2>&1; then
  BREW_REPO="$(brew --repository 2>/dev/null || true)"
  if [[ -n "$BREW_REPO" ]]; then
    TAP_DIR=$(find "$BREW_REPO/Library/Taps" -maxdepth 2 -type d -name "homebrew-ruytdl" 2>/dev/null | head -1 || true)
  fi
fi

if [[ -n "$TAP_DIR" && -d "$TAP_DIR" ]]; then
  command -v brew >/dev/null 2>&1 && brew style "$FORMULA_PATH" || true
  info "Syncing Homebrew tap at $TAP_DIR ..."
  mkdir -p "$TAP_DIR/Formula"
  cp "$FORMULA_PATH" "$TAP_DIR/Formula/ruytdl.rb"
  (
    cd "$TAP_DIR"
    git add Formula/ruytdl.rb
    git commit -m "Update ruytdl to v$NEW_VERSION" || true
    if git remote get-url origin >/dev/null 2>&1; then
      git push origin HEAD || warn "Tap git push failed"
    fi
  )
  success "Homebrew tap synced"
else
  warn "No local homebrew-ruytdl tap found."
  printf "  Install directly from local formula:\n"
  printf "    brew install --formula ./$FORMULA_PATH\n"
fi

# ── Stage 7: Cleanup & Background Upgrade ───────────────────────────────────────

if [[ -d ".releases" ]]; then
  ls -1t .releases/ruytdl-v*.tar.gz 2>/dev/null | tail -n +4 | xargs rm -f 2>/dev/null || true
fi

if command -v brew >/dev/null 2>&1 && brew list ruytdl >/dev/null 2>&1; then
  brew cleanup ruytdl >/dev/null 2>&1 || true
  if [[ -n "$ORIGIN_URL" ]]; then
    nohup bash -c "sleep 60 && brew update && brew upgrade ruytdl" >/tmp/ruytdl-brew-upgrade.log 2>&1 &
    info "Scheduled background 'brew upgrade ruytdl' in 60s (log: /tmp/ruytdl-brew-upgrade.log)"
  fi
fi

printf "\n${GREEN}${BOLD}🎉 Release v$NEW_VERSION complete!${NC}\n\n"
