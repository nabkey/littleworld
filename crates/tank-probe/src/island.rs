//! A whole small island of free minds: a real `World`
//! with real births, deaths, courting, children, bounties, hall of fame and (if a floor is
//! set) migrants. Nobody here is scripted; this module only builds the world, steps it and
//! counts what happened.

use serde::Serialize;
use tank_brain::Neural2Controller;
use tank_brain::v2::MUT_GROUPS;
use tank_sim::body::DeathCause;
use tank_sim::calendar::Date;
use tank_sim::config::Config;
use tank_sim::terrain::{self, Terrain};
use tank_sim::{BodyId, EventKind, Genome, Item, World};

/// Smallest and largest island side, in tiles.
pub const MIN_SIZE: u32 = 24;
pub const MAX_SIZE: u32 = 96;
/// Numbers per body in `Island::bodies` and per thing in `Island::things`.
pub const BODY_LEN: usize = 12;
pub const THING_LEN: usize = 4;
/// Most events kept between two `drain_events` calls (the newest win).
pub const EVENTS_MAX: usize = 256;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct IslandOpts {
    pub seed: u64,
    /// Side of the square island in tiles.
    pub size: u32,
    pub founders: u32,
    /// 0..=1 holds the Age-of-Plenty level there for ever; negative runs the config's own
    /// schedule.
    pub plenty: f32,
    /// Population floor (0: no migrants).
    pub floor: u32,
}

/// The base config resized to a `size`×`size` island: everything that is "per island" in
/// the 256×256 config (rivers, bounties a day) is scaled by area, and the terrain noise is
/// scaled by side (not below 0.3×) so a small island still has plains, forest and mountain.
pub fn island_config(base: &Config, size: u32, seed: u64) -> Config {
    let mut c = base.clone();
    c.seed = seed;
    let side = size as f32 / base.world.width.max(1) as f32;
    let area = (size * size) as f32 / (base.world.width * base.world.height).max(1) as f32;
    if size != base.world.width || size != base.world.height {
        c.world.rivers = ((base.world.rivers as f32 * area).round() as u32).max(1) as _;
        c.world.bounty_per_day = base.world.bounty_per_day * area;
        c.world.elevation_scale = base.world.elevation_scale * side.max(0.3);
        c.world.moisture_scale = base.world.moisture_scale * side.max(0.3);
    }
    c.world.width = size;
    c.world.height = size;
    c
}

/// Terrain per tile: 0 deep water, 1 shallows, 2 plains, 3 forest, 4 mountain, 5 cave,
/// plus 8 if a river runs through the tile.
pub fn terrain_codes(t: &Terrain) -> Vec<u8> {
    (0..t.len())
        .map(|i| {
            let k = if t.is_cave(i) { 5 } else { t.kind[i] as u8 };
            k + 8 * t.river[i] as u8
        })
        .collect()
}

/// The terrain the island of this size and seed has (256 and seed 9 is the
/// full-size reference island).
pub fn terrain_map(base: &Config, size: u32, seed: u64) -> Result<Vec<u8>, String> {
    let c = island_config(base, size, seed);
    terrain::generate(&c.world, seed)
        .map(|t| terrain_codes(&t))
        .map_err(|e| format!("this seed makes no usable island at this size ({e:?})"))
}

/// Everything that has happened since the island was made.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub struct IslandTotals {
    pub births: u64,
    pub births_two_parent: u64,
    pub deaths_hunger: u64,
    pub deaths_violence: u64,
    pub deaths_age: u64,
    pub migrants: u64,
    /// Children born here who grew out of childhood.
    pub weaned: u64,
    pub gifts: u64,
    pub gifts_to_children: u64,
    pub attacks: u64,
}

#[derive(Serialize)]
pub struct IslandStats {
    pub tick: u64,
    pub day: u64,
    /// Whole years since the start (0 during the first year).
    pub year: u64,
    pub season: &'static str,
    pub pop: u32,
    pub adults: u32,
    pub children: u32,
    pub plenty: f32,
    pub totals: IslandTotals,
    /// Body-ticks spent on each action, and saying each word (0 = silent), so far.
    pub actions: [u64; 7],
    pub words: [u64; 9],
    /// Mean mutation strengths of the living (spatial, core, output, plasticity, audio).
    pub mean_sigmas: [f32; MUT_GROUPS],
}

#[derive(Serialize)]
pub struct BodyInfo {
    pub id: u64,
    pub name: String,
    pub x: u32,
    pub y: u32,
    pub child: bool,
    pub age_years: f32,
    pub lifespan_years: f32,
    pub grain: f32,
    pub fruit: f32,
    pub health: f32,
    pub pack: [f32; 3],
    pub children_born: u32,
    pub children_raised: u32,
    pub doing: &'static str,
    /// The word it is saying (0 = silent).
    pub saying: u8,
    pub act: [f32; 7],
    pub dir: [f32; 4],
    pub item: [f32; 3],
    pub say: [f32; 9],
}

/// Notable events a viewer can flash on the map.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Note {
    Born,
    DiedHunger,
    DiedViolence,
    DiedAge,
    Gave,
    Attack,
    Migrant,
}

impl Note {
    pub fn name(self) -> &'static str {
        match self {
            Note::Born => "born",
            Note::DiedHunger => "died-hunger",
            Note::DiedViolence => "died-violence",
            Note::DiedAge => "died-age",
            Note::Gave => "gave",
            Note::Attack => "attack",
            Note::Migrant => "migrant",
        }
    }
}

pub struct Island {
    world: World,
    ctrl: Neural2Controller,
    hold_plenty: Option<f32>,
    totals: IslandTotals,
    actions: [u64; 7],
    words: [u64; 9],
    notes: Vec<(Note, u16, u16)>,
}

impl Island {
    /// Generate the island and place its founders: random minds if `genomes` is empty,
    /// otherwise each founder is one of `genomes` (picked at random, with replacement)
    /// mutated once, exactly as `World::with_founders` seeds any run.
    pub fn new(base: &Config, opts: IslandOpts, genomes: &[Genome]) -> Result<Island, String> {
        if !(MIN_SIZE..=MAX_SIZE).contains(&opts.size) {
            return Err(format!(
                "island size must be {MIN_SIZE} to {MAX_SIZE} tiles"
            ));
        }
        let mut cfg = island_config(base, opts.size, opts.seed);
        cfg.engine.founders = opts.founders;
        cfg.engine.population_floor = opts.floor;
        let hold_plenty = (opts.plenty >= 0.0).then_some(opts.plenty.min(1.0));
        if hold_plenty.is_some() {
            // No Age of Plenty of the world's own: the level is whatever we hold it at.
            cfg.engine.plenty_years = 0.0;
            cfg.engine.plenty_max_years = 0.0;
        }
        let mut ctrl = Neural2Controller::new(&cfg);
        let want = ctrl.layout.len();
        if let Some(g) = genomes.iter().find(|g| g.mind.len() != want) {
            return Err(format!(
                "a founder genome has {} numbers; this island's minds have {want}",
                g.mind.len()
            ));
        }
        let mut world = World::with_founders(cfg, &mut ctrl, genomes)
            .map_err(|e| format!("this seed makes no usable island at this size ({e:?})"))?;
        if let Some(l) = hold_plenty {
            world.plenty.level = l;
        }
        Ok(Island {
            world,
            ctrl,
            hold_plenty,
            totals: IslandTotals::default(),
            actions: [0; 7],
            words: [0; 9],
            notes: Vec::new(),
        })
    }

    pub fn world(&self) -> &World {
        &self.world
    }

    pub fn size(&self) -> u32 {
        self.world.terrain.width
    }

    pub fn totals(&self) -> &IslandTotals {
        &self.totals
    }

    /// Hold the Age-of-Plenty level (0..=1), or hand it back to the world (negative).
    pub fn set_plenty(&mut self, level: f32) {
        self.hold_plenty = (level >= 0.0).then_some(level.min(1.0));
    }

    /// Island-wide deafness: nobody hears any word (the sim's own `engine.deaf`).
    pub fn set_deaf(&mut self, on: bool) {
        self.world.config.engine.deaf = on;
    }

    fn note(&mut self, n: Note, pos: (u16, u16)) {
        if self.notes.len() >= EVENTS_MAX {
            self.notes.remove(0);
        }
        self.notes.push((n, pos.0, pos.1));
    }

    /// Run one tick and count what happened.
    pub fn step(&mut self) {
        if let Some(l) = self.hold_plenty {
            self.world.plenty.level = l;
        }
        let tpd = self.world.config.calendar.ticks_per_day.max(1) as u64;
        if self.world.tick.is_multiple_of(tpd) {
            // Children born here who stop being dependent today (the world marks them
            // weaned during this step).
            let w = &self.world;
            let b = &w.bodies;
            self.totals.weaned += b
                .living()
                .filter(|&s| {
                    let i = s as usize;
                    !b.weaned.get(i).copied().unwrap_or(false)
                        && !b.parents[i][0].is_none()
                        && !w.is_dependent(s)
                })
                .count() as u64;
        }
        let ev = self.world.step(&mut self.ctrl);
        for e in &ev.events {
            match &e.kind {
                EventKind::Born { parents, pos, .. } => {
                    self.totals.births += 1;
                    self.totals.births_two_parent += !parents[1].is_none() as u64;
                    self.note(Note::Born, *pos);
                }
                EventKind::Died { cause, pos, .. } => {
                    let n = match cause {
                        DeathCause::Hunger => {
                            self.totals.deaths_hunger += 1;
                            Note::DiedHunger
                        }
                        DeathCause::Violence => {
                            self.totals.deaths_violence += 1;
                            Note::DiedViolence
                        }
                        DeathCause::OldAge => {
                            self.totals.deaths_age += 1;
                            Note::DiedAge
                        }
                    };
                    self.note(n, *pos);
                }
                EventKind::Gave { to, to_pos, .. } => {
                    self.totals.gifts += 1;
                    if let Some(s) = self.world.slot_of(*to)
                        && self.world.is_dependent(s)
                    {
                        self.totals.gifts_to_children += 1;
                    }
                    self.note(Note::Gave, *to_pos);
                }
                EventKind::Attacked { target_pos, .. } => {
                    self.totals.attacks += 1;
                    self.note(Note::Attack, *target_pos);
                }
                EventKind::MigrantArrived { pos, .. } => {
                    self.totals.migrants += 1;
                    self.note(Note::Migrant, *pos);
                }
                _ => {}
            }
        }
        let b = &self.world.bodies;
        for s in b.living() {
            let i = s as usize;
            self.actions[b.last_action[i] as usize] += 1;
            self.words[b.last_signal[i].min(8) as usize] += 1;
        }
    }

    /// The notable events since the last call (at most `EVENTS_MAX`, the newest).
    pub fn drain_events(&mut self) -> Vec<(Note, u16, u16)> {
        std::mem::take(&mut self.notes)
    }

    fn hue(g: &Genome) -> f32 {
        let k = g.traits.kin;
        k[1].atan2(k[0]).to_degrees().rem_euclid(360.0)
    }

    /// `BODY_LEN` numbers per living body: id, x, y, family hue (degrees), child (0/1),
    /// grain, fruit, health (fractions of full), last action, last direction, last word,
    /// age in years.
    pub fn bodies(&self) -> Vec<f32> {
        let w = &self.world;
        let b = &w.bodies;
        let meter = w.config.body.meter_max;
        let tpy = w.ticks_per_year().max(1) as f32;
        let mut out = Vec::with_capacity(b.count as usize * BODY_LEN);
        for s in b.living() {
            let i = s as usize;
            let (x, y) = w.terrain.xy(b.pos[i] as usize);
            out.extend_from_slice(&[
                b.id[i].0 as f32,
                x as f32,
                y as f32,
                Self::hue(&b.genome[i]),
                w.is_dependent(s) as u8 as f32,
                b.grain[i] / meter,
                b.fruit[i] / meter,
                b.health[i] / w.config.body.health_max,
                b.last_action[i] as u8 as f32,
                b.last_dir[i] as u8 as f32,
                b.last_signal[i] as f32,
                (w.tick - b.born[i]) as f32 / tpy,
            ]);
        }
        out
    }

    /// `THING_LEN` numbers per thing: x, y, kind (0 grain bounty, 1 fruit bounty, 2 food
    /// on the ground, 3 ore bounty), amount (bounty: share of its food left; ground: units).
    pub fn things(&self) -> Vec<f32> {
        let w = &self.world;
        let mut out = Vec::with_capacity((w.bounties.len() + w.caches.len()) * THING_LEN);
        for bo in &w.bounties {
            let (x, y) = w.terrain.xy(bo.tile as usize);
            let kind = match bo.item {
                Item::Grain => 0.0,
                Item::Fruit => 1.0,
                Item::Ore => 3.0,
            };
            out.extend_from_slice(&[x as f32, y as f32, kind, bo.food / bo.full.max(1e-3)]);
        }
        for (t, inv) in &w.caches {
            let (x, y) = w.terrain.xy(*t as usize);
            out.extend_from_slice(&[x as f32, y as f32, 2.0, inv.iter().sum()]);
        }
        out
    }

    pub fn stats(&self) -> IslandStats {
        let w = &self.world;
        let b = &w.bodies;
        let cal = &w.config.calendar;
        let tpd = cal.ticks_per_day.max(1) as u64;
        let children = b.living().filter(|&s| w.is_dependent(s)).count() as u32;
        let pop = w.population();
        let sig = self.ctrl.layout.sigmas.clone();
        let mut mean = [0.0f32; MUT_GROUPS];
        for s in b.living() {
            let m = &b.genome[s as usize].mind;
            if m.len() >= sig.end {
                for (a, v) in mean.iter_mut().zip(&m[sig.clone()]) {
                    *a += v;
                }
            }
        }
        for a in &mut mean {
            *a /= pop.max(1) as f32;
        }
        IslandStats {
            tick: w.tick,
            day: w.tick / tpd,
            year: w.tick / w.ticks_per_year().max(1),
            season: Date::from_tick(w.tick, cal).season.name(),
            pop,
            adults: pop - children,
            children,
            plenty: w.plenty.level,
            totals: self.totals,
            actions: self.actions,
            words: self.words,
            mean_sigmas: mean,
        }
    }

    /// The body standing on a tile.
    pub fn body_at(&self, x: u32, y: u32) -> Option<u64> {
        let t = &self.world.terrain;
        if x >= t.width || y >= t.height {
            return None;
        }
        let o = self.world.occ[t.idx(x, y)];
        (o != World::EMPTY).then(|| self.world.bodies.id[o as usize].0)
    }

    /// One living body in detail, with its mind's current odds.
    pub fn body(&self, id: u64) -> Option<BodyInfo> {
        let w = &self.world;
        let s = w.slot_of(BodyId(id))?;
        let i = s as usize;
        let b = &w.bodies;
        let (x, y) = w.terrain.xy(b.pos[i] as usize);
        let tpy = w.ticks_per_year().max(1) as f32;
        let tr = &b.genome[i].traits;
        let m = self.ctrl.mind(s);
        Some(BodyInfo {
            id,
            name: if tr.surname.is_empty() {
                format!("Islander {id}")
            } else {
                tr.surname.clone()
            },
            x,
            y,
            child: w.is_dependent(s),
            age_years: (w.tick - b.born[i]) as f32 / tpy,
            lifespan_years: tr.lifespan as f32 / tpy,
            grain: b.grain[i] / w.config.body.meter_max,
            fruit: b.fruit[i] / w.config.body.meter_max,
            health: b.health[i] / w.config.body.health_max,
            pack: b.inv[i],
            children_born: b.children[i],
            children_raised: b.raised.get(i).copied().unwrap_or(0),
            doing: b.last_action[i].name(),
            saying: b.last_signal[i],
            act: m.map(|m| m.probs_act).unwrap_or_default(),
            dir: m.map(|m| m.probs_dir).unwrap_or_default(),
            item: m.map(|m| m.probs_item).unwrap_or_default(),
            say: m.map(|m| m.probs_sig).unwrap_or_default(),
        })
    }

    /// A living body's genome.
    pub fn genome(&self, id: u64) -> Option<&Genome> {
        let s = self.world.slot_of(BodyId(id))?;
        Some(&self.world.bodies.genome[s as usize])
    }

    /// One field per tile, as `Lab::field` names them.
    pub fn field(&self, name: &str) -> Vec<f32> {
        field_of(&self.world, name)
    }

    /// Stock on each tile as a share of the most a tile can hold.
    pub fn stock_share(&self) -> Vec<f32> {
        stock_share(&self.world)
    }
}

/// Stock on each tile as a share of the most a tile can hold.
pub fn stock_share(w: &World) -> Vec<f32> {
    let top = w
        .config
        .world
        .grain_cap
        .max(w.config.world.fruit_cap)
        .max(1e-6);
    w.stock.iter().map(|s| (s / top).min(1.0)).collect()
}

/// One landscape field per tile: voice (loudness), voice0..2, aroma, sound, paths, death,
/// shelter. Empty for an unknown name.
pub fn field_of(w: &World, name: &str) -> Vec<f32> {
    let f = &w.fields;
    match name {
        "voice" => (0..f.voice[0].len())
            .map(|i| {
                let v = [f.voice[0][i], f.voice[1][i], f.voice[2][i]];
                (v.iter().map(|x| x * x).sum::<f32>() / 3.0).sqrt()
            })
            .collect(),
        "voice0" => f.voice[0].clone(),
        "voice1" => f.voice[1].clone(),
        "voice2" => f.voice[2].clone(),
        "aroma" => f.aroma.clone(),
        "sound" => f.sound.clone(),
        "paths" => f.paths.clone(),
        "death" => f.death.clone(),
        "shelter" => f.shelter.clone(),
        _ => Vec::new(),
    }
}

#[cfg(test)]
#[allow(
    clippy::disallowed_types,
    reason = "integration tests run minds in a real World"
)]
mod tests {
    use super::*;

    fn site_config() -> Config {
        Config::from_toml(include_str!("../../tank-lab/lab-config.toml")).unwrap()
    }

    fn opts(size: u32, founders: u32) -> IslandOpts {
        IslandOpts {
            seed: 9,
            size,
            founders,
            plenty: 0.0,
            floor: 0,
        }
    }

    #[test]
    fn the_config_is_scaled_by_area() {
        let base = site_config();
        let c = island_config(&base, 48, 3);
        assert_eq!((c.world.width, c.world.height, c.seed), (48, 48, 3));
        assert_eq!(c.world.rivers, 1);
        assert!((c.world.bounty_per_day - 16.0 * 48.0 * 48.0 / 65536.0).abs() < 1e-6);
        assert!((c.world.elevation_scale - 56.0 * 0.3).abs() < 1e-4);
        assert!((c.world.moisture_scale - 80.0 * 0.3).abs() < 1e-4);
        let c = island_config(&base, 96, 3);
        assert_eq!(c.world.rivers, 3);
        assert!((c.world.elevation_scale - 56.0 * 0.375).abs() < 1e-4);
        // The full-size island is left unscaled.
        let real = island_config(&base, 256, 9);
        assert_eq!(real.world.rivers, base.world.rivers);
        assert_eq!(real.world.bounty_per_day, base.world.bounty_per_day);
        assert_eq!(real.world.elevation_scale, base.world.elevation_scale);
    }

    #[test]
    fn sizes_out_of_range_are_refused() {
        let base = site_config();
        assert!(Island::new(&base, opts(8, 10), &[]).is_err());
        assert!(Island::new(&base, opts(200, 10), &[]).is_err());
        assert!(terrain_map(&base, 48, 9).is_ok());
    }

    #[test]
    fn the_books_balance_and_runs_repeat() {
        let base = site_config();
        let mut a = Island::new(&base, opts(32, 40), &[]).unwrap();
        let mut b = Island::new(&base, opts(32, 40), &[]).unwrap();
        assert_eq!(a.world().population(), 40);
        for _ in 0..1500 {
            a.step();
            b.step();
        }
        assert_eq!(a.world().state_hash(), b.world().state_hash());
        let t = a.totals();
        let deaths = t.deaths_hunger + t.deaths_violence + t.deaths_age;
        assert_eq!(
            a.world().population() as u64,
            40 + t.births + t.migrants - deaths
        );
        assert!(deaths > 0, "random founders die");
        assert_eq!(t.migrants, 0, "no floor, no migrants");
        let st = a.stats();
        assert_eq!(st.pop, st.adults + st.children);
        assert_eq!(st.actions.iter().sum::<u64>(), st.words.iter().sum::<u64>());
        assert_eq!(a.bodies().len(), st.pop as usize * BODY_LEN);
        assert!(a.drain_events().len() <= EVENTS_MAX);
        assert!(a.drain_events().is_empty());
    }

    #[test]
    fn a_floor_brings_migrants_and_held_plenty_holds() {
        let base = site_config();
        let mut o = opts(32, 40);
        o.floor = 30;
        o.plenty = 1.0;
        let mut isl = Island::new(&base, o, &[]).unwrap();
        for _ in 0..4800 {
            isl.step();
        }
        assert_eq!(isl.stats().plenty, 1.0);
        assert!(isl.totals().migrants > 0);
        assert!(isl.world().population() >= 25);
        isl.set_plenty(0.25);
        isl.step();
        assert_eq!(isl.stats().plenty, 0.25);
    }
}
