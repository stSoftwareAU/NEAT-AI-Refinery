#!/usr/bin/env bash
# Hermetic tests for scripts/cargo-build-cleanup.sh (NEAT-AI-core #914).
#
# The helper is copied byte-for-byte from NEAT-AI-core and is never edited
# here. These cases run the real helper — as the wrapper, and sourced — against
# fixture roots under WORK_DIR. The only fake is a `cargo` shim that answers
# `metadata` for the directory it runs in; nothing is compiled. An abandoned
# run is a real SIGKILL, and an active build is a real flock held by a live
# process.
#
# The helper needs `jq` to read metadata and `flock` or `perl` to lock a run.
# Without them this test fails loudly rather than skipping protection it
# cannot exercise.
set -euo pipefail

# quality.sh runs this test inside the cleanup wrapper, which exports these.
unset CARGO_TARGET_DIR CARGO_BUILD_TARGET_DIR NEAT_CARGO_CLEANUP_ROOT

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
HELPER="${SCRIPT_DIR}/cargo-build-cleanup.sh"
WORK_DIR="$(mktemp -d)"
# Resolved so the paths the helper logs compare equal to the paths built here.
WORK_DIR="$(cd "${WORK_DIR}" && pwd -P)"
REAL_PATH="${PATH}"
SHIM_DIR="${WORK_DIR}/shim"
BG_PID=""

cleanup() {
  if [[ -n "${BG_PID}" ]]; then
    kill "${BG_PID}" 2>/dev/null || true
    wait "${BG_PID}" 2>/dev/null || true
  fi
  rm -rf "${WORK_DIR}"
}
trap cleanup EXIT

PASSED=0
FAILED=0

if [[ ! -f "${HELPER}" ]]; then
  echo "FAIL: helper not found: ${HELPER}" >&2
  exit 2
fi

MISSING=""
command -v jq >/dev/null 2>&1 || MISSING="${MISSING} jq"
if ! command -v flock >/dev/null 2>&1 && ! command -v perl >/dev/null 2>&1; then
  MISSING="${MISSING} flock-or-perl"
fi
if [[ -n "${MISSING}" ]]; then
  echo "FAIL: required tools missing:${MISSING} — the helper cannot be tested without them" >&2
  exit 1
fi

assert_eq() {
  local desc="$1" expected="$2" actual="$3"
  if [[ "${expected}" == "${actual}" ]]; then
    echo "  PASS: ${desc}"
    PASSED=$((PASSED + 1))
  else
    echo "  FAIL: ${desc}"
    echo "    expected: '${expected}'"
    echo "    actual:   '${actual}'"
    FAILED=$((FAILED + 1))
  fi
}

assert_contains() {
  local desc="$1" needle="$2" file="$3"
  if grep -qF -- "${needle}" "${file}"; then
    echo "  PASS: ${desc}"
    PASSED=$((PASSED + 1))
  else
    echo "  FAIL: ${desc}"
    echo "    '${needle}' not found in:"
    sed 's/^/      /' "${file}"
    FAILED=$((FAILED + 1))
  fi
}

# A cargo shim that answers only `metadata`, with the target directory of the
# directory it runs in. Anything else is a bug in the helper under test.
mkdir -p "${SHIM_DIR}"
cat >"${SHIM_DIR}/cargo" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
if [[ "${1:-}" == "metadata" ]]; then
  printf '{"target_directory":"%s/target"}\n' "$(pwd -P)"
  exit 0
fi
echo "UNEXPECTED cargo: $*" >&2
exit 99
EOF
chmod +x "${SHIM_DIR}/cargo"

# A fixture root under WORK_DIR, printed resolved.
new_root() {
  local root="${WORK_DIR}/$1"
  mkdir -p "${root}"
  (cd "${root}" && pwd -P)
}

# Run the wrapper with the shim first on PATH.
run_wrapper() {
  PATH="${SHIM_DIR}:${REAL_PATH}" bash "${HELPER}" "$@"
}

# The number of scratch run-* directories left under root $1.
count_runs() {
  local run count=0
  for run in "$1/.rust-build-targets"/run-*; do
    if [[ -e "${run}" || -L "${run}" ]]; then
      count=$((count + 1))
    fi
  done
  printf '%s' "${count}"
}

# The path a case recorded, or nothing when it recorded none.
read_record() {
  if [[ -f "$1" ]]; then
    cat "$1"
  fi
}

# "unrecorded" for an empty path, "present" or "gone" otherwise, so a path that
# was never recorded can never read as successfully removed.
path_state() {
  if [[ -z "$1" ]]; then
    echo unrecorded
  elif [[ -e "$1" ]]; then
    echo present
  else
    echo gone
  fi
}

echo "=== success: output is reclaimed; status and environment reach the command ==="
ROOT_OK="$(new_root success)"
REC_OK="${WORK_DIR}/success-target"
REC_OK_ROOT="${WORK_DIR}/success-root"
rc=0
# shellcheck disable=SC2016
run_wrapper "${ROOT_OK}" -- bash -c '
  mkdir -p "$CARGO_TARGET_DIR"
  dd if=/dev/zero of="$CARGO_TARGET_DIR/output" bs=65536 count=4 2>/dev/null
  printf "%s\n" "$CARGO_TARGET_DIR" >"$1"
  printf "%s\n" "$NEAT_CARGO_CLEANUP_ROOT" >"$2"
' _ "${REC_OK}" "${REC_OK_ROOT}" \
  >"${WORK_DIR}/success.out" 2>"${WORK_DIR}/success.err" || rc=$?
RUN_OK_TARGET="$(read_record "${REC_OK}")"
RUN_OK="${RUN_OK_TARGET%/target}"
RECLAIMED="$(sed -n 's/.*Rust cleanup: reclaimed \([0-9][0-9]*\) bytes from .*/\1/p' "${WORK_DIR}/success.err")"
assert_eq "success: the wrapper exits 0" "0" "${rc}"
assert_eq "success: the command built in a run dir under the root" "yes" \
  "$([[ "${RUN_OK_TARGET}" == "${ROOT_OK}/.rust-build-targets/run-"*"/target" ]] && echo yes || echo no)"
assert_eq "success: the scratch target is gone afterwards" "gone" \
  "$(path_state "${RUN_OK_TARGET}")"
assert_eq "success: the scratch run dir is gone afterwards" "gone" \
  "$(path_state "${RUN_OK}")"
assert_eq "success: the reclaim frees at least the 256 KiB output" "yes" \
  "$([[ "${RECLAIMED}" =~ ^[0-9]+$ && "${RECLAIMED}" -ge 262144 ]] && echo yes || echo no)"
assert_contains "success: the reclaim names the run" \
  "Rust cleanup: reclaimed ${RECLAIMED} bytes from ${RUN_OK}" "${WORK_DIR}/success.err"
assert_eq "success: the command sees NEAT_CARGO_CLEANUP_ROOT as the root" "${ROOT_OK}" \
  "$(read_record "${REC_OK_ROOT}")"

echo ""
echo "=== failure: the command's status is passed through and its output reclaimed ==="
ROOT_FAIL="$(new_root failure)"
REC_FAIL="${WORK_DIR}/failure-target"
rc=0
# shellcheck disable=SC2016
run_wrapper "${ROOT_FAIL}" -- bash -c '
  mkdir -p "$CARGO_TARGET_DIR"
  dd if=/dev/zero of="$CARGO_TARGET_DIR/output" bs=65536 count=1 2>/dev/null
  printf "%s\n" "$CARGO_TARGET_DIR" >"$1"
  exit 7
' _ "${REC_FAIL}" >"${WORK_DIR}/failure.out" 2>"${WORK_DIR}/failure.err" || rc=$?
RUN_FAIL_TARGET="$(read_record "${REC_FAIL}")"
RUN_FAIL="${RUN_FAIL_TARGET%/target}"
assert_eq "failure: the wrapper exits with the command's status" "7" "${rc}"
assert_eq "failure: the scratch target is reclaimed" "gone" \
  "$(path_state "${RUN_FAIL_TARGET}")"
assert_eq "failure: the scratch run dir is gone" "gone" \
  "$(path_state "${RUN_FAIL}")"
assert_contains "failure: the reclaim is logged" \
  "Rust cleanup: reclaimed" "${WORK_DIR}/failure.err"

echo ""
echo "=== interrupted: a SIGKILLed run is reclaimed by the next run ==="
ROOT_INT="$(new_root interrupted)"
REC_INT="${WORK_DIR}/interrupted-target"
rc=0
# shellcheck disable=SC2016
bash -c 'source "$1"; cargo_build_cleanup_init "$2" "$2/target"; mkdir -p "$CARGO_TARGET_DIR"; printf "%s\n" "$CARGO_TARGET_DIR" >"$3"; echo partial >"$CARGO_TARGET_DIR/partial"; kill -KILL $$' \
  _ "${HELPER}" "${ROOT_INT}" "${REC_INT}" \
  >"${WORK_DIR}/interrupted.out" 2>"${WORK_DIR}/interrupted.err" || rc=$?
RUN_INT_TARGET="$(read_record "${REC_INT}")"
RUN_INT="${RUN_INT_TARGET%/target}"
assert_eq "interrupted: the run was killed with SIGKILL" "137" "${rc}"
assert_eq "interrupted: the partial output was left behind" "yes" \
  "$([[ -n "${RUN_INT_TARGET}" && -f "${RUN_INT_TARGET}/partial" ]] && echo yes || echo no)"

rc=0
run_wrapper "${ROOT_INT}" -- true >"${WORK_DIR}/next.out" 2>"${WORK_DIR}/next.err" || rc=$?
assert_eq "next run: the wrapper exits 0" "0" "${rc}"
assert_eq "next run: the abandoned scratch target is reclaimed" "gone" \
  "$(path_state "${RUN_INT_TARGET}")"
assert_eq "next run: the abandoned run dir is gone" "gone" \
  "$(path_state "${RUN_INT}")"
assert_contains "next run: the reclaim names the abandoned run" \
  "Rust cleanup: reclaimed" "${WORK_DIR}/next.err"
assert_contains "next run: the reclaim names the abandoned run path" \
  "from ${RUN_INT}" "${WORK_DIR}/next.err"

echo ""
echo "=== active build: a locked run survives a sweep until its holder exits ==="
ROOT_ACT="$(new_root active)"
FIFO="${WORK_DIR}/active.fifo"
mkfifo "${FIFO}"
# shellcheck disable=SC2016
bash -c 'source "$1"; cargo_build_cleanup_init "$2" "$2/target"; echo "$CARGO_BUILD_CLEANUP_RUN" >"$3"; exec sleep 60' \
  _ "${HELPER}" "${ROOT_ACT}" "${FIFO}" &
BG_PID=$!
# Blocks until the holder has created and locked its run, then reports it.
read -r RUN_ACT <"${FIFO}"

rc=0
# shellcheck disable=SC1090
(source "${HELPER}"; cargo_build_cleanup_sweep "${ROOT_ACT}") \
  >"${WORK_DIR}/active-sweep.out" 2>"${WORK_DIR}/active-sweep.err" || rc=$?
assert_eq "active: a sweep while a build holds its run exits 0" "0" "${rc}"
assert_eq "active: the locked run survives the sweep" "present" \
  "$(path_state "${RUN_ACT}")"
assert_contains "active: the locked run is logged as skipped" \
  "Rust cleanup: skipped active build/test output ${RUN_ACT}" "${WORK_DIR}/active-sweep.err"

kill "${BG_PID}" 2>/dev/null || true
wait "${BG_PID}" 2>/dev/null || true
BG_PID=""

rc=0
# shellcheck disable=SC1090
(source "${HELPER}"; cargo_build_cleanup_sweep "${ROOT_ACT}") \
  >"${WORK_DIR}/active-after.out" 2>"${WORK_DIR}/active-after.err" || rc=$?
assert_eq "active: a sweep after the holder exits exits 0" "0" "${rc}"
assert_eq "active: once the holder has exited the run is reclaimed" "gone" \
  "$(path_state "${RUN_ACT}")"
assert_contains "active: the reclaim is logged after the holder exits" \
  "Rust cleanup: reclaimed" "${WORK_DIR}/active-after.err"

echo ""
echo "=== caller-owned targets are preserved and create no scratch output ==="
ROOT_EXT="$(new_root caller-external)"
EXT_DIR="${WORK_DIR}/caller-external-target"
mkdir -p "${EXT_DIR}"
printf 'keep\n' >"${EXT_DIR}/keep"
rc=0
export CARGO_TARGET_DIR="${EXT_DIR}"
run_wrapper "${ROOT_EXT}" -- true >"${WORK_DIR}/ext.out" 2>"${WORK_DIR}/ext.err" || rc=$?
unset CARGO_TARGET_DIR
assert_eq "external caller target: the wrapper exits 0" "0" "${rc}"
assert_eq "external caller target: the keep file survives" "yes" \
  "$([[ -f "${EXT_DIR}/keep" ]] && echo yes || echo no)"
assert_contains "external caller target: it is logged as preserved" \
  "Rust cleanup: preserving operator/shared target ${EXT_DIR}" "${WORK_DIR}/ext.err"
assert_eq "external caller target: no scratch run dir is created" "0" \
  "$(count_runs "${ROOT_EXT}")"

ROOT_SELF="$(new_root caller-self)"
mkdir -p "${ROOT_SELF}/target"
printf 'keep\n' >"${ROOT_SELF}/target/keep"
rc=0
export CARGO_TARGET_DIR="${ROOT_SELF}/target"
run_wrapper "${ROOT_SELF}" -- true >"${WORK_DIR}/self.out" 2>"${WORK_DIR}/self.err" || rc=$?
unset CARGO_TARGET_DIR
assert_eq "self caller target: the wrapper exits 0" "0" "${rc}"
assert_eq "self caller target: the keep file survives" "yes" \
  "$([[ -f "${ROOT_SELF}/target/keep" ]] && echo yes || echo no)"
assert_contains "self caller target: it is logged as preserved" \
  "Rust cleanup: preserving operator/shared target ${ROOT_SELF}/target" "${WORK_DIR}/self.err"
assert_eq "self caller target: no scratch run dir is created" "0" \
  "$(count_runs "${ROOT_SELF}")"

echo ""
echo "=== a legacy root/target/ with no env is kept by a wrapper run ==="
ROOT_LEG="$(new_root legacy)"
mkdir -p "${ROOT_LEG}/target"
printf 'keep\n' >"${ROOT_LEG}/target/keep"
rc=0
run_wrapper "${ROOT_LEG}" -- true >"${WORK_DIR}/legacy.out" 2>"${WORK_DIR}/legacy.err" || rc=$?
assert_eq "legacy: the wrapper exits 0" "0" "${rc}"
assert_eq "legacy: the unmarked target/keep survives" "yes" \
  "$([[ -f "${ROOT_LEG}/target/keep" ]] && echo yes || echo no)"
assert_contains "legacy: the wrapper's own scratch run is reclaimed" \
  "Rust cleanup: reclaimed" "${WORK_DIR}/legacy.err"
assert_eq "legacy: no run dir remains" "0" \
  "$(count_runs "${ROOT_LEG}")"

echo ""
echo "=== unrecognised and symlinked entries are skipped, and their targets survive ==="
ROOT_UNR="$(new_root unrecognised)"
mkdir -p "${ROOT_UNR}/.rust-build-targets/run-foreign"
printf 'mine\n' >"${ROOT_UNR}/.rust-build-targets/run-foreign/data"
OUTSIDE_UNR="${WORK_DIR}/unrecognised-outside"
mkdir -p "${OUTSIDE_UNR}"
printf 'outside\n' >"${OUTSIDE_UNR}/data"
ln -s "${OUTSIDE_UNR}" "${ROOT_UNR}/.rust-build-targets/run-link"
rc=0
run_wrapper "${ROOT_UNR}" -- true >"${WORK_DIR}/unr.out" 2>"${WORK_DIR}/unr.err" || rc=$?
assert_eq "unrecognised: the wrapper exits 0" "0" "${rc}"
assert_contains "unrecognised: the foreign directory is skipped" \
  "Rust cleanup: skipped unrecognised or symlinked output ${ROOT_UNR}/.rust-build-targets/run-foreign" \
  "${WORK_DIR}/unr.err"
assert_eq "unrecognised: the foreign file survives" "yes" \
  "$([[ -f "${ROOT_UNR}/.rust-build-targets/run-foreign/data" ]] && echo yes || echo no)"
assert_contains "symlinked: the symlinked entry is skipped" \
  "Rust cleanup: skipped unrecognised or symlinked output ${ROOT_UNR}/.rust-build-targets/run-link" \
  "${WORK_DIR}/unr.err"
assert_eq "symlinked: the file behind the symlink survives" "yes" \
  "$([[ -f "${OUTSIDE_UNR}/data" ]] && echo yes || echo no)"

echo ""
echo "=== sweep limit: 33 abandoned runs yield 32 reclaims and one deferral ==="
ROOT_LIM="$(new_root limit)"
LIM_ROOT="${ROOT_LIM}/.rust-build-targets"
mkdir -p "${LIM_ROOT}"
n=1
while [[ "${n}" -le 33 ]]; do
  run_dir="${LIM_ROOT}/$(printf 'run-%02d' "${n}")"
  mkdir -p "${run_dir}"
  printf '%s\n' neat-ai-cargo-build-v1 >"${run_dir}/owner"
  : >"${run_dir}/lock"
  dd if=/dev/zero of="${run_dir}/content" bs=1024 count=1 2>/dev/null
  n=$((n + 1))
done
rc=0
# shellcheck disable=SC1090
(source "${HELPER}"; cargo_build_cleanup_sweep "${ROOT_LIM}") \
  >"${WORK_DIR}/limit.out" 2>"${WORK_DIR}/limit.err" || rc=$?
assert_eq "sweep limit: one sweep exits 0" "0" "${rc}"
assert_eq "sweep limit: exactly 32 runs are reclaimed" "32" \
  "$(grep -c 'Rust cleanup: reclaimed' "${WORK_DIR}/limit.err" || true)"
assert_contains "sweep limit: the deferral is logged" \
  "Rust cleanup: sweep limit reached; remaining outputs deferred" "${WORK_DIR}/limit.err"
assert_eq "sweep limit: exactly one abandoned run remains" "1" \
  "$(count_runs "${ROOT_LIM}")"
assert_eq "sweep limit: the 33rd run is the one deferred" "present" \
  "$(path_state "${LIM_ROOT}/run-33")"

echo ""
echo "=== usage: fewer than three arguments, or no -- separator, exits 2 ==="
ROOT_USE="$(new_root usage)"
rc=0
run_wrapper "${ROOT_USE}" >"${WORK_DIR}/usage1.out" 2>"${WORK_DIR}/usage1.err" || rc=$?
assert_eq "usage: a root alone exits 2" "2" "${rc}"
assert_contains "usage: the usage line is printed" \
  "usage: cargo-build-cleanup.sh ROOT -- COMMAND" "${WORK_DIR}/usage1.err"
rc=0
run_wrapper "${ROOT_USE}" -- >"${WORK_DIR}/usage2.out" 2>"${WORK_DIR}/usage2.err" || rc=$?
assert_eq "usage: a root and -- with no command exits 2" "2" "${rc}"
rc=0
run_wrapper "${ROOT_USE}" x true >"${WORK_DIR}/usage3.out" 2>"${WORK_DIR}/usage3.err" || rc=$?
assert_eq "usage: a missing -- separator exits 2" "2" "${rc}"
assert_eq "usage: no scratch output is created" "0" \
  "$(count_runs "${ROOT_USE}")"

echo ""
echo "=== summary: ${PASSED} passed, ${FAILED} failed ==="
[[ "${FAILED}" -eq 0 ]]
