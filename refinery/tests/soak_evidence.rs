//! The production-soak evidence harness (issue #8).
//!
//! Cutting GRQ over to Refinery is gated on evidence, not on confidence, so
//! the evidence is produced by code that is itself tested: a soak run measures
//! each run, sets the retired Deno sampler's stored result beside them,
//! re-verifies the published corpus geometry,
//! proves the source corpus was not touched, and proves a failed run leaves
//! the previously published corpus exactly as it was.
//!
//! Every invariant below is asserted by calling the real API — nothing here
//! inspects source text.
//!
//! The comparison is with the stored results in `parity/golden`, so nothing
//! here needs Deno.

// The shared helpers serve several test binaries; not every one uses all of them.
#[allow(dead_code)]
mod common;

use std::fs;
use std::path::{Path, PathBuf};

use common::{edited_reference, encode, repository, TempDir, SYNTHETIC_STORED_AS};
use neat_ai_refinery::corpus::RecordShape;
use neat_ai_refinery::manifest::{CallerMetadata, Manifest};
use neat_ai_refinery::sample::{sample, SampleRate, SampleRequest};
use neat_ai_refinery::soak::{
    soak, CorpusDigest, MeasuredCommand, PublishedCorpus, SoakConfig, SoakError, SoakReport,
};

/// The sampler binary under test, built by `cargo test`.
const BINARY: &str = env!("CARGO_BIN_EXE_neat_ai_refinery");

/// Two inputs and one output — twelve bytes a record, as the other suites use.
const INPUTS: usize = 2;
const OUTPUTS: usize = 1;

fn shape() -> RecordShape {
    RecordShape::new(INPUTS, OUTPUTS).expect("valid shape")
}

/// Writes a small source corpus of `records` whole records into `directory`.
fn write_corpus(directory: &Path, records: usize) {
    fs::create_dir_all(directory).expect("create the source directory");
    let mut bytes = Vec::new();
    for record in 0..records {
        let value = record as f32;
        bytes.extend_from_slice(&encode(&[value, value + 0.5, value + 1.0]));
    }
    fs::write(directory.join("shard-a.bin"), &bytes).expect("write the corpus");
}

/// Publishes a real derived corpus and returns the directory it was published
/// to, so the verification tests work against genuine output.
fn publish_corpus(root: &Path) -> PathBuf {
    let source = root.join("trainData-binary");
    let output = root.join("trainData-binary-sampler");
    write_corpus(&source, 40);

    let request = SampleRequest {
        source,
        output: output.clone(),
        shape: shape(),
        rate: SampleRate::new(1.0).expect("a valid rate"),
        seed: Some(20_260_831),
        metadata: CallerMetadata::default(),
    };
    sample(&request).expect("publish the derived corpus");
    output
}

#[test]
fn measures_the_wall_clock_and_peak_memory_of_a_live_process() {
    let temp = TempDir::new("soak-measure");

    let measurement = MeasuredCommand::new("sleep", "sleep", temp.path())
        .arg("1")
        .measure()
        .expect("measure a process that succeeds");

    assert!(
        measurement.elapsed_ms >= 900,
        "a one second process was timed at {}ms",
        measurement.elapsed_ms
    );
    let peak = measurement
        .peak_rss_kib
        .expect("a process alive for a second is sampled at least once");
    assert!(peak > 0, "peak RSS was sampled as {peak} KiB");
    assert_eq!(measurement.label, "sleep");
}

#[test]
fn a_failed_command_fails_loud_with_what_it_wrote() {
    let temp = TempDir::new("soak-measure-failure");

    let error = MeasuredCommand::new("refinery", BINARY, temp.path())
        .args(["--source", "/does/not/exist"])
        .args(["--output", "/tmp/never-published"])
        .args(["--inputs", "2", "--outputs", "1"])
        .args(["sample", "--rate", "0.5"])
        .measure()
        .expect_err("a sampler that cannot read its source must fail loud");

    match error {
        SoakError::CommandFailed {
            label,
            code,
            stderr,
        } => {
            assert_eq!(label, "refinery");
            assert_ne!(code, Some(0), "a failure reported a success code");
            assert!(!stderr.is_empty(), "the failure captured no diagnostics");
        }
        other => panic!("expected a command failure, got {other:?}"),
    }
}

#[test]
fn a_missing_program_fails_loud_rather_than_reporting_zero() {
    let temp = TempDir::new("soak-measure-missing");

    let error = MeasuredCommand::new("absent", "/does/not/exist/neat_ai_refinery", temp.path())
        .measure()
        .expect_err("a binary that cannot be spawned is not a zero-cost run");

    assert!(matches!(error, SoakError::Spawn { .. }), "{error:?}");
}

#[test]
fn digests_notice_a_source_corpus_that_changed() {
    let temp = TempDir::new("soak-digest");
    let source = temp.path().join("trainData-binary");
    write_corpus(&source, 10);

    let before = CorpusDigest::of(&source).expect("digest the source");
    let unchanged = CorpusDigest::of(&source).expect("digest the source again");
    assert_eq!(
        before, unchanged,
        "an untouched corpus digested differently"
    );
    assert_eq!(before.files.len(), 1);
    assert_eq!(before.files[0].name, "shard-a.bin");
    assert!(before.files[0].bytes > 0);

    write_corpus(&source, 11);
    let after = CorpusDigest::of(&source).expect("digest the mutated source");

    assert_ne!(before, after, "a mutated corpus digested identically");
}

#[test]
fn verifies_a_genuinely_published_corpus() {
    let temp = TempDir::new("soak-verify");
    let published = publish_corpus(temp.path());

    let corpus = PublishedCorpus::verify(&published, shape()).expect("verify the published corpus");

    assert_eq!(corpus.file, "sample-100.bin");
    assert_eq!(corpus.record_count, 40, "a rate of 1 keeps every record");
    assert_eq!(corpus.records_read, 40);
    assert_eq!(corpus.bytes, 40 * shape().bytes_per_record() as u64);
}

#[test]
fn rejects_a_published_corpus_holding_a_partial_record() {
    let temp = TempDir::new("soak-verify-partial");
    let published = publish_corpus(temp.path());
    let corpus_file = published.join("sample-100.bin");
    let mut bytes = fs::read(&corpus_file).expect("read the published corpus");
    bytes.truncate(bytes.len() - 1);
    fs::write(&corpus_file, &bytes).expect("truncate the published corpus");

    let error = PublishedCorpus::verify(&published, shape())
        .expect_err("a partial trailing record is not valid geometry");

    assert!(matches!(error, SoakError::Invariant { .. }), "{error:?}");
}

#[test]
fn rejects_a_published_corpus_whose_bytes_no_longer_match_the_manifest() {
    let temp = TempDir::new("soak-verify-tampered");
    let published = publish_corpus(temp.path());
    let corpus_file = published.join("sample-100.bin");
    let mut bytes = fs::read(&corpus_file).expect("read the published corpus");
    bytes[0] ^= 0xff;
    fs::write(&corpus_file, &bytes).expect("tamper with the published corpus");

    let error = PublishedCorpus::verify(&published, shape())
        .expect_err("a corpus that no longer matches its checksum is not evidence");

    assert!(matches!(error, SoakError::Invariant { .. }), "{error:?}");
}

#[test]
fn rejects_a_published_corpus_the_manifest_miscounts() {
    let temp = TempDir::new("soak-verify-miscount");
    let published = publish_corpus(temp.path());
    let manifest_file = published.join("manifest.json");
    let mut manifest = Manifest::load(&manifest_file).expect("read the manifest");
    manifest.output.record_count += 1;
    fs::write(
        &manifest_file,
        serde_json::to_vec_pretty(&manifest).expect("encode the manifest"),
    )
    .expect("write the manifest back");

    let error = PublishedCorpus::verify(&published, shape())
        .expect_err("a manifest count that disagrees with the bytes is fatal");

    assert!(matches!(error, SoakError::Invariant { .. }), "{error:?}");
}

#[test]
fn rejects_a_published_corpus_of_another_record_shape() {
    let temp = TempDir::new("soak-verify-shape");
    let published = publish_corpus(temp.path());

    let error = PublishedCorpus::verify(&published, RecordShape::new(5, 1).expect("valid shape"))
        .expect_err("a corpus of another geometry is not the one that was asked for");

    assert!(matches!(error, SoakError::Invariant { .. }), "{error:?}");
}

/// The soak configuration the tests use — small enough to run in seconds.
fn config(workspace: &Path, reference: Option<PathBuf>) -> SoakConfig {
    SoakConfig {
        workspace: workspace.to_path_buf(),
        binary: PathBuf::from(BINARY),
        shape: shape(),
        shards: 2,
        records_per_shard: 400,
        rate: SampleRate::new(0.5).expect("a valid rate"),
        rounds: 2,
        reference,
        consumer: None,
    }
}

#[test]
fn a_soak_run_captures_the_evidence_the_cut_over_needs() {
    let temp = TempDir::new("soak-run");

    let report = soak(&config(temp.path(), None)).expect("run the soak");

    assert_eq!(report.rounds.len(), 2, "both rounds should be reported");
    for round in &report.rounds {
        let published = &round.published;
        assert_eq!(published.records_read, 800, "the whole corpus is read");
        assert!(
            (200..=600).contains(&published.record_count),
            "a rate of 0.5 kept {} of 800 records",
            published.record_count
        );
        assert!(round.measurement.elapsed_ms > 0);
    }

    assert!(
        report.source_unchanged,
        "the soak must prove the source corpus was not written to"
    );
    assert!(
        report.atomic_publication.previous_corpus_intact,
        "a failed run must leave the published corpus exactly as it was"
    );
    assert_eq!(
        report.atomic_publication.scratch_left_behind, 0,
        "a failed run left staging directories behind"
    );
    assert!(
        report.reference.is_none(),
        "no reference sampler was asked for"
    );
    assert!(!report.host.os.is_empty(), "the host must be identified");
}

#[test]
fn a_soak_report_renders_as_committable_evidence() {
    let temp = TempDir::new("soak-report");
    let report = soak(&config(temp.path(), None)).expect("run the soak");

    let json = report.to_json().expect("encode the report");
    let markdown = report.to_markdown();

    let parsed: serde_json::Value = serde_json::from_str(&json).expect("the report is JSON");
    assert_eq!(parsed["host"]["os"], serde_json::json!(report.host.os));
    assert_eq!(parsed["rounds"].as_array().expect("rounds").len(), 2);
    assert_eq!(parsed["source_unchanged"], serde_json::json!(true));
    assert!(markdown.contains("| round |"), "{markdown}");
    assert!(markdown.contains(&report.host.arch), "{markdown}");
    assert!(
        markdown.contains("no source corpus mutation"),
        "the evidence must state the immutability result: {markdown}"
    );
}

#[test]
fn a_soak_run_compares_refinery_with_the_stored_reference() {
    let temp = TempDir::new("soak-reference");
    let golden = repository("parity/golden");

    let report = soak(&config(temp.path(), Some(golden))).expect("run the soak");

    let reference = report
        .reference
        .as_ref()
        .expect("the stored sampler was reported");
    assert_eq!(reference.label, "typescript");
    assert_eq!(reference.elapsed_ms, 17);
    assert_eq!(report.reference_records_written, Some(392));
    assert_eq!(report.rounds[0].published.records_read, 800);
    let markdown = report.to_markdown();
    assert!(markdown.contains("| typescript |"), "{markdown}");
    for named in [
        "`parity/grq_sampler.ts` at commit `08a6e8c0e757635a3175450155844617699c40c0`",
        "`linux`/`aarch64` (6 cpus, peak RSS method `proc-vmhwm`)",
        "docs/evidence/soak-linux-aarch64-consumer.json",
    ] {
        assert!(markdown.contains(named), "{named} is missing: {markdown}");
    }
    assert!(
        markdown.contains("This run's peak RSS is sampled"),
        "{markdown}"
    );
    assert!(report.consumer.is_none(), "no consumer check was asked for");
}

#[test]
fn a_soak_that_cannot_run_its_consumer_check_fails() {
    let temp = TempDir::new("soak-consumer-missing");
    let mut unrunnable = config(temp.path(), None);
    unrunnable.consumer = Some(temp.path().join("missing-parity"));

    // Without Deno, or with no directory to start it in, the spawn fails.
    match soak(&unrunnable).expect_err("an unrun consumer check is not evidence") {
        SoakError::Spawn { program, .. } => assert_eq!(program, "deno"),
        other => panic!("expected a spawn failure, got {other:?}"),
    }
}

/// The detail of the stored-reference invariant a soak over `golden` breaks.
fn refusal(mut config: SoakConfig, golden: PathBuf) -> String {
    config.reference = Some(golden);
    match soak(&config).expect_err("the stored reference must be refused") {
        SoakError::Invariant { check, detail } => {
            assert_eq!(check, "stored reference");
            detail
        }
        other => panic!("expected an invariant, got {other:?}"),
    }
}

#[test]
fn a_soak_refuses_a_stored_reference_read_from_another_corpus() {
    let temp = TempDir::new("soak-reference-source");
    let golden = edited_reference(
        &temp.path().join("golden"),
        Some(SYNTHETIC_STORED_AS),
        |record| {
            record["source"]["files"][0]["sha256"] = serde_json::json!("0".repeat(64));
        },
    );

    let detail = refusal(config(temp.path(), None), golden);

    assert!(
        detail.contains("source corpus") && detail.contains("shard-000.bin"),
        "{detail}"
    );
}

#[test]
fn a_soak_refuses_a_stored_reference_that_read_another_record_count() {
    let temp = TempDir::new("soak-reference-count");
    let golden = edited_reference(
        &temp.path().join("golden"),
        Some(SYNTHETIC_STORED_AS),
        |record| {
            record["records_read"] = serde_json::json!(799);
        },
    );

    let detail = refusal(config(temp.path(), None), golden);

    assert!(
        detail.contains("read 800 records") && detail.contains("read 799"),
        "{detail}"
    );
}

#[test]
fn a_soak_refuses_a_stored_reference_that_published_another_file_name() {
    let temp = TempDir::new("soak-reference-name");
    let golden = edited_reference(
        &temp.path().join("golden"),
        Some(SYNTHETIC_STORED_AS),
        |record| {
            record["output"]["name"] = serde_json::json!("sample-51.bin");
        },
    );

    let detail = refusal(config(temp.path(), None), golden);

    assert!(
        detail.contains("published sample-50.bin") && detail.contains("sample-51.bin"),
        "{detail}"
    );
}

#[test]
fn a_soak_refuses_inputs_with_no_stored_result() {
    let temp = TempDir::new("soak-reference-unstored");
    let mut unstored = config(temp.path(), None);
    unstored.records_per_shard = 401;

    let detail = refusal(unstored, repository("parity/golden"));

    assert!(
        detail.contains("no result is stored for 2 inputs + 1 outputs, 2 shards × 401 records"),
        "{detail}"
    );
    assert!(!temp.path().join("logs").exists(), "no work was started");
    assert!(!temp.path().join("trainData-binary").exists());
}

#[test]
fn committed_evidence_that_measured_its_reference_still_loads() {
    let path = repository("docs/evidence/soak-linux-aarch64.json");
    let committed: SoakReport =
        serde_json::from_slice(&fs::read(path).expect("read the committed report"))
            .expect("the committed report still loads");

    assert!(committed.reference.is_some());
    assert!(committed.reference_origin.is_none());
    assert!(!committed.to_markdown().contains("stored result"));
}
