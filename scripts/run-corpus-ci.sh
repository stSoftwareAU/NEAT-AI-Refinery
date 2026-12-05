#!/usr/bin/env bash
set -euo pipefail
# The workflow restores the workspace target; it is owned by the CI cache.
: "${GITHUB_WORKSPACE:?GitHub workspace is required}"
cd "$GITHUB_WORKSPACE"
export CARGO_TARGET_DIR="$GITHUB_WORKSPACE/target"
# Inputs are data: refuse anything outside the shapes the callers use.
if [[ ! "$CORPUS_SCRIPT" =~ ^\./[A-Za-z0-9_-]+/run\.sh$ ]]; then
  echo "::error::script must be ./<dir>/run.sh" >&2
  exit 1
fi
if [[ ! "$CORPUS_ARGS" =~ ^[A-Za-z0-9\ ._-]*$ ]]; then
  echo "::error::args may hold only letters, digits, spaces, '.', '_' and '-'" >&2
  exit 1
fi
if [[ ! "$EVIDENCE_NAME" =~ ^[a-z0-9-]*$ ]]; then
  echo "::error::evidence-name may hold only lower-case letters, digits and '-'" >&2
  exit 1
fi
read -r -a args <<< "$CORPUS_ARGS"
if [ -n "$EVIDENCE_NAME" ]; then
  args+=(--evidence "${RUNNER_TEMP}/${EVIDENCE_NAME}-evidence")
fi
"$CORPUS_SCRIPT" ${args[@]+"${args[@]}"} < /dev/null
