//! The benchmark run itself.
//!
//! One corpus, built once, read by every case through the real binary — the
//! build a caller would run, not an in-process shortcut, so the figures
//! include process start-up and the published manifest is available to read
//! the output size back off.

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};

use super::{
    BenchCase, BenchError, BenchReport, BenchTransform, CaseResult, CorpusFacts, Reference,
};
use crate::corpus::{write_synthetic_corpus, RecordShape};
use crate::manifest::{Manifest, ToolIdentity, MANIFEST_FILE_NAME};
use crate::soak::{
    resolve_synthetic, CorpusDigest, HostFacts, MeasuredCommand, ResolvedReference, RunMeasurement,
};

/// The retired Deno sampler's stored figures, to set beside Refinery's.
#[derive(Debug, Clone, PartialEq)]
pub struct BenchReference {
    /// The stored reference directory, `parity/golden`.
    pub directory: PathBuf,
    /// The rate it sampled at — the rate of the Refinery case it mirrors.
    pub rate: f64,
}

/// What to benchmark, and over how much.
#[derive(Debug, Clone, PartialEq)]
pub struct BenchConfig {
    /// A scratch directory the corpus and captured output are built in.
    pub workspace: PathBuf,
    /// The `neat_ai_refinery` binary to measure — the one production runs.
    pub binary: PathBuf,
    /// The record shape every case reads the corpus with.
    pub shape: RecordShape,
    /// Corpus files to build.
    pub shards: usize,
    /// Records in each of them.
    pub records_per_shard: usize,
    /// How many times each case is run; the fastest run is reported.
    pub repeats: usize,
    /// The cases to measure, in order.
    pub cases: Vec<BenchCase>,
    /// The comparison with the stored reference, when one is wanted.
    pub reference: Option<BenchReference>,
}

/// Runs one benchmark and returns the evidence it produced.
///
/// # Errors
///
/// Returns [`BenchError::Config`] when the run would measure nothing or the
/// reference has no case to mirror, [`BenchError::Measure`] when a measured
/// process cannot be started or fails, or the stored reference cannot be read,
/// fails its own checks or does not answer for this corpus, [`BenchError::Invariant`] when a case or the stored result
/// did not read the whole corpus or published bytes that disagree with its own
/// manifest, and [`BenchError::Io`] when the workspace cannot be prepared.
pub fn bench(config: &BenchConfig) -> Result<BenchReport, BenchError> {
    if config.repeats == 0 {
        return Err(BenchError::config(
            "a benchmark of zero repeats measures nothing",
        ));
    }
    if config.cases.is_empty() {
        return Err(BenchError::config(
            "a benchmark of no cases measures nothing",
        ));
    }

    // Resolved before the corpus is built, so inputs with nothing stored fail
    // without doing any work.
    let stored = config
        .reference
        .as_ref()
        .map(|wanted| resolve_reference(wanted, config))
        .transpose()?;

    let workspace = &config.workspace;
    let logs = workspace.join("logs");
    fs::create_dir_all(&logs).map_err(|e| BenchError::io(&logs, e))?;

    let source = workspace.join("trainData-binary");
    let corpus_bytes = write_synthetic_corpus(
        &source,
        config.shards,
        config.records_per_shard,
        config.shape,
    )?;
    let corpus_records = (config.shards as u64) * (config.records_per_shard as u64);

    if let Some((_, stored)) = &stored {
        stored.result.check_source(&CorpusDigest::of(&source)?)?;
        if stored.result.records_read != corpus_records {
            return Err(BenchError::invariant(
                "corpus coverage",
                format!(
                    "the stored reference read {} of the {corpus_records} records in the corpus",
                    stored.result.records_read
                ),
            ));
        }
    }

    let mut cases = Vec::with_capacity(config.cases.len());
    for case in &config.cases {
        cases.push(measure_case(case, &source, &logs, config, corpus_records)?);
    }

    let reference = stored.map(|(mirrors, stored)| Reference {
        mirrors,
        result: CaseResult {
            label: "typescript".to_string(),
            transform: format!("Sampler.ts --rate {}", stored.result.rate),
            repeats: stored.timing.repeats,
            elapsed_ms: stored.timing.elapsed_ms,
            peak_rss_kib: stored.timing.peak_rss_kib,
            peak_rss_method: stored.timing.peak_rss_method,
            input_bytes: stored.result.source.files.iter().map(|f| f.bytes).sum(),
            output_bytes: stored.result.output.bytes,
            records_read: stored.result.records_read,
            records_written: stored.result.records_written,
        },
        stored: Some(stored.origin),
    });

    Ok(BenchReport {
        tool: ToolIdentity::current(),
        host: HostFacts::detect(),
        record_shape: config.shape.into(),
        corpus: CorpusFacts {
            shards: config.shards,
            records_per_shard: config.records_per_shard,
            bytes: corpus_bytes,
        },
        repeats: config.repeats,
        cases,
        reference,
    })
}

/// Runs one case `repeats` times and reads its figures off what it published.
fn measure_case(
    case: &BenchCase,
    source: &Path,
    logs: &Path,
    config: &BenchConfig,
    corpus_records: u64,
) -> Result<CaseResult, BenchError> {
    let output = config.workspace.join(format!("out-{}", case.label));
    let args = transform_args(case, source, &output, config)?;

    let mut fastest: Option<RunMeasurement> = None;
    let mut peak_rss_kib: Option<u64> = None;
    let mut peak_rss_method = String::new();
    for repeat in 1..=config.repeats {
        let measurement =
            MeasuredCommand::new(format!("{}-{repeat}", case.label), &config.binary, logs)
                .args(args.clone())
                .measure()?;
        peak_rss_kib = match (peak_rss_kib, measurement.peak_rss_kib) {
            (Some(seen), Some(sample)) => Some(seen.max(sample)),
            (seen, sample) => seen.or(sample),
        };
        peak_rss_method.clone_from(&measurement.peak_rss_method);
        if fastest
            .as_ref()
            .is_none_or(|best| measurement.elapsed_ms < best.elapsed_ms)
        {
            fastest = Some(measurement);
        }
    }
    let fastest = fastest.ok_or_else(|| {
        BenchError::invariant("repeats", "no run was measured, despite repeats above zero")
    })?;

    let manifest = Manifest::load(output.join(MANIFEST_FILE_NAME))?;
    if manifest.source.record_count != corpus_records {
        return Err(BenchError::invariant(
            "corpus coverage",
            format!(
                "{} read {} of the {corpus_records} records in the corpus",
                case.label, manifest.source.record_count
            ),
        ));
    }
    let published = output.join(&manifest.output.file);
    let on_disk = fs::metadata(&published)
        .map_err(|e| BenchError::io(&published, e))?
        .len();
    if on_disk != manifest.output.bytes {
        return Err(BenchError::invariant(
            "published bytes",
            format!(
                "{} holds {on_disk} bytes, its manifest records {}",
                published.display(),
                manifest.output.bytes
            ),
        ));
    }

    Ok(CaseResult {
        label: case.label.clone(),
        transform: case.description(),
        repeats: config.repeats,
        elapsed_ms: fastest.elapsed_ms,
        peak_rss_kib,
        peak_rss_method,
        input_bytes: manifest.source.files.iter().map(|file| file.bytes).sum(),
        output_bytes: manifest.output.bytes,
        records_read: manifest.source.record_count,
        records_written: manifest.output.record_count,
    })
}

/// The command line a case is run as, writing a pipeline's configuration out
/// when it needs one.
fn transform_args(
    case: &BenchCase,
    source: &Path,
    output: &Path,
    config: &BenchConfig,
) -> Result<Vec<OsString>, BenchError> {
    let mut args: Vec<OsString> = vec![
        OsString::from("--source"),
        source.into(),
        OsString::from("--output"),
        output.into(),
        OsString::from("--inputs"),
        config.shape.inputs().to_string().into(),
        OsString::from("--outputs"),
        config.shape.outputs().to_string().into(),
        OsString::from("--metadata"),
        format!("bench_case={}", case.label).into(),
    ];

    match &case.transform {
        BenchTransform::Sample { rate } => args.extend([
            OsString::from("sample"),
            OsString::from("--rate"),
            rate.to_string().into(),
        ]),
        BenchTransform::Quantise { scheme } => args.extend([
            OsString::from("quantise"),
            OsString::from("--scheme"),
            scheme.into(),
        ]),
        BenchTransform::Pipeline { config: pipeline } => {
            let path = config
                .workspace
                .join(format!("{}-pipeline.json", case.label));
            fs::write(&path, pipeline.to_json()?).map_err(|e| BenchError::io(&path, e))?;
            args.extend([
                OsString::from("pipeline"),
                OsString::from("--config"),
                path.into(),
            ]);
        }
    }

    Ok(args)
}

/// The stored figures for this benchmark's corpus, with the label of the case
/// they are compared with.
fn resolve_reference(
    wanted: &BenchReference,
    config: &BenchConfig,
) -> Result<(String, ResolvedReference), BenchError> {
    let mirrors = config
        .cases
        .iter()
        .find(|case| case.sample_rate().is_some_and(|rate| rate == wanted.rate))
        .ok_or_else(|| {
            BenchError::config(format!(
                "the stored reference is wanted at rate {}, and no case in this benchmark samples at that rate",
                wanted.rate
            ))
        })?;
    let stored = resolve_synthetic(
        &wanted.directory,
        config.shape,
        config.shards,
        config.records_per_shard,
        wanted.rate,
    )?;
    Ok((mirrors.label.clone(), stored))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config() -> BenchConfig {
        BenchConfig {
            workspace: PathBuf::from("/tmp/refinery-bench-args"),
            binary: PathBuf::from("neat_ai_refinery"),
            shape: RecordShape::new(2511, 1).expect("valid shape"),
            shards: 2,
            records_per_shard: 10,
            repeats: 1,
            cases: BenchCase::standard_suite(0.05),
            reference: None,
        }
    }

    fn rendered(args: &[OsString]) -> Vec<String> {
        args.iter()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect()
    }

    #[test]
    fn a_sampling_case_runs_the_production_command_line() {
        let args = transform_args(
            &BenchCase::sample(0.05),
            Path::new("/corpus"),
            Path::new("/out"),
            &config(),
        )
        .expect("build the command line");

        assert_eq!(
            rendered(&args),
            vec![
                "--source",
                "/corpus",
                "--output",
                "/out",
                "--inputs",
                "2511",
                "--outputs",
                "1",
                "--metadata",
                "bench_case=sample",
                "sample",
                "--rate",
                "0.05",
            ]
        );
    }

    #[test]
    fn a_quantisation_case_names_its_scheme() {
        let args = transform_args(
            &BenchCase::quantise(),
            Path::new("/corpus"),
            Path::new("/out"),
            &config(),
        )
        .expect("build the command line");

        let rendered = rendered(&args);
        assert_eq!(
            &rendered[rendered.len() - 3..],
            ["quantise", "--scheme", "bfloat16"]
        );
    }

    #[test]
    fn a_pipeline_case_writes_the_configuration_it_runs() {
        let mut config = config();
        config.workspace = std::env::temp_dir().join(format!(
            "refinery-bench-pipeline-args-{}",
            std::process::id()
        ));
        fs::create_dir_all(&config.workspace).expect("create the workspace");

        let args = transform_args(
            &BenchCase::pipeline(0.05),
            Path::new("/corpus"),
            Path::new("/out"),
            &config,
        )
        .expect("build the command line");

        let rendered = rendered(&args);
        assert_eq!(rendered[rendered.len() - 2], "--config");
        let written = fs::read_to_string(&rendered[rendered.len() - 1])
            .expect("the pipeline configuration is on disk");
        let parsed = crate::pipeline::PipelineConfig::from_json(&written)
            .expect("the configuration the binary would read");
        assert_eq!(parsed.stages.len(), 2);

        fs::remove_dir_all(&config.workspace).expect("clean up");
    }
}
