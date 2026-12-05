# Reclaim owned Rust build artefacts through the canonical cleanup helper

## Summary

Refinery's Cargo build paths now go through NEAT-AI-core's canonical owned-build
helper.

- `scripts/runlib.sh` is re-synced byte-for-byte from NEAT-AI-core `Develop`
  (dcb1b96, core #914).
- `scripts/cargo-build-cleanup.sh` is added from the same commit; the new
  `runlib.sh` sources it.
- `quality.sh`, `bench/run.sh`, `soak/run.sh` and `parity/run.sh` re-exec
  themselves through the helper.

A default build now lands in a locked, owner-marked
`.rust-build-targets/run-*/target`. That directory is reclaimed after success,
failure or interruption. A later run sweeps abandoned runs, including the
already-installed fast path. Caller-provided and shared targets are kept, and
each outcome is logged.

CI `family-sync` now syncs both files. Before this change, the next family-sync
refresh would have pulled a `runlib.sh` that sources a helper this repository
did not have, which would have broken every install. Closes #92.

## Spec

### Intent and Rationale

- The issue asks for reuse of the current helper. Core #914 already ships it,
  and this repository's copy contract ("copied byte-for-byte, never edited
  downstream") rules out a local variant. So the change re-copies both canonical
  files and wires the local entry points to them.
- Every entry point that runs Cargo on a host was audited:
  - `runlib.sh` is the production install path.
  - `quality.sh` is the gate every worker task runs.
  - `bench/run.sh`, `soak/run.sh` and `parity/run.sh` are direct
    `cargo build`/`run`/`test` paths.

  Each uses the helper's own re-exec pattern, the same one core's `quality.sh`
  uses.

### Essential Design Decisions

- Kept on purpose, per the helper: an unmarked legacy `target/`, any explicit
  `CARGO_TARGET_DIR`/`CARGO_BUILD_TARGET_DIR` (even inside the checkout), a
  Cargo-configured target outside the checkout, and a run whose lock is still
  held (an active build). Installed binaries, stamps, toolchains, training data
  and resume state are outside its reach. A `target/` left by an older install
  therefore stays until removed by hand once; the README says so.
- bench and soak export
  `NEAT_AI_REFINERY_BINARY_PATH=$CARGO_TARGET_DIR/release/neat_ai_refinery`
  unless the caller already set it. Without that, the examples' default
  `target/release/` path would miss the scratch build.
- `_corpus-runner.yml` sets `CARGO_TARGET_DIR` to the workspace `target/`. That
  makes the CI build caller-owned, so the `target/` cache that `rust-setup`
  restores keeps working rather than every corpus job building cold.
- `family-sync` treats both files as one set: fetch each with `curl --fail`,
  `cmp -s` each, commit both, and fail the run on any drift. `validation`
  requires both files. `family_gates.rs` makes each of these needles
  load-bearing, with a test that removing any one of them is reported.

### Undiscoverable Facts

- Intent revalidation: clear — reviewed Develop@07222f4c0a11 — since
  2026-12-05T07:00:32Z (issue opened) — 0 overlapping, 0 cited by an owner, 0
  delivered by this issue. Classification: **actionable**.
- The upstream helper landed in NEAT-AI-core 6eff108772 ("Clean owned Rust build
  artefacts across build and run entry points") and 321b056356. The copied blobs
  match core `Develop` exactly: `runlib.sh` 1b23844a0ba8 and
  `cargo-build-cleanup.sh` 50819d2acda7.
- On this worker, `./quality.sh` ran with a shared `CARGO_TARGET_DIR` under
  `/var/tmp/vibe-cargo-target/…`. The helper logged
  `Rust cleanup: preserving operator/shared target …` and kept it. This was a
  real run of the shared-target branch.

## Evidence

This is a backend, script and CI change; no UI files are touched.

```mermaid
flowchart TD
    A["runlib.sh / quality.sh / bench / soak / parity"] --> B["cargo-build-cleanup.sh init"]
    B --> S["sweep ≤32 abandoned .rust-build-targets/run-*"]
    B --> C{"CARGO_TARGET_DIR set, or Cargo target<br/>not the checkout's target/?"}
    C -- yes --> K["preserve it, log 'preserving operator/shared target'"]
    C -- no --> L["lock + owner-mark run-XXXX/target, export CARGO_TARGET_DIR"]
    L --> R["cargo build / test / run"]
    R -- "success, failure or signal" --> X["EXIT trap: du -sk, rm -rf owned run,<br/>log 'reclaimed N bytes'"]
    R -- "SIGKILL" --> Y["left behind, unlocked → next run's sweep reclaims it"]
```

- `scripts/test-runlib.sh` (57 passed). It runs the real `runlib.sh` with a
  `cargo` shim and checks these cases:
  - Fresh install: the scratch build is reclaimed and logged, and the legacy
    `target/` survives.
  - Failed build: the scratch build is reclaimed, and the previous binary and
    stamp are kept.
  - Explicit outside, explicit checkout-local and Cargo-configured shared
    targets are all preserved.
  - An already-installed run sweeps an abandoned run with zero cargo
    invocations. The abandoned run is produced by the real helper and then
    killed with `SIGKILL`.
- `scripts/test-cargo-build-cleanup.sh` (51 passed) covers the helper itself:
  - wrapper success and the reclaimed byte count;
  - the failure exit status propagating, with the output still reclaimed;
  - an interrupted run being swept by the next run;
  - an active (locked) run being skipped, then reclaimed once released;
  - caller and legacy targets preserved;
  - unrecognised and symlinked entries skipped;
  - the 32-run sweep limit;
  - usage errors.
- `refinery/tests/build_cleanup_wiring.rs` (5 passed) runs the real
  `bench/run.sh`, `soak/run.sh` and `parity/run.sh` in fixture repositories
  against `cargo` and `deno` shims. It checks:
  - the scratch target is used and then reclaimed;
  - a failure propagates (exit 3) and still reclaims;
  - `NEAT_AI_REFINERY_BINARY_PATH` points at the build;
  - a caller-owned target is preserved;
  - a legacy `target/` is untouched.

  All five failed against the base-branch scripts (07222f4) and pass at head.
- `refinery/tests/family_gates.rs` and `refinery/tests/corpus_runner.rs` extend
  the workflow validators for the two-file sync, the required file, the
  shell-checks step, executable bits and the corpus-runner `CARGO_TARGET_DIR`.
  Each has a negative test.

## Test Plan

- `./quality.sh < /dev/null` passed on the final code (rc=0, "All quality checks
  passed!"). It covers `bash -n`, shellcheck, both script contracts,
  markdownlint, actionlint, cargo-deny, fmt, clippy, `cargo test --workspace`
  and the doc build.
- Edited existing tests:
  - `scripts/test-runlib.sh`: "target/ is removed after a successful install"
    and "the removal names the path and the bytes freed" are replaced. The
    canonical `runlib.sh` (core #914) no longer deletes an unmarked `target/`,
    so that behaviour is obsolete. The replacements assert that the owned
    scratch build is reclaimed with its byte count, and that the legacy
    `target/` survives. "a failed build keeps target/" is now: the legacy
    `target/` survives and the scratch is reclaimed. The binary, stamp, stdout,
    already-installed, no-cargo and `--filter-platform` assertions are all kept.
  - `refinery/tests/family_gates.rs`:
    `family_sync_fetches_the_canonical_copy_and_fails_loud` became
    `family_sync_fetches_the_canonical_copies_and_fails_loud`, driven by
    `family_sync_gaps`. It still requires `curl --fail`, `cmp -s` and the core
    base URL, now for both files. The `git add` assertion now names both files,
    and the rebase assertion is unchanged.
- `.gitignore` and `.markdownlint-cli2.yaml` now ignore `.rust-build-targets/`,
  as they already did for `target/`, so a concurrent run's scratch output is
  never committed or linted. After that change, `markdownlint-cli2` over the
  whole repository reports 0 issues across 49 files.
- Twinned copies: `scripts/runlib.sh` and `scripts/cargo-build-cleanup.sh` are
  copies of core's files and are checked by blob hash. No other copy was found.

## Not done / remaining risk

- The scripts were not run under macOS bash 3.2. They are written to that
  constraint, and the `soak`/`benchmark` workflows exercise macOS in CI.
- A `target/` left by an older `runlib.sh` or `quality.sh` run is not deleted
  automatically. This is a deliberate upstream design choice, documented in the
  README.
- The CI `quality` job still runs cargo directly into the runner's cached
  `target/`. Runners are ephemeral, so this is out of the host-cleanup scope.
- `bench/run.sh`, `soak/run.sh` and `parity/run.sh` were exercised only through
  shims, not a real Deno or release build.
