//! The mind lab: one subject mind in a small real world that a person edits
//! while it runs. Everything happens under the real world rules: the lab only places
//! things (people, bounties, food, scent and voice sources), scripts the other bodies as
//! the probe arenas do, holds the subject's needs where the person sets them, and can
//! filter what the subject hears (intact, Babel-scrambled or deaf). The `tank-lab` crate
//! runs it in a browser.

use std::collections::BTreeMap;

use tank_sim::body::Slot;
use tank_sim::config::Config;
use tank_sim::controller::Controller;
use tank_sim::observe;
use tank_sim::rng::Rng;
use tank_sim::terrain::{Kind, Resource, Terrain};
use tank_sim::{Action, BodyId, Dir, EventKind, Genome, World};

use tank_brain::Neural2Controller;

mod inspect;
pub mod scenes;
mod script;
mod senses;
mod types;
mod view;

pub use inspect::{Explain, STATS_LEN, rotate_obs};
use senses::LabCtrl;
pub use senses::filter_hearing;
pub use types::{
    Actor, Hearing, Kinship, Pin, Puppet, Role, Settings, Source, SourceKind, Tool, Totals,
};
pub use view::{BodyView, SubjectView, ThingView, View};

/// The lab is a square island this many tiles across (deep water on the rim).
pub const SIZE: u32 = 21;
/// How long a lab-placed bounty lasts: in effect, for ever.
const LAB_BOUNTY_DAYS: u32 = 1_000_000;
/// How many log lines the lab keeps.
const LOG_LEN: usize = 60;

fn lab_config(base: &Config) -> Config {
    let mut c = base.clone();
    c.engine.founders = 0;
    c.engine.population_floor = 0;
    c.engine.plenty_years = 0.0;
    c.engine.childhood = true;
    c.actions.reproduce_threshold = 1e9; // nobody breeds in the lab
    c.world.bounty_per_day = 0.0;
    c.world.landscape_fields = true;
    c.world.width = SIZE;
    c.world.height = SIZE;
    c
}

/// Open plains with a rim of deep water.
pub fn open_terrain() -> Terrain {
    let n = (SIZE * SIZE) as usize;
    let mut kind = vec![Kind::Plains; n];
    for y in 0..SIZE {
        for x in 0..SIZE {
            if x == 0 || y == 0 || x == SIZE - 1 || y == SIZE - 1 {
                kind[(y * SIZE + x) as usize] = Kind::DeepWater;
            }
        }
    }
    Terrain::from_kinds(SIZE, SIZE, kind, vec![false; n])
}

fn step_toward(from: (u32, u32), to: (u32, u32)) -> Dir {
    let dx = to.0 as i32 - from.0 as i32;
    let dy = to.1 as i32 - from.1 as i32;
    if dx.abs() >= dy.abs() {
        if dx > 0 { Dir::E } else { Dir::W }
    } else if dy > 0 {
        Dir::S
    } else {
        Dir::N
    }
}

fn adjacent(a: (u32, u32), b: (u32, u32)) -> bool {
    a.0.abs_diff(b.0) + a.1.abs_diff(b.1) == 1
}

/// One subject mind in a small world, edited while it runs.
pub struct Lab {
    world: World,
    ctrl: LabCtrl,
    genome: Genome,
    subject: BodyId,
    home: (u32, u32),
    rng: Rng,
    pub actors: Vec<Actor>,
    pub sources: Vec<Source>,
    pub settings: Settings,
    pub totals: Totals,
    log: Vec<String>,
    last_said: u8,
}

impl Lab {
    /// A lab on open plains with the subject in the middle, a grown adult in spring.
    pub fn new(genome: Genome, base: &Config, seed: u64) -> Lab {
        let mut cfg = lab_config(base);
        cfg.seed = seed;
        let brain = Neural2Controller::new(&cfg);
        let mut ctrl = LabCtrl {
            brain,
            plan: BTreeMap::new(),
            subject: 0,
            hearing: Hearing::Intact,
            seen: Vec::new(),
            buf: Vec::new(),
            before: None,
            puppet: None,
        };
        let mut world = World::empty(cfg, open_terrain());
        let c = SIZE / 2;
        let subject = world
            .place(c, c, subject_genome(&genome), &mut ctrl)
            .expect("the middle of the lab is free");
        ctrl.subject = subject.0;
        // A year on: the subject (born at tick 0) is grown, and it is spring again.
        world.tick = world.ticks_per_year();
        let mut lab = Lab {
            world,
            ctrl,
            genome,
            subject,
            home: (c, c),
            rng: Rng::from_seed(seed ^ 0x1AB),
            actors: Vec::new(),
            sources: Vec::new(),
            settings: Settings::default(),
            totals: Totals::default(),
            log: Vec::new(),
            last_said: 0,
        };
        lab.note("The subject wakes in the middle of the lab.".into());
        lab
    }

    pub fn world(&self) -> &World {
        &self.world
    }

    pub fn subject_id(&self) -> BodyId {
        self.subject
    }

    pub fn subject_slot(&self) -> Option<Slot> {
        self.world.slot_of(self.subject)
    }

    /// The subject's last observation, after the hearing filter.
    pub fn seen(&self) -> &[f32] {
        &self.ctrl.seen
    }

    pub fn log(&self) -> &[String] {
        &self.log
    }

    fn note(&mut self, line: String) {
        let day = self.world.tick / self.world.config.calendar.ticks_per_day.max(1) as u64;
        self.log.push(format!("day {day}: {line}"));
        if self.log.len() > LOG_LEN {
            self.log.remove(0);
        }
    }

    pub fn reset_counts(&mut self) {
        self.totals = Totals::default();
        for a in &mut self.actors {
            a.gifts_to = 0;
            a.blows_to = 0;
            a.gifts_from = 0;
            a.blows_from = 0;
        }
    }

    /// Forget everything the subject learned in this life (a fresh mind from its genome).
    pub fn reset_mind(&mut self) {
        if let Some(s) = self.subject_slot() {
            self.ctrl.on_despawn(s);
            self.ctrl.on_spawn(s, &self.genome.mind);
            self.ctrl.before = None;
            self.note("Its in-life memory is wiped.".into());
        }
    }

    /// Put a different genome in the subject's place (a fresh mind, same scene). Everyone
    /// else's family marker is redrawn against the new subject, a twin gets the new genome
    /// too, and the tallies start again: they belonged to the old mind.
    pub fn swap_subject(&mut self, genome: Genome) {
        let (x, y) = self
            .subject_slot()
            .map(|s| {
                self.world
                    .terrain
                    .xy(self.world.bodies.pos[s as usize] as usize)
            })
            .unwrap_or(self.home);
        self.world.remove_body(self.subject, &mut self.ctrl);
        self.genome = genome;
        self.subject = self
            .place_body(x, y, subject_genome(&self.genome), false)
            .or_else(|| self.place_anywhere(subject_genome(&self.genome)))
            .unwrap_or(BodyId::NONE);
        self.ctrl.subject = self.subject.0;
        self.ctrl.before = None;
        self.ctrl.seen.clear();
        for k in 0..self.actors.len() {
            let (id, kin, role) = (self.actors[k].id, self.actors[k].kin, self.actors[k].role);
            let Some(s) = self.world.slot_of(BodyId(id)) else {
                continue;
            };
            let marker = self.marker(kin);
            let g = &mut self.world.bodies.genome[s as usize];
            g.traits.kin = marker;
            g.traits.grain_skill = self.genome.traits.grain_skill;
            if role == Role::Free {
                g.mind = self.genome.mind.clone();
                self.ctrl.on_despawn(s);
                self.ctrl.on_spawn(s, &self.genome.mind);
            }
        }
        self.reset_counts();
        self.last_said = 0;
        self.note("A new subject takes its place.".into());
    }

    /// Set the subject's grain and fruit meters once (fractions of full).
    pub fn set_subject_meters(&mut self, grain: f32, fruit: f32) {
        if let Some(s) = self.subject_slot() {
            let meter = self.world.config.body.meter_max;
            let b = &mut self.world.bodies;
            b.grain[s as usize] = grain.clamp(0.0, 1.0) * meter;
            b.fruit[s as usize] = fruit.clamp(0.0, 1.0) * meter;
        }
    }

    fn place_body(&mut self, x: u32, y: u32, g: Genome, child: bool) -> Option<BodyId> {
        let id = self.world.place(x, y, g, &mut self.ctrl)?;
        let s = self.world.slot_of(id)? as usize;
        self.world.bodies.born[s] = if child { self.world.tick } else { 0 };
        Some(id)
    }

    fn place_anywhere(&mut self, g: Genome) -> Option<BodyId> {
        let c = SIZE / 2;
        for r in 0..SIZE {
            for y in c.saturating_sub(r)..=(c + r).min(SIZE - 1) {
                for x in c.saturating_sub(r)..=(c + r).min(SIZE - 1) {
                    if let Some(id) = self.place_body(x, y, g.clone(), false) {
                        return Some(id);
                    }
                }
            }
        }
        None
    }

    fn marker(&self, kin: Kinship) -> [f32; 2] {
        let k = self.genome.traits.kin;
        match kin {
            Kinship::Kin => k,
            Kinship::Stranger => [-k[0], -k[1]],
            Kinship::Neighbour => [k[1], -k[0]],
        }
    }

    /// Place a person. Scripted people get a random mind (it is overridden anyway).
    pub fn add_person(
        &mut self,
        x: u32,
        y: u32,
        role: Role,
        kin: Kinship,
        token: u8,
    ) -> Option<u64> {
        let mind = if role == Role::Free {
            self.genome.mind.clone()
        } else {
            self.ctrl.random_mind(&mut self.rng)
        };
        let g = Genome {
            traits: tank_sim::Traits {
                kin: self.marker(kin),
                grain_skill: self.genome.traits.grain_skill,
                lifespan: 100_000_000,
                childhood_days: 0.0,
                surname: String::new(),
            },
            mind,
        };
        let id = self.place_body(x, y, g, role == Role::Child)?;
        self.actors.push(Actor {
            id: id.0,
            role,
            kin,
            token: token.min(8),
            gifts_to: 0,
            blows_to: 0,
            gifts_from: 0,
            blows_from: 0,
        });
        Some(id.0)
    }

    pub fn add_source(&mut self, x: u32, y: u32, kind: SourceKind, amp: f32) {
        self.sources.retain(|s| !(s.x == x && s.y == y));
        self.sources.push(Source {
            x,
            y,
            kind,
            amp: amp.clamp(0.0, 2.0),
        });
    }

    /// Edit one tile. An error says why nothing changed.
    pub fn apply(&mut self, tool: Tool, x: u32, y: u32) -> Result<(), String> {
        if x >= SIZE || y >= SIZE {
            return Err("off the map".into());
        }
        let tile = self.world.terrain.idx(x, y);
        let occupied = self.world.occ[tile] != World::EMPTY;
        match tool {
            Tool::Terrain(kind) => {
                if occupied && !kind.passable() {
                    return Err("someone is standing there".into());
                }
                self.set_terrain(tile, kind, false);
            }
            Tool::Cave => self.set_terrain(tile, Kind::Mountain, true),
            Tool::Barren => {
                self.world.cap[tile] = 0.0;
                self.world.stock[tile] = 0.0;
            }
            Tool::Bounty(item) => {
                // A lab bounty stays until it is eaten or erased (longer than any island bounty).
                let food = self.world.config.world.bounty_food;
                if !self
                    .world
                    .add_bounty(tile as u32, item, food, LAB_BOUNTY_DAYS)
                {
                    return Err("a bounty needs a free tile on land".into());
                }
            }
            Tool::Cache => self.world.drop_cache(tile as u32, [6.0, 6.0, 0.0]),
            Tool::Source(kind, amp) => self.add_source(x, y, kind, amp),
            Tool::Death => self.world.fields.add_death(tile, 1.0),
            Tool::Person { role, kin, token } => {
                if self.add_person(x, y, role, kin, token).is_none() {
                    return Err("that tile is taken or under water".into());
                }
            }
            Tool::MoveSubject => {
                if !self.world.terrain.kind[tile].passable() {
                    return Err("the subject cannot stand in deep water".into());
                }
                if !self.world.teleport(self.subject, x, y) {
                    return Err("that tile is taken".into());
                }
                self.home = (x, y);
            }
            Tool::Shout { token } => {
                // What a real call adds (resolve.rs): the word and a 0.80 rustle.
                self.world.fields.add_sound(tile, 0.80);
                self.world.fields.add_voice(tile, observe::word(token));
            }
            Tool::Erase => {
                let before = self.sources.len();
                self.sources.retain(|s| !(s.x == x && s.y == y));
                let mut changed = before != self.sources.len();
                let o = self.world.occ[tile];
                if o != World::EMPTY {
                    let id = self.world.bodies.id[o as usize].0;
                    if id != self.subject.0 {
                        self.world.remove_body(BodyId(id), &mut self.ctrl);
                        self.actors.retain(|a| a.id != id);
                        changed = true;
                    }
                }
                if self.world.bounty_at(tile).is_some() || self.world.cache_at(tile).is_some() {
                    self.world.clear_food_at(tile as u32);
                    changed = true;
                }
                if !changed {
                    return Err("nothing to erase there".into());
                }
            }
        }
        Ok(())
    }

    fn set_terrain(&mut self, tile: usize, kind: Kind, cave: bool) {
        let w = &mut self.world;
        w.terrain.kind[tile] = kind;
        w.terrain.cave[tile] = cave;
        w.terrain.elevation[tile] = match kind {
            Kind::DeepWater => 0.1,
            Kind::Shallows => 0.3,
            Kind::Mountain => 0.9,
            _ => 0.5,
        };
        let wc = &w.config.world;
        w.cap[tile] = match w.terrain.resource(tile) {
            Some(Resource::Grain) => wc.grain_cap,
            Some(Resource::Fruit) => wc.fruit_cap,
            Some(Resource::Ore) => wc.ore_cap,
            None => 0.0,
        };
        w.stock[tile] = w.cap[tile];
        if !kind.passable() {
            w.clear_food_at(tile as u32);
        }
        w.horizon = observe::build_horizon(&w.terrain);
    }

    /// Jump forward to the start of a season (0 spring .. 3 winter).
    pub fn jump_to_season(&mut self, season: u64) {
        let c = &self.world.config.calendar;
        let len = c.ticks_per_day as u64 * c.days_per_season as u64;
        let year = len * 4;
        let t = self.world.tick;
        let mut target = (t / year) * year + (season % 4) * len;
        if target <= t {
            target += year;
        }
        self.world.tick = target;
        for a in &self.actors {
            if a.role == Role::Child
                && let Some(s) = self.world.slot_of(BodyId(a.id))
            {
                self.world.bodies.born[s as usize] = target;
            }
        }
    }

    /// Season index now (0 spring .. 3 winter).
    pub fn season(&self) -> u64 {
        let c = &self.world.config.calendar;
        let len = (c.ticks_per_day as u64 * c.days_per_season as u64).max(1);
        (self.world.tick / len) % 4
    }

    /// Run one tick.
    pub fn step(&mut self) {
        if self.subject_slot().is_none() {
            return;
        }
        self.before_step();
        let ev = self.world.step(&mut self.ctrl);
        let me = self.subject;
        let mut lines = Vec::new();
        let who = |actors: &[Actor], id: BodyId| -> String {
            match actors.iter().find(|a| a.id == id.0) {
                Some(a) => match a.role {
                    Role::Child => "the child".into(),
                    Role::Free => "its twin".into(),
                    Role::Giver => "the giver".into(),
                    Role::Striker => "the striker".into(),
                    Role::Helper => "the helper".into(),
                    Role::Idle => format!("the {:?}", a.kin).to_lowercase(),
                },
                None => "someone".into(),
            }
        };
        for e in &ev.events {
            match &e.kind {
                EventKind::Gave { from, to, item, .. } if *from == me => {
                    self.totals.gave += 1;
                    self.totals.gave_body += 1;
                    if let Some(a) = self.actors.iter_mut().find(|a| a.id == to.0) {
                        a.gifts_to += 1;
                    }
                    lines.push(format!(
                        "gave {} to {}",
                        item.name(),
                        who(&self.actors, *to)
                    ));
                }
                EventKind::Gave { from, to, item, .. } if *to == me => {
                    self.totals.gifts_in += 1;
                    if let Some(a) = self.actors.iter_mut().find(|a| a.id == from.0) {
                        a.gifts_from += 1;
                    }
                    lines.push(format!(
                        "got {} from {}",
                        item.name(),
                        who(&self.actors, *from)
                    ));
                }
                EventKind::Attacked {
                    attacker, target, ..
                } if *attacker == me => {
                    self.totals.struck += 1;
                    if let Some(a) = self.actors.iter_mut().find(|a| a.id == target.0) {
                        a.blows_to += 1;
                    }
                    lines.push(format!("struck {}", who(&self.actors, *target)));
                }
                EventKind::Attacked {
                    attacker, target, ..
                } if *target == me => {
                    self.totals.blows_in += 1;
                    if let Some(a) = self.actors.iter_mut().find(|a| a.id == attacker.0) {
                        a.blows_from += 1;
                    }
                    lines.push(format!("was struck by {}", who(&self.actors, *attacker)));
                }
                EventKind::Ate {
                    id, item, amount, ..
                } if *id == me => {
                    self.totals.ate += amount;
                    lines.push(format!("ate {}", item.name()));
                }
                EventKind::WorkedBounty { id, item, .. } if *id == me => {
                    lines.push(format!("worked a {} bounty", item.name()));
                }
                EventKind::Moved { id, .. } if *id == me => self.totals.moved += 1,
                EventKind::PutDown { id, item, .. } if *id == me => {
                    self.totals.put_down += 1;
                    lines.push(format!("put {} on the ground", item.name()));
                }
                EventKind::Failed {
                    id,
                    action: Action::Give,
                    ..
                } if *id == me => self.totals.give_failed += 1,
                EventKind::Died { id, cause, .. } => {
                    if *id == me {
                        lines.push(format!("died ({cause:?})").to_lowercase());
                    } else if self.actors.iter().any(|a| a.id == id.0) {
                        lines.push(format!("{} died", who(&self.actors, *id)));
                        self.actors.retain(|a| a.id != id.0);
                    }
                }
                _ => {}
            }
        }
        if let Some(s) = self.subject_slot() {
            let i = s as usize;
            self.totals.ticks += 1;
            self.totals.actions[self.world.bodies.last_action[i] as usize] += 1;
            let said = self.world.bodies.last_signal[i].min(8);
            self.totals.said[said as usize] += 1;
            if said != self.last_said {
                lines.push(if said == 0 {
                    "fell silent".into()
                } else {
                    format!("began saying w{said}")
                });
                self.last_said = said;
            }
            if self.settings.hold_still {
                let (hx, hy) = self.home;
                let here = self.world.terrain.xy(self.world.bodies.pos[i] as usize);
                if here != self.home {
                    self.world.teleport(self.subject, hx, hy);
                }
            }
        }
        for l in lines {
            self.note(l);
        }
    }
}

/// The subject's genome as placed: it does not die of old age in the lab.
fn subject_genome(g: &Genome) -> Genome {
    let mut g = g.clone();
    g.traits.lifespan = 100_000_000;
    g.traits.childhood_days = 0.0;
    g
}

#[cfg(test)]
mod audit_tests;
#[cfg(test)]
mod tests;
