# Pin Deno 2.9.9 in CI from `.deno-version`

## Summary

Before: the shared corpus runner (`.github/workflows/_corpus-runner.yml`, called by `benchmark.yml`, `parity.yml` and `soak.yml`) asked `denoland/setup-deno` for `deno-version: v2.x`, so the corpus gates installed whatever the newest Deno 2.x was on the day they ran.

After: they install exactly Deno 2.9.9, read from `.deno-version` at the repo root, the same file hosts will read. Moving to a new Deno is a one-line change to that file. This is phase 0 ("freeze") of the Deno migration.

How: added `.deno-version` (`2.9.9`) and replaced `deno-version: v2.x` with `deno-version-file: .deno-version` in the runner's only setup-deno step. The action's SHA pin and its `# v2.0.5` comment are unchanged. The runner's own `actions/checkout` step (default repository and path, so this repo at the workspace root) runs before setup-deno, so `.deno-version` is in the checked-out tree where the action looks for it. `.gitignore` does not ignore dotfiles, so no exception was needed. No version bump: `version-increment.yml` runs only on `refinery/src/**`, `refinery/Cargo.toml`, `Cargo.lock` and its own scripts, and this PR touches none of them. There is no issue for this change, so nothing is closed.

## Evidence

```mermaid
flowchart LR
    C[benchmark / parity / soak] --> R[_corpus-runner.yml]
    R --> K[actions/checkout] --> D[setup-deno deno-version-file]
    F[.deno-version 2.9.9] --> D
    F --> H[hosts]
```

## Test Plan

Tests first, in `refinery/tests/corpus_runner.rs` (the drift gate that already holds the runner):

- **Added** `every_deno_install_reads_the_pinned_version_file`: every `denoland/setup-deno` step in `.github/workflows/` and `.github/actions/*/` sets `deno-version-file: .deno-version` and none sets `deno-version`.
- **Added** `the_deno_version_file_pins_one_exact_2_9_release`: `.deno-version` holds exactly one `2.9.x` version and a newline.
- **Added** `the_runner_checks_out_the_repo_before_installing_deno`: the runner's checkout comes before setup-deno, since the action reads the file from the workspace.
- `workflow()` now reuses the new `repo_root()` helper. No test was removed or changed.

The first two failed before the change (runner still on `v2.x`, file missing) and pass after it; the third passed throughout as a guard. `cargo test --workspace --all-features -- --test-threads=2` passes with no failures, `cargo clippy --workspace --all-targets --all-features -- -D warnings -D clippy::filter_next -D clippy::collapsible_if` and `cargo fmt --all -- --check` are clean.

🤖 Generated with [Claude Code](https://claude.com/claude-code)
