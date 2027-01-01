#!/usr/bin/env bash
# Golden parity harness — Refinery's sampler against the stored results of the
# retired port of GRQ's `Sampler.ts` (parity/golden/), and NEAT-AI's own library
# evolving and training a creature on a corpus Refinery published (issue #5).
#
# The program for the second half is a package of its own, parity/Cargo.toml,
# because it is built with NEAT-AI. The tests that run it are ignored under a
# plain `cargo test`; this script runs them all.
#
# The build output is reclaimed by scripts/cargo-build-cleanup.sh when the run
# ends (Issue #92); an explicit CARGO_TARGET_DIR is kept.
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
manifest="$repo_root/parity/Cargo.toml"

# Re-run through the owned-build helper so the build output is reclaimed on exit (Issue #92).
root="$(cd "$repo_root" && pwd -P)"
if [[ "${NEAT_CARGO_CLEANUP_ROOT:-}" != "$root" ]]; then
  exec bash "$root/scripts/cargo-build-cleanup.sh" "$root" -- bash "$root/parity/run.sh" "$@"
fi

echo "Golden parity harness (NEAT-AI-Refinery)"
echo "========================================"

echo "Checking the program that has NEAT-AI train on a corpus..."
cargo fmt --manifest-path "$manifest" -- --check
cargo clippy --release --locked --manifest-path "$manifest" -- -D warnings

echo "Building it..."
cargo build --release --locked --manifest-path "$manifest"
export NEAT_AI_REFINERY_EVOLVE_DIR="$CARGO_TARGET_DIR/release/evolve_dir"

echo "Running the parity harness..."
cargo test \
  --manifest-path "$repo_root/Cargo.toml" \
  --test parity_harness -- --include-ignored --nocapture --test-threads=2 < /dev/null

echo "Parity harness passed!"
