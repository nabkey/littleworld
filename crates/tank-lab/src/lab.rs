//! `LabSession`: one mind under study in a 21×21 arena. A thin shell over
//! `tank_probe::lab::Lab`.

use serde_json::json;
use tank_brain::genome_file;
use tank_probe::lab::{Hearing, Kinship, Lab, Pin, Puppet, Tool, scenes};
use tank_probe::{Arena, run as run_probe};
use tank_sim::Genome;
use tank_sim::config::Config;
use tank_sim::observe as ob;
use wasm_bindgen::prelude::*;

use crate::{base_config, decode, err, panic_hook};

#[wasm_bindgen]
pub struct LabSession {
    lab: Lab,
    base: Config,
    genome: Genome,
    seed: u64,
    learning: bool,
}

impl LabSession {
    /// The config a fresh lab is built from: the bundled one, with every learning rate
    /// zero if learning is switched off.
    fn lab_base(&self) -> Config {
        let mut c = self.base.clone();
        if !self.learning {
            c.brain.max_eta = 0.0;
            c.brain.relief_eta = 0.0;
        }
        c
    }
}

#[wasm_bindgen]
impl LabSession {
    /// A lab for a genome file's bytes (empty: a random, unevolved mind).
    #[wasm_bindgen(constructor)]
    pub fn new(genome: &[u8], seed: u32) -> Result<LabSession, JsError> {
        panic_hook();
        let base = base_config();
        let seed = seed as u64;
        let genome = decode(&base, genome, seed).map_err(err)?;
        Ok(LabSession {
            lab: Lab::new(genome.clone(), &base, seed),
            base,
            genome,
            seed,
            learning: true,
        })
    }

    /// Every scene as `[[id, title], ...]`.
    pub fn scenes() -> String {
        serde_json::to_string(&scenes::SCENES).unwrap_or_default()
    }

    /// Observation constants for reading `seen()` (see also `obs_layout`).
    pub fn layout() -> String {
        json!({
            "radius": 2,
            "tile_channels": ob::TILE_CHANNELS,
            "self_offset": ob::ObsLayout::new(2).self_offset(),
            "ch": {
                "plains": ob::CH_PLAINS, "forest": ob::CH_FOREST, "mountain": ob::CH_MOUNTAIN,
                "stock": ob::CH_STOCK, "cache_grain": ob::CH_CACHE_GRAIN,
                "cache_fruit": ob::CH_CACHE_FRUIT, "bounty": ob::CH_BOUNTY,
                "occupied": ob::CH_OCCUPIED, "kin": ob::CH_KIN, "health": ob::CH_HEALTH,
                "dependent": ob::CH_DEPENDENT, "facing_me": ob::CH_FACING_ME,
                "courting": ob::CH_COURTING, "sound": ob::CH_SOUND, "aroma": ob::CH_AROMA,
                "path": ob::CH_PATH, "death": ob::CH_DEATH, "shelter": ob::CH_SHELTER,
                "word": ob::CH_WORD,
            },
            "self": {
                "hear_word": ob::SELF_HEAR_WORD, "hear_dx": ob::SELF_HEAR_DX,
                "hear_dy": ob::SELF_HEAR_DY, "gift": ob::SELF_GIFT, "attacked": ob::SELF_ATTACKED,
            },
        })
        .to_string()
    }

    /// Start a scene afresh with the current genome (a new mind: nothing learned yet).
    /// `token` 0..8 is the word a scene's caller or voice uses; 0 is the silent control.
    pub fn load_scene(&mut self, id: &str, token: u8) -> bool {
        let mut lab = Lab::new(self.genome.clone(), &self.lab_base(), self.seed);
        if !scenes::build(&mut lab, id, token) {
            return false;
        }
        self.lab = lab;
        true
    }

    /// The seed the next `load_scene` uses (another life of the same mind).
    pub fn set_seed(&mut self, seed: u32) {
        self.seed = seed as u64;
    }

    /// Learning within a life on or off (off: every learning rate zero), from the next
    /// `load_scene`.
    pub fn set_learning(&mut self, on: bool) {
        self.learning = on;
    }

    /// Put a new genome in the subject's place, keeping the scene. Everyone's family
    /// marker is redrawn against it and the tallies restart.
    pub fn set_genome(&mut self, bytes: &[u8], seed: u32) -> Result<(), JsError> {
        self.genome = decode(&self.base, bytes, seed as u64).map_err(err)?;
        self.lab.swap_subject(self.genome.clone());
        Ok(())
    }

    /// The current subject's genome file.
    pub fn genome_bytes(&self) -> Vec<u8> {
        genome_file::encode(&self.genome)
    }

    pub fn step(&mut self, ticks: u32) {
        for _ in 0..ticks {
            self.lab.step();
        }
    }

    /// The whole lab as JSON (see `tank_probe::lab::View`).
    pub fn view(&self) -> String {
        serde_json::to_string(&self.lab.view()).unwrap_or_default()
    }

    /// 48 numbers, no JSON: the cheap per-tick readout.
    pub fn stats(&self) -> Vec<f32> {
        self.lab.stats().to_vec()
    }

    pub fn terrain(&self) -> Vec<u8> {
        self.lab.terrain_codes()
    }

    pub fn stock(&self) -> Vec<f32> {
        self.lab.stock_share()
    }

    pub fn field(&self, name: &str) -> Vec<f32> {
        self.lab.field(name)
    }

    /// The subject's last observation (after the hearing filter).
    pub fn seen(&self) -> Vec<f32> {
        self.lab.seen().to_vec()
    }

    /// That observation with the world turned clockwise by quarter turns.
    pub fn seen_rotated(&self, quarter_turns: u8) -> Vec<f32> {
        self.lab.seen_rotated(quarter_turns)
    }

    /// "If it had sensed this instead": `act[7], dir[4], item[3], say[9]` from a copy of
    /// the mind as it stood before its last think. Changes nothing.
    pub fn what_if(&self, obs: &[f32]) -> Vec<f32> {
        self.lab.what_if(obs)
    }

    /// The subject's most recent think, unrolled (JSON), or "" before its first think.
    pub fn explain(&self) -> String {
        self.lab
            .explain()
            .and_then(|e| serde_json::to_string(&e).ok())
            .unwrap_or_default()
    }

    /// The 32 values of short-term memory.
    pub fn hidden(&self) -> Vec<f32> {
        self.lab.hidden()
    }

    /// The 16 values of face memory.
    pub fn face_memory(&self) -> Vec<f32> {
        self.lab.face_memory()
    }

    /// Edit a tile. Returns "" or why nothing changed.
    pub fn apply(&mut self, tool: &str, x: u32, y: u32, token: u8, kin: &str, amp: f32) -> String {
        let kin = match kin {
            "stranger" => Kinship::Stranger,
            "neighbour" => Kinship::Neighbour,
            _ => Kinship::Kin,
        };
        match Tool::parse(tool, token, kin, amp) {
            None => format!("unknown tool {tool}"),
            Some(t) => self.lab.apply(t, x, y).err().unwrap_or_default(),
        }
    }

    pub fn set_hearing(&mut self, h: &str) {
        self.lab.settings.hearing = match h {
            "babel" => Hearing::Babel,
            "deaf" => Hearing::Deaf,
            _ => Hearing::Intact,
        };
    }

    pub fn set_hold_still(&mut self, on: bool) {
        self.lab.settings.hold_still = on;
    }

    /// Hold the subject's meters (fractions; a negative value lets that one run free).
    pub fn set_pin(&mut self, grain: f32, fruit: f32, health: f32) {
        let p = |v: f32| (v >= 0.0).then_some(v.min(1.0));
        self.lab.settings.pin = Pin {
            grain: p(grain),
            fruit: p(fruit),
            health: p(health),
        };
    }

    /// Hold the subject's pack at exactly this (`on`), or let it run free.
    pub fn set_pack(&mut self, on: bool, grain: f32, fruit: f32, ore: f32) {
        self.lab.settings.pack = on.then_some([grain, fruit, ore]);
    }

    /// Make the subject's body a puppet: "rest", "gather" or "eat" every tick whatever its
    /// mind chooses (the mind still thinks). "" hands the body back to the mind.
    pub fn set_puppet(&mut self, action: &str) {
        self.lab.settings.puppet = Puppet::parse(action);
    }

    /// Hold the Age-of-Plenty level (0 normal .. 1 full plenty: living costs 0.4×).
    pub fn set_plenty(&mut self, level: f32) {
        self.lab.settings.plenty = level.clamp(0.0, 1.0);
    }

    pub fn reset_mind(&mut self) {
        self.lab.reset_mind();
    }

    /// Zero the 32 memory values only (what it learned in this life stays).
    pub fn reset_hidden(&mut self) {
        self.lab.reset_hidden();
    }

    pub fn reset_counts(&mut self) {
        self.lab.reset_counts();
    }

    pub fn jump_to_season(&mut self, season: u32) {
        self.lab.jump_to_season(season as u64);
    }

    /// Run a probe arena (as `tank-cli probe` does) for the current genome. JSON report.
    pub fn probe(&self, arena: &str, episodes: u32, seed: u32) -> Result<String, JsError> {
        let a = Arena::parse(arena).ok_or_else(|| err(format!("unknown arena {arena}")))?;
        let r = run_probe(&self.genome, a, episodes.max(1), seed as u64, &self.base);
        serde_json::to_string(&r).map_err(err)
    }
}
