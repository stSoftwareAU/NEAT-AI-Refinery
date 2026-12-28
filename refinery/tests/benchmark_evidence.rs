//! The benchmark harness (issue #14).
//!
//! Refinery's performance claims are only worth what the measurement behind
//! them is worth, so the harness that produces the numbers is itself tested:
//! every case is measured through the real binary, every figure is read back
//! off the corpus that was actually published, and a run that fails to read
//! the whole corpus is a failure rather than a fast result.
//!
//! Every assertion below calls the real API — nothing here inspects source
//! text.
//!
//! The comparison is with the stored results of the retired Deno sampler in
//! `parity/golden`, so nothing here needs Deno.

// The shared helpers serve several test binaries; not every one uses all of them.
#[allow(dead_code)]
mod common;

use std::fs;
use std::path::{Path, PathBuf};

use common::{edited_reference, repository, TempDir, SYNTHETIC_STORED_AS};
use neat_ai_refinery::bench::{
    bench, BenchCase, BenchConfig, BenchError, BenchReference, BenchReport, Comparison,
};
use neat_ai_refinery::corpus::RecordShape;
use neat_ai_refinery::soak::SoakError;

/// The binary under test, built by `cargo test`.
const BINARY: &str = env!("CARGO_BIN_EXE_neat_ai_refinery");

/// Two inputs and one output — twelve bytes a record, as the other suites use.
const INPUTS: usize = 2;
const OUTPUTS: usize = 1;

/// Corpus dimensions small enough that the suite runs in seconds.
const SHARDS: usize = 2;
const RECORDS_PER_SHARD: usize = 400;
const CORPUS_RECORDS: u64 = (SHARDS * RECORDS_PER_SHARD) as u64;

/// The rate every sampling case in these tests runs at.
const RATE: f64 = 0.5;

fn shape() -> RecordShape {
    RecordShape::new(INPUTS, OUTPUTS).expect("valid shape")
}

/// The stored reference in `directory`, sampled at the tests' rate.
fn stored_in(directory: &Path) -> Option<BenchReference> {
    Some(BenchReference {
        directory: directory.to_path_buf(),
        rate: RATE,
    })
}

/// The benchmark configuration the tests measure.
fn config(workspace: &Path, reference: Option<BenchReference>) -> BenchConfig {
    BenchConfig {
        workspace: workspace.to_path_buf(),
        binary: PathBuf::from(BINARY),
        shape: shape(),
        shards: SHARDS,
        records_per_shard: RECORDS_PER_SHARD,
        repeats: 2,
        cases: BenchCase::standard_suite(RATE),
        reference,
    }
}

/// One benchmark run over the small corpus, for the tests that only read it.
fn measured(name: &str) -> (TempDir, BenchReport) {
    let temp = TempDir::new(name);
    let report = bench(&config(temp.path(), None)).expect("run the benchmark");
    (temp, report)
}

#[test]
fn measures_every_case_in_the_standard_suite() {
    let (_temp, report) = measured("bench-suite");

    assert_eq!(
        report
            .cases
            .iter()
            .map(|case| case.label.as_str())
            .collect::<Vec<_>>(),
        vec!["sample", "quantise", "pipeline"],
        "the suite must cover the sample rate and the transform pipeline"
    );

    for case in &report.cases {
        assert!(
            case.elapsed_ms > 0,
            "{} was timed at zero milliseconds",
            case.label
        );
        assert_eq!(
            case.records_read, CORPUS_RECORDS,
            "{} did not read the whole corpus",
            case.label
        );
        assert_eq!(
            case.input_bytes, report.corpus.bytes,
            "{} read {} of the {} corpus bytes",
            case.label, case.input_bytes, report.corpus.bytes
        );
        assert!(case.output_bytes > 0, "{} published nothing", case.label);
        assert!(
            case.records_per_second() > 0.0,
            "{} reported no throughput",
            case.label
        );
        assert!(
            case.input_gib_per_second() > 0.0,
            "{} reported no read throughput",
            case.label
        );
        assert!(
            case.peak_rss_kib.is_some_and(|kib| kib > 0),
            "{} reported no peak memory",
            case.label
        );
        assert_eq!(case.repeats, 2, "{} was not repeated", case.label);
    }

    assert!(!report.host.os.is_empty(), "the host must be identified");
    assert_eq!(report.record_shape.inputs, INPUTS);
    assert!(report.reference.is_none(), "no reference was asked for");
}

#[test]
fn reports_the_output_size_each_transform_actually_published() {
    let (_temp, report) = measured("bench-output-size");

    let sample = report.case("sample").expect("the sample case was measured");
    assert!(
        sample.records_written > 0 && sample.records_written < CORPUS_RECORDS,
        "a rate of {RATE} kept {} of {CORPUS_RECORDS} records",
        sample.records_written
    );
    assert_eq!(
        sample.output_bytes,
        sample.records_written * shape().bytes_per_record() as u64,
        "the sample output size must be the records it kept"
    );

    let quantise = report
        .case("quantise")
        .expect("the quantise case was measured");
    assert_eq!(
        quantise.records_written, CORPUS_RECORDS,
        "quantisation keeps every record"
    );
    assert_eq!(
        quantise.output_bytes,
        quantise.input_bytes / 2,
        "bfloat16 halves the corpus"
    );
    assert!(
        (quantise.output_ratio() - 0.5).abs() < 1e-9,
        "quantise reported an output ratio of {}",
        quantise.output_ratio()
    );
}

#[test]
fn renders_as_committable_evidence() {
    let (_temp, report) = measured("bench-report");

    let json = report.to_json().expect("encode the report");
    let markdown = report.to_markdown();

    let parsed: serde_json::Value = serde_json::from_str(&json).expect("the report is JSON");
    assert_eq!(parsed["host"]["os"], serde_json::json!(report.host.os));
    assert_eq!(parsed["cases"].as_array().expect("cases").len(), 3);

    assert!(markdown.contains("| case |"), "{markdown}");
    assert!(markdown.contains(&report.host.arch), "{markdown}");
    assert!(
        markdown.contains("input GiB/s") && markdown.contains("peak RSS"),
        "the evidence must name the metrics it reports: {markdown}"
    );
    assert!(
        markdown.contains("records/s"),
        "the evidence must report records/s: {markdown}"
    );

    let round_tripped: BenchReport = serde_json::from_str(&json).expect("the report round-trips");
    assert_eq!(round_tripped.cases.len(), report.cases.len());
    assert_eq!(round_tripped.corpus.bytes, report.corpus.bytes);
}

#[test]
fn refuses_a_configuration_that_would_measure_nothing() {
    let temp = TempDir::new("bench-refusals");

    let mut zero_repeats = config(temp.path(), None);
    zero_repeats.repeats = 0;
    let error = bench(&zero_repeats).expect_err("zero repeats measure nothing");
    assert!(matches!(error, BenchError::Config { .. }), "{error:?}");

    let mut no_cases = config(temp.path(), None);
    no_cases.cases = Vec::new();
    let error = bench(&no_cases).expect_err("a benchmark of no cases measures nothing");
    assert!(matches!(error, BenchError::Config { .. }), "{error:?}");
}

#[test]
fn fails_loud_when_the_binary_under_measurement_cannot_run() {
    let temp = TempDir::new("bench-missing-binary");
    let mut broken = config(temp.path(), None);
    broken.binary = PathBuf::from("/does/not/exist/neat_ai_refinery");

    let error = bench(&broken).expect_err("a binary that cannot be spawned is not a fast run");

    assert!(matches!(error, BenchError::Measure { .. }), "{error:?}");
}

#[test]
fn a_baseline_comparison_passes_a_run_that_held_its_ground() {
    let (_temp, report) = measured("bench-baseline-clean");

    let comparison =
        Comparison::of(&report, &report, 0.25).expect("a report is comparable with itself");

    assert!(
        comparison.is_clean(),
        "a run compared with itself regressed: {:?}",
        comparison.regressions()
    );
    comparison
        .assert_clean()
        .expect("a clean comparison must not fail the gate");
    assert!(comparison.to_markdown().contains("| case |"));
}

#[test]
fn a_baseline_comparison_fails_loud_on_a_throughput_regression() {
    let (_temp, baseline) = measured("bench-baseline-regression");
    let mut slower = baseline.clone();
    for case in &mut slower.cases {
        case.elapsed_ms = case.elapsed_ms * 4 + 4;
    }

    let comparison = Comparison::of(&baseline, &slower, 0.25).expect("comparable reports");

    assert!(!comparison.is_clean(), "a four-times slower run passed");
    let regressions = comparison.regressions();
    assert_eq!(
        regressions.len(),
        baseline.cases.len(),
        "every case regressed: {regressions:?}"
    );
    assert!(
        regressions.iter().any(|line| line.contains("sample")),
        "{regressions:?}"
    );
    let error = comparison
        .assert_clean()
        .expect_err("a regression must fail the gate");
    assert!(matches!(error, BenchError::Regression { .. }), "{error:?}");
}

#[test]
fn a_baseline_comparison_flags_a_case_that_stopped_being_measured() {
    let (_temp, baseline) = measured("bench-baseline-missing");
    let mut narrowed = baseline.clone();
    narrowed.cases.retain(|case| case.label != "quantise");

    let comparison = Comparison::of(&baseline, &narrowed, 0.25).expect("comparable reports");

    assert!(!comparison.is_clean(), "a lost case is a lost gate");
    assert!(
        comparison
            .regressions()
            .iter()
            .any(|line| line.contains("quantise")),
        "{:?}",
        comparison.regressions()
    );
}

#[test]
fn a_baseline_comparison_refuses_a_baseline_of_another_corpus() {
    let (_temp, baseline) = measured("bench-baseline-incomparable");
    let mut other = baseline.clone();
    other.corpus.records_per_shard *= 2;
    other.corpus.bytes *= 2;

    let error =
        Comparison::of(&baseline, &other, 0.25).expect_err("two different corpora do not compare");

    assert!(matches!(error, BenchError::Config { .. }), "{error:?}");
}

#[test]
fn a_baseline_comparison_refuses_a_tolerance_it_cannot_apply() {
    let (_temp, report) = measured("bench-baseline-tolerance");

    for tolerance in [-0.1, 1.0, f64::NAN] {
        let error = Comparison::of(&report, &report, tolerance)
            .expect_err("a tolerance outside [0, 1) is not a gate");
        assert!(matches!(error, BenchError::Config { .. }), "{error:?}");
    }
}

#[test]
fn the_speedup_gate_needs_a_reference_to_gate_on() {
    let (_temp, report) = measured("bench-speedup-unmeasured");

    assert!(report.sample_speedup().is_none());
    let error = report
        .check_speedup(1.5)
        .expect_err("a gate with nothing to compare against must not pass");
    assert!(matches!(error, BenchError::Config { .. }), "{error:?}");
}

#[test]
fn compares_refinery_against_the_stored_reference_and_gates_on_it() {
    let temp = TempDir::new("bench-reference");
    let golden = repository("parity/golden");

    let report = bench(&config(temp.path(), stored_in(&golden))).expect("run the benchmark");

    let reference = report
        .reference
        .as_ref()
        .expect("the stored sampler was reported");
    assert_eq!(reference.mirrors, "sample");
    assert_eq!(reference.result.elapsed_ms, 17);
    assert_eq!(reference.result.records_read, 800);
    assert_eq!(reference.result.records_written, 392);
    assert_eq!(reference.result.output_bytes, 4704);
    let origin = reference
        .stored
        .clone()
        .expect("the figures are stored ones");

    let speedup = report.sample_speedup().expect("both are reported");
    assert!(speedup > 0.0, "the speedup was reported as {speedup}");
    let markdown = report.to_markdown();
    assert!(markdown.contains("| typescript |"), "{markdown}");
    for named in [
        "`parity/grq_sampler.ts` at commit `08a6e8c0e757635a3175450155844617699c40c0`",
        "`linux`/`aarch64` (6 cpus, peak RSS method `proc-vmhwm`)",
        "docs/evidence/soak-linux-aarch64-consumer.json",
    ] {
        assert!(markdown.contains(named), "{named} is missing: {markdown}");
    }

    // The gate is the one CI enforces: a floor it must clear, not a claim. It
    // is judged on the platform the timing was stored from, whatever this is.
    let mut there = report.clone();
    there.host = origin.host.clone();
    let error = there
        .check_speedup(speedup * 100.0)
        .expect_err("a gate above the measured speedup must fail loud");
    assert!(matches!(error, BenchError::Regression { .. }), "{error:?}");
    there
        .check_speedup(speedup / 2.0)
        .expect("a gate below the measured speedup passes");

    there.host.os = "another-os".to_string();
    let error = there
        .check_speedup(speedup / 2.0)
        .expect_err("another platform's timing cannot be gated against");
    assert!(matches!(error, BenchError::Config { .. }), "{error:?}");
}

#[test]
fn refuses_a_stored_reference_read_from_another_corpus() {
    let temp = TempDir::new("bench-reference-source");
    let golden = edited_reference(
        &temp.path().join("golden"),
        Some(SYNTHETIC_STORED_AS),
        |record| {
            record["source"]["files"][0]["sha256"] = serde_json::json!("0".repeat(64));
        },
    );

    let error = bench(&config(temp.path(), stored_in(&golden)))
        .expect_err("a result of another corpus is not a comparison");

    match error {
        BenchError::Measure {
            source: SoakError::Invariant { detail, .. },
        } => assert!(
            detail.contains("source corpus") && detail.contains("shard-000.bin"),
            "{detail}"
        ),
        other => panic!("expected the source to be refused, got {other:?}"),
    }
}

#[test]
fn refuses_a_stored_reference_that_read_another_record_count() {
    let temp = TempDir::new("bench-reference-count");
    let golden = edited_reference(
        &temp.path().join("golden"),
        Some(SYNTHETIC_STORED_AS),
        |record| {
            record["records_read"] = serde_json::json!(799);
        },
    );

    let error = bench(&config(temp.path(), stored_in(&golden)))
        .expect_err("a reference that did not read the whole corpus is not comparable");

    match error {
        BenchError::Invariant { check, detail } => {
            assert_eq!(check, "corpus coverage");
            assert!(detail.contains("799 of the 800"), "{detail}");
        }
        other => panic!("expected the count to be refused, got {other:?}"),
    }
}

#[test]
fn refuses_inputs_with_no_stored_result_before_building_a_corpus() {
    let temp = TempDir::new("bench-reference-unstored");
    let mut unstored = config(temp.path(), stored_in(&repository("parity/golden")));
    unstored.records_per_shard = 401;

    let error = bench(&unstored).expect_err("nothing is stored for this corpus");

    let message = error.to_string();
    assert!(
        message.contains("no result is stored for 2 inputs + 1 outputs, 2 shards × 401 records"),
        "{message}"
    );
    assert!(message.contains("--no-reference"), "{message}");
    assert!(!temp.path().join("trainData-binary").exists());
}

#[test]
fn refuses_a_reference_rate_no_case_samples_at() {
    let temp = TempDir::new("bench-reference-rate");
    let reference = BenchReference {
        directory: repository("parity/golden"),
        rate: 0.25,
    };

    let error = bench(&config(temp.path(), Some(reference)))
        .expect_err("a rate no case samples at has nothing to mirror");

    assert!(matches!(error, BenchError::Config { .. }), "{error:?}");
    let message = error.to_string();
    assert!(
        message.contains(
            "the stored reference is wanted at rate 0.25, and no case in this benchmark \
             samples at that rate"
        ),
        "{message}"
    );
}

#[test]
fn committed_evidence_that_measured_its_reference_still_loads() {
    let path = repository("docs/evidence/bench-linux-aarch64.json");
    let committed: BenchReport =
        serde_json::from_slice(&fs::read(path).expect("read the committed report"))
            .expect("the committed report still loads");

    let reference = committed.reference.as_ref().expect("it has a reference");
    assert!(reference.stored.is_none(), "it was measured in that run");
    let markdown = committed.to_markdown();
    assert!(!markdown.contains("stored result"), "{markdown}");
    assert!(markdown.contains("the Deno sampler does"), "{markdown}");
    assert!(Comparison::of(&committed, &committed, 0.25)
        .expect("comparable with itself")
        .is_clean());
}
