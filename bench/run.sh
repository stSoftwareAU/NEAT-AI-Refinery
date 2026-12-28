#!/usr/bin/env bash
# Refinery benchmark — throughput, peak RSS and output size (issue #14).
#
# One run on one host: each transform measured over the same synthetic corpus
# through the release binary, and compared with the stored results of the
# retired Deno sampler (parity/golden/). No Deno is needed. A run at inputs with
# no stored result fails, naming them, unless --no-reference is passed.
#
# Usage:
#   ./bench/run.sh                          # production shape, 8×20000 records, rate 0.05
#   ./bench/run.sh --repeats 5              # any benchmark option is passed through
#   ./bench/run.sh --shards 4 --records 10000 --min-speedup 0.75
#                                           # fail below 0.75× the stored sampler's records/s;
#                                           # needs a stored timing from this os and arch
#   ./bench/run.sh --baseline docs/evidence/bench-linux-aarch64.json
#   BENCH_BASE_SHA=<full-sha> ./bench/run.sh --ci-baseline --tolerance 0.25
#                                           # compare base and head on this runner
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

# CI compares two builds on this runner; the retired sampler is never run.
args=()
ci_baseline=false
for arg in "$@"; do
  if [[ "$arg" == "--ci-baseline" ]]; then
    ci_baseline=true
  else
    args+=("$arg")
  fi
done
if [[ "$ci_baseline" == true ]]; then
  : "${BENCH_BASE_SHA:?benchmark base commit is required}"
  if [[ ! "$BENCH_BASE_SHA" =~ ^[0-9a-f]{40}$ ]]; then
    echo "benchmark base must be a full commit SHA" >&2
    exit 1
  fi
  scratch="$(mktemp -d)"
  cleanup_baseline() {
    if [[ -d "$scratch/base" ]]; then
      git -C "$root" worktree remove --force "$scratch/base"
    fi
    rm -r "$scratch"
  }
  trap cleanup_baseline EXIT
  git -C "$root" fetch --depth=1 origin "$BENCH_BASE_SHA"
  git -C "$root" worktree add --detach "$scratch/base" "$BENCH_BASE_SHA"
  # Separate targets ensure each revision runs its own release executable.
  CARGO_TARGET_DIR="$scratch/base-target" \
    NEAT_AI_REFINERY_BINARY_PATH="$scratch/base-target/release/neat_ai_refinery" \
    bash "$scratch/base/bench/run.sh" ${args[@]+"${args[@]}"} --no-reference --evidence "$scratch/base-evidence"
  reports=("$scratch/base-evidence/"*.json)
  if [[ ${#reports[@]} != 1 || ! -f "${reports[0]}" ]]; then
    echo "benchmark base must produce exactly one JSON report" >&2
    exit 1
  fi
  args+=(--baseline "${reports[0]}")
fi

echo "Refinery benchmark"
echo "=================="

# The examples locate the binary through this variable, so point it at the build output (Issue #92).
export NEAT_AI_REFINERY_BINARY_PATH="${NEAT_AI_REFINERY_BINARY_PATH:-$CARGO_TARGET_DIR/release/neat_ai_refinery}"

echo "Building the release binary..."
cargo build --release --manifest-path "$repo_root/Cargo.toml"

echo "Running the benchmark..."
cargo run --release --manifest-path "$repo_root/Cargo.toml" \
  --example benchmark -- ${args[@]+"${args[@]}"} < /dev/null

echo "Benchmark complete — commit the evidence under docs/evidence/."
