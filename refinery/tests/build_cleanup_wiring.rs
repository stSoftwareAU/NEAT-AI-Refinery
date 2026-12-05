//! Wiring gate for the owned Cargo build helper (Issue #92).
//!
//! `scripts/cargo-build-cleanup.sh` reclaims a run's build output only when
//! each Cargo entry point re-runs itself through it. An entry point that drops
//! the re-exec builds into the checkout and leaves its output behind, and a
//! bench or soak that does not export the binary path builds the release
//! binary somewhere the run never looks. These tests read the committed
//! scripts and fail the build the moment either property goes missing.

use std::fs;
use std::path::{Path, PathBuf};

/// The entry points that build with Cargo, so each must re-run through the helper.
const ENTRY_POINTS: [&str; 4] = ["quality.sh", "bench/run.sh", "soak/run.sh", "parity/run.sh"];

/// The line that hands the release binary path to the examples. It must read
/// the helper's target directory, not the checkout's `target/`.
const BINARY_EXPORT: &str = "export NEAT_AI_REFINERY_BINARY_PATH=\"${NEAT_AI_REFINERY_BINARY_PATH:-$CARGO_TARGET_DIR/release/neat_ai_refinery}\"";

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("the crate directory has a parent")
        .to_path_buf()
}

fn read(relative: &str) -> String {
    let path = repo_root().join(relative);
    fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()))
}

/// Whether `script` re-runs itself through the cleanup helper: an `if` guard
/// on NEAT_CARGO_CLEANUP_ROOT, and an `exec bash` line invoking the helper.
fn reexecs_through_cleanup_helper(script: &str) -> bool {
    let guarded = script.lines().any(|line| {
        line.trim_start()
            .starts_with("if [[ \"${NEAT_CARGO_CLEANUP_ROOT:-}\" != ")
    });
    let execs = script.lines().any(|line| {
        let line = line.trim_start();
        line.starts_with("exec bash ") && line.contains("scripts/cargo-build-cleanup.sh")
    });
    guarded && execs
}

/// Whether `script` exports the release binary path from `CARGO_TARGET_DIR`.
fn exports_binary_path_from_target_dir(script: &str) -> bool {
    script.lines().any(|line| line.trim() == BINARY_EXPORT)
}

/// Whether `script` runs the owned-build helper's contract test.
fn runs_cleanup_contract(script: &str) -> bool {
    script
        .lines()
        .any(|line| line.trim() == "./scripts/test-cargo-build-cleanup.sh")
}

#[test]
fn every_entry_point_reexecs_through_the_cleanup_helper() {
    for entry in ENTRY_POINTS {
        assert!(
            reexecs_through_cleanup_helper(&read(entry)),
            "{entry} must re-run itself through scripts/cargo-build-cleanup.sh behind a \
             NEAT_CARGO_CLEANUP_ROOT guard, or its Cargo output is never reclaimed"
        );
    }
}

#[test]
fn the_reexec_check_fails_when_the_exec_line_is_gone() {
    let script: String = read("bench/run.sh")
        .lines()
        .filter(|line| !line.trim_start().starts_with("exec bash "))
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        !reexecs_through_cleanup_helper(&script),
        "a script without its `exec bash` line must not pass the re-exec check"
    );
}

#[test]
fn bench_and_soak_export_the_binary_path_from_the_cargo_target_dir() {
    for entry in ["bench/run.sh", "soak/run.sh"] {
        assert!(
            exports_binary_path_from_target_dir(&read(entry)),
            "{entry} must export NEAT_AI_REFINERY_BINARY_PATH from CARGO_TARGET_DIR, or the \
             examples look for the binary under the checkout's target/"
        );
    }
}

#[test]
fn the_binary_export_check_fails_without_the_export() {
    let script: String = read("soak/run.sh")
        .lines()
        .filter(|line| !line.contains("NEAT_AI_REFINERY_BINARY_PATH"))
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        !exports_binary_path_from_target_dir(&script),
        "a script without the binary-path export must not pass the export check"
    );
}

#[test]
fn quality_runs_the_cleanup_helper_contract() {
    assert!(
        runs_cleanup_contract(&read("quality.sh")),
        "quality.sh must run ./scripts/test-cargo-build-cleanup.sh"
    );
}

#[test]
fn the_contract_check_fails_without_the_step() {
    let script: String = read("quality.sh")
        .lines()
        .filter(|line| line.trim() != "./scripts/test-cargo-build-cleanup.sh")
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        !runs_cleanup_contract(&script),
        "a quality.sh without the helper contract step must not pass the check"
    );
}
