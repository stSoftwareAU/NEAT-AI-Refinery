#!/usr/bin/env bash
# Golden parity harness — Refinery's sampler against the stored results of the
# retired port of GRQ's `Sampler.ts` (parity/golden/), plus the NEAT-AI
# `evolveDir` consumer check (issue #5).
#
# Only the consumer check needs Deno. This script requires it all the same and
# fails loud when it is missing: a skipped gate that reports success would be
# worse than no gate at all.
#
# The build output is reclaimed by scripts/cargo-build-cleanup.sh when the run
# ends (Issue #92); an explicit CARGO_TARGET_DIR is kept.
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
parity_dir="$repo_root/parity"

# Re-run through the owned-build helper so the build output is reclaimed on exit (Issue #92).
root="$(cd "$repo_root" && pwd -P)"
if [[ "${NEAT_CARGO_CLEANUP_ROOT:-}" != "$root" ]]; then
  exec bash "$root/scripts/cargo-build-cleanup.sh" "$root" -- bash "$root/parity/run.sh" "$@"
fi

echo "Golden parity harness (NEAT-AI-Refinery)"
echo "========================================"

if ! command -v deno &>/dev/null; then
  echo "deno is required for the evolveDir consumer check — install: https://docs.deno.com/runtime/getting_started/installation/" >&2
  exit 1
fi
deno --version | head -1

echo "Checking the harness scripts..."
(
  cd "$parity_dir"
  deno fmt --check
  deno lint
  deno check evolve_dir.ts
)

echo "Running the parity harness..."
# REFINERY_PARITY_REQUIRED turns a missing `deno` into a failure rather than a
# skip, so this gate cannot pass by not running.
REFINERY_PARITY_REQUIRED=1 cargo test \
  --manifest-path "$repo_root/Cargo.toml" \
  --test parity_harness -- --nocapture --test-threads=2 < /dev/null

echo "Parity harness passed!"
