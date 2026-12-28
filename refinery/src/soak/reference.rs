//! The stored results of the retired Deno sampler.
//!
//! GRQ's sampler is no longer run. What it published over the harnesses'
//! corpora, and what it last cost, are kept in `parity/golden/`: a
//! `reference.json` index beside the outputs small enough to commit. A stored
//! output is verified against the index whenever it is loaded, and a stored
//! result only answers for the corpus it was read from
//! ([`StoredResult::check_source`]).

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::{CorpusDigest, FileDigest, HostFacts, SoakError};
use crate::corpus::RecordShape;
use crate::manifest::Checksum;

/// The index file inside a stored reference directory.
const INDEX_FILE: &str = "reference.json";

/// The invariant every refusal here is reported under.
const CHECK: &str = "stored reference";

/// Which rule built a stored result's corpus.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CorpusRule {
    /// The parity harness' fixture records.
    Fixture,
    /// [`crate::corpus::write_synthetic_corpus`].
    Synthetic,
}

/// The corpus a stored figure was taken over.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct StoredCorpus {
    /// The rule that built it.
    pub rule: CorpusRule,
    /// Input values per record.
    pub inputs: usize,
    /// Output values per record.
    pub outputs: usize,
    /// Corpus files.
    pub shards: usize,
    /// Records in each of them.
    pub records_per_shard: usize,
}

impl StoredCorpus {
    /// The inputs in words, for a refusal.
    fn describe(&self, rate: f64) -> String {
        format!(
            "{} inputs + {} outputs, {} shards × {} records at rate {rate}",
            self.inputs, self.outputs, self.shards, self.records_per_shard
        )
    }
}

/// What the retired sampler published for one corpus and rate.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct StoredResult {
    /// The corpus it read.
    pub corpus: StoredCorpus,
    /// The rate it sampled at.
    pub rate: f64,
    /// The source corpus, digested after the sampler had run over it.
    pub source: CorpusDigest,
    /// Records it read.
    pub records_read: u64,
    /// Records it published.
    pub records_written: u64,
    /// The file it published.
    pub output: FileDigest,
    /// The committed copy of that file; `null` when it is too large to commit.
    #[serde(deserialize_with = "Option::deserialize")]
    pub stored_as: Option<String>,
}

impl StoredResult {
    /// Refuses a corpus other than the one this result was read from.
    ///
    /// # Errors
    ///
    /// Returns [`SoakError::Invariant`] naming the file that differs.
    pub fn check_source(&self, built: &CorpusDigest) -> Result<(), SoakError> {
        if built == &self.source {
            return Ok(());
        }
        let differs = self
            .source
            .files
            .iter()
            .find(|file| !built.files.contains(file))
            .or_else(|| {
                built
                    .files
                    .iter()
                    .find(|file| !self.source.files.contains(file))
            })
            .map_or("the file order", |file| file.name.as_str());
        Err(SoakError::invariant(
            CHECK,
            format!("the source corpus is not the one the retired sampler read: {differs} differs"),
        ))
    }
}

/// What the retired sampler last cost over one corpus and rate, on one host.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct StoredTiming {
    /// The corpus it read.
    pub corpus: StoredCorpus,
    /// The rate it sampled at.
    pub rate: f64,
    /// The host it was measured on.
    pub host: HostFacts,
    /// How many runs the figure is the fastest of.
    pub repeats: usize,
    /// Wall-clock, in milliseconds.
    pub elapsed_ms: u64,
    /// Peak resident set size in KiB; `null` when it was not sampled.
    #[serde(deserialize_with = "Option::deserialize")]
    pub peak_rss_kib: Option<u64>,
    /// How that peak was obtained.
    pub peak_rss_method: String,
    /// The report or CI run the figure was copied from.
    pub taken_from: String,
}

/// Where a report's reference figures came from, when they were not measured
/// by the run that reports them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredOrigin {
    /// The retired sampler's script.
    pub script: String,
    /// The commit that script was last run at.
    pub commit: String,
    /// The host its timing was measured on.
    pub host: HostFacts,
    /// The report or CI run the timing was copied from.
    pub taken_from: String,
}

impl StoredOrigin {
    /// The sentence a report states the origin in. `peak_rss_method` is how the
    /// stored peak was obtained, which another host may do differently.
    #[must_use]
    pub fn sentence(&self, peak_rss_method: &str) -> String {
        format!(
            "The `typescript` row was not measured in this run: it is the stored result of the \
             retired Deno sampler (`{}` at commit `{}`), with its last measured timing from \
             `{}`/`{}` ({} cpus, peak RSS method `{peak_rss_method}`) — {}.",
            self.script,
            self.commit,
            self.host.os,
            self.host.arch,
            self.host
                .cpu_count
                .map_or_else(|| "unknown".to_string(), |count| count.to_string()),
            self.taken_from,
        )
    }
}

/// The script and commit the stored results were recorded from.
#[derive(Debug, Clone, Deserialize)]
struct Provenance {
    script: String,
    commit: String,
}

/// Whether `name` can only be an entry directly inside the reference directory:
/// ASCII letters, digits, `-`, `_` and `.`, not starting with a `.`.
fn is_plain_file_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('.')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

/// The index as it is written on disk.
#[derive(Debug, Deserialize)]
struct Index {
    provenance: Provenance,
    results: Vec<StoredResult>,
    timings: Vec<StoredTiming>,
}

/// A loaded and verified stored reference directory.
#[derive(Debug)]
pub struct StoredReference {
    directory: PathBuf,
    index: Index,
}

impl StoredReference {
    /// Loads `directory`, verifying every stored result against the index.
    ///
    /// # Errors
    ///
    /// Returns [`SoakError::Io`] or [`SoakError::Json`] when the index or a
    /// stored output cannot be read, [`SoakError::Corpus`] when a result's
    /// record shape is not a valid one, and [`SoakError::Invariant`] when a
    /// result's counts disagree with its size, or [`Self::output`] refuses its
    /// stored file.
    pub fn load(directory: impl AsRef<Path>) -> Result<Self, SoakError> {
        let directory = directory.as_ref().to_path_buf();
        let path = directory.join(INDEX_FILE);
        let bytes = fs::read(&path).map_err(|e| SoakError::io(&path, e))?;
        let reference = Self {
            index: serde_json::from_slice(&bytes)?,
            directory,
        };

        for result in &reference.index.results {
            let record =
                RecordShape::new(result.corpus.inputs, result.corpus.outputs)?.bytes_per_record();
            if result.records_written.checked_mul(record as u64) != Some(result.output.bytes) {
                return Err(SoakError::invariant(
                    CHECK,
                    format!(
                        "{} ({}): {} records of {record} bytes are not the {} bytes recorded",
                        result.output.name,
                        result.corpus.describe(result.rate),
                        result.records_written,
                        result.output.bytes
                    ),
                ));
            }
            if result.stored_as.is_some() {
                reference.output(result)?;
            }
        }
        Ok(reference)
    }

    /// The result recorded for `corpus` sampled at `rate`.
    ///
    /// # Errors
    ///
    /// Returns [`SoakError::Invariant`] when nothing is stored for those
    /// inputs.
    pub fn result(&self, corpus: &StoredCorpus, rate: f64) -> Result<&StoredResult, SoakError> {
        self.index
            .results
            .iter()
            .find(|result| &result.corpus == corpus && result.rate == rate)
            .ok_or_else(|| {
                let stored: Vec<String> = self
                    .index
                    .results
                    .iter()
                    .filter(|result| result.corpus.rule == corpus.rule)
                    .map(|result| result.corpus.describe(result.rate))
                    .collect();
                SoakError::invariant(
                    CHECK,
                    format!(
                        "no result is stored for {}; stored for this corpus rule: [{}]; other \
                         inputs need `--no-reference`",
                        corpus.describe(rate),
                        stored.join("; ")
                    ),
                )
            })
    }

    /// The timing for `corpus` at `rate`: this platform's when one is stored,
    /// otherwise another host's, which a report then names.
    ///
    /// # Errors
    ///
    /// Returns [`SoakError::Invariant`] when no timing is stored for those
    /// inputs.
    pub fn timing(&self, corpus: &StoredCorpus, rate: f64) -> Result<&StoredTiming, SoakError> {
        self.timing_for(corpus, rate, &HostFacts::detect())
    }

    fn timing_for(
        &self,
        corpus: &StoredCorpus,
        rate: f64,
        host: &HostFacts,
    ) -> Result<&StoredTiming, SoakError> {
        let matching = || {
            self.index
                .timings
                .iter()
                .filter(|timing| &timing.corpus == corpus && timing.rate == rate)
        };
        matching()
            .find(|timing| timing.host.same_platform(host))
            .or_else(|| matching().next())
            .ok_or_else(|| {
                SoakError::invariant(
                    CHECK,
                    format!(
                        "no timing is stored for {}; other inputs need `--no-reference`",
                        corpus.describe(rate)
                    ),
                )
            })
    }

    /// The bytes of a committed output, verified against the index.
    ///
    /// # Errors
    ///
    /// Returns [`SoakError::Io`] when the file cannot be read and
    /// [`SoakError::Invariant`] when none is committed, its name is not a
    /// plain file name, it is not a regular file, or its size or SHA-256 is not the recorded one.
    pub fn output(&self, result: &StoredResult) -> Result<Vec<u8>, SoakError> {
        let name = result.stored_as.as_ref().ok_or_else(|| {
            SoakError::invariant(
                CHECK,
                format!(
                    "the output for {} is not committed, only its checksum",
                    result.corpus.describe(result.rate)
                ),
            )
        })?;
        if !is_plain_file_name(name) {
            return Err(SoakError::invariant(
                CHECK,
                format!("{INDEX_FILE} names {name:?}, which is not a plain file name"),
            ));
        }
        let path = self.directory.join(name);
        // Not followed: a link here could lead out of the directory.
        let found = fs::symlink_metadata(&path).map_err(|e| SoakError::io(&path, e))?;
        if !found.is_file() {
            return Err(SoakError::invariant(
                CHECK,
                format!("{} is not a regular file", path.display()),
            ));
        }
        let bytes = fs::read(&path).map_err(|e| SoakError::io(&path, e))?;
        if bytes.len() as u64 != result.output.bytes {
            return Err(SoakError::invariant(
                CHECK,
                format!(
                    "{}: its size is {} bytes, {INDEX_FILE} records {}",
                    path.display(),
                    bytes.len(),
                    result.output.bytes
                ),
            ));
        }
        let sha256 = Checksum::of_file(&path)?.value;
        if sha256 != result.output.sha256 {
            return Err(SoakError::invariant(
                CHECK,
                format!(
                    "{}: its SHA-256 is {sha256}, {INDEX_FILE} records {}",
                    path.display(),
                    result.output.sha256
                ),
            ));
        }
        Ok(bytes)
    }
}

/// Everything a harness reports the retired sampler with.
#[derive(Debug)]
pub(crate) struct ResolvedReference {
    pub(crate) result: StoredResult,
    pub(crate) timing: StoredTiming,
    pub(crate) origin: StoredOrigin,
}

/// Loads `directory` and resolves what is stored for a synthetic corpus.
pub(crate) fn resolve_synthetic(
    directory: &Path,
    shape: RecordShape,
    shards: usize,
    records_per_shard: usize,
    rate: f64,
) -> Result<ResolvedReference, SoakError> {
    let reference = StoredReference::load(directory)?;
    let corpus = StoredCorpus {
        rule: CorpusRule::Synthetic,
        inputs: shape.inputs(),
        outputs: shape.outputs(),
        shards,
        records_per_shard,
    };
    let result = reference.result(&corpus, rate)?.clone();
    let timing = reference.timing(&corpus, rate)?.clone();
    let origin = StoredOrigin {
        script: reference.index.provenance.script.clone(),
        commit: reference.index.provenance.commit.clone(),
        host: timing.host.clone(),
        taken_from: timing.taken_from.clone(),
    };
    Ok(ResolvedReference {
        result,
        timing,
        origin,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn corpus() -> StoredCorpus {
        StoredCorpus {
            rule: CorpusRule::Synthetic,
            inputs: 2,
            outputs: 1,
            shards: 2,
            records_per_shard: 400,
        }
    }

    fn host(os: &str, arch: &str) -> HostFacts {
        HostFacts {
            os: os.to_string(),
            arch: arch.to_string(),
            family: "unix".to_string(),
            cpu_count: Some(4),
        }
    }

    fn timing(os: &str, arch: &str) -> StoredTiming {
        StoredTiming {
            corpus: corpus(),
            rate: 0.5,
            host: host(os, arch),
            repeats: 1,
            elapsed_ms: 17,
            peak_rss_kib: None,
            peak_rss_method: "proc-vmhwm".to_string(),
            taken_from: "a report".to_string(),
        }
    }

    fn reference(timings: Vec<StoredTiming>) -> StoredReference {
        StoredReference {
            directory: PathBuf::new(),
            index: Index {
                provenance: Provenance {
                    script: "script".to_string(),
                    commit: "commit".to_string(),
                },
                results: Vec::new(),
                timings,
            },
        }
    }

    #[test]
    fn prefers_the_timing_of_this_platform_and_otherwise_takes_the_first() {
        let reference = reference(vec![timing("linux", "x86_64"), timing("macos", "aarch64")]);

        let same = reference
            .timing_for(&corpus(), 0.5, &host("macos", "aarch64"))
            .expect("a timing");
        assert_eq!(same.host.os, "macos");
        let other = reference
            .timing_for(&corpus(), 0.5, &host("linux", "aarch64"))
            .expect("a timing");
        assert_eq!(other.host.arch, "x86_64");

        let error = reference
            .timing_for(&corpus(), 0.25, &host("linux", "x86_64"))
            .expect_err("nothing stored at that rate");
        assert!(
            error.to_string().contains(
                "no timing is stored for 2 inputs + 1 outputs, 2 shards × 400 records at rate 0.25"
            ),
            "{error}"
        );
    }

    fn file(name: &str) -> FileDigest {
        FileDigest {
            name: name.to_string(),
            bytes: 4704,
            sha256: String::new(),
        }
    }

    fn result(source: &[&str], stored_as: Option<&str>) -> StoredResult {
        StoredResult {
            corpus: corpus(),
            rate: 0.5,
            source: digest(source),
            records_read: 800,
            records_written: 392,
            output: file("sample-50.bin"),
            stored_as: stored_as.map(str::to_string),
        }
    }

    fn digest(names: &[&str]) -> CorpusDigest {
        CorpusDigest {
            files: names.iter().map(|name| file(name)).collect(),
        }
    }

    #[test]
    fn names_what_differs_in_a_source_corpus() {
        let stored = result(&["a.bin", "b.bin"], None);

        stored
            .check_source(&digest(&["a.bin", "b.bin"]))
            .expect("the same corpus");
        for (built, named) in [
            (vec!["a.bin"], "b.bin differs"),
            (vec!["a.bin", "b.bin", "c.bin"], "c.bin differs"),
            (vec!["b.bin", "a.bin"], "the file order differs"),
        ] {
            let error = stored
                .check_source(&digest(&built))
                .expect_err("another corpus");
            assert!(error.to_string().contains(named), "{built:?}: {error}");
        }
    }

    #[test]
    fn states_where_the_stored_figures_came_from() {
        let mut origin = StoredOrigin {
            script: "parity/grq_sampler.ts".to_string(),
            commit: "abc123".to_string(),
            host: host("macos", "aarch64"),
            taken_from: "CI run 7".to_string(),
        };
        assert_eq!(
            origin.sentence("ps-rss-sampled"),
            "The `typescript` row was not measured in this run: it is the stored result of the \
             retired Deno sampler (`parity/grq_sampler.ts` at commit `abc123`), with its last \
             measured timing from `macos`/`aarch64` (4 cpus, peak RSS method `ps-rss-sampled`) — \
             CI run 7."
        );

        origin.host.cpu_count = None;
        assert!(origin.sentence("ps-rss-sampled").contains("(unknown cpus,"));
    }

    #[test]
    fn refuses_an_output_name_that_could_leave_the_directory() {
        for name in [
            "",
            ".",
            "..",
            ".hidden",
            "../sample-50.bin",
            "missing/../../sample-50.bin",
            "inner/sample-50.bin",
            "/etc/hostname",
            "..\\sample-50.bin",
        ] {
            let error = reference(Vec::new())
                .output(&result(&[], Some(name)))
                .expect_err("only a plain file name is joined to the directory");
            assert!(
                error.to_string().contains("not a plain file name"),
                "{name:?}: {error}"
            );
        }
        assert!(is_plain_file_name("fixture-1x200_sample-50.bin"));
    }

    #[test]
    fn refuses_to_read_an_output_that_is_not_committed() {
        let error = reference(Vec::new())
            .output(&result(&[], None))
            .expect_err("only its checksum is stored");
        assert!(
            error
                .to_string()
                .contains("is not committed, only its checksum"),
            "{error}"
        );
    }

    #[test]
    fn refuses_a_record_that_omits_a_nullable_field() {
        let mut result = serde_json::json!({
            "corpus": {
                "rule": "synthetic",
                "inputs": 2,
                "outputs": 1,
                "shards": 2,
                "records_per_shard": 400,
            },
            "rate": 0.5,
            "source": { "files": [] },
            "records_read": 800,
            "records_written": 392,
            "output": { "name": "sample-50.bin", "bytes": 4704, "sha256": "" },
        });
        let error = serde_json::from_value::<StoredResult>(result.clone())
            .expect_err("an omitted stored_as is not a null one");
        assert!(
            error.to_string().contains("missing field `stored_as`"),
            "{error}"
        );
        result["stored_as"] = serde_json::Value::Null;
        serde_json::from_value::<StoredResult>(result).expect("an explicit null is accepted");

        let mut timing = serde_json::json!({
            "corpus": {
                "rule": "synthetic",
                "inputs": 2,
                "outputs": 1,
                "shards": 2,
                "records_per_shard": 400,
            },
            "rate": 0.5,
            "host": host("linux", "aarch64"),
            "repeats": 1,
            "elapsed_ms": 17,
            "peak_rss_method": "proc-vmhwm",
            "taken_from": "a report",
        });
        let error = serde_json::from_value::<StoredTiming>(timing.clone())
            .expect_err("an omitted peak_rss_kib is not a null one");
        assert!(
            error.to_string().contains("missing field `peak_rss_kib`"),
            "{error}"
        );
        timing["peak_rss_kib"] = serde_json::Value::Null;
        serde_json::from_value::<StoredTiming>(timing).expect("an explicit null is accepted");
    }
}
