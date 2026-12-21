#!/usr/bin/env bash
# Local gate — mirrors `.github/workflows/ci.yml`.
set -euo pipefail

if [ -f "$HOME/.cargo/env" ]; then
  # shellcheck disable=SC1091
  source "$HOME/.cargo/env"
fi

# Re-run through the owned-build helper so Cargo output is reclaimed on exit (Issue #92).
QUALITY_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd -P)"
if [[ "${NEAT_CARGO_CLEANUP_ROOT:-}" != "$QUALITY_ROOT" ]]; then
  exec bash "$QUALITY_ROOT/scripts/cargo-build-cleanup.sh" "$QUALITY_ROOT" -- bash "$QUALITY_ROOT/quality.sh" "$@"
fi

export RUSTFLAGS="-D warnings"
echo "Pre-deployment Quality Check (NEAT-AI-Refinery)"
echo "=============================================="

echo "Checking bash script syntax..."
while IFS= read -r script; do
  bash -n "$script"
done < <(find . -name "*.sh" -type f -not -path "./target/*" -not -path "./.git/*" -not -path "./.rust-build-targets/*")

echo "Running shellcheck on bash scripts..."
if ! command -v shellcheck &>/dev/null; then
  echo "shellcheck is required — install: https://github.com/koalaman/shellcheck#installing"
  exit 1
fi
SHELLCHECK_FAILED=0
while IFS= read -r script; do
  echo "  shellcheck: $script"
  if ! shellcheck -x -s bash "$script"; then
    SHELLCHECK_FAILED=1
  fi
done < <(find . -name "*.sh" -type f -not -path "./target/*" -not -path "./.git/*" -not -path "./.rust-build-targets/*")
if [[ "$SHELLCHECK_FAILED" -ne 0 ]]; then
  echo "shellcheck: FAILED"
  exit 1
fi
echo "shellcheck: all scripts passed"

echo "Checking the Deno pin (NEAT-AI-core#1059)..."
./scripts/check-deno-pin.sh

echo "Checking scripts/runlib.sh already-installed contract (Issue #54)..."
./scripts/test-runlib.sh

echo "Checking scripts/cargo-build-cleanup.sh owned-output lifecycle (Issue #92)..."
./scripts/test-cargo-build-cleanup.sh
bash scripts/test-sync-core-scripts.sh
./scripts/test-build-cleanup.sh

echo "Checking scripts/auto-version.sh bump and downgrade contract (Issue #53)..."
./scripts/test-auto-version.sh

echo "Checking scripts/changelog-release.sh CHANGELOG.md release contract (Issue #80)..."
./scripts/test-changelog-release.sh

echo "Checking scripts/sbom-diff.sh new-component annotations (Issue #65)..."
./scripts/test-sbom-diff.sh

if command -v markdownlint-cli2 &>/dev/null; then
  echo "Running markdownlint-cli2..."
  markdownlint-cli2
else
  echo "markdownlint-cli2 not installed — skipping (CI runs it for real)"
fi

if command -v actionlint &>/dev/null; then
  echo "Running actionlint..."
  actionlint
else
  echo "actionlint not installed — skipping (CI runs it for real)"
fi

echo "Running licence and dependency audit (cargo-deny)..."
if ! command -v cargo-deny &>/dev/null; then
  echo "cargo-deny is required — install: cargo install cargo-deny --locked"
  exit 1
fi
cargo deny check

echo "Checking formatting..."
cargo fmt --all -- --check

echo "Running linter..."
cargo clippy --workspace --all-targets --all-features -- \
  -D warnings \
  -D clippy::filter_next \
  -D clippy::collapsible_if

echo "Running tests..."
cargo test --workspace --all-features -- --test-threads=2

echo "Building documentation..."
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --all-features

echo "All quality checks passed!"
