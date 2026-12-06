//! Scenario tests: one or more per behaviour.

use std::collections::{BTreeMap, BTreeSet};

use crate::actions::{Action, Choice, Dir, FailReason, Item};
use crate::body::{BodyId, DeathCause, Genome, Traits, kin_similarity};
use crate::config::Config;
use crate::controller::{Controller, RandomController, ThinkInput};
use crate::events::{EventKind, TickEvents};
use crate::observe::{self, ObsLayout};
use crate::rng::Rng;
use crate::terrain::{Kind, Terrain};
use crate::world::World;

mod bodies;
mod bounties;
mod family;
mod land;
mod population;
mod senses;

/// Plays fixed choices per body id; everyone else rests. Records who it saw.
#[derive(Default)]
struct Script {
    plan: BTreeMap<u64, Choice>,
    seen: Vec<(u64, Vec<u64>)>,
    last_obs: BTreeMap<u64, Vec<f32>>,
}

impl Script {
    fn set(&mut self, id: BodyId, action: Action, dir: Dir, item: Item, signal: u8) {
        self.plan.insert(
            id.0,
            Choice {
                action,
                dir,
                item,
                signal,
            },
        );
    }
    fn clear(&mut self) {
        self.plan.clear();
    }
}

impl Controller for Script {
    fn name(&self) -> &'static str {
        "script"
    }
    fn think(&mut self, input: &ThinkInput, out: &mut [Choice]) {
        self.seen.push((input.tick, input.ids.to_vec()));
        let l = input.layout.len();
        for (k, c) in out.iter_mut().enumerate() {
            *c = self.plan.get(&input.ids[k]).copied().unwrap_or_default();
            self.last_obs
                .insert(input.ids[k], input.obs[k * l..(k + 1) * l].to_vec());
        }
    }
}

fn quiet_config() -> Config {
    let mut c = Config::default();
    c.engine.founders = 0;
    c.engine.population_floor = 0;
    c.engine.plenty_years = 0.0;
    // Scripted bodies are placed newborn; most tests want them able to breed solo.
    c.engine.asexual_taper = false;
    c.actions.maturity_days = 0.0;
    c.engine.childhood = false;
    c.world.bounty_per_day = 0.0;
    c.body.start_meters = 0.95;
    c
}

/// A flat island: border of deep water, everything else `land`.
fn flat(w: u32, h: u32, land: Kind) -> Terrain {
    let mut kind = vec![land; (w * h) as usize];
    for y in 0..h {
        for x in 0..w {
            if x == 0 || y == 0 || x == w - 1 || y == h - 1 {
                kind[(y * w + x) as usize] = Kind::DeepWater;
            }
        }
    }
    Terrain::from_kinds(w, h, kind, vec![false; (w * h) as usize])
}

fn genome(grain_skill: f32) -> Genome {
    Genome {
        traits: Traits {
            kin: [1.0, 0.0],
            grain_skill,
            lifespan: 1_000_000,
            childhood_days: 0.0,
            surname: String::new(),
        },
        mind: vec![],
    }
}

fn world(cfg: Config, kind: Kind) -> World {
    World::empty(cfg, flat(16, 16, kind))
}

fn slot(w: &World, id: BodyId) -> usize {
    w.slot_of(id).expect("alive") as usize
}

// ---------------- world-terrain ----------------

// ---------------- agent-body ----------------

// ---------------- agent-actions ----------------

// ---------------- sim-engine ----------------

fn hash_run(threads: usize, ticks: u64) -> Vec<u64> {
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(threads)
        .build()
        .unwrap();
    pool.install(|| {
        let mut ctrl = RandomController;
        let mut cfg = Config::default();
        cfg.world.width = 96;
        cfg.world.height = 96;
        cfg.engine.founders = 400;
        let mut w = World::new(cfg, &mut ctrl).unwrap();
        (0..ticks)
            .map(|_| {
                w.step(&mut ctrl);
                w.state_hash()
            })
            .collect()
    })
}

// ---------------- lineage roots ----------------

fn born_in(ev: &crate::events::TickEvents) -> Option<BodyId> {
    ev.events.iter().find_map(|e| match e.kind {
        EventKind::Born { id, .. } => Some(id),
        _ => None,
    })
}

// ---------------- Age of Plenty taper ----------------

// ---------------- food-keeping ----------------

fn gathered(ev: &TickEvents) -> f32 {
    ev.events
        .iter()
        .filter_map(|e| match e.kind {
            EventKind::Gathered { amount, .. } => Some(amount),
            _ => None,
        })
        .sum()
}

// ---------------- faces ----------------

// ---------------- signal-words ----------------

// ---------------- cooperation ----------------

/// A world with one grain bounty placed by hand at (8, 5).
fn with_bounty() -> World {
    let mut w = world(quiet_config(), Kind::Plains);
    let tile = w.terrain.idx(8, 5) as u32;
    w.bounties.push(crate::world::Bounty {
        tile,
        item: Item::Grain,
        food: 60.0,
        full: 60.0,
        until: 1_000_000,
        recent: Vec::new(),
    });
    w
}

// ---------------- communication lab ----------------

fn lab_config() -> Config {
    let mut c = quiet_config();
    c.engine.hear_radius = 10;
    c
}
