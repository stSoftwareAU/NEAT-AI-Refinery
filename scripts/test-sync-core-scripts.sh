#!/usr/bin/env bash
# Exercise the real family-sync implementation; only HTTP is faked.
set -euo pipefail
repo=$(cd "$(dirname "$0")/.." && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir -p "$work/bin" "$work/remote" "$work/repo/scripts" "$work/temp"
export REMOTE="$work/remote" RUNNER_TEMP="$work/temp" GITHUB_OUTPUT="$work/output"
export PATH="$work/bin:$PATH"
cat > "$work/bin/curl" <<'SH'
#!/usr/bin/env bash
set -euo pipefail
out= url= fail=false
while [[ $# -gt 0 ]]; do
  case "$1" in
    --fail) fail=true; shift ;;
    --output) out=$2; shift 2 ;;
    --retry|--retry-delay|--max-time) shift 2 ;;
    --silent|--show-error|--location) shift ;;
    https://raw.githubusercontent.com/stSoftwareAU/NEAT-AI-core/Develop/scripts/*) url=$1; shift ;;
    *) exit 98 ;;
  esac
done
name=${url##*/}
[[ -n "$out" && -n "$name" ]] || exit 98
if [[ ! -f "$REMOTE/$name" ]]; then
  printf '404 not found\n' > "$out"
  [[ "$fail" == false ]] && exit 0
  exit 22
fi
cp "$REMOTE/$name" "$out"
SH
chmod +x "$work/bin/curl"
cd "$work/repo"
sync() { : > "$GITHUB_OUTPUT"; bash "$repo/scripts/sync-core-scripts.sh" sync; }
gate() { DRIFTED="$1" bash "$repo/scripts/sync-core-scripts.sh" gate; }
for name in runlib.sh cargo-build-cleanup.sh family-pins.sh; do
  printf '#!/usr/bin/env bash\necho old\n' > "scripts/$name"
  printf '#!/usr/bin/env bash\necho %s\n' "$name" > "$REMOTE/$name"
done
# Second fetch fails: no local copy may change.
mv "$REMOTE/cargo-build-cleanup.sh" "$work/saved"
if sync; then echo 'missing second script accepted' >&2; exit 1; fi
grep -q 'echo old' scripts/runlib.sh
grep -q 'echo old' scripts/cargo-build-cleanup.sh
test ! -s "$GITHUB_OUTPUT"
# Empty or malformed successful responses are also refused before any copy changes.
: > "$REMOTE/cargo-build-cleanup.sh"
if sync; then echo 'empty script accepted' >&2; exit 1; fi
grep -q 'echo old' scripts/runlib.sh
printf '#!/usr/bin/env bash\nif then\n' > "$REMOTE/cargo-build-cleanup.sh"
if sync; then echo 'invalid script accepted' >&2; exit 1; fi
grep -q 'echo old' scripts/runlib.sh
mv "$work/saved" "$REMOTE/cargo-build-cleanup.sh"
sync
for name in runlib.sh cargo-build-cleanup.sh family-pins.sh; do
  cmp "$REMOTE/$name" "scripts/$name"
  test -x "scripts/$name"
done
test "$(cat "$GITHUB_OUTPUT")" = drifted=true
if gate true; then echo 'drift incorrectly passed CI' >&2; exit 1; fi
sync
test "$(cat "$GITHUB_OUTPUT")" = drifted=false
gate false
if gate ''; then echo 'missing drift result incorrectly passed CI' >&2; exit 1; fi
# Drift in only the second file is also detected and repaired.
rm scripts/cargo-build-cleanup.sh
sync
test "$(cat "$GITHUB_OUTPUT")" = drifted=true
cmp "$REMOTE/cargo-build-cleanup.sh" scripts/cargo-build-cleanup.sh
if gate true; then exit 1; fi
echo 'PASS canonical script sync, no partial refresh, drift and clean gates'
