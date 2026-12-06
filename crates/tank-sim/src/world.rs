//! The world and its tick engine.

use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use crate::actions::{Action, Choice, Dir, FailReason, Item, Outcome};
use crate::body::{Bodies, BodyId, DeathCause, Genome, NewBody, Slot, Traits};
use crate::calendar::{self, Date};
use crate::config::Config;
use crate::controller::{Controller, ThinkInput};
use crate::events::{Event, EventKind, Pos, TickEvents};
use crate::observe::{self, ObsLayout};
use crate::rng::{Purpose, Rng};
use crate::terrain::{self, GenError, Kind, Resource, Terrain};

mod life;
mod resolve;
mod upkeep;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct HallEntry {
    pub score: f64,
    pub id: BodyId,
    #[serde(default)]
    pub children: u32,
    #[serde(default)]
    pub raised: u32,
    pub genome: Genome,
}

/// A body's final state, recorded as it is removed (for observers; not part of state).
#[derive(Clone, Debug)]
pub struct Obituary {
    pub id: BodyId,
    pub tick: u64,
    pub pos: Pos,
    pub cause: DeathCause,
    pub killer: BodyId,
    pub grain: f32,
    pub fruit: f32,
    pub born: u64,
    pub generation: u32,
    pub parents: [BodyId; 2],
    pub lineage_root: BodyId,
    pub children: u32,
    pub raised: u32,
    pub inv: [f32; 3],
    pub traits: Traits,
    pub last_action: Action,
    pub last_dir: Dir,
    pub last_signal: u8,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct World {
    pub config: Config,
    pub seed: u64,
    pub tick: u64,
    pub terrain: Terrain,
    /// Stock cap per tile (0 where nothing grows).
    pub cap: Vec<f32>,
    pub stock: Vec<f32>,
    /// Dropped caches, sorted by tile index.
    pub caches: Vec<(u32, [f32; 3])>,
    /// Occupant slot per tile, or `EMPTY`.
    pub occ: Vec<u32>,
    pub bodies: Bodies,
    pub next_id: u64,
    pub hall: Vec<HallEntry>,
    /// The Age of Plenty's level and the tally that decides when it fades.
    pub plenty: crate::plenty::Plenty,
    /// Passable land tiles touching water: where migrants come ashore.
    pub coast: Vec<u32>,
    /// Bounties on the map, in the order they appeared.
    pub bounties: Vec<Bounty>,
    /// Emergent landscape fields (sound/rustling, aroma, worn paths, death scent, shelter).
    #[serde(default)]
    pub fields: crate::fields::LandscapeFields,
    /// Per tile: index + 1 into `bounties`, or 0. Rebuilt each tick; not saved.
    #[serde(skip)]
    bounty_at: Vec<u16>,
    /// Bodies removed during the last tick, in order. Cleared at the start of each step.
    #[serde(skip)]
    pub obituaries: Vec<Obituary>,
    #[serde(skip)]
    pub weaned_today: u32,
    /// Precomputed 4-direction coarse terrain horizon (distance 3..=10, terrain only),
    /// 16 floats per tile: `[dir * 4 + (plains, forest, mountain, water)]`. Static; not saved.
    #[serde(skip)]
    pub horizon: Vec<[f32; 16]>,
    #[serde(skip)]
    scratch: Scratch,
}

#[derive(Clone, Debug, Default)]
struct Scratch {
    /// Workers on each bounty this tick (counted before anyone acts).
    bounty_workers: Vec<u8>,
    /// (bounty index, body id) for everyone working a bounty this tick.
    bounty_ids: Vec<(usize, u64)>,
    slots: Vec<Slot>,
    ids: Vec<u64>,
    obs: Vec<f32>,
    choices: Vec<Choice>,
    choice_of: Vec<Choice>,
    done: Vec<bool>,
    /// Body id each slot held at sense time (0 if empty), to ignore reused slots.
    sense_id: Vec<u64>,
}

/// Rich, short-lived food that yields only to two or more working together.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Bounty {
    pub tile: u32,
    pub item: Item,
    pub food: f32,
    /// Food it held when it appeared.
    pub full: f32,
    /// Tick at which whatever is left is lost.
    pub until: u64,
    /// Who worked it recently, and when (body id, tick), for `world.bounty_window`.
    #[serde(default)]
    pub recent: Vec<(u64, u64)>,
}

/// A tile index as an (x, y) event position.
#[inline]
fn pos_of(t: &Terrain, i: u32) -> Pos {
    let (x, y) = t.xy(i as usize);
    (x as u16, y as u16)
}

impl World {
    pub const EMPTY: u32 = u32::MAX;

    /// Generate a world from its config and place the founders.
    pub fn new(config: Config, ctrl: &mut dyn Controller) -> Result<World, GenError> {
        Self::with_founders(config, ctrl, &[])
    }

    /// Build a world on given terrain (tests, probe arenas) and place the founders.
    pub fn with_terrain(config: Config, terrain: Terrain, ctrl: &mut dyn Controller) -> World {
        let mut w = Self::empty(config, terrain);
        w.place_founders(ctrl, &[]);
        w
    }

    /// Generate a world whose founders descend (with mutation) from the given genomes
    ///.
    pub fn with_founders(
        config: Config,
        ctrl: &mut dyn Controller,
        genomes: &[Genome],
    ) -> Result<World, GenError> {
        let terrain = terrain::generate(&config.world, config.seed)?;
        let mut w = Self::empty(config, terrain);
        w.place_founders(ctrl, genomes);
        Ok(w)
    }

    /// A world with no bodies at all.
    pub fn empty(config: Config, terrain: Terrain) -> World {
        let n = terrain.len();
        let wc = &config.world;
        let cap: Vec<f32> = (0..n)
            .map(|i| match terrain.resource(i) {
                Some(Resource::Grain) => wc.grain_cap,
                Some(Resource::Fruit) => wc.fruit_cap,
                Some(Resource::Ore) => wc.ore_cap,
                None => 0.0,
            })
            .collect();
        let mut coast = Vec::new();
        for i in 0..n {
            if !terrain.kind[i].is_land() {
                continue;
            }
            let (x, y) = terrain.xy(i);
            if terrain::neighbours4(x, y, terrain.width, terrain.height)
                .any(|(nx, ny)| terrain.kind[terrain.idx(nx, ny)].is_water())
            {
                coast.push(i as u32);
            }
        }
        let horizon = observe::build_horizon(&terrain);
        let mut fields = crate::fields::LandscapeFields::new(n);
        fields.update_shelter(&terrain, &Bodies::default());
        World {
            seed: config.seed,
            stock: cap.clone(),
            cap,
            caches: Vec::new(),
            occ: vec![Self::EMPTY; n],
            bodies: Bodies::default(),
            next_id: 1,
            hall: Vec::new(),
            plenty: crate::plenty::Plenty::new(&config.engine),
            coast,
            bounties: Vec::new(),
            fields,
            bounty_at: Vec::new(),
            obituaries: Vec::new(),
            weaned_today: 0,
            horizon,
            tick: 0,
            terrain,
            config,
            scratch: Scratch::default(),
        }
    }

    pub fn layout(&self) -> ObsLayout {
        ObsLayout::new(self.config.engine.sense_radius)
    }

    /// A called token as stored and heard: tokens 5-8 sound like 1-4 with a four-word
    /// alphabet.
    fn spoken(&self, slot: Slot, token: u8) -> u8 {
        let e = &self.config.engine;
        if e.child_mute && self.is_dependent(slot) {
            return 0;
        }
        let t = token.min(8);
        if e.alphabet == 4 && t > 4 { t - 4 } else { t }
    }

    /// Food a call costs this body this tick.
    fn call_cost_of(&self, slot: Slot) -> f32 {
        let e = &self.config.engine;
        if e.child_call_cost >= 0.0 && self.is_dependent(slot) {
            e.child_call_cost
        } else {
            e.call_cost
        }
    }

    pub fn date(&self) -> Date {
        Date::from_tick(self.tick, &self.config.calendar)
    }

    pub fn ticks_per_year(&self) -> u64 {
        calendar::ticks_per_year(&self.config.calendar)
    }

    pub fn population(&self) -> u32 {
        self.bodies.count
    }

    /// The bounty on a tile, if any.
    pub fn bounty_at(&self, tile: usize) -> Option<&Bounty> {
        if self.bounty_at.len() == self.stock.len() {
            match self.bounty_at[tile] {
                0 => None,
                k => self.bounties.get(k as usize - 1),
            }
        } else {
            self.bounties.iter().find(|b| b.tile as usize == tile)
        }
    }

    /// Whether a body may stand on (move to, be born or arrive at) a tile.
    fn free_tile(&self, tile: u32) -> bool {
        self.terrain.kind[tile as usize].passable()
            && self.occ[tile as usize] == Self::EMPTY
            && self.bounty_at(tile as usize).is_none()
    }

    /// A childhood's length in days: the floor plus the inherited part.
    pub fn childhood_of(&self, traits: &Traits) -> f32 {
        if !self.config.engine.childhood {
            return 0.0;
        }
        self.config.body.childhood_min_days + traits.childhood_days
    }

    /// Whether a body is still a child: it cannot gather and must be fed.
    pub fn is_dependent(&self, slot: Slot) -> bool {
        let i = slot as usize;
        let days = self.childhood_of(&self.bodies.genome[i].traits);
        let age = self.tick.saturating_sub(self.bodies.born[i]);
        days > 0.0 && (age as f32) < days * self.config.calendar.ticks_per_day as f32
    }

    /// Metabolism multiplier now: `plenty_factor` at full plenty, normal once it is over.
    pub fn metabolism_factor(&self) -> f32 {
        self.plenty.metabolism(&self.config.engine)
    }

    pub fn in_plenty(&self) -> bool {
        self.plenty.level > 0.0
    }

    /// Probability that a solo `Action::Reproduce` falls back to 1-parent asexual birth.
    /// With `engine.asexual_taper`, it follows the plenty level (1 at full plenty, 0 once
    /// it is over); without, lone breeding is always allowed.
    pub fn asexual_chance(&self) -> f32 {
        if !self.config.engine.asexual_taper {
            return 1.0;
        }
        self.plenty.level
    }

    pub fn cache_at(&self, tile: usize) -> Option<&[f32; 3]> {
        self.caches
            .binary_search_by_key(&(tile as u32), |c| c.0)
            .ok()
            .map(|k| &self.caches[k].1)
    }

    /// Place a body on a free passable tile (tests, probe arenas, imports).
    pub fn place(
        &mut self,
        x: u32,
        y: u32,
        genome: Genome,
        ctrl: &mut dyn Controller,
    ) -> Option<BodyId> {
        let tile = self.terrain.idx(x, y) as u32;
        if !self.free_tile(tile) {
            return None;
        }
        let id = self.alloc_id();
        let start = self.config.body.start_meters * self.config.body.meter_max;
        self.spawn(
            NewBody {
                id,
                pos: tile,
                grain: start,
                fruit: start,
                health: self.config.body.health_max,
                born: self.tick,
                generation: 0,
                parents: [BodyId::NONE; 2],
                lineage_root: id,
                genome,
            },
            ctrl,
        );
        Some(id)
    }

    /// Move a body to a free tile instantly (tests and probe arenas only).
    pub fn teleport(&mut self, id: BodyId, x: u32, y: u32) -> bool {
        let Some(s) = self.slot_of(id) else {
            return false;
        };
        let tile = self.terrain.idx(x, y) as u32;
        if self.occ[tile as usize] != Self::EMPTY {
            return false;
        }
        let old = self.bodies.pos[s as usize];
        self.occ[old as usize] = Self::EMPTY;
        self.occ[tile as usize] = s;
        self.bodies.pos[s as usize] = tile;
        true
    }

    pub fn slot_of(&self, id: BodyId) -> Option<Slot> {
        self.bodies.index.get(&id).copied()
    }

    fn alloc_id(&mut self) -> BodyId {
        let id = BodyId(self.next_id);
        self.next_id += 1;
        id
    }

    fn neighbour(&self, tile: u32, dir: Dir) -> Option<u32> {
        let (x, y) = self.terrain.xy(tile as usize);
        let (dx, dy) = dir.delta();
        let nx = x as i64 + dx as i64;
        let ny = y as i64 + dy as i64;
        if nx < 0 || ny < 0 || nx >= self.terrain.width as i64 || ny >= self.terrain.height as i64 {
            return None;
        }
        Some(self.terrain.idx(nx as u32, ny as u32) as u32)
    }

    fn spawn(&mut self, mut nb: NewBody, ctrl: &mut dyn Controller) -> Slot {
        if nb.genome.traits.surname.is_empty() {
            nb.genome.traits.surname = crate::surname::initial(nb.lineage_root.0);
        }
        let pos = nb.pos;
        let slot = self.bodies.insert(nb);
        self.occ[pos as usize] = slot;
        ctrl.on_spawn(slot, &self.bodies.genome[slot as usize].mind);
        slot
    }

    fn fresh_genome(&self, rng: &mut Rng, ctrl: &dyn Controller) -> Genome {
        Genome {
            traits: Traits::random(rng, &self.config.body, self.ticks_per_year()),
            mind: ctrl.random_mind(rng),
        }
    }

    fn place_founders(&mut self, ctrl: &mut dyn Controller, seeds: &[Genome]) {
        let mut rng = Rng::stream(self.seed, 0, Purpose::Founders, 0);
        let mut land: Vec<u32> = (0..self.terrain.len() as u32)
            .filter(|&i| self.terrain.kind[i as usize].is_land())
            .collect();
        rng.shuffle(&mut land);
        let n = (self.config.engine.founders as usize).min(land.len());
        let start = self.config.body.start_meters * self.config.body.meter_max;
        for &tile in &land[..n] {
            let genome = if seeds.is_empty() {
                self.fresh_genome(&mut rng, ctrl)
            } else {
                let g = &seeds[rng.below(seeds.len() as u32) as usize];
                let tpy = self.ticks_per_year();
                Genome {
                    traits: Traits::inherit(&g.traits, None, &mut rng, &self.config.body, tpy),
                    mind: ctrl.breed(&g.mind, None, &mut rng),
                }
            };
            let id = self.alloc_id();
            self.spawn(
                NewBody {
                    id,
                    pos: tile,
                    grain: start,
                    fruit: start,
                    health: self.config.body.health_max,
                    born: 0,
                    generation: 0,
                    parents: [BodyId::NONE; 2],
                    lineage_root: id,
                    genome,
                },
                ctrl,
            );
        }
    }

    /// Advance one tick.
    pub fn step(&mut self, ctrl: &mut dyn Controller) -> TickEvents {
        let tick = self.tick;
        let mut ev: Vec<Event> = Vec::new();
        self.obituaries.clear();
        if tick == 0 && self.plenty.level > 0.0 {
            ev.push(Event {
                tick,
                kind: EventKind::PlentyBegan,
            });
        }
        let tpy = self.ticks_per_year();
        let tpd = self.config.calendar.ticks_per_day.max(1) as u64;
        if self.plenty.ended.is_none() && tick.is_multiple_of(tpd) {
            let adults = self
                .bodies
                .living()
                .filter(|&s| !self.is_dependent(s))
                .count() as u64;
            self.plenty.note_adults(adults, tpd);
        }
        if self.plenty.tick(&self.config.engine, tick, tpy) == crate::plenty::Change::Ended {
            // Clear Age-of-Plenty champions so post-plenty evolution isn't drowned out by
            // ancient asexual non-feeding genomes at the population floor.
            self.hall.clear();
            ev.push(Event {
                tick,
                kind: EventKind::PlentyEnded,
            });
        }
        // Gentle yearly score decay so the hall always reflects recent-era fitness.
        if tick > 0 && tick.is_multiple_of(tpy) {
            for e in &mut self.hall {
                e.score *= 0.9;
            }
        }
        // Credit parents when a dependent child survives past childhood (weans).
        if tick.is_multiple_of(tpd) {
            self.credit_weaned();
        }

        let mut pt = crate::prof::start();
        self.bounty_day(&mut ev);

        crate::prof::lap(0, &mut pt);
        // --- sense ---
        let mut sc = std::mem::take(&mut self.scratch);
        sc.slots.clear();
        sc.slots.extend(self.bodies.living());
        sc.ids.clear();
        sc.ids
            .extend(sc.slots.iter().map(|&s| self.bodies.id[s as usize].0));
        if self.horizon.len() != self.terrain.len() {
            self.horizon = observe::build_horizon(&self.terrain);
        }
        if self.config.world.landscape_fields {
            self.fields.update_shelter(&self.terrain, &self.bodies);
        } else if self.fields.shelter.len() != self.terrain.len() {
            self.fields.ensure_len(self.terrain.len());
        }
        if self.bodies.last_item.len() < self.bodies.alive.len() {
            self.bodies
                .last_item
                .resize(self.bodies.alive.len(), Item::Grain);
        }
        let layout = self.layout();
        let len = layout.len();
        sc.obs.resize(sc.slots.len() * len, 0.0);
        {
            let world = &*self;
            sc.obs
                .par_chunks_mut(len)
                .zip(sc.slots.par_iter())
                .for_each(|(o, &s)| {
                    let t = crate::prof::start();
                    observe::build(world, s, &layout, o);
                    crate::prof::stop(10, t);
                });
        }
        crate::prof::lap(1, &mut pt);

        // --- think ---
        sc.choices.clear();
        sc.choices.resize(sc.slots.len(), Choice::default());
        ctrl.think(
            &ThinkInput {
                tick,
                seed: self.seed,
                slots: &sc.slots,
                ids: &sc.ids,
                obs: &sc.obs,
                layout: &layout,
            },
            &mut sc.choices,
        );

        crate::prof::lap(2, &mut pt);
        // --- resolve ---
        let cap = self.bodies.capacity();
        sc.choice_of.clear();
        sc.choice_of.resize(cap, Choice::default());
        sc.done.clear();
        sc.done.resize(cap, false);
        sc.sense_id.clear();
        sc.sense_id.resize(cap, 0);
        for (k, &s) in sc.slots.iter().enumerate() {
            let i = s as usize;
            sc.choice_of[i] = sc.choices[k];
            sc.sense_id[i] = sc.ids[k];
            let b = &mut self.bodies;
            b.feedback[i].gift_from = None;
            b.feedback[i].attacked_from = None;
            b.feedback[i].worked_bounty = false;
            b.feedback[i].prev_grain = b.grain[i];
            b.feedback[i].prev_fruit = b.fruit[i];
            b.feedback[i].prev_health = b.health[i];
            b.effort[i] = 0.0;
        }
        // Who is working which bounty this tick, decided before anyone acts.
        sc.bounty_workers.clear();
        sc.bounty_workers.resize(self.bounties.len(), 0);
        sc.bounty_ids.clear();
        for (k, &s) in sc.slots.iter().enumerate() {
            let c = sc.choices[k];
            if c.action != Action::Gather || self.is_dependent(s) {
                continue;
            }
            if let Some((_, b)) = self.bounty_beside(self.bodies.pos[s as usize], c.dir) {
                let w = &mut sc.bounty_workers[b as usize - 1];
                *w = w.saturating_add(1);
                sc.bounty_ids.push((b as usize - 1, sc.ids[k]));
            }
        }
        // With a window, a bounty's workers are the distinct people who worked
        // it in the last `bounty_window` ticks or are working it now.
        let window = self.config.world.bounty_window as u64;
        if window > 0 {
            for (k, b) in self.bounties.iter_mut().enumerate() {
                b.recent.retain(|&(_, t)| t + window >= tick);
                let now = sc.bounty_ids.iter().filter(|&&(bk, _)| bk == k);
                let mut n = now.clone().count();
                n += b
                    .recent
                    .iter()
                    .filter(|&&(id, _)| !now.clone().any(|&(_, j)| j == id))
                    .count();
                sc.bounty_workers[k] = n.min(255) as u8;
            }
        }
        sc.bounty_ids.clear();
        let mut order = sc.slots.clone();
        Rng::stream(self.seed, tick, Purpose::Order, 0).shuffle(&mut order);
        for &s in &order {
            let i = s as usize;
            // Slots can be reused by a newborn this tick; only resolve original bodies.
            if sc.done[i] || !self.bodies.alive[i] || self.bodies.id[i].0 != sc.sense_id[i] {
                continue;
            }
            sc.done[i] = true;
            let c = sc.choice_of[i];
            self.resolve_one(
                s,
                c,
                &sc.choice_of,
                &sc.sense_id,
                &mut sc.done,
                &sc.bounty_workers,
                ctrl,
                &mut ev,
            );
        }
        self.scratch = sc;
        // Contact completion: any two adjacent courting bodies conceive, then tick timers down.
        self.resolve_courting(ctrl, &mut ev);
        // Emptied bounties are gone.
        if self.bounties.iter().any(|b| b.food < 1e-3) {
            let (gone, kept): (Vec<Bounty>, Vec<Bounty>) = std::mem::take(&mut self.bounties)
                .into_iter()
                .partition(|b| b.food < 1e-3);
            self.bounties = kept;
            for b in gone {
                ev.push(Event {
                    tick,
                    kind: EventKind::BountyGone {
                        pos: pos_of(&self.terrain, b.tile),
                        item: b.item,
                        left: 0.0,
                    },
                });
            }
            self.rebuild_bounty_index();
        }

        crate::prof::lap(3, &mut pt);
        // --- metabolism and spoilage ---
        self.metabolise();
        crate::prof::lap(4, &mut pt);

        // --- regrowth ---
        self.regrow();
        crate::prof::lap(5, &mut pt);

        // --- deaths ---
        let living: Vec<Slot> = self.bodies.living().collect();
        for s in living {
            let i = s as usize;
            if self.bodies.health[i] <= 0.0 {
                self.kill(s, DeathCause::Hunger, BodyId::NONE, ctrl, &mut ev);
            } else if self.tick - self.bodies.born[i]
                >= self.bodies.genome[i].traits.lifespan as u64
            {
                self.kill(s, DeathCause::OldAge, BodyId::NONE, ctrl, &mut ev);
            }
        }

        crate::prof::lap(6, &mut pt);
        // --- migrants ---
        self.migrants(ctrl, &mut ev);
        crate::prof::lap(7, &mut pt);

        // --- landscape fields (rustling sound, bounty aroma, worn paths, death scent) ---
        if self.config.world.landscape_fields {
            let bounty_tiles: Vec<u32> = self.bounties.iter().map(|b| b.tile).collect();
            self.fields.step(&self.terrain, &bounty_tiles, &self.caches);
        }

        self.tick += 1;
        TickEvents { tick, events: ev }
    }

    /// Hash of all simulation state.
    pub fn state_hash(&self) -> u64 {
        let mut h = Fnv::new();
        h.u64(self.tick);
        h.u64(self.next_id);
        for &s in &self.stock {
            h.f32(s);
        }
        for (t, c) in &self.caches {
            h.u64(*t as u64);
            c.iter().for_each(|&v| h.f32(v));
        }
        for b in &self.bounties {
            h.u64(b.tile as u64);
            h.f32(b.food);
            h.u64(b.until);
        }
        let b = &self.bodies;
        for s in b.living() {
            let i = s as usize;
            h.u64(s as u64);
            h.u64(b.id[i].0);
            h.u64(b.pos[i] as u64);
            h.f32(b.grain[i]);
            h.f32(b.fruit[i]);
            h.f32(b.health[i]);
            h.u64(b.born[i]);
            h.u64(b.generation[i] as u64);
            b.inv[i].iter().for_each(|&v| h.f32(v));
            let g = &b.genome[i];
            g.traits.kin.iter().for_each(|&v| h.f32(v));
            h.f32(g.traits.grain_skill);
            h.u64(g.traits.lifespan as u64);
            g.mind.iter().for_each(|&v| h.f32(v));
            h.u64(b.last_action[i] as u64 | (b.last_signal[i] as u64) << 8);
            h.u64(b.courting.get(i).copied().unwrap_or(0) as u64);
        }
        for &f in &b.free {
            h.u64(f as u64);
        }
        for e in &self.hall {
            h.u64(e.id.0);
        }
        h.finish()
    }
}

struct Fnv(u64);

impl Fnv {
    fn new() -> Fnv {
        Fnv(0xcbf2_9ce4_8422_2325)
    }
    fn u64(&mut self, v: u64) {
        for b in v.to_le_bytes() {
            self.0 ^= b as u64;
            self.0 = self.0.wrapping_mul(0x0100_0000_01b3);
        }
    }
    fn f32(&mut self, v: f32) {
        self.u64(v.to_bits() as u64);
    }
    fn finish(&self) -> u64 {
        self.0
    }
}
