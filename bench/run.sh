#!/usr/bin/env bash
# Refinery benchmark — throughput, peak RSS and output size (issue #14).
#
# One run on one host: each transform measured over the same synthetic corpus
# through the release binary, and the Deno sampler GRQ shipped measured beside
# it for comparison. Everything it needs is checked first and a missing tool is
# a failure, never a skip: a benchmark that quietly measured half of itself
# would be worse evidence than none.
#
# Usage:
#   ./bench/run.sh                          # production shape, 8×20000 records, rate 0.05
#   ./bench/run.sh --repeats 5              # any benchmark option is passed through
#   ./bench/run.sh --min-speedup 1.5        # fail unless Refinery beats the Deno sampler
#   ./bench/run.sh --baseline docs/evidence/bench-linux-aarch64.json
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
  exec bash "$root/scripts/cargo-build-cleanup.sh" "$root" -- bash "$root/bench/run.sh" "$@"
fi

echo "Refinery benchmark"
echo "=================="

if ! command -v deno &>/dev/null; then
  echo "deno is required — the benchmark compares Refinery against the Deno sampler." >&2
  echo "Install it (https://docs.deno.com/runtime/getting_started/installation/)," >&2
  echo "or pass --no-reference to capture Refinery's numbers alone." >&2
  # --no-reference is an explicit operator decision, so honour it without deno.
  case " $* " in
    *" --no-reference "*) ;;
    *) exit 1 ;;
  esac
else
  deno --version | head -1
fi

# The examples locate the binary through this variable, so point it at the build output (Issue #92).
export NEAT_AI_REFINERY_BINARY_PATH="${NEAT_AI_REFINERY_BINARY_PATH:-$CARGO_TARGET_DIR/release/neat_ai_refinery}"

echo "Building the release binary..."
cargo build --release --manifest-path "$repo_root/Cargo.toml"

echo "Running the benchmark..."
cargo run --release --manifest-path "$repo_root/Cargo.toml" \
  --example benchmark -- "$@" < /dev/null

echo "Benchmark complete — commit the evidence under docs/evidence/."
