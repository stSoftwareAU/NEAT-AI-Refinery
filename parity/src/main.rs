//! Can NEAT-AI open a corpus that Refinery published, and train on it?
//!
//! It gets the folder exactly as `neat_ai_refinery sample` published it: the same path, the
//! same `sample-<percent>.bin`, the same records of a fixed width. A small creature evolves
//! on it for a few generations, and is trained on it meanwhile.
//!
//! When that went well, one line of JSON says so:
//! `{"consumed":true,"error":0.04,"generations":3,"trained":2}`. For a folder that NEAT-AI
//! cannot use the program fails, with the reason on standard error.

use std::error::Error;
use std::path::PathBuf;

use clap::Parser;
use neat_ai::evolve::{Judge, Setup, evolve};
use neat_ai::neat_core::Creature;
use neat_ai::random::Numbers;
use serde_json::json;

/// Has NEAT-AI evolve and train a small creature on a corpus.
#[derive(Parser)]
struct Options {
    /// The folder that Refinery published.
    #[arg(long)]
    corpus: PathBuf,
    /// Input values per record.
    #[arg(long)]
    inputs: usize,
    /// Output values per record.
    #[arg(long)]
    outputs: usize,
}

/// A target of 0 is never reached, so the run always has all of its generations.
const RUN: &str = r#"{
    "seed": 1,
    "iterations": 3,
    "populationSize": 4,
    "threads": 1,
    "targetError": 0,
    "trainPerGen": 1,
    "discoverySampleRate": -1
}"#;

fn main() -> Result<(), Box<dyn Error>> {
    let options = Options::parse();
    let numbers = Numbers::new(Some(1));
    let first = Creature::new(options.inputs, options.outputs, &mut || numbers.next())?;

    let setup = Setup::new(RUN.parse()?, Judge::Data(options.corpus));
    let outcome = evolve(setup, first, Vec::new(), |note| eprintln!("{note:?}"))?.result?;

    let trainings = outcome.training_outcomes;
    let trained = trainings.improvements + trainings.regressions + trainings.no_change;
    if !outcome.error.is_finite() || trained == 0 {
        return Err(
            format!("no creature was scored and trained on the corpus: {outcome:?}").into(),
        );
    }
    println!(
        "{}",
        json!({
            "consumed": true,
            "error": outcome.error,
            "generations": outcome.generation,
            "trained": trained,
        })
    );
    Ok(())
}
