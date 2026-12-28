//! Captures the production-soak evidence the GRQ cut-over is gated on.
//!
//! ```bash
//! ./soak/run.sh                       # the whole gate, including the comparison with the retired Deno sampler
//! cargo run --release --example production_soak -- --help
//! ```
//!
//! Defaults to the production record shape (2511 inputs, 1 output), eight
//! shards of 20 000 records, a rate of 0.05 and three measured rounds. The
//! corpus is built under the system temporary directory and removed again; the
//! report is written to the evidence directory as
//! `soak-<os>-<arch>.json` and `soak-<os>-<arch>.md`.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use neat_ai_refinery::corpus::RecordShape;
use neat_ai_refinery::sample::SampleRate;
use neat_ai_refinery::soak::{soak, SoakConfig};

/// The environment variable GRQ resolves the binary with, reused here so a
/// soak measures the same build the fleet would run.
const BINARY_ENV: &str = "NEAT_AI_REFINERY_BINARY_PATH";

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("production_soak: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let options = Options::parse(env::args().skip(1))?;
    if options.help {
        println!("{USAGE}");
        return Ok(());
    }

    let workspace = env::temp_dir().join(format!("refinery-soak-{}", std::process::id()));
    fs::create_dir_all(&workspace)?;

    let config = options.config(&workspace)?;

    println!(
        "Soaking {} — {} shards × {} records at rate {}, {} round(s)",
        config.binary.display(),
        config.shards,
        config.records_per_shard,
        options.rate,
        config.rounds
    );

    // The workspace is scratch either way: a failed soak must not leave a
    // multi-gigabyte corpus behind on the host it just failed on.
    let outcome = soak(&config);
    let _ = fs::remove_dir_all(&workspace);
    let report = outcome?;

    let markdown = report.to_markdown();
    println!("\n{markdown}");

    fs::create_dir_all(&options.evidence)?;
    let stem = options
        .name
        .clone()
        .unwrap_or_else(|| format!("soak-{}-{}", report.host.os, report.host.arch));
    let json_path = options.evidence.join(format!("{stem}.json"));
    let markdown_path = options.evidence.join(format!("{stem}.md"));
    fs::write(&json_path, report.to_json()? + "\n")?;
    fs::write(&markdown_path, &markdown)?;
    println!(
        "Evidence written to {} and {}",
        json_path.display(),
        markdown_path.display()
    );
    Ok(())
}

/// The command-line surface, kept deliberately small.
const USAGE: &str = "\
production_soak — capture Refinery soak evidence for the GRQ cut-over

  --rounds N       measured sampling rounds (default 3)
  --shards N       corpus files to build (default 8)
  --records N      records per corpus file (default 20000)
  --rate R         sampling rate in (0, 1] (default 0.05)
  --inputs N       input values per record (default 2511)
  --outputs N      output values per record (default 1)
  --binary PATH    the neat_ai_refinery binary to soak
                   (default $NEAT_AI_REFINERY_BINARY_PATH, else target/release/neat_ai_refinery)
  --parity DIR     the parity/ directory: golden/ holds the stored results of the
                   retired Deno sampler, beside evolve_dir.ts
  --evidence DIR   where the report is written (default docs/evidence)
  --name STEM      file stem for the report (default soak-<os>-<arch>)
  --no-reference   skip the comparison with the stored results
  --consumer       also run evolve_dir.ts over the published corpus (needs Deno and jsr.io)
  --help";

/// The parsed options.
struct Options {
    rounds: usize,
    shards: usize,
    records: usize,
    rate: f64,
    inputs: usize,
    outputs: usize,
    binary: PathBuf,
    parity: PathBuf,
    evidence: PathBuf,
    name: Option<String>,
    no_reference: bool,
    consumer: bool,
    help: bool,
}

impl Options {
    /// Parses `--key value` pairs, failing loud on anything unrecognised.
    fn parse(argv: impl Iterator<Item = String>) -> Result<Self, String> {
        let mut options = Self::default();
        let mut argv = argv.peekable();
        while let Some(key) = argv.next() {
            match key.as_str() {
                "--help" | "-h" => options.help = true,
                "--no-reference" => options.no_reference = true,
                "--consumer" => options.consumer = true,
                _ => {
                    let value = argv
                        .next()
                        .ok_or_else(|| format!("{key} needs a value\n\n{USAGE}"))?;
                    options.set(&key, &value)?;
                }
            }
        }
        Ok(options)
    }

    /// Applies one `--key value` pair.
    fn set(&mut self, key: &str, value: &str) -> Result<(), String> {
        let count = |what: &str| -> Result<usize, String> {
            value
                .parse::<usize>()
                .map_err(|e| format!("{what} must be a whole number: {e}"))
        };
        match key {
            "--rounds" => self.rounds = count("--rounds")?,
            "--shards" => self.shards = count("--shards")?,
            "--records" => self.records = count("--records")?,
            "--inputs" => self.inputs = count("--inputs")?,
            "--outputs" => self.outputs = count("--outputs")?,
            "--rate" => {
                self.rate = value
                    .parse()
                    .map_err(|e| format!("--rate must be a number: {e}"))?;
            }
            "--binary" => self.binary = PathBuf::from(value),
            "--parity" => self.parity = PathBuf::from(value),
            "--evidence" => self.evidence = PathBuf::from(value),
            "--name" => self.name = Some(value.to_string()),
            other => return Err(format!("unrecognised option {other}\n\n{USAGE}")),
        }
        Ok(())
    }

    /// The soak these options ask for, building its corpus in `workspace`.
    fn config(&self, workspace: &Path) -> Result<SoakConfig, Box<dyn std::error::Error>> {
        Ok(SoakConfig {
            workspace: workspace.to_path_buf(),
            binary: self.binary.clone(),
            shape: RecordShape::new(self.inputs, self.outputs)?,
            shards: self.shards,
            records_per_shard: self.records,
            rate: SampleRate::new(self.rate)?,
            rounds: self.rounds,
            reference: self.reference(),
            consumer: self.consumer(),
        })
    }

    /// The stored results to compare with, unless switched off.
    fn reference(&self) -> Option<PathBuf> {
        (!self.no_reference).then(|| self.parity.join("golden"))
    }

    /// Where `evolve_dir.ts` lives, when the consumer check was asked for.
    fn consumer(&self) -> Option<PathBuf> {
        self.consumer.then(|| self.parity.clone())
    }
}

impl Default for Options {
    fn default() -> Self {
        let root = repository_root();
        Self {
            rounds: 3,
            shards: 8,
            records: 20_000,
            rate: 0.05,
            inputs: 2511,
            outputs: 1,
            binary: env::var_os(BINARY_ENV).map_or_else(
                || root.join("target/release/neat_ai_refinery"),
                PathBuf::from,
            ),
            parity: root.join("parity"),
            evidence: root.join("docs/evidence"),
            name: None,
            no_reference: false,
            consumer: false,
            help: false,
        }
    }
}

/// The workspace root this example was built from.
fn repository_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap_or(Path::new("."))
        .to_path_buf()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The reference and consumer directories a command line soaks with.
    fn directories(flags: &[&str]) -> (Option<PathBuf>, Option<PathBuf>) {
        let argv = ["--parity", "/parity"].iter().chain(flags);
        let config = Options::parse(argv.map(ToString::to_string))
            .expect("known options")
            .config(Path::new("/workspace"))
            .expect("a valid soak");
        (config.reference, config.consumer)
    }

    #[test]
    fn the_stored_reference_and_the_consumer_check_are_chosen_separately() {
        let golden = Some(PathBuf::from("/parity/golden"));
        let parity = Some(PathBuf::from("/parity"));

        assert_eq!(directories(&[]), (golden.clone(), None));
        assert_eq!(directories(&["--consumer"]), (golden, parity.clone()));
        assert_eq!(directories(&["--no-reference"]), (None, None));
        assert_eq!(
            directories(&["--consumer", "--no-reference"]),
            (None, parity)
        );
    }
}
