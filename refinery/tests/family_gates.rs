//! Gates for the family version-increment and `runlib.sh` sync jobs (Issue #53).
//!
//! Both gates are configuration, and configuration is where this pair fails
//! silently. A dropped `paths:` entry leaves source changes shipping under an
//! unchanged crate version, so a fleet host keeps the stale binary it already
//! stamped; a `curl` that has lost `--fail` writes a 404 body over
//! `scripts/runlib.sh` and commits it as the canonical copy. Neither shows up
//! as a red job — they show up as a wrong artefact on a machine nobody is
//! watching. These tests read the committed workflows and fail the build the
//! moment either property goes missing.
//!
//! The sync job also carries `scripts/cargo-build-cleanup.sh`, the owned Cargo
//! build helper (Issue #92). The same gates hold it: both scripts are fetched
//! from NEAT-AI-core, compared byte-for-byte, committed together, required by
//! the validation job, contract-tested in shell-checks and committed executable.

use std::fs;
use std::path::{Path, PathBuf};

/// Every path whose change must force a version bump: the crate source, its
/// manifest, the workspace lockfile, and the three files that define the
/// gate itself.
const GATED_PATHS: [&str; 6] = [
    "refinery/src/**",
    "refinery/Cargo.toml",
    "Cargo.lock",
    "scripts/auto-version.sh",
    "scripts/changelog-release.sh",
    ".github/workflows/version-increment.yml",
];

/// The guard that must appear twice in the `version-increment` job block —
/// once for the commit step, once for the fork-report step — or one of the
/// two has lost its CHANGELOG.md check.
const CHANGELOG_DIFF_NEEDLE: &str =
    "git diff --quiet -- refinery/Cargo.toml Cargo.lock CHANGELOG.md";

/// The remaining needles the `version-increment` job block must carry so a
/// bump actually records and releases the CHANGELOG.md entry (Issue #80).
const CHANGELOG_RELEASE_NEEDLES: [&str; 5] = [
    "PR_NUMBER: ${{ github.event.pull_request.number }}",
    "if [ \"$HEAD_REF\" = \"chore/cargo-upgrade\" ]; then",
    "entry=\"Weekly Cargo dependency update (#${PR_NUMBER}).\"",
    "./scripts/changelog-release.sh CHANGELOG.md \"$manifest_version\" \"$(date -u +%Y-%m-%d)\" \"$entry\"",
    "git add refinery/Cargo.toml Cargo.lock CHANGELOG.md",
];

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("the crate directory has a parent")
        .to_path_buf()
}

fn workflow(name: &str) -> String {
    let path = repo_root().join(".github/workflows").join(name);
    fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()))
}

/// The body of the job named `job` in `yaml`, up to the next job at the same
/// indentation. Scoping the assertions to one job is the point: a `git rebase`
/// somewhere else in `ci.yml` must not stand in for the one this job needs.
fn job_block(yaml: &str, job: &str) -> String {
    let header = format!("  {job}:");
    let start = yaml
        .find(&header)
        .unwrap_or_else(|| panic!("no `{header}` job in the workflow"));
    let body = &yaml[start + header.len()..];

    let mut block = String::from(&header);
    for line in body.lines() {
        // A job header is exactly two spaces of indent followed by a name.
        let is_next_job = line.starts_with("  ")
            && !line.starts_with("   ")
            && line.trim_end().ends_with(':')
            && !line.trim_start().starts_with('#');
        if is_next_job {
            break;
        }
        block.push('\n');
        block.push_str(line);
    }
    block
}

#[test]
fn version_increment_gates_every_source_path() {
    let yaml = workflow("version-increment.yml");
    for path in GATED_PATHS {
        assert!(
            yaml.contains(&format!("- \"{path}\"")),
            "version-increment.yml does not gate `{path}` — a change there would ship under an \
             unchanged crate version"
        );
    }
}

#[test]
fn version_increment_runs_on_pull_requests_only() {
    let yaml = workflow("version-increment.yml");
    assert!(
        yaml.contains("  pull_request:"),
        "version-increment.yml must run on pull_request"
    );
    assert!(
        !yaml.contains("\n  push:"),
        "version-increment.yml must not run on push — the bump belongs on the PR branch"
    );
}

#[test]
fn version_increment_covers_milestone_branches() {
    let yaml = workflow("version-increment.yml");
    assert!(
        yaml.contains("      - Develop"),
        "version-increment.yml must cover PRs into Develop"
    );
    assert!(
        yaml.contains("      - \"milestone/**\""),
        "version-increment.yml must cover PRs into milestone/** — milestone sub-issue PRs never \
         touch Develop"
    );
}

/// The same-repo guard belongs on the push, not on the job: a fork PR cannot
/// receive a pushed commit, but the checks that need no write access — the
/// downgrade check, and the byte-for-byte comparison against core — must still
/// run for it. Guarding the whole job turned both into a skip, and `ci-required`
/// scores a skip as OK.
#[test]
fn only_the_push_is_guarded_to_this_repository() {
    let guard = "github.event.pull_request.head.repo.full_name == github.repository";

    let bump = job_block(&workflow("version-increment.yml"), "version-increment");
    let (bump_header, bump_steps) = bump
        .split_once("    steps:")
        .expect("the bump job declares steps");
    assert!(
        !bump_header.contains(guard),
        "the bump job must not be skipped wholesale on a fork — the downgrade check needs no \
         write access"
    );
    assert!(
        bump_steps.contains(&format!("        if: {guard}")),
        "the bump's push step must be guarded to this repository"
    );

    let sync = job_block(&workflow("ci.yml"), "family-sync");
    let (sync_header, sync_steps) = sync
        .split_once("    steps:")
        .expect("the family-sync job declares steps");
    assert!(
        !sync_header.contains(guard),
        "family-sync must not be skipped wholesale on a fork — the comparison needs no write access"
    );
    assert!(
        sync_steps.contains(guard),
        "family-sync's push step must be guarded to this repository"
    );
}

/// Drift is a failure even once it has been corrected. The refreshed copy is
/// pushed rather than gated — `shell-checks` ran against the bytes the PR
/// arrived with, and a commit pushed with the default token starts no run of
/// its own — so a green job here would report unlinted content as checked.
#[test]
fn family_sync_fails_the_run_when_the_copy_had_drifted() {
    let block = job_block(&workflow("ci.yml"), "family-sync");
    let (_, after_compare) = block
        .split_once("Fail the run when the copy had drifted")
        .expect("family-sync must carry a step that fails on drift");
    assert!(
        after_compare.contains("if: steps.compare.outputs.drifted == 'true'"),
        "the failing step must be conditioned on drift"
    );
    assert!(
        after_compare.contains("exit 1"),
        "the failing step must exit non-zero, or drift passes silently"
    );
}

/// The runner masks the secret, not its base64, so an encoded credential that
/// is never `::add-mask::`-ed survives any later echo or `set -x` in the log.
/// `base64 -w0` is GNU-only besides, and this repository runs macOS jobs.
#[test]
fn the_push_credential_is_masked_and_encoded_portably() {
    for (name, job) in [
        ("ci.yml", "family-sync"),
        ("version-increment.yml", "version-increment"),
    ] {
        let block = job_block(&workflow(name), job);
        assert!(
            block.contains("echo \"::add-mask::${credential}\""),
            "{name}:{job} must mask the encoded credential"
        );
        assert!(
            block.contains("base64 | tr -d"),
            "{name}:{job} must encode with `base64 | tr -d`"
        );
        // The comment above the command names `base64 -w0` to explain why it
        // is not used, so only executable lines are searched for it.
        let gnu_only = block
            .lines()
            .filter(|line| !line.trim_start().starts_with('#'))
            .any(|line| line.contains("base64 -w0"));
        assert!(
            !gnu_only,
            "{name}:{job} runs `base64 -w0`, which is GNU-only — this repository runs macOS jobs"
        );
    }
}

/// The bump rewrites `Cargo.lock` with awk and nothing downstream reads the
/// lockfile before the commit merges, so the workflow confirms the two agree.
#[test]
fn the_bump_verifies_the_lockfile_against_the_manifest() {
    let block = job_block(&workflow("version-increment.yml"), "version-increment");
    assert!(
        block.contains("if [ \"$manifest_version\" != \"$lock_version\" ]; then"),
        "the bump must compare the rewritten Cargo.lock against refinery/Cargo.toml"
    );
}

/// On a fork PR `origin` is the fork, whose copy of the base branch may be
/// stale or missing entirely — comparing against that is worse than not
/// comparing at all.
#[test]
fn the_base_version_is_read_from_this_repository() {
    let block = job_block(&workflow("version-increment.yml"), "version-increment");
    assert!(
        block.contains("git fetch --no-tags \"https://github.com/${GITHUB_REPOSITORY}.git\""),
        "the base branch must be fetched from this repository, not from the PR's origin"
    );
    assert!(
        block.contains("base/${BASE_REF}:refinery/Cargo.toml"),
        "the base manifest must be read from the ref fetched above"
    );
}

#[test]
fn version_increment_drives_the_bump_script_with_the_lockfile() {
    let block = job_block(&workflow("version-increment.yml"), "version-increment");
    assert!(
        block.contains("./scripts/auto-version.sh refinery/Cargo.toml \"$base\" Cargo.lock"),
        "the bump job must call auto-version.sh with the manifest, the base version and the \
         lockfile, so Cargo.lock does not drift from Cargo.toml"
    );
    assert!(
        block.contains("git rebase \"origin/${HEAD_REF}\""),
        "the bump job must rebase before pushing — family-sync pushes to the same branch"
    );
}

#[test]
fn every_checkout_in_the_family_workflows_refuses_to_persist_credentials() {
    for name in ["version-increment.yml", "ci.yml"] {
        let yaml = workflow(name);
        let checkouts = yaml.matches("uses: actions/checkout@").count();
        let refusals = yaml.matches("persist-credentials: false").count();
        assert_eq!(
            checkouts, refusals,
            "{name} has {checkouts} checkout(s) but {refusals} `persist-credentials: false` — a \
             persisted token is readable by every later step"
        );
    }
}

/// The needles the `family-sync` job block must carry so both canonical scripts
/// are fetched from NEAT-AI-core, fail loud, are compared byte-for-byte and are
/// committed together. `runlib.sh` and `cargo-build-cleanup.sh` (Issue #92) are
/// synced as one set, so a gap in either is a gap in the sync.
const FAMILY_SYNC_NEEDLES: [&str; 5] = [
    "CANONICAL_BASE: https://raw.githubusercontent.com/stSoftwareAU/NEAT-AI-core/Develop/scripts",
    "for name in runlib.sh cargo-build-cleanup.sh; do",
    "curl --fail",
    "cmp -s",
    "git add scripts/runlib.sh scripts/cargo-build-cleanup.sh",
];

/// The needles from `FAMILY_SYNC_NEEDLES` that `block` does not contain.
fn family_sync_gaps(block: &str) -> Vec<&'static str> {
    let mut gaps = Vec::new();
    for needle in FAMILY_SYNC_NEEDLES {
        if !block.contains(needle) {
            gaps.push(needle);
        }
    }
    gaps
}

#[test]
fn family_sync_fetches_the_canonical_copies_and_fails_loud() {
    let block = job_block(&workflow("ci.yml"), "family-sync");
    assert_eq!(family_sync_gaps(&block), Vec::<&str>::new());
}

#[test]
fn family_sync_gaps_catches_every_missing_needle() {
    let block = job_block(&workflow("ci.yml"), "family-sync");

    for needle in FAMILY_SYNC_NEEDLES {
        let broken = block.replace(needle, "");
        assert_eq!(
            family_sync_gaps(&broken),
            vec![needle],
            "removing `{needle}` must be reported as the only gap"
        );
    }
}

#[test]
fn family_sync_rebases_before_it_pushes_a_refresh() {
    let block = job_block(&workflow("ci.yml"), "family-sync");
    assert!(
        block.contains("git rebase \"origin/${HEAD_REF}\""),
        "family-sync must rebase before pushing — the version-increment workflow pushes to the \
         same branch"
    );
    assert!(
        block.contains("git add scripts/runlib.sh scripts/cargo-build-cleanup.sh"),
        "family-sync must commit only the two synced scripts"
    );
}

#[test]
fn family_sync_is_part_of_the_aggregated_merge_gate() {
    let yaml = workflow("ci.yml");
    assert!(
        yaml.contains("needs: [validation, quality, security, shell-checks, family-sync]"),
        "ci-required must wait on family-sync, or a failed fetch never blocks the merge"
    );
    let block = job_block(&yaml, "ci-required");
    assert!(
        block.contains("needs.family-sync.result"),
        "ci-required must read the family-sync result"
    );
    assert!(
        block.contains("check \"family-sync\""),
        "ci-required must check the family-sync result, not merely read it"
    );
}

#[test]
fn validation_requires_the_canonical_script_to_be_present() {
    let block = job_block(&workflow("ci.yml"), "validation");
    assert!(
        block.contains("\"scripts/runlib.sh\""),
        "the required-files list must name scripts/runlib.sh"
    );
    assert!(
        block.contains("\"scripts/cargo-build-cleanup.sh\""),
        "the required-files list must name scripts/cargo-build-cleanup.sh"
    );
}

#[test]
fn shell_checks_run_every_script_contract() {
    let block = job_block(&workflow("ci.yml"), "shell-checks");
    for script in [
        "./scripts/test-runlib.sh",
        "./scripts/test-auto-version.sh",
        "./scripts/test-changelog-release.sh",
        "./scripts/test-cargo-build-cleanup.sh",
    ] {
        assert!(
            block.contains(script),
            "the shell-checks job must run {script} — a copied script with no contract test is \
             linted but never exercised"
        );
    }
}

#[test]
fn the_family_scripts_are_committed_executable() {
    for script in [
        "scripts/runlib.sh",
        "scripts/cargo-build-cleanup.sh",
        "scripts/test-cargo-build-cleanup.sh",
        "scripts/auto-version.sh",
        "scripts/test-runlib.sh",
        "scripts/test-auto-version.sh",
        "scripts/changelog-release.sh",
        "scripts/test-changelog-release.sh",
    ] {
        let path = repo_root().join(script);
        let metadata = fs::metadata(&path)
            .unwrap_or_else(|error| panic!("cannot stat {}: {error}", path.display()));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert!(
                metadata.permissions().mode() & 0o111 != 0,
                "{script} is not executable — CI invokes it directly"
            );
        }
        #[cfg(not(unix))]
        assert!(metadata.is_file(), "{script} is missing");
    }
}

/// The needles that must appear in the `version-increment` job block for
/// CHANGELOG.md to actually be released on a bump (Issue #80). A bump that
/// leaves `[Unreleased]` unreleased makes the *next* bump mislabel those
/// entries under a later version — or drop a version from the history
/// entirely, since nothing ever records it as its own heading.
fn changelog_release_gaps(block: &str) -> Vec<&'static str> {
    let mut gaps = Vec::new();
    for needle in CHANGELOG_RELEASE_NEEDLES {
        if !block.contains(needle) {
            gaps.push(needle);
        }
    }
    // The commit step and the fork-report step each carry their own copy of
    // the guard, so a single occurrence means one of the two lost it.
    if block.matches(CHANGELOG_DIFF_NEEDLE).count() < 2 {
        gaps.push(CHANGELOG_DIFF_NEEDLE);
    }
    gaps
}

#[test]
fn version_increment_releases_the_changelog() {
    let block = job_block(&workflow("version-increment.yml"), "version-increment");
    assert_eq!(changelog_release_gaps(&block), Vec::<&str>::new());
}

#[test]
fn changelog_release_gaps_catches_every_missing_needle() {
    let block = job_block(&workflow("version-increment.yml"), "version-increment");

    for needle in CHANGELOG_RELEASE_NEEDLES {
        let broken = block.replace(needle, "");
        assert_eq!(
            changelog_release_gaps(&broken),
            vec![needle],
            "removing `{needle}` must be reported as the only gap"
        );
    }

    // Removing just one of the diff needle's two occurrences must still be
    // caught — the commit step and the fork-report step each need their own.
    let broken_once = block.replacen(CHANGELOG_DIFF_NEEDLE, "", 1);
    assert_eq!(
        changelog_release_gaps(&broken_once),
        vec![CHANGELOG_DIFF_NEEDLE],
        "removing one of the two diff-guard occurrences must still be reported"
    );
}

/// `cargo-upgrade.yml` opens its PR from `chore/cargo-upgrade`, and the bump
/// step matches that exact branch name to decide whether to record the
/// weekly entry. Renaming the branch there without updating the match would
/// silently stop the weekly entry from ever being written.
#[test]
fn cargo_upgrade_branch_matches_the_weekly_changelog_entry_guard() {
    let yaml = workflow("cargo-upgrade.yml");
    assert!(
        yaml.contains("branch: chore/cargo-upgrade"),
        "cargo-upgrade.yml must open its PR from chore/cargo-upgrade — the branch name the \
         version-increment job matches on to record the weekly changelog entry"
    );
}

#[test]
fn job_block_stops_at_the_next_job() {
    let yaml = concat!(
        "jobs:\n",
        "  first:\n",
        "    run: alpha\n",
        "  second:\n",
        "    run: beta\n",
    );
    let block = job_block(yaml, "first");
    assert!(block.contains("alpha"), "the named job's body is included");
    assert!(!block.contains("beta"), "the next job's body is excluded");
}
