#!/usr/bin/env bash
# Hermetic tests for the canonical scripts/runlib.sh (Issues #54, #53, #92).
#
# `scripts/runlib.sh` is copied byte-for-byte from NEAT-AI-core `Develop` and
# is never edited here, so this file asserts the contract that copy owes
# Refinery: install `neat_ai_refinery` under CARGO_HOME, stamp it with the
# crate semver, and build nothing when the stamp already matches. A build runs
# in a locked, owner-marked scratch directory under `.rust-build-targets/`,
# which is reclaimed on success, on failure and on exit. A legacy `target/`
# and any caller-owned target directory are preserved, never removed.
#
# No real compile ever happens. A `cargo` shim answers `metadata`, records
# every invocation, and fabricates a release binary in whichever build
# directory cargo would use — so "ran no cargo build" is read off the log
# rather than inferred.
#
# quality.sh runs this test inside the cleanup wrapper, which exports the
# target and root variables, so they are cleared here to keep every case
# starting from the same environment.
set -euo pipefail

unset CARGO_TARGET_DIR CARGO_BUILD_TARGET_DIR NEAT_CARGO_CLEANUP_ROOT

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
RUNLIB="${SCRIPT_DIR}/runlib.sh"
REPO_ROOT="$(cd "${SCRIPT_DIR}/.." && pwd)"
WORK_DIR="$(mktemp -d)"
# Resolved so the paths runlib logs compare equal to the paths built here.
WORK_DIR="$(cd "${WORK_DIR}" && pwd -P)"
trap 'rm -rf "${WORK_DIR}"' EXIT
REAL_PATH="${PATH}"
SHIM_DIR="${WORK_DIR}/shim"
CARGO_LOG="${WORK_DIR}/cargo.log"
# The shim writes the build directory it used here, so a test can find it.
BUILD_TARGET_FILE="${WORK_DIR}/build-target"

CRATE="neat-ai-refinery"
BIN_NAME="neat_ai_refinery"
VERSION="9.9.9"

PASSED=0
FAILED=0

if [[ ! -x "${RUNLIB}" ]]; then
  echo "FAIL: runlib not found or not executable: ${RUNLIB}" >&2
  exit 2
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

assert_matches() {
  local desc="$1" pattern="$2" file="$3"
  if grep -qE -- "${pattern}" "${file}"; then
    echo "  PASS: ${desc}"
    PASSED=$((PASSED + 1))
  else
    echo "  FAIL: ${desc}"
    echo "    /${pattern}/ not found in:"
    sed 's/^/      /' "${file}"
    FAILED=$((FAILED + 1))
  fi
}

# Escape a literal path so it can sit inside an extended regular expression.
ere_escape() {
  local text="$1" out="" i char
  for ((i = 0; i < ${#text}; i++)); do
    char="${text:i:1}"
    case "${char}" in
      '.' | '[' | ']' | '(' | ')' | '{' | '}' | '*' | '+' | '?' | '|' | '^' | '$' | "\\")
        out+="\\${char}" ;;
      *) out+="${char}" ;;
    esac
  done
  printf '%s' "${out}"
}

# The number of scratch run-* directories left under checkout $1.
count_runs() {
  local run count=0
  for run in "$1/.rust-build-targets"/run-*; do
    if [[ -e "${run}" || -L "${run}" ]]; then
      count=$((count + 1))
    fi
  done
  printf '%s' "${count}"
}

# The path recorded by the shim, or nothing when no build recorded one.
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

# A cargo shim that logs every invocation to $CARGO_LOG, answers `metadata`
# for the crate under $1, and fabricates <bin> in the build directory for
# `build`. That directory is $CARGO_TARGET_DIR when set, otherwise the
# metadata target, which SHIM_METADATA_TARGET_DIR overrides and defaults to
# <checkout>/target. The directory used is recorded in $BUILD_TARGET_FILE.
install_shims() {
  local checkout="$1"
  mkdir -p "${SHIM_DIR}"
  cat >"${SHIM_DIR}/cargo" <<EOF
#!/usr/bin/env bash
set -euo pipefail
printf '%s\n' "\$*" >>"${CARGO_LOG}"
if [[ "\${1:-}" == "metadata" ]]; then
  cat <<JSON
{
  "packages": [
    {
      "name": "${CRATE}",
      "version": "${VERSION}",
      "manifest_path": "${checkout}/refinery/Cargo.toml",
      "targets": [
        { "kind": ["lib"], "name": "${BIN_NAME}" },
        { "kind": ["bin"], "name": "${BIN_NAME}" }
      ]
    }
  ],
  "target_directory": "\${SHIM_METADATA_TARGET_DIR:-${checkout}/target}"
}
JSON
  exit 0
fi
if [[ "\${1:-}" == "build" ]]; then
  build_dir="\${CARGO_TARGET_DIR:-\${SHIM_METADATA_TARGET_DIR:-${checkout}/target}}"
  mkdir -p "\${build_dir}/release"
  printf 'fabricated binary\n' >"\${build_dir}/release/${BIN_NAME}"
  chmod +x "\${build_dir}/release/${BIN_NAME}"
  printf '%s\n' "\${build_dir}" >"${BUILD_TARGET_FILE}"
  exit 0
fi
echo "UNEXPECTED cargo: \$*" >&2
exit 99
EOF
  chmod +x "${SHIM_DIR}/cargo"
  # `-vV` names the host, which runlib passes to `cargo metadata
  # --filter-platform`; a rustc that names none is refused (Issue #70).
  # It reports the NEAT-AI family floor (NEAT-AI-core#747): runlib.sh never
  # builds below 1.99, so an older shim would send the gate to rustup.
  cat >"${SHIM_DIR}/rustc" <<'EOF'
#!/usr/bin/env bash
echo "rustc 1.99.0 (shim)"
if [[ "${1:-}" == "-vV" ]]; then
  echo "binary: rustc"
  echo "host: x86_64-unknown-linux-gnu"
  echo "release: 1.99.0"
fi
EOF
  chmod +x "${SHIM_DIR}/rustc"
}

# A checkout at $1 shaped like this repository: a one-member workspace whose
# member declares an explicit [[bin]] table, exactly as refinery/Cargo.toml
# does. Pass "auto" as $2 to omit that table.
make_checkout() {
  local checkout="$1" bin_table="${2:-explicit}"
  mkdir -p "${checkout}/refinery/src"
  cat >"${checkout}/Cargo.toml" <<'EOF'
[workspace]
members = ["refinery"]
resolver = "2"
EOF
  cat >"${checkout}/refinery/Cargo.toml" <<EOF
[package]
name = "${CRATE}"
version = "${VERSION}"
edition = "2021"

[lib]
name = "${BIN_NAME}"
path = "src/lib.rs"
EOF
  if [[ "${bin_table}" == "explicit" ]]; then
    cat >>"${checkout}/refinery/Cargo.toml" <<EOF

[[bin]]
name = "${BIN_NAME}"
path = "src/main.rs"
EOF
  fi
  printf 'fn main() {}\n' >"${checkout}/refinery/src/main.rs"
  printf '' >"${checkout}/refinery/src/lib.rs"
  mkdir -p "${checkout}/target/release"
  printf 'stale build output\n' >"${checkout}/target/release/marker"
}

# Run runlib from checkout $1 with CARGO_HOME $2, capturing stdout/stderr.
run_runlib() {
  local checkout="$1" cargo_home="$2" out_file="$3" err_file="$4" rc=0
  (
    cd "${checkout}"
    CARGO_HOME="${cargo_home}" PATH="${SHIM_DIR}:${REAL_PATH}" \
      bash "${RUNLIB}"
  ) >"${out_file}" 2>"${err_file}" || rc=$?
  printf '%s' "${rc}"
}

echo "=== fresh install: binary and stamp; build reclaimed; legacy target/ kept ==="
CHECKOUT="${WORK_DIR}/fresh"
CARGO_HOME_DIR="${WORK_DIR}/fresh-cargo"
make_checkout "${CHECKOUT}"
install_shims "${CHECKOUT}"
rm -f "${BUILD_TARGET_FILE}"
: >"${CARGO_LOG}"
RC="$(run_runlib "${CHECKOUT}" "${CARGO_HOME_DIR}" "${WORK_DIR}/fresh.out" "${WORK_DIR}/fresh.err")"
BUILD_DIR="$(read_record "${BUILD_TARGET_FILE}")"
assert_eq "fresh install exits 0" "0" "${RC}"
assert_eq "stdout is the installed binary path" \
  "${CARGO_HOME_DIR}/bin/${BIN_NAME}" "$(cat "${WORK_DIR}/fresh.out")"
assert_eq "the binary is installed and executable" "yes" \
  "$([[ -x "${CARGO_HOME_DIR}/bin/${BIN_NAME}" ]] && echo yes || echo no)"
assert_eq "the stamp carries the crate version" "${VERSION}" \
  "$(cat "${CARGO_HOME_DIR}/bin/.${CRATE}.version" 2>/dev/null || echo missing)"
assert_eq "the legacy target/ survives a successful install" "yes" \
  "$([[ -f "${CHECKOUT}/target/release/marker" ]] && echo yes || echo no)"
assert_eq "the build ran in a scratch run dir under the checkout" "yes" \
  "$([[ "${BUILD_DIR}" == "${CHECKOUT}/.rust-build-targets/run-"*"/target" ]] && echo yes || echo no)"
assert_eq "the scratch build dir is gone afterwards" "gone" \
  "$(path_state "${BUILD_DIR}")"
assert_eq "no run-* scratch dir remains" "0" \
  "$(count_runs "${CHECKOUT}")"
assert_matches "the reclaim names the scratch run and the bytes freed" \
  "Rust cleanup: reclaimed [0-9]+ bytes from $(ere_escape "${CHECKOUT}/.rust-build-targets/run-")" \
  "${WORK_DIR}/fresh.err"
assert_eq "cargo build ran exactly once" "1" \
  "$(grep -c '^build ' "${CARGO_LOG}" || true)"
assert_eq "the dependency graph is filtered to the rustc host" "1" \
  "$(grep -c -- '^metadata .*--filter-platform x86_64-unknown-linux-gnu' "${CARGO_LOG}" || true)"

echo ""
echo "=== second run at the same version: already installed, no build ==="
make_checkout "${CHECKOUT}"
: >"${CARGO_LOG}"
RC="$(run_runlib "${CHECKOUT}" "${CARGO_HOME_DIR}" "${WORK_DIR}/again.out" "${WORK_DIR}/again.err")"
assert_eq "second run exits 0" "0" "${RC}"
assert_eq "second run prints the installed path" \
  "${CARGO_HOME_DIR}/bin/${BIN_NAME}" "$(cat "${WORK_DIR}/again.out")"
assert_contains "second run names the installed version" \
  "[${CRATE}] already installed v${VERSION}" "${WORK_DIR}/again.err"
assert_eq "second run runs no cargo build" "0" \
  "$(grep -c '^build ' "${CARGO_LOG}" || true)"

echo ""
echo "=== an explicit [[bin]] table naming the crate costs no cargo call ==="
# refinery/Cargo.toml carries an explicit [[bin]] table to name the binary
# neat_ai_refinery rather than neat-ai-refinery. The canonical fast path reads
# a table that names the crate as unambiguous, so the skip runs no cargo
# command at all — not even `cargo metadata` (Issue #70).
assert_eq "the explicit [[bin]] shape skips without cargo metadata" "0" \
  "$(grep -c '^metadata ' "${CARGO_LOG}" || true)"
assert_eq "the explicit [[bin]] shape runs no cargo command at all" "0" \
  "$(wc -l <"${CARGO_LOG}" | tr -d ' ')"

CHECKOUT_AUTO="${WORK_DIR}/auto"
make_checkout "${CHECKOUT_AUTO}" auto
: >"${CARGO_LOG}"
RC="$(run_runlib "${CHECKOUT_AUTO}" "${CARGO_HOME_DIR}" "${WORK_DIR}/auto.out" "${WORK_DIR}/auto.err")"
assert_eq "the auto-discovered shape exits 0" "0" "${RC}"
assert_contains "the auto-discovered shape reports already installed" \
  "[${CRATE}] already installed v${VERSION}" "${WORK_DIR}/auto.err"
assert_eq "the auto-discovered shape runs no cargo command at all" "0" \
  "$(wc -l <"${CARGO_LOG}" | tr -d ' ')"

echo ""
echo "=== a deleted stamp forces a rebuild ==="
rm -f "${CARGO_HOME_DIR}/bin/.${CRATE}.version"
make_checkout "${CHECKOUT}"
: >"${CARGO_LOG}"
RC="$(run_runlib "${CHECKOUT}" "${CARGO_HOME_DIR}" "${WORK_DIR}/restamp.out" "${WORK_DIR}/restamp.err")"
assert_eq "the rebuild exits 0" "0" "${RC}"
assert_eq "the rebuild ran cargo build" "1" \
  "$(grep -c '^build ' "${CARGO_LOG}" || true)"
assert_eq "the stamp is written again" "${VERSION}" \
  "$(cat "${CARGO_HOME_DIR}/bin/.${CRATE}.version" 2>/dev/null || echo missing)"

echo ""
echo "=== a failed build keeps target/, the previous install, and reclaims its output ==="
CHECKOUT_FAIL="${WORK_DIR}/failing"
CARGO_HOME_FAIL="${WORK_DIR}/failing-cargo"
make_checkout "${CHECKOUT_FAIL}"
mkdir -p "${CARGO_HOME_FAIL}/bin"
printf 'previous binary\n' >"${CARGO_HOME_FAIL}/bin/${BIN_NAME}"
chmod +x "${CARGO_HOME_FAIL}/bin/${BIN_NAME}"
printf '0.0.1\n' >"${CARGO_HOME_FAIL}/bin/.${CRATE}.version"
cat >"${SHIM_DIR}/cargo" <<EOF
#!/usr/bin/env bash
set -euo pipefail
printf '%s\n' "\$*" >>"${CARGO_LOG}"
if [[ "\${1:-}" == "metadata" ]]; then
  cat <<'JSON'
{
  "packages": [
    {
      "name": "${CRATE}",
      "version": "${VERSION}",
      "manifest_path": "${CHECKOUT_FAIL}/refinery/Cargo.toml",
      "targets": [ { "kind": ["bin"], "name": "${BIN_NAME}" } ]
    }
  ],
  "target_directory": "${CHECKOUT_FAIL}/target"
}
JSON
  exit 0
fi
# A failing compile leaves partial output in the build directory it was given.
build_dir="\${CARGO_TARGET_DIR:-${CHECKOUT_FAIL}/target}"
mkdir -p "\${build_dir}"
dd if=/dev/zero of="\${build_dir}/partial.rlib" bs=65536 count=1 2>/dev/null
printf '%s\n' "\${build_dir}" >"${BUILD_TARGET_FILE}"
echo "compile error (shim)" >&2
exit 101
EOF
chmod +x "${SHIM_DIR}/cargo"
rm -f "${BUILD_TARGET_FILE}"
: >"${CARGO_LOG}"
RC="$(run_runlib "${CHECKOUT_FAIL}" "${CARGO_HOME_FAIL}" "${WORK_DIR}/fail.out" "${WORK_DIR}/fail.err")"
FAIL_BUILD_DIR="$(read_record "${BUILD_TARGET_FILE}")"
assert_eq "a failed build exits non-zero" "101" "${RC}"
assert_eq "a failed build keeps the legacy target/" "yes" \
  "$([[ -f "${CHECKOUT_FAIL}/target/release/marker" ]] && echo yes || echo no)"
assert_eq "a failed build wrote into a scratch run dir under the checkout" "yes" \
  "$([[ "${FAIL_BUILD_DIR}" == "${CHECKOUT_FAIL}/.rust-build-targets/run-"*"/target" ]] && echo yes || echo no)"
assert_eq "a failed build's scratch dir is gone" "gone" \
  "$(path_state "${FAIL_BUILD_DIR}")"
assert_eq "no run-* scratch dir remains after a failed build" "0" \
  "$(count_runs "${CHECKOUT_FAIL}")"
assert_matches "a failed build logs the reclaim of its partial output" \
  "Rust cleanup: reclaimed [0-9]+ bytes from $(ere_escape "${CHECKOUT_FAIL}/.rust-build-targets/run-")" \
  "${WORK_DIR}/fail.err"
assert_eq "a failed build leaves the previous binary in place" "previous binary" \
  "$(cat "${CARGO_HOME_FAIL}/bin/${BIN_NAME}")"
assert_eq "a failed build leaves the previous stamp in place" "0.0.1" \
  "$(cat "${CARGO_HOME_FAIL}/bin/.${CRATE}.version")"

# Every case below needs the success shim again.
echo ""
echo "=== an explicit CARGO_TARGET_DIR outside the checkout is caller-owned ==="
CHECKOUT_EXT="${WORK_DIR}/external"
CARGO_HOME_EXT="${WORK_DIR}/external-cargo"
EXT_TARGET="${WORK_DIR}/operator-target"
make_checkout "${CHECKOUT_EXT}"
install_shims "${CHECKOUT_EXT}"
mkdir -p "${EXT_TARGET}"
printf 'keep\n' >"${EXT_TARGET}/keepme"
rm -f "${BUILD_TARGET_FILE}"
: >"${CARGO_LOG}"
export CARGO_TARGET_DIR="${EXT_TARGET}"
RC="$(run_runlib "${CHECKOUT_EXT}" "${CARGO_HOME_EXT}" "${WORK_DIR}/ext.out" "${WORK_DIR}/ext.err")"
unset CARGO_TARGET_DIR
assert_eq "the external target install exits 0" "0" "${RC}"
assert_eq "the external target install is executable" "yes" \
  "$([[ -x "${CARGO_HOME_EXT}/bin/${BIN_NAME}" ]] && echo yes || echo no)"
assert_eq "the external target build ran in the caller's directory" "${EXT_TARGET}" \
  "$(read_record "${BUILD_TARGET_FILE}")"
assert_eq "the caller's keepme file survives" "yes" \
  "$([[ -f "${EXT_TARGET}/keepme" ]] && echo yes || echo no)"
assert_contains "the external target is logged as preserved" \
  "Rust cleanup: preserving operator/shared target ${EXT_TARGET}" "${WORK_DIR}/ext.err"
assert_eq "the external target creates no scratch run dir" "0" \
  "$(count_runs "${CHECKOUT_EXT}")"

echo ""
echo "=== an explicit CARGO_TARGET_DIR at the checkout's own target/ is caller-owned ==="
CHECKOUT_SELF="${WORK_DIR}/self-target"
CARGO_HOME_SELF="${WORK_DIR}/self-target-cargo"
make_checkout "${CHECKOUT_SELF}"
install_shims "${CHECKOUT_SELF}"
rm -f "${BUILD_TARGET_FILE}"
: >"${CARGO_LOG}"
export CARGO_TARGET_DIR="${CHECKOUT_SELF}/target"
RC="$(run_runlib "${CHECKOUT_SELF}" "${CARGO_HOME_SELF}" "${WORK_DIR}/self.out" "${WORK_DIR}/self.err")"
unset CARGO_TARGET_DIR
assert_eq "the self-target install exits 0" "0" "${RC}"
assert_eq "the self-target build ran in the caller's target/" "${CHECKOUT_SELF}/target" \
  "$(read_record "${BUILD_TARGET_FILE}")"
assert_eq "the self-target legacy marker survives" "yes" \
  "$([[ -f "${CHECKOUT_SELF}/target/release/marker" ]] && echo yes || echo no)"
assert_contains "the self-target is logged as preserved" \
  "Rust cleanup: preserving operator/shared target ${CHECKOUT_SELF}/target" "${WORK_DIR}/self.err"
assert_eq "the self-target creates no scratch run dir" "0" \
  "$(count_runs "${CHECKOUT_SELF}")"

echo ""
echo "=== a cargo-configured target outside the checkout is preserved ==="
CHECKOUT_CFG="${WORK_DIR}/configured"
CARGO_HOME_CFG="${WORK_DIR}/configured-cargo"
CFG_TARGET="${WORK_DIR}/configured-target"
make_checkout "${CHECKOUT_CFG}"
install_shims "${CHECKOUT_CFG}"
mkdir -p "${CFG_TARGET}"
printf 'keep\n' >"${CFG_TARGET}/keepme"
rm -f "${BUILD_TARGET_FILE}"
: >"${CARGO_LOG}"
export SHIM_METADATA_TARGET_DIR="${CFG_TARGET}"
RC="$(run_runlib "${CHECKOUT_CFG}" "${CARGO_HOME_CFG}" "${WORK_DIR}/cfg.out" "${WORK_DIR}/cfg.err")"
unset SHIM_METADATA_TARGET_DIR
assert_eq "the configured target install exits 0" "0" "${RC}"
assert_eq "the configured target build ran in the metadata target" "${CFG_TARGET}" \
  "$(read_record "${BUILD_TARGET_FILE}")"
assert_eq "the configured target keepme survives" "yes" \
  "$([[ -f "${CFG_TARGET}/keepme" ]] && echo yes || echo no)"
assert_contains "the configured target is logged as preserved" \
  "Rust cleanup: preserving operator/shared target ${CFG_TARGET}" "${WORK_DIR}/cfg.err"
assert_eq "the configured target creates no scratch run dir" "0" \
  "$(count_runs "${CHECKOUT_CFG}")"

echo ""
echo "=== an already-installed run sweeps an abandoned scratch run ==="
CHECKOUT_SWEEP="${WORK_DIR}/sweep"
CARGO_HOME_SWEEP="${WORK_DIR}/sweep-cargo"
make_checkout "${CHECKOUT_SWEEP}"
install_shims "${CHECKOUT_SWEEP}"
: >"${CARGO_LOG}"
RC="$(run_runlib "${CHECKOUT_SWEEP}" "${CARGO_HOME_SWEEP}" "${WORK_DIR}/seed.out" "${WORK_DIR}/seed.err")"
assert_eq "the install that seeds the sweep exits 0" "0" "${RC}"

# An abandoned run, made by the real helper: SIGKILL means no EXIT trap runs
# and the scratch output is left behind, exactly as an interrupted build does.
ABANDON_RECORD="${WORK_DIR}/abandoned-target"
ABANDON_RC=0
# shellcheck disable=SC2016
bash -c 'source "$1"; cargo_build_cleanup_init "$2" "$2/target"; mkdir -p "$CARGO_TARGET_DIR"; echo "$CARGO_TARGET_DIR" > "$3"; echo partial > "$CARGO_TARGET_DIR/partial"; kill -KILL $$' \
  _ "${SCRIPT_DIR}/cargo-build-cleanup.sh" "${CHECKOUT_SWEEP}" "${ABANDON_RECORD}" \
  >"${WORK_DIR}/abandon.out" 2>"${WORK_DIR}/abandon.err" || ABANDON_RC=$?
ABANDONED_TARGET="$(read_record "${ABANDON_RECORD}")"
ABANDONED_RUN="${ABANDONED_TARGET%/target}"
assert_eq "the abandoned run was killed with SIGKILL" "137" "${ABANDON_RC}"
assert_eq "the abandoned run left its partial output behind" "yes" \
  "$([[ -f "${ABANDONED_TARGET}/partial" ]] && echo yes || echo no)"

: >"${CARGO_LOG}"
RC="$(run_runlib "${CHECKOUT_SWEEP}" "${CARGO_HOME_SWEEP}" "${WORK_DIR}/sweep.out" "${WORK_DIR}/sweep.err")"
assert_eq "the already-installed run exits 0" "0" "${RC}"
assert_contains "the already-installed run names the installed version" \
  "[${CRATE}] already installed v${VERSION}" "${WORK_DIR}/sweep.err"
assert_eq "the abandoned run is gone" "gone" \
  "$(path_state "${ABANDONED_RUN}")"
assert_matches "the sweep logs the reclaim of the abandoned run" \
  "Rust cleanup: reclaimed [0-9]+ bytes from $(ere_escape "${ABANDONED_RUN}")" \
  "${WORK_DIR}/sweep.err"
assert_eq "the already-installed sweep runs no cargo command at all" "0" \
  "$(wc -l <"${CARGO_LOG}" | tr -d ' ')"

echo ""
echo "=== this repository's own manifest is the shape under test ==="
assert_eq "the workspace names exactly one member" "1" \
  "$(grep -c '^members = \["refinery"\]$' "${REPO_ROOT}/Cargo.toml" || true)"
assert_eq "the crate installs as ${BIN_NAME}" "1" \
  "$(grep -c "^name = \"${CRATE}\"$" "${REPO_ROOT}/refinery/Cargo.toml" || true)"

echo ""
echo "=== summary: ${PASSED} passed, ${FAILED} failed ==="
[[ "${FAILED}" -eq 0 ]]
