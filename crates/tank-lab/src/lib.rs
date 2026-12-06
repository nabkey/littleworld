//! Browser bindings for the simulation: a thin wasm-bindgen shell around the pure crates.
//! Everything a page shows comes from the real `neural2` minds running under the real
//! world rules:
//!
//! - `LabSession` (`lab.rs`): one mind under study in a small arena (`tank_probe::lab`);
//! - `IslandSession` (`island.rs`): a whole small island of free minds
//!   (`tank_probe::island`);
//! - free functions (`genetics.rs`): the real breeding, mutation and distance routines,
//!   and descriptions of the 805 inputs and the 6,581 genes.

use tank_brain::{Neural2Controller, genome_file};
use tank_sim::config::Config;
use tank_sim::controller::Controller;
use tank_sim::rng::Rng;
use tank_sim::{Genome, Traits};
use wasm_bindgen::prelude::*;

mod genetics;
mod island;
mod lab;

pub use genetics::*;
pub use island::IslandSession;
pub use lab::LabSession;

/// The world config every session is built from.
const LAB_CONFIG: &str = include_str!("../lab-config.toml");

pub(crate) fn base_config() -> Config {
    Config::from_toml(LAB_CONFIG).expect("the bundled lab config parses")
}

/// A fresh random `neural2` genome with neutral body traits: a mind before any evolution.
pub(crate) fn random_mind_genome(cfg: &Config, seed: u64) -> Genome {
    let ctrl = Neural2Controller::new(cfg);
    let mut rng = Rng::from_seed(seed);
    Genome {
        traits: Traits {
            kin: [1.0, 0.0],
            grain_skill: 0.5,
            lifespan: 100_000_000,
            childhood_days: 0.0,
            surname: String::new(),
        },
        mind: ctrl.random_mind(&mut rng),
    }
}

/// A genome from a genome file's bytes; empty bytes mean a random, unevolved mind from `seed`.
pub(crate) fn decode(cfg: &Config, bytes: &[u8], seed: u64) -> Result<Genome, String> {
    if bytes.is_empty() {
        return Ok(random_mind_genome(cfg, seed));
    }
    let g = genome_file::decode(bytes)?;
    let want = tank_brain::v2::Layout2::for_config(cfg).len();
    if g.mind.len() != want {
        return Err(format!(
            "this genome has {} numbers; this build's minds have {want}",
            g.mind.len()
        ));
    }
    Ok(g)
}

/// Split a genome pack (`u32` LE count, then per genome a `u32` LE length and the file's
/// bytes) into genomes.
pub(crate) fn decode_pack(cfg: &Config, bytes: &[u8]) -> Result<Vec<Genome>, String> {
    let word = |at: usize| -> Result<usize, String> {
        bytes
            .get(at..at + 4)
            .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize)
            .ok_or_else(|| "the genome pack is cut short".to_string())
    };
    if bytes.is_empty() {
        return Ok(Vec::new());
    }
    let n = word(0)?;
    let mut at = 4;
    let mut out = Vec::with_capacity(n.min(4096));
    for _ in 0..n {
        let len = word(at)?;
        at += 4;
        let file = bytes
            .get(at..at + len)
            .ok_or_else(|| "the genome pack is cut short".to_string())?;
        at += len;
        if file.is_empty() {
            return Err("a genome in the pack is empty".into());
        }
        out.push(decode(cfg, file, 0)?);
    }
    Ok(out)
}

pub(crate) fn err(e: impl std::fmt::Display) -> JsError {
    JsError::new(&e.to_string())
}

pub(crate) fn panic_hook() {
    #[cfg(target_arch = "wasm32")]
    console_error_panic_hook::set_once();
}

#[cfg(test)]
mod tests;
