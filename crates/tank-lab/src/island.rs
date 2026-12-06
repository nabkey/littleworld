//! `IslandSession`: a whole small island of free minds in the browser. A thin shell over
//! `tank_probe::island::Island`.

use serde_json::{Value, json};
use tank_brain::genome_file;
use tank_probe::island::{Island, IslandOpts, terrain_codes};
use wasm_bindgen::prelude::*;

use crate::{base_config, decode_pack, err, panic_hook};

#[wasm_bindgen]
pub struct IslandSession {
    island: Island,
}

#[wasm_bindgen]
impl IslandSession {
    /// `opts`: JSON `{seed, size, founders, plenty, floor}`. `pack`: a genome pack, or
    /// empty for random founders.
    #[wasm_bindgen(constructor)]
    pub fn new(opts: &str, pack: &[u8]) -> Result<IslandSession, JsError> {
        panic_hook();
        let o: Value = serde_json::from_str(opts).map_err(err)?;
        let num = |k: &str, default: f64| o.get(k).and_then(Value::as_f64).unwrap_or(default);
        let base = base_config();
        let genomes = decode_pack(&base, pack).map_err(err)?;
        let opts = IslandOpts {
            seed: num("seed", 9.0).max(0.0) as u64,
            size: num("size", 48.0).max(0.0) as u32,
            founders: num("founders", 80.0).max(0.0) as u32,
            plenty: num("plenty", 0.0) as f32,
            floor: num("floor", 0.0).max(0.0) as u32,
        };
        Ok(IslandSession {
            island: Island::new(&base, opts, &genomes).map_err(err)?,
        })
    }

    pub fn step(&mut self, ticks: u32) {
        for _ in 0..ticks {
            self.island.step();
        }
    }

    pub fn size(&self) -> u32 {
        self.island.size()
    }

    pub fn tick(&self) -> f64 {
        self.island.world().tick as f64
    }

    pub fn terrain(&self) -> Vec<u8> {
        terrain_codes(&self.island.world().terrain)
    }

    pub fn stock(&self) -> Vec<f32> {
        self.island.stock_share()
    }

    pub fn field(&self, name: &str) -> Vec<f32> {
        self.island.field(name)
    }

    /// 12 numbers per living body.
    pub fn bodies(&self) -> Vec<f32> {
        self.island.bodies()
    }

    /// 4 numbers per thing: x, y, kind, amount.
    pub fn things(&self) -> Vec<f32> {
        self.island.things()
    }

    pub fn stats(&self) -> String {
        serde_json::to_string(&self.island.stats()).unwrap_or_default()
    }

    /// Notable events since the last call: `[[kind, x, y], ...]`.
    pub fn events(&mut self) -> String {
        let ev: Vec<Value> = self
            .island
            .drain_events()
            .into_iter()
            .map(|(n, x, y)| json!([n.name(), x, y]))
            .collect();
        Value::Array(ev).to_string()
    }

    /// The id of the body on a tile, or -1.
    pub fn body_at(&self, x: u32, y: u32) -> f64 {
        self.island.body_at(x, y).map_or(-1.0, |id| id as f64)
    }

    /// One living body as JSON, or "" if it is dead or unknown.
    pub fn body(&self, id: f64) -> String {
        if id < 0.0 {
            return String::new();
        }
        self.island
            .body(id as u64)
            .and_then(|b| serde_json::to_string(&b).ok())
            .unwrap_or_default()
    }

    /// A living body's genome file (empty if it is dead or unknown).
    pub fn genome(&self, id: f64) -> Vec<u8> {
        if id < 0.0 {
            return Vec::new();
        }
        self.island
            .genome(id as u64)
            .map(genome_file::encode)
            .unwrap_or_default()
    }

    pub fn set_deaf(&mut self, on: bool) {
        self.island.set_deaf(on);
    }

    pub fn set_plenty(&mut self, level: f32) {
        self.island.set_plenty(level);
    }
}
