//! Golden parity harness — Refinery's sampler against GRQ's `Sampler.ts`.
//!
//! GRQ's sampler is retired. What it published over this harness' fixed
//! corpora is stored in `parity/golden` (see `docs/parity-harness.md` for how
//! it was recorded). The comparison tests hold Refinery's output and that
//! stored one to the same invariants from issue #5, after checking the corpus
//! just built is the one the stored result was read from. How a corpus is
//! published can only be tested for Refinery.
//!
//! Byte-for-byte equality is deliberately **not** the target: the two draw
//! from different random generators. What is compared is the contract a caller
//! depends on — record validity, provenance, the sampled share, output
//! ordering, naming and source immutability.
//!
//! The two `evolve_dir` tests close the loop: NEAT-AI's `Creature.evolveDir`
//! opens a corpus Refinery published, unchanged, and scores creatures against
//! it. A third test has a soak hand its published corpus to the same script.
//! Only these three need `deno` on `PATH`. Without it they print a skip notice
//! and pass; set `REFINERY_PARITY_REQUIRED=1` — as
//! `.github/workflows/parity.yml` does — to make a missing `deno` fail loud
//! instead.

// The shared helpers serve several test binaries; not every one uses all of them.
#[allow(dead_code)]
mod common;

use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use common::{copy_of_stored, edited_reference, encode, repository, TempDir};
use neat_ai_refinery::corpus::RecordShape;
use neat_ai_refinery::manifest::CallerMetadata;
use neat_ai_refinery::sample::{sample, SampleRate, SampleRequest};
use neat_ai_refinery::soak::{
    soak, CorpusDigest, CorpusRule, SoakConfig, SoakError, StoredCorpus, StoredReference,
    StoredResult,
};

/// Two inputs and one output — twelve bytes a record, as the unit fixtures use.
const INPUTS: usize = 2;
const OUTPUTS: usize = 1;
const BYTES_PER_RECORD: usize = (INPUTS + OUTPUTS) * 4;

/// Permissions `evolve_dir.ts` runs under.
///
/// `--allow-net=jsr.io` is what NEAT-AI needs to fetch its WASM activation
/// bundle the first time it runs on a machine; afterwards the bundle is served
/// from its own cache directory and no request is made. A developer machine
/// that has run the harness before therefore passes without the flag while a
/// clean CI runner cannot, so the permission is granted here rather than left
/// to the cache. It is scoped to the host the pinned `jsr:@stsoftware/neat-ai`
/// dependency is published on — no wider.
const EVOLVE_DIR_PERMISSIONS: &[&str] = &[
    "--allow-read",
    "--allow-write",
    "--allow-env",
    "--allow-run",
    "--allow-sys",
    "--allow-net=jsr.io",
];

/// Which sampler produced an output — both are held to the same invariants.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sampler {
    /// The Rust port under test.
    Refinery,
    /// The golden reference: the stored results of GRQ's `Sampler.ts`.
    Grq,
}

impl Sampler {
    fn label(self) -> &'static str {
        match self {
            Self::Refinery => "refinery (rust)",
            Self::Grq => "grq reference (stored)",
        }
    }
}

fn shape() -> RecordShape {
    RecordShape::new(INPUTS, OUTPUTS).expect("valid shape")
}

/// The `parity/` directory holding the stored results and `evolve_dir.ts`.
fn parity_dir() -> PathBuf {
    repository("parity")
}

/// Is `deno` runnable?
///
/// A missing `deno` is a skip locally and a failure wherever
/// `REFINERY_PARITY_REQUIRED` is set, so the harness can never be quietly
/// absent from a gate that is meant to enforce it.
fn deno_available(test: &str) -> bool {
    let found = Command::new("deno")
        .arg("--version")
        .output()
        .is_ok_and(|output| output.status.success());

    if !found {
        assert!(
            std::env::var_os("REFINERY_PARITY_REQUIRED").is_none(),
            "{test}: REFINERY_PARITY_REQUIRED is set but `deno` is not on PATH — \
             the parity harness cannot run"
        );
        eprintln!("SKIPPED {test}: `deno` is not on PATH — install Deno to run the parity harness");
    }
    found
}

/// Runs a harness script and returns its stdout, failing loud on a non-zero
/// exit with everything the script wrote.
fn run_deno(script: &str, permissions: &[&str], args: &[&str]) -> String {
    let mut command = Command::new("deno");
    command.current_dir(parity_dir()).arg("run");
    command.args(permissions);
    command.arg(script).args(args);

    let output = command
        .output()
        .unwrap_or_else(|e| panic!("run {script}: {e}"));
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    assert!(
        output.status.success(),
        "{script} exited {:?}\n--- stdout ---\n{stdout}\n--- stderr ---\n{}",
        output.status.code(),
        String::from_utf8_lossy(&output.stderr)
    );
    stdout
}

/// The stored result for one fixture and rate.
struct Golden {
    result: StoredResult,
}

impl Golden {
    /// Loads it, having checked the fixture just built at `source` is the one
    /// the retired sampler read.
    fn of(source: &Path, shards: usize, records_per_shard: usize, rate: f64) -> Self {
        let reference =
            StoredReference::load(parity_dir().join("golden")).expect("load the stored results");
        let corpus = StoredCorpus {
            rule: CorpusRule::Fixture,
            inputs: INPUTS,
            outputs: OUTPUTS,
            shards,
            records_per_shard,
        };
        let result = reference
            .result(&corpus, rate)
            .expect("a stored result")
            .clone();
        result
            .check_source(&CorpusDigest::of(source).expect("digest the fixture"))
            .expect("the stored result is of this very corpus");
        Self { result }
    }

    /// Writes the stored output into `output` under its published name.
    fn write_to(&self, output: &Path) {
        fs::create_dir_all(output).expect("create the output directory");
        let name = self.result.stored_as.as_ref().expect("a stored output");
        // Loading the reference checked this file's size and SHA-256.
        let bytes = fs::read(parity_dir().join("golden").join(name)).expect("read it");
        fs::write(output.join(&self.result.output.name), bytes).expect("write the stored output");
    }
}

/// Runs the Rust sampler over `source`, publishing `output`.
fn run_refinery_sampler(source: &Path, output: &Path, rate: f64, seed: u64) {
    let request = SampleRequest {
        source: source.to_path_buf(),
        output: output.to_path_buf(),
        shape: shape(),
        rate: SampleRate::new(rate).expect("valid rate"),
        seed: Some(seed),
        metadata: CallerMetadata::default(),
    };
    sample(&request).expect("the refinery sampler succeeds");
}

/// Puts one sampler's output in `output`: Refinery runs, the reference is
/// the stored result.
fn run_sampler(which: Sampler, golden: &Golden, source: &Path, output: &Path, seed: u64) {
    match which {
        Sampler::Refinery => run_refinery_sampler(source, output, golden.result.rate, seed),
        Sampler::Grq => golden.write_to(output),
    }
}

/// The fixed corpus every test samples.
///
/// Records are generated by a documented rule rather than committed as a blob,
/// so the fixture is identical on every machine and readable in the diff:
/// record `i` of `total` holds `[i / total, ((i * 7) % 97) / 97, i / total *
/// ((i * 7) % 97) / 97]` — values inside `[0, 1)`, distinct per record, and
/// with an output that is a real function of the inputs so a consumer has
/// something to learn.
fn build_corpus(dir: &Path, shards: usize, records_per_shard: usize) -> Vec<Vec<u8>> {
    fs::create_dir_all(dir).expect("create the source corpus");
    let total = (shards * records_per_shard) as f32;

    let mut all = Vec::with_capacity(shards * records_per_shard);
    for shard in 0..shards {
        let mut bytes = Vec::with_capacity(records_per_shard * BYTES_PER_RECORD);
        for index in 0..records_per_shard {
            let position = (shard * records_per_shard + index) as f32;
            let first = position / total;
            let second = ((shard * records_per_shard + index) as u32 * 7 % 97) as f32 / 97.0;
            let record = encode(&[first, second, first * second]);
            bytes.extend_from_slice(&record);
            all.push(record);
        }
        let name = format!("shard-{}.bin", (b'a' + shard as u8) as char);
        fs::write(dir.join(name), bytes).expect("write a shard");
    }
    all
}

/// Splits a published corpus file into whole records, failing loud on a
/// trailing partial record — the first invariant the harness checks.
fn published_records(which: Sampler, file: &Path) -> Vec<Vec<u8>> {
    let bytes = fs::read(file).unwrap_or_else(|e| panic!("{}: read {file:?}: {e}", which.label()));
    assert_eq!(
        bytes.len() % BYTES_PER_RECORD,
        0,
        "{}: {file:?} holds a partial record — {} bytes is not a multiple of {BYTES_PER_RECORD}",
        which.label(),
        bytes.len()
    );
    bytes.chunks(BYTES_PER_RECORD).map(<[u8]>::to_vec).collect()
}

/// The single corpus file a published directory must hold, and its name.
///
/// Refinery also publishes a `manifest.json` beside the corpus — provenance
/// the GRQ reference has no equivalent of — so the corpus is the one `.bin`
/// file, and that count is what both samplers are held to.
fn published_file(which: Sampler, dir: &Path) -> (String, PathBuf) {
    let names: BTreeSet<String> = entries(dir)
        .into_iter()
        .filter(|name| name.ends_with(".bin"))
        .collect();
    assert_eq!(
        names.len(),
        1,
        "{}: a published corpus holds exactly one corpus file, found {names:?}",
        which.label()
    );
    let name = names.into_iter().next().expect("one entry");
    let path = dir.join(&name);
    (name, path)
}

/// Every file name directly inside `dir`.
fn entries(dir: &Path) -> BTreeSet<String> {
    fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("read {dir:?}: {e}"))
        .map(|entry| entry.expect("read the entry").file_name())
        .map(|name| name.to_string_lossy().into_owned())
        .collect()
}

/// Every source file name paired with its bytes — the immutability snapshot.
fn snapshot(dir: &Path) -> Vec<(String, Vec<u8>)> {
    let mut files: Vec<(String, Vec<u8>)> = fs::read_dir(dir)
        .expect("read the source directory")
        .map(|entry| entry.expect("read the entry").path())
        .map(|path| {
            let name = path
                .file_name()
                .expect("a named file")
                .to_string_lossy()
                .into_owned();
            (name, fs::read(&path).expect("read the source file"))
        })
        .collect();
    files.sort();
    files
}

/// Checks every published record came from the source corpus, no record was
/// invented, and none was duplicated beyond its source multiplicity.
fn records_originate(published: &[Vec<u8>], source: &[Vec<u8>]) -> Result<(), String> {
    let mut available: HashMap<&[u8], usize> = HashMap::new();
    for record in source {
        *available.entry(record.as_slice()).or_insert(0) += 1;
    }

    for record in published {
        let count = available.get_mut(record.as_slice()).ok_or_else(|| {
            format!("published a record that is not in the source corpus: {record:?}")
        })?;
        if *count == 0 {
            return Err("published a record more often than the source holds it".to_string());
        }
        *count -= 1;
    }
    Ok(())
}

fn assert_records_originate(which: Sampler, published: &[Vec<u8>], source: &[Vec<u8>]) {
    if let Err(reason) = records_originate(published, source) {
        panic!("{}: {reason}", which.label());
    }
}

/// Checks a sample holds exactly the stored records, each as often, in
/// whatever order. Where they came from is [`records_originate`]'s question.
fn compare_with_stored(published: &[Vec<u8>], stored: &[Vec<u8>]) -> Result<(), String> {
    if published.len() != stored.len() {
        return Err(format!(
            "published {} records, the stored sample holds {}",
            published.len(),
            stored.len()
        ));
    }
    let sorted = |records: &[Vec<u8>]| {
        let mut records = records.to_vec();
        records.sort();
        records
    };
    if sorted(published) != sorted(stored) {
        return Err("published different records from the stored sample".to_string());
    }
    Ok(())
}

/// Both samplers, so every invariant test states its subject once.
const BOTH: [Sampler; 2] = [Sampler::Refinery, Sampler::Grq];

#[test]
fn both_samplers_publish_whole_records_that_came_from_the_source() {
    let temp = TempDir::new("parity-provenance");
    let source = temp.path().join("trainData-binary");
    let records = build_corpus(&source, 2, 500);
    let golden = Golden::of(&source, 2, 500, 0.5);

    for which in BOTH {
        let output = temp.path().join(format!("out-{which:?}"));
        run_sampler(which, &golden, &source, &output, 20_260_831);

        let (_, file) = published_file(which, &output);
        let published = published_records(which, &file);
        assert!(
            !published.is_empty(),
            "{}: a rate of 0.5 over 1000 records must keep some",
            which.label()
        );
        assert_records_originate(which, &published, &records);
    }
}

#[test]
fn both_samplers_keep_close_to_the_requested_share() {
    let temp = TempDir::new("parity-rate");
    let source = temp.path().join("trainData-binary");
    let total = 20_000;
    build_corpus(&source, 2, total / 2);
    let golden = Golden::of(&source, 2, total / 2, 0.05);

    // Binomial(20 000, 0.05): mean 1000, sd ≈ 30.8. Five standard deviations
    // either way is a bound a correct sampler clears essentially always, and
    // one a wrong rate — 0.04 or 0.06 — misses every time.
    let (low, high) = (846, 1_154);

    for which in BOTH {
        let output = temp.path().join(format!("out-{which:?}"));
        run_sampler(which, &golden, &source, &output, 4_242);

        let (_, file) = published_file(which, &output);
        let kept = published_records(which, &file).len();
        assert!(
            (low..=high).contains(&kept),
            "{}: kept {kept} of {total} records at rate 0.05 — outside [{low}, {high}]",
            which.label()
        );
    }
}

#[test]
fn both_samplers_randomise_the_output_order_without_losing_a_record() {
    let temp = TempDir::new("parity-order");
    let source = temp.path().join("trainData-binary");
    let records = build_corpus(&source, 2, 400);
    let golden = Golden::of(&source, 2, 400, 1.0);
    let mut samples = Vec::new();

    for which in BOTH {
        let output = temp.path().join(format!("out-{which:?}"));
        // A rate of 1 keeps everything, so ordering is the only thing left to
        // differ: the sample is a permutation of the source, not a copy of it.
        run_sampler(which, &golden, &source, &output, 7);

        let (name, file) = published_file(which, &output);
        assert_eq!(name, "sample-100.bin", "{}", which.label());

        let published = published_records(which, &file);
        assert_eq!(
            published.len(),
            records.len(),
            "{}: a rate of 1 keeps every record",
            which.label()
        );
        assert_records_originate(which, &published, &records);
        assert_ne!(
            published,
            records,
            "{}: the published order must be randomised, not the source order",
            which.label()
        );
        samples.push(published);
    }

    compare_with_stored(&samples[0], &samples[1]).expect("both keep exactly the same records");
}

#[test]
fn both_samplers_name_the_published_file_the_same_way() {
    let temp = TempDir::new("parity-naming");
    let source = temp.path().join("trainData-binary");
    build_corpus(&source, 1, 200);

    // The name is what a caller resolves, so the rounding rule matters more
    // than the bytes behind it: whole percent, half away from zero, and a rate
    // under half a percent naming `sample-0.bin` in both implementations.
    for (rate, expected) in [
        (1.0, "sample-100.bin"),
        (0.5, "sample-50.bin"),
        (0.125, "sample-13.bin"),
        (0.05, "sample-5.bin"),
        (0.004, "sample-0.bin"),
    ] {
        let golden = Golden::of(&source, 1, 200, rate);
        let mut names = Vec::new();
        for which in BOTH {
            let output = temp.path().join(format!("out-{which:?}-{expected}"));
            run_sampler(which, &golden, &source, &output, 99);
            let (name, _) = published_file(which, &output);
            names.push(name);
        }
        assert_eq!(names[0], expected, "refinery named rate {rate}");
        assert_eq!(
            names[0], names[1],
            "rate {rate}: refinery published {}, the GRQ reference published {}",
            names[0], names[1]
        );
    }
}

#[test]
fn neither_sampler_changes_the_source_corpus() {
    let temp = TempDir::new("parity-immutable");
    let source = temp.path().join("trainData-binary");
    build_corpus(&source, 3, 200);
    let before = snapshot(&source);

    // The stored digest was taken after the retired sampler had run, and
    // `Golden::of` refuses a corpus that differs from it, so loading the
    // result shows that run changed nothing.
    Golden::of(&source, 3, 200, 0.5);

    run_refinery_sampler(&source, &temp.path().join("out"), 0.5, 5);
    assert_eq!(
        snapshot(&source),
        before,
        "{}: the source corpus must be byte-identical after sampling",
        Sampler::Refinery.label()
    );
}

#[test]
fn refinery_replaces_a_live_corpus_whole_and_leaves_no_scratch() {
    let temp = TempDir::new("parity-publish");
    let source = temp.path().join("trainData-binary");
    build_corpus(&source, 2, 300);
    let golden = Golden::of(&source, 2, 300, 0.5);
    let which = Sampler::Refinery;

    // A live corpus from a previous run, holding a file the new run does not
    // write. Publication replaces the directory whole, so the stale file must
    // be gone rather than merged with the new sample.
    let output = temp.path().join("live");
    fs::create_dir_all(&output).expect("create the live corpus");
    fs::write(output.join("sample-99.bin"), vec![0_u8; BYTES_PER_RECORD])
        .expect("write the stale corpus");

    run_refinery_sampler(&source, &output, 0.5, 13);

    let (name, _) = published_file(which, &output);
    assert_eq!(
        name,
        "sample-50.bin",
        "{}: the stale corpus must be replaced, not merged",
        which.label()
    );
    assert_eq!(name, golden.result.output.name);

    // Nothing beside the published directory: no staging directory and no
    // renamed-aside `.deleting-*` left behind.
    for name in entries(temp.path()) {
        assert!(
            !name.contains(".deleting-") && !name.contains(".staging-"),
            "{}: left scratch behind: {name}",
            which.label()
        );
    }
}

#[test]
fn a_one_record_change_to_a_refinery_sample_is_refused() {
    let temp = TempDir::new("parity-one-record");
    let source = temp.path().join("trainData-binary");
    let records = build_corpus(&source, 2, 400);
    let golden = Golden::of(&source, 2, 400, 1.0);

    let reference = temp.path().join("reference");
    golden.write_to(&reference);
    let (_, file) = published_file(Sampler::Grq, &reference);
    let stored = published_records(Sampler::Grq, &file);

    let output = temp.path().join("out");
    run_refinery_sampler(&source, &output, 1.0, 7);
    let (_, file) = published_file(Sampler::Refinery, &output);
    let published = published_records(Sampler::Refinery, &file);
    records_originate(&published, &records).expect("an honest sample comes from the source");
    compare_with_stored(&published, &stored).expect("an honest sample passes");

    let refusal = |changed: &[Vec<u8>]| {
        compare_with_stored(changed, &stored).expect_err("one record is enough")
    };
    let origin_refusal = |changed: &[Vec<u8>]| {
        records_originate(changed, &records).expect_err("one record is enough")
    };
    let different = "published different records from the stored sample";

    let mut altered = published.clone();
    altered[0][0] ^= 0xff;
    assert_eq!(refusal(&altered), different);
    let reason = origin_refusal(&altered);
    assert!(reason.contains("not in the source corpus"), "{reason}");

    let mut dropped = published.clone();
    dropped.pop();
    assert_eq!(
        refusal(&dropped),
        "published 799 records, the stored sample holds 800"
    );

    let mut duplicated = published.clone();
    duplicated[0] = duplicated[1].clone();
    assert_eq!(refusal(&duplicated), different);
    assert_eq!(
        origin_refusal(&duplicated),
        "published a record more often than the source holds it"
    );
}

/// Why a stored reference was refused on load.
fn load_refusal(directory: &Path) -> String {
    match StoredReference::load(directory).expect_err("the change must be refused") {
        SoakError::Invariant { check, detail } => {
            assert_eq!(check, "stored reference");
            detail
        }
        other => panic!("expected an invariant, got {other:?}"),
    }
}

#[test]
fn a_one_record_change_to_a_stored_result_is_refused() {
    let temp = TempDir::new("parity-stored-change");
    let name = "fixture-2x400-sample-100.bin";
    StoredReference::load(copy_of_stored(&temp.path().join("unchanged")))
        .expect("an unmodified copy loads");

    let altered = copy_of_stored(&temp.path().join("altered"));
    let mut bytes = fs::read(altered.join(name)).expect("read the stored output");
    bytes[0] ^= 0xff;
    fs::write(altered.join(name), &bytes).expect("alter one record");
    let detail = load_refusal(&altered);
    assert!(
        detail.contains(name) && detail.contains("its SHA-256 is"),
        "{detail}"
    );

    let removed = copy_of_stored(&temp.path().join("removed"));
    bytes.truncate(bytes.len() - BYTES_PER_RECORD);
    fs::write(removed.join(name), &bytes).expect("remove one record");
    let detail = load_refusal(&removed);
    assert!(
        detail.contains(name) && detail.contains("its size is 9588 bytes"),
        "{detail}"
    );

    // A result kept as a checksum only is still held to its own arithmetic.
    let mut written = 0;
    let miscounted = edited_reference(&temp.path().join("miscounted"), None, |record| {
        written = record["records_written"].as_u64().expect("a count") + 1;
        record["records_written"] = written.into();
    });
    let detail = load_refusal(&miscounted);
    assert!(
        detail.contains(&format!("{written} records of 10048 bytes are not the")),
        "{detail}"
    );
}

#[test]
fn an_unreadable_stored_reference_is_refused() {
    let temp = TempDir::new("parity-stored-unreadable");
    let name = "fixture-2x400-sample-100.bin";

    for missing in ["reference.json", name] {
        let copy = copy_of_stored(&temp.path().join(format!("without-{missing}")));
        fs::remove_file(copy.join(missing)).expect("remove a stored file");
        match StoredReference::load(&copy).expect_err("a missing file is not a reference") {
            SoakError::Io { path, .. } => assert_eq!(path, copy.join(missing)),
            other => panic!("expected {missing} to be unreadable, got {other:?}"),
        }
    }

    // The same bytes, so only the link itself can be what is refused.
    #[cfg(unix)]
    {
        let linked = copy_of_stored(&temp.path().join("linked"));
        let outside = temp.path().join("outside.bin");
        fs::rename(linked.join(name), &outside).expect("move the output outside");
        std::os::unix::fs::symlink(&outside, linked.join(name)).expect("link to it");
        let detail = load_refusal(&linked);
        assert!(
            detail.contains(name) && detail.contains("is not a regular file"),
            "{detail}"
        );

        // A missing component, then `..`, then a link out of the directory.
        let traversal = "missing/../link/outside.bin";
        let named = edited_reference(&temp.path().join("traversal"), Some(name), |record| {
            record["stored_as"] = traversal.into();
        });
        std::os::unix::fs::symlink(temp.path(), named.join("link")).expect("link outside");
        let detail = load_refusal(&named);
        assert!(
            detail.contains(traversal) && detail.contains("not a plain file name"),
            "{detail}"
        );
    }

    let shapeless = edited_reference(&temp.path().join("shapeless"), Some(name), |record| {
        record["corpus"]["inputs"] = 0.into();
    });
    let error = StoredReference::load(&shapeless).expect_err("no record has zero inputs");
    assert!(matches!(error, SoakError::Corpus { .. }), "{error:?}");

    let malformed = copy_of_stored(&temp.path().join("malformed"));
    fs::write(malformed.join("reference.json"), "{").expect("truncate the index");
    let error = StoredReference::load(&malformed).expect_err("half an index is not a reference");
    assert!(matches!(error, SoakError::Json { .. }), "{error:?}");
}

#[test]
fn evolve_dir_consumes_a_refinery_published_corpus() {
    if !deno_available("evolve_dir_consumes_a_refinery_published_corpus") {
        return;
    }
    let temp = TempDir::new("parity-evolve");
    let source = temp.path().join("trainData-binary");
    build_corpus(&source, 2, 128);
    let output = temp.path().join("trainData-binary-sampler");

    run_refinery_sampler(&source, &output, 1.0, 20_260_831);

    // The directory is handed to NEAT-AI exactly as Refinery published it —
    // same path, same `sample-100.bin` name, same fixed-width records.
    let stdout = run_deno(
        "evolve_dir.ts",
        EVOLVE_DIR_PERMISSIONS,
        &[
            "--corpus",
            &output.to_string_lossy(),
            "--inputs",
            &INPUTS.to_string(),
            "--outputs",
            &OUTPUTS.to_string(),
        ],
    );

    assert!(
        stdout.contains("\"consumed\":true"),
        "evolveDir did not consume the published corpus: {stdout}"
    );
}

#[test]
fn evolve_dir_rejects_a_corpus_refinery_would_never_publish() {
    if !deno_available("evolve_dir_rejects_a_corpus_refinery_would_never_publish") {
        return;
    }
    let temp = TempDir::new("parity-evolve-control");
    let corpus = temp.path().join("trainData-binary-sampler");
    fs::create_dir_all(&corpus).expect("create the corpus directory");

    // The control for the test above: a file ending mid-record — the one thing
    // Refinery's writer cannot emit. If NEAT-AI accepted this too, consuming a
    // Refinery corpus would prove nothing about the records inside it.
    fs::write(
        corpus.join("sample-100.bin"),
        vec![1_u8; BYTES_PER_RECORD + 4],
    )
    .expect("write the malformed corpus");

    let stdout = run_deno(
        "evolve_dir.ts",
        EVOLVE_DIR_PERMISSIONS,
        &[
            "--corpus",
            &corpus.to_string_lossy(),
            "--inputs",
            &INPUTS.to_string(),
            "--outputs",
            &OUTPUTS.to_string(),
            "--expect-failure",
        ],
    );

    assert!(
        stdout.contains("\"consumed\":false"),
        "evolveDir accepted a corpus holding a partial record: {stdout}"
    );
}

#[test]
fn a_soak_hands_its_published_corpus_to_evolve_dir_without_a_stored_reference() {
    if !deno_available("a_soak_hands_its_published_corpus_to_evolve_dir_without_a_stored_reference")
    {
        return;
    }
    let temp = TempDir::new("parity-soak-consumer");

    let report = soak(&SoakConfig {
        workspace: temp.path().to_path_buf(),
        binary: PathBuf::from(env!("CARGO_BIN_EXE_neat_ai_refinery")),
        shape: shape(),
        shards: 2,
        records_per_shard: 400,
        rate: SampleRate::new(0.5).expect("a valid rate"),
        rounds: 1,
        reference: None,
        consumer: Some(parity_dir()),
    })
    .expect("run the soak with its consumer check");

    let consumer = report
        .consumer
        .as_ref()
        .expect("the consumer check was reported");
    assert!(consumer.consumed, "{}", consumer.summary);
    assert!(report.reference.is_none(), "no reference was asked for");
    let markdown = report.to_markdown();
    assert!(
        markdown.contains("evolveDir consumed the published corpus"),
        "{markdown}"
    );
}

#[test]
fn oversized_and_non_regular_reference_indexes_are_refused() {
    let temp = TempDir::new("index-bounds");
    StoredReference::load(repository("parity/golden")).expect("committed index is valid");
    let large = temp.path().join("large");
    fs::create_dir(&large).unwrap();
    fs::File::create(large.join("reference.json"))
        .unwrap()
        .set_len(1_048_577)
        .unwrap();
    let error = StoredReference::load(&large).expect_err("oversized index");
    assert!(matches!(error, SoakError::Invariant { .. }), "{error}");
    assert!(
        error.to_string().contains("stored reference")
            && error.to_string().contains("index exceeds"),
        "{error}"
    );
    let directory = temp.path().join("directory");
    fs::create_dir_all(directory.join("reference.json")).unwrap();
    let error = StoredReference::load(&directory).expect_err("directory index");
    assert!(
        error.to_string().contains("stored reference")
            && error.to_string().contains("regular file"),
        "{error}"
    );
    #[cfg(unix)]
    {
        let linked = temp.path().join("linked");
        fs::create_dir(&linked).unwrap();
        std::os::unix::fs::symlink(
            repository("parity/golden/reference.json"),
            linked.join("reference.json"),
        )
        .unwrap();
        let error = StoredReference::load(&linked).expect_err("linked index");
        assert!(
            error.to_string().contains("stored reference")
                && error.to_string().contains("regular file"),
            "{error}"
        );
    }
}
