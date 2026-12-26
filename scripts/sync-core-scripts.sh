#!/usr/bin/env bash
# Fetch every canonical script completely before modifying any local copy.
set -euo pipefail
case "${1:-}" in
  sync)
    : "${RUNNER_TEMP:?runner temp is required}" "${GITHUB_OUTPUT:?GitHub output is required}"
    canonical_base=https://raw.githubusercontent.com/stSoftwareAU/NEAT-AI-core/Develop/scripts
    for name in runlib.sh cargo-build-cleanup.sh family-pins.sh; do
      url="$canonical_base/$name"
      if ! curl --fail --silent --show-error --location --retry 3 --retry-delay 5 --max-time 60 \
        --output "$RUNNER_TEMP/$name" "$url"; then
        echo "Failed to fetch scripts/$name from $url" >&2
        exit 1
      fi
      if [[ ! -s "$RUNNER_TEMP/$name" ]] ||
        ! grep -q '^#!' <<< "$(head -n 1 "$RUNNER_TEMP/$name")" ||
        ! bash -n "$RUNNER_TEMP/$name"; then
        echo "Invalid canonical script: $url" >&2
        exit 1
      fi
    done
    drifted=false
    for name in runlib.sh cargo-build-cleanup.sh family-pins.sh; do
      local_copy="scripts/$name"
      fetched="$RUNNER_TEMP/$name"
      if cmp -s "$fetched" "$local_copy"; then
        continue
      fi
      cp "$fetched" "$local_copy"
      chmod +x "$local_copy"
      drifted=true
    done
    printf 'drifted=%s\n' "$drifted" >> "$GITHUB_OUTPUT"
    ;;
  gate)
    case "${DRIFTED:-}" in
      false) exit 0 ;;
      true)
        echo "Canonical scripts drifted; fresh CI must validate the refreshed copies." >&2
        exit 1 ;;
      *) echo "Missing or invalid family-sync result" >&2; exit 1 ;;
    esac
    ;;
  *) echo "Usage: $0 sync|gate" >&2; exit 2 ;;
esac
