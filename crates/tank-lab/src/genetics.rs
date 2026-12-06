//! Free functions: genome tools and the layouts of the mind's inputs and genes. Thin
//! wrappers over `tank_probe::genetics` and `tank_probe::island::terrain_map`.

use tank_brain::genome_file;
use tank_brain::v2::MUT_GROUPS;
use tank_probe::{genetics as gx, island};
use wasm_bindgen::prelude::*;

use crate::{base_config, decode, err};

/// What the 805 inputs are (JSON).
#[wasm_bindgen]
pub fn obs_layout() -> String {
    serde_json::to_string(&gx::obs_layout(&base_config())).unwrap_or_default()
}

/// What the 6,581 genes are (JSON).
#[wasm_bindgen]
pub fn genome_layout() -> String {
    serde_json::to_string(&gx::genome_layout(&base_config())).unwrap_or_default()
}

/// The 6,581 numbers of a genome (empty bytes: the random mind of `seed`).
#[wasm_bindgen]
pub fn genome_genes(genome: &[u8], seed: u32) -> Result<Vec<f32>, JsError> {
    Ok(decode(&base_config(), genome, seed as u64)
        .map_err(err)?
        .mind)
}

/// Body traits, mutation strengths and weight sizes of a genome (JSON).
#[wasm_bindgen]
pub fn genome_info(genome: &[u8], seed: u32) -> Result<String, JsError> {
    let cfg = base_config();
    let g = decode(&cfg, genome, seed as u64).map_err(err)?;
    serde_json::to_string(&gx::info(&cfg, &g)).map_err(err)
}

/// A random founder's genome file. Its mind is the one an empty genome and this seed give.
#[wasm_bindgen]
pub fn random_genome(seed: u32) -> Vec<u8> {
    genome_file::encode(&gx::random_genome(&base_config(), seed as u64))
}

/// A child of two genomes: the real crossover, then the real mutation. A genome file.
#[wasm_bindgen]
pub fn breed(a: &[u8], b: &[u8], seed: u32) -> Result<Vec<u8>, JsError> {
    let cfg = base_config();
    let ga = decode(&cfg, a, seed as u64).map_err(err)?;
    let gb = decode(&cfg, b, seed as u64 ^ 1).map_err(err)?;
    Ok(genome_file::encode(&gx::breed(&cfg, &ga, &gb, seed as u64)))
}

/// For the same child as `breed(a, b, seed)`: per gene, 0 from A, 1 from B, 2 mutated.
#[wasm_bindgen]
pub fn breed_origin(a: &[u8], b: &[u8], seed: u32) -> Result<Vec<u8>, JsError> {
    let cfg = base_config();
    let ga = decode(&cfg, a, seed as u64).map_err(err)?;
    let gb = decode(&cfg, b, seed as u64 ^ 1).map_err(err)?;
    Ok(gx::breed_origin(&cfg, &ga, &gb, seed as u64))
}

/// One real mutation pass. `sigmas` empty: the genome's own strengths; five values: those.
#[wasm_bindgen]
pub fn mutate(genome: &[u8], seed: u32, sigmas: &[f32]) -> Result<Vec<u8>, JsError> {
    let cfg = base_config();
    let g = decode(&cfg, genome, seed as u64).map_err(err)?;
    let s = match sigmas.len() {
        0 => None,
        MUT_GROUPS => {
            let mut a = [0.0f32; MUT_GROUPS];
            a.copy_from_slice(sigmas);
            Some(a)
        }
        n => return Err(err(format!("sigmas must be empty or 5 numbers, not {n}"))),
    };
    Ok(genome_file::encode(&gx::mutate(&cfg, &g, seed as u64, s)))
}

/// The sim's own genetic distance (unrelated random minds are about 1.95 apart).
#[wasm_bindgen]
pub fn genome_distance(a: &[u8], b: &[u8]) -> Result<f32, JsError> {
    let cfg = base_config();
    let ga = decode(&cfg, a, 0).map_err(err)?;
    let gb = decode(&cfg, b, 1).map_err(err)?;
    Ok(gx::distance(&cfg, &ga, &gb))
}

/// Terrain codes of the island that `size` and `seed` generate (256 and 9: the real one).
#[wasm_bindgen]
pub fn terrain_map(size: u32, seed: u32) -> Result<Vec<u8>, JsError> {
    island::terrain_map(&base_config(), size, seed as u64).map_err(err)
}
