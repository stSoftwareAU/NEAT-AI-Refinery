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
- **Please check the CI speed gate.** `benchmark.yml` moves from
  `--repeats 2 --min-speedup 1.25` to `--repeats 5 --min-speedup 0.75`. The
  reason is under **Essential Design Decisions**.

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
- A stored timing comes from another moment on another runner, so the ratio
  varies with runner speed. In the last 48 successful benchmark runs per OS, a
  0.75 floor would have failed 1 of 96. It catches a slowdown of roughly 2 to 3
  times, not a small one.
- The gate refuses a timing stored from another platform. Inputs with no stored
  result are an error unless `--no-reference` is given.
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
| Parity tests with no `deno` on `PATH`                     | 8 ran and passed; 3 `evolveDir` tests printed SKIPPED     |
| `./parity/run.sh`                                         | exit 0                                                    |
| `./soak/run.sh --shards 2 --records 5000 --rounds 3`      | exit 0                                                    |
| `./soak/run.sh` with `--consumer --no-reference`          | exit 0, `"consumed":true`                                 |
| `./bench/run.sh --repeats 3 --min-speedup 0.75` (8×20000) | exit 0, 251 ms, 2.29× the stored rate                     |
| `./bench/run.sh` with the CI arguments, on linux/aarch64  | exit 1 as designed: that size has no linux/aarch64 timing |

The four `parity`, `soak` and `bench` script runs that exited 0 and the one
refusal were made at `e88f1f4`; later commits change tests, docs and one help
line. Timings were taken on a shared, parallel host and are indicative only.

## Acceptance Criteria

<!-- vibe-spec-review inputs="diff+issue-body" -->

- **met** — The parity tests run without Deno and refuse a one-record change,
  shown by a test. Evidence:
  `a_one_record_change_to_a_refinery_sample_is_refused` and
  `a_one_record_change_to_a_stored_result_is_refused` in
  `refinery/tests/parity_harness.rs`, passing with no `deno` on `PATH`. The
  `evolveDir` tests in that file still need Deno (#110). reviewer: met
- **met** — The document that describes the method says where the stored results
  came from. Evidence: `docs/parity-harness.md`, "Where the stored results came
  from". reviewer: met
- **unrequested** — The CI speed gate changes from 1.25× over 2 repeats to 0.75×
  over 5. reviewer: unrequested reason: the old ratio compared two timings from
  one runner; a stored timing needs a floor that allows for runner speed.
- **unrequested** — The soak's `--consumer` check no longer depends on having a
  reference. reviewer: unrequested reason: it used to be reached through the
  Deno reference, which is gone.
- **unrequested** — The benchmark and soak fail for inputs with no stored result
  unless `--no-reference` is given. reviewer: unrequested reason: the old
  sampler could run on any inputs; without it, passing silently would hide that
  nothing was compared.

## Standards Review

<!-- vibe-standards-review inputs="diff+CODING-STANDARDS.md" -->

- **violation** — `refinery/src/soak/run.rs`: the rewired `--consumer` path had
  no test. reason: fixed in this diff, by
  `a_soak_hands_its_published_corpus_to_evolve_dir_without_a_stored_reference`
  and `a_soak_that_cannot_run_its_consumer_check_fails`.
- **violation** — `.github/workflows/benchmark.yml`: the changed gate had no
  negative validator test. reason: fixed in this diff, by
  `a_benchmark_gate_that_lost_its_floor_is_refused`.
- **clean** — named tests exist, stub fidelity, persisted data shape, fail loud,
  refusal tests, dummy and "how" tests, test-only members, workflow security,
  commit safety, Australian English, CHANGELOG entry.

Both reviews read the diff at `e88f1f4`. The fixes in `2415649` were checked by
the tests and the quality gate, not by a second review.

## Test Plan

### Added

- `refinery/tests/parity_harness.rs`: the two one-record tests and the soak
  consumer test above.
- `refinery/tests/soak_evidence.rs`: refuses a stored reference with another
  corpus, record count or file name; refuses inputs with no stored result; fails
  when the consumer check cannot run; old evidence still loads.
- `refinery/tests/benchmark_evidence.rs`: the same refusals for another corpus,
  another record count and missing results; refuses a reference rate no case
  samples at; old evidence still loads.
- `refinery/tests/build_cleanup_wiring.rs`: the bench and soak scripts run
  without Deno; `--consumer` runs it, and fails before building when it is
  missing.
- `refinery/tests/corpus_runner.rs`: a benchmark workflow without its floor or
  repeats is refused.
- Unit tests in `refinery/src/soak/reference.rs` and
  `refinery/src/bench/report.rs`: platform choice, omitted fields, uncommitted
  outputs, and the gate for this and another platform.

### Changed

- Renamed, because they now use the stored reference:
  `a_soak_run_compares_refinery_with_the_stored_reference` and
  `compares_refinery_against_the_stored_reference_and_gates_on_it`.
- `both_samplers_replace_a_live_corpus_whole_and_leave_no_scratch` is now
  `refinery_replaces_a_live_corpus_whole_and_leaves_no_scratch`. The old sampler
  no longer publishes, so only Refinery is tested. The recording run showed the
  old one doing the same.
- `each_caller_invokes_the_runner_once_with_its_own_inputs` expects the new
  benchmark arguments.

### Removed

- `a_summary_missing_its_counts_fails_loud` and
  `an_empty_reference_directory_is_not_a_zero_byte_success`. They tested the
  code that parsed the Deno run's output, which is deleted.

### Not checked

- The new CI arguments have not run on the linux/x86_64 or macOS runners. The
  pull request's own checks will be the first run.
- Stored and Refinery records are compared exactly only at a rate of 1. At other
  rates the two samplers choose different records, so the tests check the share,
  the file name and that every record came from the source.
