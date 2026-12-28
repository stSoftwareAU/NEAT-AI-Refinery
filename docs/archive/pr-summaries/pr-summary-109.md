# Compare with the Deno sampler's stored results

## Summary

Closes #109.

The old Deno sampler was run one last time on the set inputs. Its results are
now stored in `parity/golden/`, and the parity tests, the benchmark and the soak
compare Refinery with them. `parity/grq_sampler.ts` is deleted.

- **Stored results:** `parity/golden/reference.json` lists 14 results. Eleven
  are stored whole. The three production-shape outputs (4.8 MB, 19.8 MB and 80.6
  MB) are stored as size and SHA-256 only.
- **Speed:** the last measured timings are stored and the old sampler is not
  timed again. `--min-speedup` is now a multiple of its stored records per
  second on the same OS and architecture.
- **CI regression gate:** base and head builds run on the same runner with five
  repeats and a 25% tolerance for throughput, peak RSS and output size. Stored
  Deno timings remain reported comparisons.

Deno is still needed for the `evolveDir` check. Removing it is #110.

## Spec

### Intent and Rationale

- Refinery is judged against fixed bytes instead of a second program that has to
  be kept running.
- Intent revalidation: the worker's record read "unverified … reviewed
  Develop@08a6e8c0e757 — since 2026-12-27T02:34:59Z". I checked by hand and
  found no commit since 2026-12-20 to the files the issue names. Classification:
  **actionable**.

### Essential Design Decisions

- `refinery/src/soak/reference.rs` owns the stored reference. The parity tests,
  `refinery/src/soak/run.rs` and `refinery/src/bench/run.rs` all load it there,
  and it checks source digests, record counts, file names, sizes and SHA-256.
- CI fetches the base tip explicitly and builds it in a temporary worktree and
  separate target directory. The base uses `--no-reference`; the head compares
  through `Comparison::of` with `--baseline` and `--tolerance 0.25`.
- The optional `--min-speedup` gate refuses a timing stored from another
  platform. The report gives no speedup for such a timing; CI uses the base/head
  comparison instead. Inputs with no stored result are an error unless
  `--no-reference` is given.
- The index must be a regular file of at most 1 MiB.
- Stored output names must be plain file names of regular files, so the index
  cannot lead a read out of `parity/golden/`.
- Reports already committed under `docs/evidence/` still load: the old shape is
  read, and `stored` is absent rather than required.

### Undiscoverable Facts

- `Math.random()` was seeded with `--seed=109`, so the recording can be
  repeated. Two runs gave identical files. For several shards the bytes also
  depend on the order the filesystem lists them in.
- The 4×10000 and 2×5000 CI timings come from `benchmark.yml` run 52166860453
  and `soak.yml` run 52166860423, whose artefacts expire.

## Evidence

Command-line and test change with no web interface, so there is no screenshot.

```mermaid
flowchart LR
    A["grq_sampler.ts at 08a6e8c<br/>run once, then deleted"] --> B["parity/golden/<br/>reference.json + .bin files"]
    B --> C["soak/reference.rs<br/>checks size and SHA-256"]
    C --> D[Parity tests]
    C --> E[Benchmark]
    C --> F[Soak]
```

`docs/parity-harness.md`, section "Where the stored results came from", records
the commit, script checksum, Deno version, seed and command.

| Check                                                     | Result                                                    |
| --------------------------------------------------------- | --------------------------------------------------------- |
| `./quality.sh`                                            | exit 0, "All quality checks passed!"                      |
| Parity tests with no `deno` on `PATH`                     | 9 ran and passed; 3 `evolveDir` tests printed SKIPPED     |
| `./parity/run.sh`                                         | exit 0                                                    |
| `./soak/run.sh --shards 2 --records 5000 --rounds 3`      | exit 0                                                    |
| `./soak/run.sh` with `--consumer --no-reference`          | exit 0, `"consumed":true`                                 |
| `./bench/run.sh --repeats 3 --min-speedup 0.75` (8×20000) | exit 0, 259 ms, 2.22× the stored rate                     |
| `./bench/run.sh` with the CI arguments, on linux/aarch64  | exit 1 as designed: that size has no linux/aarch64 timing |

The two `bench` runs and the run with no `deno` were made at `abeff7e`, and the
rest at `87dd224`; the commit between them changes no benchmark code. Timings
were taken on a shared, parallel host and are indicative only.

## Acceptance Criteria

<!-- vibe-spec-review inputs="diff+issue-body" -->

- **met** — The parity tests run without Deno and refuse a one-record change,
  shown by a test — evidence:
  `refinery/tests/parity_harness.rs::a_one_record_change_to_a_refinery_sample_is_refused`
  and
  `refinery/tests/parity_harness.rs::a_one_record_change_to_a_stored_result_is_refused`
  — reviewer: met — reason: the reviewer reads this as the comparisons with the
  old sampler; the three `evolveDir` tests in that file still need Deno (#110),
  so "every test in the file" would be partial.
- **met** — The document that describes the method says where the stored results
  came from — evidence: `docs/parity-harness.md:92` — reviewer: met
- **unrequested** — The soak's `--consumer` check no longer depends on having a
  reference — evidence: `refinery/src/soak/run.rs:113` — reviewer: unrequested —
  reason: it used to be reached through the Deno reference, which is gone.
- **unrequested** — A third parity test needs Deno — evidence:
  `refinery/tests/parity_harness.rs::a_soak_hands_its_published_corpus_to_evolve_dir_without_a_stored_reference`
  — reviewer: unrequested — reason: it covers the rewired `--consumer` path,
  which had no test.
- **unrequested** — Stored file names that are not plain, and symlinks, are
  refused — evidence: `refinery/src/soak/reference.rs` — reviewer: unrequested —
  reason: the Standards review asked for it.
- **unrequested** — `cargo test` also runs the `production_soak` example's tests
  — evidence: `refinery/Cargo.toml:18` — reviewer: unrequested — reason: the
  Standards review found that example's changed options untested.

The Spec reviewer read the diff at `d538bf3`. The two later commits are clean-up
from the Standards review and do not change the entries above.

## Standards Review

<!-- vibe-standards-review inputs="diff+CODING-STANDARDS.md" -->

- **resolved** — CI now compares base and head on the same runner through the
  existing baseline gate; historical Deno timings are report-only in CI.
- **violation** — the rewired `--consumer` path had no test — evidence:
  `refinery/src/soak/run.rs:113` — reason: fixed in this diff, by
  `a_soak_hands_its_published_corpus_to_evolve_dir_without_a_stored_reference`
  and `a_soak_that_cannot_run_its_consumer_check_fails`.
- **violation** — the changed benchmark gate had no negative validator test —
  evidence: `refinery/tests/corpus_runner.rs` — reason: fixed in this diff, by
  `a_benchmark_gate_that_lost_its_floor_is_refused`.
- **violation** — the soak example's option wiring had no test — evidence:
  `refinery/examples/production_soak.rs:242` — reason: fixed in this diff.
- **violation** — tests took expected report text from the code under test, or
  left it unasserted — evidence: `refinery/src/soak/reference.rs` — reason:
  fixed in this diff.
- **violation** — new error branches had no test — evidence:
  `refinery/tests/parity_harness.rs:613` — reason: fixed in this diff.
- **violation** — a file name from the index was joined to a path unchecked, and
  a symlink was followed — evidence: `refinery/src/soak/reference.rs` — reason:
  fixed in this diff.
- **violation** — the same-platform rule was written twice — evidence:
  `refinery/src/soak/host.rs:40` — reason: fixed in this diff.
- **violation** — test helpers discarded errors — evidence:
  `refinery/tests/build_cleanup_wiring.rs:218` — reason: fixed in this diff.
- **violation** — doc comments left out errors or claimed too much — evidence:
  `refinery/src/soak/run.rs:47` — reason: fixed in this diff.
- **violation** — library members existed only for tests — evidence:
  `refinery/src/soak/reference.rs` — reason: fixed in this diff. The unused
  derives and the public `output` method are gone; the `Stored*` exports stay
  because the parity tests #109 asks for look results up through them.
- **violation** — an assertion could not fail — evidence:
  `refinery/tests/parity_harness.rs:455` — reason: fixed in this diff.
- **violation** — a report gave a speedup against another platform's timing —
  evidence: `refinery/src/bench/report.rs:176` — reason: fixed in this diff.
- **violation** — two shell-script tests claimed more than they reached —
  evidence: `refinery/tests/build_cleanup_wiring.rs:352` — reason: fixed in this
  diff.
- **violation** — refusal tests did not assert the rule that refused — evidence:
  `refinery/src/soak/reference.rs` — reason: fixed in this diff.
- **clean** — fail-loud behaviour, old report shapes, path confinement, removal
  of the old sampler, one owner per rule, refusal tests, workflow validator, doc
  comments and figures, Australian English, secrets.

The first two fixed entries came from a review at `e88f1f4`. The others came
from six later rounds, the last over `87dd224`, before this feedback fix. The
reviewers were not shown this summary file.

## PR #112 feedback validation

- `cargo test --test corpus_runner --test parity_harness --test benchmark_evidence`
  passed on the earlier feedback head, as did
  `cargo test --lib bench::baseline`.
- `cargo clippy --workspace --all-targets --all-features -- -D warnings`,
  `cargo fmt --all -- --check`, ShellCheck for `bench/run.sh` and `actionlint`
  passed.
- The new oversized-index regression failed before the guard: JSON parse error
  rather than the required stored-reference invariant. It passes with the guard.
- A real base/head CI-mode run on this shared linux/aarch64 host built both
  revisions and exited 1 through the new gate: sample was 0.86× and quantise
  0.87× baseline throughput at 10% tolerance. These timings are indicative on a
  shared host; they are not evidence of a diagnosed implementation slowdown. The
  later feedback fix raises the tolerance to 25% to accommodate this noise.
- `./quality.sh` exited 1 at markdownlint, scanning worker-generated
  `.git/graft/` and `.git/worktrees/.../graft/` Markdown. Shell checks before
  that stage passed. No repository lint exclusions were changed.
- Not checked: a successful full quality gate, macOS CI execution, and a
  deterministic concurrent-growth index fixture.

## Test Plan

### Added

- `refinery/tests/parity_harness.rs`: the two one-record tests and the soak
  consumer test above; a missing, malformed, linked or wrongly named stored file
  is refused.
- `refinery/tests/soak_evidence.rs`: refuses a stored reference with another
  corpus, record count or file name; refuses inputs with no stored result; fails
  when the consumer check cannot run; old evidence still loads.
- `refinery/tests/benchmark_evidence.rs`: the same refusals for another corpus,
  another record count and missing results; refuses a reference rate no case
  samples at; old evidence still loads.
- `refinery/tests/build_cleanup_wiring.rs`: the bench and soak scripts run with
  no Deno installed; the `--consumer` preflight reports the Deno it finds, and
  fails before building when there is none. The CI baseline tests also drive
  real git fetch/worktree operations against a local fixture, checking report
  forwarding and distinct targets, missing/short SHAs, and zero/multiple base
  reports before head measurement. These add coverage of existing script
  behaviour; they pass on the pre-fix script too.
- `refinery/examples/production_soak.rs`: `--consumer` and `--no-reference` are
  chosen separately.
- `refinery/tests/corpus_runner.rs`: a benchmark workflow without its
  same-runner gate, configured tolerance or repeats is refused.
- Unit tests in `refinery/src/soak/reference.rs`, `refinery/src/soak/host.rs`
  and `refinery/src/bench/report.rs`: platform choice, omitted fields, what
  differs in a source corpus, unsafe file names, the origin sentence, and the
  gate and report wording for this and another platform.

### Changed

- Renamed, because they now use the stored reference:
  `a_soak_run_compares_refinery_with_the_stored_reference` and
  `compares_refinery_against_the_stored_reference_and_gates_on_it`.
- `both_samplers_replace_a_live_corpus_whole_and_leave_no_scratch` is now
  `refinery_replaces_a_live_corpus_whole_and_leaves_no_scratch`. The old sampler
  no longer publishes, so only Refinery is tested. The recording run showed the
  old one doing the same.
- `refinery/tests/corpus_runner.rs::each_caller_invokes_the_runner_once_with_its_own_inputs`
  replaces the obsolete live-Deno 1.25× threshold with a base/head comparison.
  The stored 0.75× floor is removed from CI. Same-runner regression protection
  is enforced with `--ci-baseline --tolerance 0.25`; the negative validator
  rejects removing the gate, increasing tolerance, or reducing repeats.
- `refinery/tests/parity_harness.rs::oversized_and_non_regular_reference_indexes_are_refused`
  checks oversized, directory and linked indexes, with the committed index as
  the allowed control. Before the fix the oversized case returned a JSON error
  instead of the required stored-reference invariant.
- Branch outcomes: index regularity and size refusals are covered by that test;
  existing malformed/missing index and stored-output refusals remain in
  `refinery/tests/parity_harness.rs::an_unreadable_stored_reference_is_refused`.
  The bounded read also refuses an index that grows beyond the limit during
  reading; deterministic concurrent growth is not staged by the fixture.
- Read `docs/benchmarks.md`, baseline and speedup gate sections; updated the CI
  comparison description and workflow comments. Also corrected the README
  benchmark section, benchmark module rustdoc, `check_speedup` rustdoc and the
  benchmark evidence test comment to distinguish the optional manual gate.

### Removed

- `a_summary_missing_its_counts_fails_loud` and
  `an_empty_reference_directory_is_not_a_zero_byte_success`. They tested the
  code that parsed the Deno run's output, which is deleted.

### Not checked

- The revised 25% tolerance has not been measured on macOS in this fix run.
- Stored and Refinery records are compared exactly only at a rate of 1. At other
  rates the two samplers choose different records, so the tests check the share,
  the file name and that every record came from the source.

## PR #112 second feedback validation

- Targeted
  `cargo test --test build_cleanup_wiring --test corpus_runner --test benchmark_evidence`
  passed. Existing assertions remain; the workflow pin now requires 25%
  tolerance instead of 10%, while the negative validator still rejects 50%
  tolerance.
- Branch outcomes: `refinery/tests/build_cleanup_wiring.rs` covers successful
  base/head wiring, absent and short base SHAs, and absent and multiple reports.
  No production branches were added.
- `docs/benchmarks.md` records noise evidence and its provenance. The prior
  local run was historical, and the additional CI pairs are review-reported
  because fetching CI logs returned Forbidden.
- Formatting, workspace Clippy, ShellCheck for `bench/run.sh`, actionlint and
  `git diff --check` passed. Markdownlint failed on generated `.git/graft/` and
  `.git/worktrees/.../graft/` files; no lint configuration was changed.
- The full quality gate exited 1: `scripts/test-sync-core-scripts.sh` could not
  fetch the canonical `scripts/cargo-build-cleanup.sh` from NEAT-AI-core's
  Develop branch. No repository workaround was added for that network failure.
- Not checked: successful full quality gate, fresh same-code timing
  measurements, macOS execution, and deterministic concurrent-growth index
  fixture.
