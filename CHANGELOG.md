# Changelog

<!-- markdownlint-configure-file { "MD024": { "siblings_only": true } } -->

Notable changes to `neat-ai-refinery` are recorded here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions are
those of `refinery/Cargo.toml`, which follows
[Semantic Versioning](https://semver.org/). Fleet hosts rebuild the binary
whenever that version moves; see `CONTRIBUTING.md` for how entries are added.

## [Unreleased]

### Fixed

- **The weekly dependency update covers the parity program (NEAT-AI-core#1162).**
  `parity/` has a `Cargo.lock` of its own, so its crates and its pin on NEAT-AI
  stayed as they were. `cargo-upgrade.yml` now updates both, and moves the pin to
  NEAT-AI's newest release.

## [0.1.23] - 2026-12-31

### Changed

- **The check that NEAT-AI can train on Refinery's corpora is now in Rust, and
  Refinery no longer uses Deno (#110).** `parity/evolve_dir.ts` is replaced by a
  small program built with NEAT-AI's own library. It evolves a creature on what
  Refinery published, and now also fails when no training ran. The Deno pin, its
  sync workflow and its check are gone, and so is the CodeQL scan of TypeScript,
  which this repository no longer holds.

## [0.1.22] - 2026-12-31

### Security

- **The secret scan is now NEAT-AI-core's shared one (NEAT-AI-core#1116).**
  `gitleaks.yml` calls core's action, so the whole family runs one pinned
  gitleaks version (now 8.30.1) and Dependabot moves it. A scan that cannot see
  the pull request's commits, or that has no rules, fails.

## [0.1.20] - 2026-12-28

### Changed

- **The bot's commits go through core's shared `bot-push` action
  (NEAT-AI-core#1105).** `family-sync` and `version-increment` each had their
  own copy of the commit and push.

### Security

- **The Semgrep check now runs NEAT-AI-core's shared scan (NEAT-AI-core#1106).**
  Semgrep moves from 1.86.0 to the family's 1.175.0, and the scan covers the
  whole repository. Later versions arrive as Dependabot bumps of the action.

## [0.1.19] - 2026-12-28

### Changed

- **`scripts/auto-version.sh` is now NEAT-AI-core's copy (NEAT-AI-core#1104).**
  It was an older copy taken from NEAT-AI-Ockham. The version bump works as
  before.

## [0.1.18] - 2026-12-28

### Changed

- Weekly Cargo dependency update (#113).

## [0.1.17] - 2026-12-28

### Security

- **CodeQL scans PRs into milestone branches (NEAT-AI-Discovery#2651).**
  `codeql.yml` ran only on PRs into `Develop`, so a milestone's sub-issue PRs
  were first scanned at the rollup. Its filter now includes `milestone/*`.
- **A crashed Semgrep scan now fails its check (NEAT-AI#4425).** `semgrep ci`
  exits 0 by default when Semgrep itself fails, so the check could pass without a
  completed scan. `semgrep.yml` now passes `--no-suppress-errors`.
- **CI fixes from the family's security scan (NEAT-AI-Backpropagation#251, #258
  and #260).** `cargo-upgrade.yml` holds a crates.io version at the newest one at
  least 24 hours old, through NEAT-AI-core's `scripts/family-pins.sh`, which
  `family-sync` now keeps in step with the other two canonical scripts.
  `deno-pin-sync.yml` pins core's reusable workflow by commit SHA, because it
  receives the push credentials, and `workflow_pins.rs` no longer lets a core
  workflow follow `@Develop`. The Semgrep job no longer receives a token that
  would have stopped its scan.

### Changed

- **Parity, benchmark and soak runs compare with stored results (#109).** The
  retired Deno sampler `parity/grq_sampler.ts` is deleted, and what it published
  is kept in `parity/golden/`. The comparisons now run under plain `cargo test`,
  and `bench/run.sh` needs no Deno; `soak/run.sh` needs it only for
  `--consumer`. A bench or soak at inputs with no stored result fails unless
  `--no-reference` is passed. `--min-speedup` is now a multiple of the old
  sampler's stored throughput on the same OS and architecture, not of a
  measurement taken in the same run. `benchmark.yml` compares base and head
  on the same runner over five repeats, allowing 25% drift in throughput,
  peak RSS and output size.
- **Dependabot moves the Markdown lint pin to each core release
  (NEAT-AI-core#1081).** The new `.github/dependabot.yml` runs the
  `github-actions` updater weekly, allowed only NEAT-AI-core, with no cooldown
  for `stSoftwareAU` modules (NEAT-AI-Backpropagation#261). The pin's trailing
  comment now names the core release the SHA is (`v0.47.15`), so Dependabot
  rewrites the SHA and the comment together instead of someone editing them by
  hand.
- **Markdown lint runs NEAT-AI-core's shared action (NEAT-AI-core#1079).**
  The `markdownlint` job in `.github/workflows/markdown-lint.yml` now calls
  `stSoftwareAU/NEAT-AI-core/.github/actions/markdown-lint`, pinned to a core
  commit SHA like every other action, which checks out without persisted
  credentials, sets up an exact patched Node and runs the family's pinned
  markdownlint-cli2 against this repository's own `.markdownlint-cli2.yaml`.
  Moving the lint forward means moving that SHA.
- **The Deno pin is refreshed from NEAT-AI-core on every PR (NEAT-AI-core#1059).**
  `.github/workflows/deno-pin-sync.yml` calls core's reusable Deno pin sync
  workflow, which copies `.deno-version` and `scripts/check-deno-pin.sh` from
  core `Develop`, commits any change onto the PR branch and runs the checker.
  CI's Quality Checks job now runs the checker too, so it covers the Deno
  setup in `_corpus-runner.yml` on every PR.

## [0.1.16] - 2026-12-21

### Changed

- Weekly Cargo dependency update (#99).
- The Deno pin has one home: `.deno-version` and `scripts/check-deno-pin.sh`
  are byte-for-byte copies of NEAT-AI-core's, refreshed on every PR by
  `deno-pin-sync.yml`; `quality.sh` runs the check (NEAT-AI-core#1059).

## [0.1.15] - 2026-12-14

### Changed

- Weekly Cargo dependency update (#96).

## [0.1.14] - 2026-12-07

### Changed

- Reclaim owned Rust build outputs after install, quality and corpus runs;
  preserve active/shared targets and recover abandoned outputs (#92).
- Weekly Cargo dependency update (#95).

## [0.1.13] - 2026-11-30

### Changed

- Weekly Cargo dependency update (#91).

## [0.1.12] - 2026-11-23

### Changed

- Weekly Cargo dependency update (#88).

## [0.1.11] - 2026-11-16

### Changed

- Weekly Cargo dependency update (#87).

## [0.1.10] - 2026-11-09

### Changed

- Weekly Cargo dependency update (#86).

## [0.1.8] - 2026-10-19

### Changed

- Weekly Cargo dependency update (#84).

## [0.1.7] - 2026-10-12

### Changed

- Weekly Cargo dependency update (#83).

## [0.1.6] - 2026-10-08

### Added

- `version-increment.yml` releases `[Unreleased]` under the version it bumps
  to, adding the weekly Cargo refresh line on its PR (#80).

## [0.1.4] - 2026-10-05

### Added

- `CHANGELOG.md`, with `refinery/tests/changelog.rs` holding its format (#64).
- `sbom.yml` diffs a PR's SBOM against the latest Develop baseline and annotates
  new components, warning on those not declared in `refinery/Cargo.toml` (#65).

### Changed

- The CI test step runs a quiet `cargo test`, matching `quality.sh` (#63).
- `benchmark.yml`, `parity.yml` and `soak.yml` share the reusable
  `_corpus-runner.yml` workflow; their checks now report as `<job> / Run` (#68).
- `.github/actions/rust-setup` also caches `target/`, keyed on the toolchain
  and `Cargo.lock`, so Rust workflows stop recompiling from scratch (#69).
- Weekly Cargo dependency update (#78).

## [0.1.3] - 2026-09-21

### Changed

- Weekly Cargo dependency update (#58).

## [0.1.2] - 2026-09-15

### Changed

- Weekly Cargo dependency update (#57).

## [0.1.1] - 2026-09-14

The first version bump. Everything below landed while the crate still read
`0.1.0`, so fleet hosts first rebuilt it at `0.1.1`.

### Added

- `version-increment.yml` bumps the patch on any PR touching the crate, and the
  canonical NEAT-AI-core `scripts/runlib.sh` is kept in sync by a
  `family-sync` job (#53).
- `neat_ai_refinery` installs through `scripts/runlib.sh` (#54).
- Exit 28 prints `required_bytes=<int>`, so GRQ's ENOSPC gate can retry (#51).
- `docs/incident-response.md`: the procedure for an actively-exploited
  advisory (#49).
- Throughput, peak RSS and output-size benchmarks (#14).
- Documentation of the GRQ TypeScript sampler's removal and its rollback
  switch (#9).
- A social preview image in the README (#29).

### Changed

- Workflows share the `.github/actions/rust-setup` composite action (#43).
- The Semgrep image is pinned by digest and version tag (#42).
- Weekly Cargo dependency update (#47).

### Fixed

- A full volume exits 28 rather than 1, so GRQ's ENOSPC retry fires (#38).

## [0.1.0] - 2026-08-31

### Added

- CI and security posture carried over from NEAT-AI's Rust subprojects (#1).
- The fixed-width corpus format and the immutable-source contract (#2).
- Streaming binary corpus reader and writer (#3).
- A port of GRQ's materialised sampler (#4), with a golden parity harness
  against GRQ's `Sampler.ts` (#5).
- A reproducible seed and transformation manifest beside every derived
  corpus (#6).
- The GRQ consumer manifest contract (#7) and the production soak that cut GRQ
  over to Refinery (#8).
- Quantisation (#11) and seeded fuzz augmentation (#12) as composable
  transforms, and pipelines that compose them in explicit order (#13).

### Security

- A derived corpus that overlaps its source, either way, is refused (#4).
