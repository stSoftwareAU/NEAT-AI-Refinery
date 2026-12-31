#!/usr/bin/env bash
# Production soak — the evidence gate for making Refinery the GRQ default
# (issue #8).
#
# One run on one host: repeated sampling rounds through the release binary,
# compared with the stored results of the retired Deno sampler (parity/golden/),
# and the invariants the cut-over depends on. Everything it needs is checked
# and a missing tool is a failure, never a skip: a soak that quietly ran half
# of itself would be worse evidence than none. A run at inputs with no stored
# result fails, naming them, unless --no-reference is passed.
#
# Usage:
#   ./soak/run.sh                      # production shape, 8×20000 records, rate 0.05
#   ./soak/run.sh --rounds 5           # any production_soak option is passed through
#   ./soak/run.sh --consumer           # also re-check NEAT-AI's evolveDir (also builds NEAT-AI)
#
# The build output is reclaimed by scripts/cargo-build-cleanup.sh when the run
# ends (Issue #92); an explicit CARGO_TARGET_DIR is kept.
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

if [ -f "$HOME/.cargo/env" ]; then
  # shellcheck disable=SC1091
  source "$HOME/.cargo/env"
fi

# Re-run through the owned-build helper so the build output is reclaimed on exit (Issue #92).
root="$(cd "$repo_root" && pwd -P)"
if [[ "${NEAT_CARGO_CLEANUP_ROOT:-}" != "$root" ]]; then
  exec bash "$root/scripts/cargo-build-cleanup.sh" "$root" -- bash "$root/soak/run.sh" "$@"
fi

echo "Refinery production soak"
echo "========================"

# The examples locate the binary through this variable, so point it at the build output (Issue #92).
export NEAT_AI_REFINERY_BINARY_PATH="${NEAT_AI_REFINERY_BINARY_PATH:-$CARGO_TARGET_DIR/release/neat_ai_refinery}"

echo "Building the release binary..."
cargo build --release --manifest-path "$repo_root/Cargo.toml"

case " $* " in
  *" --consumer "*)
    echo "Building the program that has NEAT-AI train on the corpus..."
    cargo build --release --locked --manifest-path "$repo_root/parity/Cargo.toml"
    export NEAT_AI_REFINERY_EVOLVE_DIR="$CARGO_TARGET_DIR/release/evolve_dir"
    ;;
esac

echo "Running the soak..."
cargo run --release --manifest-path "$repo_root/Cargo.toml" \
  --example production_soak -- "$@" < /dev/null

echo "Soak complete — commit the evidence under docs/evidence/."
