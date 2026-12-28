#![cfg(unix)]
//! Behavioural gate for the owned Cargo build lifecycle (Issue #92).
//!
//! The bench, soak and parity entry points re-run through
//! `scripts/cargo-build-cleanup.sh`, so each run builds into a scratch
//! `target/` that is reclaimed when the run ends. Without that, every
//! benchmark or soak leaves gigabytes of Cargo output in the checkout. Three
//! properties are protected here:
//!
//! - each entry point builds and tests into scratch, reclaims it on exit, and
//!   still reclaims it, with its exit status intact, when the run fails;
//! - the release binary path handed to the examples follows that scratch
//!   target, so a run measures the binary it has just built;
//! - a caller-owned `CARGO_TARGET_DIR`, and a legacy `target/` in the checkout,
//!   are never deleted.
//!
//! Each case copies the real scripts into a fixture repository under a temp
//! directory and runs them with `cargo` and `deno` shims first on `PATH`, so
//! the test never touches the real checkout's build output or a real toolchain.
//!
//! The same fixture holds the entry points to their Deno requirement: the bench
//! and a soak without `--consumer` never run `deno`, and a `--consumer` soak
//! refuses to start without it.

// The shared helpers serve several test binaries; not every one uses all of them.
#[allow(dead_code)]
mod common;

use common::TempDir;
use std::fs;
use std::io::ErrorKind;
use std::os::unix::fs::{symlink, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

const BENCH: &str = "bench/run.sh";
const SOAK: &str = "soak/run.sh";
const PARITY: &str = "parity/run.sh";
const HELPER: &str = "scripts/cargo-build-cleanup.sh";
const SCRATCH_DIR: &str = ".rust-build-targets";
const NO_REFERENCE: [&str; 1] = ["--no-reference"];

/// Variables a fixture run must not inherit from the caller's build setup.
const CLEARED_ENV: [&str; 8] = [
    "CARGO_TARGET_DIR",
    "CARGO_BUILD_TARGET_DIR",
    "NEAT_CARGO_CLEANUP_ROOT",
    "NEAT_AI_REFINERY_BINARY_PATH",
    "RUSTUP_TOOLCHAIN",
    "SHIM_CARGO_EXIT",
    "BENCH_BASE_SHA",
    "SHIM_REPORT_COUNT",
];

/// Logs every invocation as one line: the arguments, then the two variables
/// the scripts set, `unset` when absent. `metadata` reports the fixture's
/// `target/`, `build` writes a release binary into `CARGO_TARGET_DIR`, and
/// `run`/`test` write the requested evidence report(s) and exit with
/// `SHIM_CARGO_EXIT`. Reports only exercise script discovery and forwarding;
/// the real benchmark JSON format is covered by benchmark_evidence.rs.
const CARGO_SHIM: &str = r#"#!/usr/bin/env bash
set -euo pipefail
printf '%s\tCARGO_TARGET_DIR=%s\tNEAT_AI_REFINERY_BINARY_PATH=%s\n' \
  "$*" "${CARGO_TARGET_DIR-unset}" "${NEAT_AI_REFINERY_BINARY_PATH-unset}" >> "$NEAT_TEST_LOG"
case "${1-}" in
  metadata)
    printf '{"target_directory":"%s/target"}\n' "$NEAT_TEST_FIXTURE"
    ;;
  build)
    mkdir -p "$CARGO_TARGET_DIR/release"
    dd if=/dev/zero of="$CARGO_TARGET_DIR/release/neat_ai_refinery" bs=1024 count=128 2>/dev/null
    ;;
  run|test)
    previous=""
    for arg in "$@"; do
      if [[ "$previous" == "--evidence" ]]; then
        mkdir -p "$arg"
        for ((i=0; i<${SHIM_REPORT_COUNT:-1}; i++)); do
          printf '{}\n' > "$arg/report-$i.json"
        done
      fi
      previous="$arg"
    done
    exit "${SHIM_CARGO_EXIT:-0}"
    ;;
esac
"#;

/// Answers the `--version` call and the `fmt`, `lint` and `check` calls of the
/// parity harness, and nothing else.
const DENO_SHIM: &str = r#"#!/usr/bin/env bash
set -euo pipefail
case "${1-}" in
  --version) echo "deno 0.0.0 (shim)" ;;
  fmt|lint|check) exit 0 ;;
  *) echo "deno shim: unexpected arguments: $*" >&2; exit 1 ;;
esac
"#;

const MANIFEST: &str = "[package]\nname = \"fixture\"\nversion = \"0.0.0\"\nedition = \"2021\"\n";

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("the crate directory has a parent")
        .to_path_buf()
}

/// Copies the real `relative` file from the checkout into `root`, keeping its mode.
fn copy_into(root: &Path, relative: &str) {
    let source = repo_root().join(relative);
    let destination = root.join(relative);
    fs::create_dir_all(
        destination
            .parent()
            .expect("a script path has a parent directory"),
    )
    .expect("create the fixture directory");
    fs::copy(&source, &destination)
        .unwrap_or_else(|error| panic!("copy {} into the fixture: {error}", source.display()));
}

fn install_shim(dir: &Path, name: &str, body: &str) {
    let path = dir.join(name);
    fs::write(&path, body).expect("write a shim");
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755))
        .expect("make the shim executable");
}

/// One logged `cargo` invocation.
#[derive(Debug)]
struct Invocation {
    args: String,
    target_dir: Option<String>,
    binary_path: Option<String>,
}

impl Invocation {
    fn parse(line: &str) -> Self {
        let mut fields = line.split('\t');
        Self {
            args: fields.next().unwrap_or_default().to_owned(),
            target_dir: logged_value(fields.next(), "CARGO_TARGET_DIR"),
            binary_path: logged_value(fields.next(), "NEAT_AI_REFINERY_BINARY_PATH"),
        }
    }

    fn subcommand(&self) -> &str {
        self.args.split_whitespace().next().unwrap_or_default()
    }
}

/// The value logged for `key`, or `None` when the variable was unset.
fn logged_value(field: Option<&str>, key: &str) -> Option<String> {
    let value = field?.strip_prefix(key)?.strip_prefix('=')?;
    (value != "unset").then(|| value.to_owned())
}

/// A fixture repository with the real helper and scripts, plus shims on `PATH`.
/// The temp directory is removed when the fixture drops, including on panic.
struct Fixture {
    _guard: TempDir,
    base: PathBuf,
    root: PathBuf,
    home: PathBuf,
    shim: PathBuf,
    log: PathBuf,
}

impl Fixture {
    fn new(label: &str, scripts: &[&str]) -> Self {
        let guard = TempDir::new(label);
        let base = fs::canonicalize(guard.path()).expect("canonicalise the temporary directory");
        let fixture = Self {
            _guard: guard,
            root: base.join("repo"),
            home: base.join("home"),
            shim: base.join("shim"),
            log: base.join("invocations.log"),
            base,
        };
        fs::create_dir_all(fixture.root.join("parity")).expect("create the parity directory");
        fs::create_dir_all(&fixture.home).expect("create an empty HOME");
        fs::create_dir_all(&fixture.shim).expect("create the shim directory");
        copy_into(&fixture.root, HELPER);
        for script in scripts {
            copy_into(&fixture.root, script);
        }
        fs::write(fixture.root.join("Cargo.toml"), MANIFEST).expect("write a minimal Cargo.toml");
        install_shim(&fixture.shim, "cargo", CARGO_SHIM);
        install_shim(&fixture.shim, "deno", DENO_SHIM);
        fixture
    }

    /// Runs `script` under `bash` in the fixture with the shims first on `PATH`,
    /// the outer cleanup and target variables removed, and stdin closed.
    fn run(&self, script: &str, args: &[&str], env: &[(&str, &str)]) -> Output {
        let path = format!(
            "{}:{}",
            self.shim.display(),
            std::env::var("PATH").unwrap_or_default()
        );
        let mut command = Command::new("bash");
        command
            .arg(self.root.join(script))
            .args(args)
            .current_dir(&self.root)
            .env("PATH", path)
            .env("HOME", &self.home)
            .env("NEAT_TEST_LOG", &self.log)
            .env("NEAT_TEST_FIXTURE", &self.root)
            .stdin(Stdio::null());
        for var in CLEARED_ENV {
            command.env_remove(var);
        }
        for (key, value) in env {
            command.env(key, value);
        }
        command
            .output()
            .unwrap_or_else(|error| panic!("cannot run bash {script}: {error}"))
    }

    fn invocations(&self) -> Vec<Invocation> {
        let text = fs::read_to_string(&self.log).unwrap_or_default();
        text.lines().map(Invocation::parse).collect()
    }

    /// Replaces the caller's `PATH` with the shims and a mirror of every tool
    /// on it except `deno`, so a host with Deno installed anywhere still runs
    /// the script without one.
    fn path_without_deno(&self) -> String {
        fs::remove_file(self.shim.join("deno")).expect("remove the deno shim");
        let tools = self.base.join("tools");
        fs::create_dir_all(&tools).expect("create the tool mirror");
        for dir in std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()) {
            let entries = match fs::read_dir(&dir) {
                Ok(entries) => entries,
                // A `PATH` may name directories this host does not have.
                Err(error) if error.kind() == ErrorKind::NotFound => continue,
                Err(error) => panic!("read {} on PATH: {error}", dir.display()),
            };
            for entry in entries {
                let entry = entry.expect("read an entry on PATH");
                if entry.file_name() == "deno" {
                    continue;
                }
                match symlink(entry.path(), tools.join(entry.file_name())) {
                    Ok(()) => {}
                    // The first directory on `PATH` wins, so a clash is skipped.
                    Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
                    Err(error) => panic!("mirror {}: {error}", entry.path().display()),
                }
            }
        }
        format!("{}:{}", self.shim.display(), tools.display())
    }

    /// The first logged `cargo <subcommand>` invocation.
    fn invocation(&self, subcommand: &str) -> Invocation {
        self.invocations()
            .into_iter()
            .find(|invocation| invocation.subcommand() == subcommand)
            .unwrap_or_else(|| {
                panic!(
                    "cargo {subcommand} was never invoked; the shim log says:\n{}",
                    fs::read_to_string(&self.log).unwrap_or_default()
                )
            })
    }

    /// Asserts that `target` is a scratch `<root>/.rust-build-targets/run-*/target`
    /// and that its run directory has been reclaimed.
    fn assert_scratch_reclaimed(&self, target: &str) {
        let target = Path::new(target);
        let run = target
            .parent()
            .expect("the scratch target has a run directory");
        let scratch_root = self.root.join(SCRATCH_DIR);
        let is_scratch = run.parent() == Some(scratch_root.as_path())
            && run
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with("run-"))
            && target.ends_with("target");
        assert!(
            is_scratch,
            "cargo must build into a scratch target at {}/run-*/target, but it used {}",
            scratch_root.display(),
            target.display()
        );
        assert!(
            !run.exists(),
            "the scratch run directory {} must be reclaimed when the run ends",
            run.display()
        );
    }
}

fn describe(output: &Output) -> String {
    format!(
        "exit {:?}\n--- stdout ---\n{}\n--- stderr ---\n{}",
        output.status.code(),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

/// Asserts that stderr reports a reclaim with a byte count.
fn assert_reclaim_logged(stderr: &str) {
    let logged = stderr
        .lines()
        .filter_map(|line| line.strip_prefix("Rust cleanup: reclaimed "))
        .any(|rest| rest.starts_with(|c: char| c.is_ascii_digit()));
    assert!(
        logged,
        "stderr must log `Rust cleanup: reclaimed <N> bytes from <run>` when the scratch is \
         reclaimed; stderr was:\n{stderr}"
    );
}

#[test]
fn bench_builds_and_runs_in_a_scratch_target_that_is_reclaimed() {
    let fixture = Fixture::new("bench-scratch", &[BENCH]);
    let output = fixture.run(BENCH, &NO_REFERENCE, &[]);
    assert!(
        output.status.success(),
        "bench/run.sh --no-reference must succeed; {}",
        describe(&output)
    );

    let build = fixture.invocation("build");
    let run = fixture.invocation("run");
    let target = build
        .target_dir
        .clone()
        .expect("cargo build must see a CARGO_TARGET_DIR from the helper");
    assert_eq!(
        run.target_dir.as_deref(),
        Some(target.as_str()),
        "cargo run must see the same CARGO_TARGET_DIR that cargo build used"
    );
    fixture.assert_scratch_reclaimed(&target);

    let expected_binary = format!("{target}/release/neat_ai_refinery");
    assert_eq!(
        run.binary_path.as_deref(),
        Some(expected_binary.as_str()),
        "the examples must be pointed at the binary the build wrote into the scratch target"
    );

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_reclaim_logged(&stderr);
    let banners = stdout
        .lines()
        .filter(|line| *line == "Refinery benchmark")
        .count();
    assert_eq!(
        banners, 1,
        "the banner must print once, not once before and once after the re-exec; stdout was:\n{stdout}"
    );
}

#[test]
fn bench_and_soak_run_without_deno_installed() {
    for (label, script) in [("bench-no-deno", BENCH), ("soak-no-deno", SOAK)] {
        let fixture = Fixture::new(label, &[script]);
        let path = fixture.path_without_deno();
        let output = fixture.run(script, &[], &[("PATH", path.as_str())]);
        assert!(
            output.status.success(),
            "{script} must succeed on a host without deno; {}",
            describe(&output)
        );
        fixture.invocation("run");
    }
}

#[test]
fn soak_consumer_preflight_reports_the_deno_it_found() {
    let fixture = Fixture::new("soak-consumer", &[SOAK]);
    let output = fixture.run(SOAK, &["--consumer"], &[]);
    assert!(
        output.status.success(),
        "soak/run.sh --consumer must succeed when deno is present; {}",
        describe(&output)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("deno 0.0.0 (shim)"),
        "the preflight must print the version it found; stdout was:\n{stdout}"
    );
}

#[test]
fn soak_consumer_check_without_deno_fails_before_building() {
    let fixture = Fixture::new("soak-consumer-no-deno", &[SOAK]);
    let path = fixture.path_without_deno();
    let output = fixture.run(SOAK, &["--consumer"], &[("PATH", path.as_str())]);
    assert_eq!(
        output.status.code(),
        Some(1),
        "soak/run.sh --consumer without deno must fail; {}",
        describe(&output)
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("deno is required"),
        "the failure must name deno; stderr was:\n{stderr}"
    );
    assert!(
        !fixture
            .invocations()
            .iter()
            .any(|call| matches!(call.subcommand(), "build" | "run")),
        "the soak must stop before cargo builds or runs anything"
    );
}

#[test]
fn soak_failure_still_reclaims_the_scratch_target() {
    let fixture = Fixture::new("soak-failure", &[SOAK]);
    let output = fixture.run(SOAK, &NO_REFERENCE, &[("SHIM_CARGO_EXIT", "3")]);
    assert_eq!(
        output.status.code(),
        Some(3),
        "a failing soak must propagate its exit status; {}",
        describe(&output)
    );

    let run = fixture.invocation("run");
    let target = run
        .target_dir
        .expect("cargo run must see a CARGO_TARGET_DIR from the helper");
    fixture.assert_scratch_reclaimed(&target);
    assert_reclaim_logged(&String::from_utf8_lossy(&output.stderr));
}

#[test]
fn parity_test_runs_in_a_scratch_target_that_is_reclaimed() {
    let fixture = Fixture::new("parity-scratch", &[PARITY]);
    let output = fixture.run(PARITY, &[], &[]);
    assert!(
        output.status.success(),
        "parity/run.sh must succeed; {}",
        describe(&output)
    );

    let test = fixture.invocation("test");
    let target = test
        .target_dir
        .expect("cargo test must see a CARGO_TARGET_DIR from the helper");
    fixture.assert_scratch_reclaimed(&target);
    assert_reclaim_logged(&String::from_utf8_lossy(&output.stderr));
}

#[test]
fn caller_owned_target_is_preserved_and_not_reclaimed() {
    let fixture = Fixture::new("shared-target", &[BENCH]);
    let shared = fixture.base.join("shared-target");
    fs::create_dir_all(&shared).expect("create the caller-owned target");
    fs::write(shared.join("keepme"), b"operator data").expect("seed the caller-owned target");
    let shared_str = shared.to_str().expect("the temporary path is UTF-8");

    let output = fixture.run(BENCH, &NO_REFERENCE, &[("CARGO_TARGET_DIR", shared_str)]);
    assert!(
        output.status.success(),
        "bench/run.sh with a caller-owned CARGO_TARGET_DIR must succeed; {}",
        describe(&output)
    );
    assert!(
        shared.join("keepme").is_file(),
        "the caller-owned target's contents must survive the run"
    );
    assert!(
        shared.join("release/neat_ai_refinery").is_file(),
        "the release binary must be built into the caller-owned target"
    );

    let run = fixture.invocation("run");
    let expected_binary = format!("{shared_str}/release/neat_ai_refinery");
    assert_eq!(
        run.binary_path.as_deref(),
        Some(expected_binary.as_str()),
        "the examples must be pointed at the caller-owned target's binary"
    );

    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("preserving operator/shared target"),
        "the helper must announce that it preserved the caller-owned target; stderr was:\n{stderr}"
    );

    // Absent or empty scratch root: no run directory was ever created.
    let scratch = fixture.root.join(SCRATCH_DIR);
    let leftover_runs = match fs::read_dir(&scratch) {
        Ok(entries) => entries
            .flatten()
            .filter(|entry| entry.file_name().to_string_lossy().starts_with("run-"))
            .count(),
        Err(_) => 0,
    };
    assert_eq!(
        leftover_runs, 0,
        "no scratch run directory may be created when the target is caller-owned"
    );
}

#[test]
fn legacy_checkout_target_is_left_alone() {
    let fixture = Fixture::new("legacy-target", &[BENCH]);
    let keep = fixture.root.join("target/keep");
    fs::create_dir_all(keep.parent().expect("keep has a parent")).expect("create legacy target");
    fs::write(&keep, b"legacy").expect("seed the legacy target");

    let output = fixture.run(BENCH, &NO_REFERENCE, &[]);
    assert!(
        output.status.success(),
        "bench/run.sh --no-reference must succeed; {}",
        describe(&output)
    );
    assert_eq!(
        fs::read(&keep).expect("the legacy target/keep file must survive the run"),
        b"legacy".to_vec(),
        "the legacy checkout target/ must not be modified by a run"
    );
}

#[test]
fn corpus_ci_uses_and_preserves_the_restored_workspace_target() {
    const RUNNER: &str = "scripts/run-corpus-ci.sh";
    let fixture = Fixture::new("corpus-cache", &[BENCH, RUNNER]);
    let cached = fixture.root.join("target");
    fs::create_dir_all(&cached).expect("create the restored Cargo cache");
    fs::write(cached.join("keep"), b"cached").expect("seed cache");
    let workspace = fixture.root.to_str().expect("UTF-8 fixture");
    for expected in ["0", "3"] {
        let output = fixture.run(
            RUNNER,
            &[],
            &[
                ("GITHUB_WORKSPACE", workspace),
                ("CORPUS_SCRIPT", "./bench/run.sh"),
                ("CORPUS_ARGS", "--no-reference"),
                ("EVIDENCE_NAME", ""),
                ("SHIM_CARGO_EXIT", expected),
            ],
        );
        assert_eq!(
            output.status.code(),
            Some(expected.parse().expect("exit code")),
            "{}",
            describe(&output)
        );
        assert_eq!(
            fs::read(cached.join("keep")).expect("cache survives"),
            b"cached"
        );
        assert!(cached.join("release/neat_ai_refinery").is_file());
        assert!(!fixture.root.join(SCRATCH_DIR).exists());
    }
    let calls = fixture.invocations();
    let builds: Vec<_> = calls
        .iter()
        .filter(|call| call.subcommand() == "build")
        .collect();
    assert_eq!(builds.len(), 2);
    for call in calls
        .iter()
        .filter(|call| matches!(call.subcommand(), "build" | "run"))
    {
        assert_eq!(call.target_dir.as_deref(), cached.to_str());
    }
}

#[test]
fn ci_baseline_passes_the_base_report_to_the_head_in_separate_targets() {
    let fixture = Fixture::new("ci-baseline", &[BENCH]);
    let sha = commit_fixture(&fixture);
    let output = fixture.run(BENCH, &["--ci-baseline"], &[("BENCH_BASE_SHA", &sha)]);
    assert!(output.status.success(), "{}", describe(&output));
    let runs: Vec<_> = fixture
        .invocations()
        .into_iter()
        .filter(|i| i.subcommand() == "run")
        .collect();
    assert_eq!(runs.len(), 2);
    assert!(
        runs[0].args.contains(" --no-reference --evidence "),
        "{runs:?}"
    );
    let evidence = runs[0].args.split(" --evidence ").nth(1).unwrap();
    assert!(
        runs[1]
            .args
            .ends_with(&format!(" --baseline {evidence}/report-0.json")),
        "{runs:?}"
    );
    assert_ne!(runs[0].target_dir, runs[1].target_dir);
    assert!(runs.iter().all(|run| run.target_dir.is_some()));
}

fn commit_fixture(fixture: &Fixture) -> String {
    for args in [
        vec!["init", "--quiet"],
        vec!["add", "Cargo.toml", BENCH, HELPER],
        vec![
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "commit",
            "--quiet",
            "-m",
            "Fixture",
        ],
        vec!["remote", "add", "origin", fixture.root.to_str().unwrap()],
    ] {
        let output = Command::new("git")
            .args(args)
            .current_dir(&fixture.root)
            .output()
            .unwrap();
        assert!(output.status.success(), "{}", describe(&output));
    }
    let output = Command::new("git")
        .args(["rev-parse", "HEAD"])
        .current_dir(&fixture.root)
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", describe(&output));
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

#[test]
fn ci_baseline_refuses_missing_or_short_base_before_measurement() {
    for (sha, message) in [
        (None, "benchmark base commit is required"),
        (Some("abcd"), "benchmark base must be a full commit SHA"),
    ] {
        let fixture = Fixture::new("ci-base-invalid", &[BENCH]);
        let env: Vec<_> = sha.map(|s| ("BENCH_BASE_SHA", s)).into_iter().collect();
        let output = fixture.run(BENCH, &["--ci-baseline"], &env);
        assert!(!output.status.success());
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(message),
            "{}",
            describe(&output)
        );
        assert!(!fixture
            .invocations()
            .iter()
            .any(|i| i.subcommand() == "run"));
    }
}

#[test]
fn ci_baseline_refuses_missing_or_multiple_reports_before_measuring_head() {
    for count in ["0", "2"] {
        let fixture = Fixture::new("ci-base-report", &[BENCH]);
        let sha = commit_fixture(&fixture);
        let output = fixture.run(
            BENCH,
            &["--ci-baseline"],
            &[("BENCH_BASE_SHA", &sha), ("SHIM_REPORT_COUNT", count)],
        );
        assert!(!output.status.success());
        assert!(
            String::from_utf8_lossy(&output.stderr)
                .contains("benchmark base must produce exactly one JSON report"),
            "{}",
            describe(&output)
        );
        assert_eq!(
            fixture
                .invocations()
                .iter()
                .filter(|i| i.subcommand() == "run")
                .count(),
            1
        );
    }
}
