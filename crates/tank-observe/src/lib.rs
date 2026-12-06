//! The observatory: turns what bodies do into peoples, relations, prices and a chronicle.
//!
//! Nothing here changes the world. It reads each tick's events and the world's state and
//! keeps its own history, which is saved in checkpoints so resumes and forks continue it.

pub mod history;
pub mod louvain;
mod notice;
mod peoples;
mod seasons;
mod views;
mod words;

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use serde::{Deserialize, Serialize};
use tank_proto::observe::{
    Entry, EntryKind, Importance, LexiconEntry, METRICS, Origin, Overlay, PeopleView,
    RelationState, RelationView, Route, Sample,
};
use tank_proto::places::Places;
use tank_proto::{StaticWorld, names};
use tank_sim::body::{DeathCause, kin_similarity};
use tank_sim::calendar;
use tank_sim::config::ObservatoryConfig;
use tank_sim::rng::{Purpose, Rng};
use tank_sim::terrain::Kind;
use tank_sim::{Action, BodyId, EventKind, Item, TickEvents, World};

use crate::history::History;

/// Gifts from one body to another awaiting a return: (tick, item, amount).
type GiftQueue = VecDeque<(u64, u8, f32)>;

/// Most blows remembered for war fronts.
const MAX_VIOLENCE: usize = 4000;

/// An exponentially decaying counter, updated once per day.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
pub struct Ema {
    pub v: f32,
}

impl Ema {
    pub fn add(&mut self, x: f32) {
        self.v += x;
    }
    /// Advance one day with the given half-life (days).
    pub fn day(&mut self, half_life: f32) {
        self.v *= 0.5f32.powf(1.0 / half_life.max(0.1));
    }
    /// Approximate rate per day.
    pub fn rate(&self, half_life: f32) -> f32 {
        self.v * (1.0 - 0.5f32.powf(1.0 / half_life.max(0.1)))
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
struct Tie {
    w: f32,
    t: u64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Ties {
    map: BTreeMap<(u64, u64), Tie>,
}

impl Ties {
    fn key(a: u64, b: u64) -> (u64, u64) {
        if a < b { (a, b) } else { (b, a) }
    }
    fn decayed(t: &Tie, now: u64, half_life_ticks: f32) -> f32 {
        t.w * 0.5f32.powf((now - t.t) as f32 / half_life_ticks.max(1.0))
    }
    fn add(&mut self, a: u64, b: u64, w: f32, now: u64, half_life_ticks: f32) {
        if a == b || a == 0 || b == 0 {
            return;
        }
        let e = self
            .map
            .entry(Self::key(a, b))
            .or_insert(Tie { w: 0.0, t: now });
        e.w = (Self::decayed(e, now, half_life_ticks) + w).max(0.0);
        e.t = now;
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Relation {
    attacks: Ema,
    gifts: Ema,
    exchanges: Ema,
    /// Exchanged volume per item, a→b and b→a (a < b).
    flow: [[Ema; 3]; 2],
    state: RelationState,
    since: u64,
    /// Consecutive days above (or below) the thresholds that move the state.
    hot_days: u32,
    calm_days: u32,
    ally_days: u32,
    traded: bool,
}

impl Default for Relation {
    fn default() -> Self {
        Relation {
            attacks: Ema::default(),
            gifts: Ema::default(),
            exchanges: Ema::default(),
            flow: Default::default(),
            state: RelationState::Neutral,
            since: 0,
            hot_days: 0,
            calm_days: 0,
            ally_days: 0,
            traded: false,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct People {
    id: u64,
    name: String,
    hue: f32,
    members: BTreeSet<u64>,
    founded: u64,
    origin: Origin,
    dissolved: Option<u64>,
    absorbed_into: Option<u64>,
    occupancy: Vec<f32>,
    chief: Option<u64>,
    chief_candidate: Option<(u64, u32)>,
    /// Partitions in a row this people has not been found.
    #[serde(default)]
    missed: u32,
    centre: (f32, f32),
    wealth_per_head: f32,
    gini: f32,
    sharing: Ema,
    exchanges: Ema,
    lineages: Vec<(u64, u32)>,
    population_history: Vec<u32>,
}

/// A group seen in a partition but not yet announced (hysteresis).
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Pending {
    members: BTreeSet<u64>,
    seen: u32,
    split_from: Option<u64>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Day {
    births: u32,
    deaths: [u32; 3],
    migrants: u32,
    exchanges: u32,
    sharing: u32,
    ore_exchanges: u32,
    ore_regives: u32,
    attacks_within: u32,
    attacks_between: u32,
    bounty_taken: f32,
    bounty_lost: f32,
    dependents_starved: u32,
    births_two_parent: u32,
}

/// Situations a signal can be associated with.
pub const SITUATIONS: [&str; 8] = [
    "being attacked",
    "attacker nearby",
    "food on their tile",
    "kin nearby",
    "a stranger nearby",
    "giving",
    "receiving",
    "courting",
];

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Lexicon {
    /// [token 1..=8][situation] counts and per-token totals, decaying yearly.
    with: Vec<[f32; 8]>,
    uses: Vec<f32>,
    /// Situation counts over all observed signals (the baseline).
    base: [f32; 8],
    all: f32,
    /// Uses per day, EMA.
    per_day: Vec<Ema>,
    today: Vec<u32>,
}

impl Default for Lexicon {
    fn default() -> Self {
        Lexicon {
            with: vec![[0.0; 8]; 9],
            uses: vec![0.0; 9],
            base: [0.0; 8],
            all: 0.0,
            per_day: vec![Ema::default(); 9],
            today: vec![0; 9],
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Watch {
    due: u64,
    signaller: u64,
    people: u64,
    /// (slot, id, action when the call was made, changed since).
    neighbours: Vec<(u32, u64, u8, bool)>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Observatory {
    next_people: u64,
    next_entry: u64,
    day: Day,
    season_hunger: u32,
    season_pop_start: u32,
    /// Each body's most recent people and when it was last seen in it, so a group that
    /// forms after a spell apart is still known to have broken away.
    #[serde(default)]
    last_people: BTreeMap<u64, (u64, u64)>,
    /// Hunger deaths as a share of the starting population, for the last four seasons.
    #[serde(default)]
    hunger_shares: Vec<f32>,
    season_migrants: u32,
    season_raids: BTreeMap<(u64, u64), (u32, (u16, u16))>,
    minor_this_season: u32,
    /// Gives awaiting a return gift: (from, to) -> (tick, item, amount).
    pending: BTreeMap<(u64, u64), GiftQueue>,
    /// Recent exchange prices: (tick, fruit-in-grain or ore-in-grain, which).
    prices: VecDeque<(u64, u8, f32)>,
    price_fruit: f32,
    price_ore: f32,
    ore_holders: BTreeMap<u64, u64>,
    money_index: f32,
    money_announced: bool,
    ties: Ties,
    peoples: Vec<People>,
    pending_peoples: Vec<Pending>,
    member_of: BTreeMap<u64, u64>,
    relations: BTreeMap<(u64, u64), Relation>,
    tribute: BTreeMap<u64, Ema>,
    influence: BTreeMap<u64, Ema>,
    watches: VecDeque<Watch>,
    change_rate: Ema,
    lexicon: Lexicon,
    recent_attacks: VecDeque<(u64, u16, u16, u64)>,
    recent_gifts: VecDeque<(u64, u64)>,
    /// Blows between peoples in the last season: (x, y, a, b, tick), a < b.
    recent_violence: Vec<(u16, u16, u64, u64, u64)>,
    /// Food each people put down on keeping ground this season, and where.
    season_kept: BTreeMap<u64, (f32, (u16, u16))>,
    /// Peoples the chronicle has already called food-keepers.
    keepers: BTreeSet<u64>,
    /// Peoples the chronicle has seen work a bounty together.
    bounty_peoples: BTreeSet<u64>,
    lineage_peak: BTreeMap<u64, u32>,
    eldest: Option<(u64, u64)>,
    pub history: History,
    lineage_history: Vec<tank_proto::observe::LineageSample>,
    pub chronicle: Vec<Entry>,
    keyframes: Vec<Overlay>,
    overlay: Option<Overlay>,
    diversity: f32,
    #[serde(skip)]
    places: Option<Places>,
    #[serde(skip)]
    fresh: Vec<Entry>,
}

/// The static world description an observatory needs for place names.
pub fn static_world(w: &World) -> StaticWorld {
    let t = &w.terrain;
    let mut river = vec![0u8; t.len().div_ceil(8)];
    for (i, &r) in t.river.iter().enumerate() {
        if r {
            river[i / 8] |= 1 << (i % 8);
        }
    }
    let mut caves = vec![0u8; t.len().div_ceil(8)];
    for i in 0..t.len() {
        if t.is_cave(i) {
            caves[i / 8] |= 1 << (i % 8);
        }
    }
    StaticWorld {
        width: t.width as u16,
        height: t.height as u16,
        terrain: t.kind.iter().map(|k| *k as u8).collect(),
        river,
        caves,
        caps: [
            w.config.world.grain_cap,
            w.config.world.fruit_cap,
            w.config.world.ore_cap,
        ],
        elevation: t
            .elevation
            .iter()
            .map(|e| (e.clamp(0.0, 1.0) * 255.0) as u8)
            .collect(),
    }
}

fn pos_of(w: &World, slot: u32) -> (u16, u16) {
    let (x, y) = w.terrain.xy(w.bodies.pos[slot as usize] as usize);
    (x as u16, y as u16)
}

fn gini(mut v: Vec<f32>) -> f32 {
    if v.len() < 2 {
        return 0.0;
    }
    v.sort_by(|a, b| a.total_cmp(b));
    let n = v.len() as f64;
    let sum: f64 = v.iter().map(|&x| x as f64).sum();
    if sum <= 0.0 {
        return 0.0;
    }
    let mut acc = 0.0f64;
    for (i, &x) in v.iter().enumerate() {
        acc += (2.0 * (i as f64 + 1.0) - n - 1.0) * x as f64;
    }
    (acc / (n * sum)).clamp(0.0, 1.0) as f32
}

/// Share of total wealth held by each tenth of the population, poorest first.
fn deciles(v: &[f32]) -> [f32; 10] {
    let mut out = [0.0f32; 10];
    if v.is_empty() {
        return out;
    }
    let mut s = v.to_vec();
    s.sort_by(|a, b| a.total_cmp(b));
    let total: f32 = s.iter().sum::<f32>().max(1e-9);
    let n = s.len();
    for (i, x) in s.iter().enumerate() {
        out[(i * 10 / n).min(9)] += x / total;
    }
    out
}

fn median(v: &mut [f32]) -> Option<f32> {
    if v.is_empty() {
        return None;
    }
    v.sort_by(|a, b| a.total_cmp(b));
    Some(v[v.len() / 2])
}

impl Observatory {
    pub fn new(w: &World) -> Observatory {
        let mut o = Observatory {
            next_people: 1,
            next_entry: 1,
            history: History::new(w.config.observatory.recent_days as usize),
            price_fruit: 1.0,
            season_pop_start: w.population(),
            ..Default::default()
        };
        o.places = Some(Places::new(&static_world(w)));
        o
    }

    fn places(&mut self, w: &World) -> &Places {
        if self.places.is_none() {
            self.places = Some(Places::new(&static_world(w)));
        }
        self.places.as_ref().unwrap()
    }

    /// Chronicle entries recorded since the last call (for streaming and the log file).
    pub fn take_fresh(&mut self) -> Vec<Entry> {
        std::mem::take(&mut self.fresh)
    }

    pub fn people_of(&self, body: u64) -> Option<(u64, String, bool)> {
        let pid = *self.member_of.get(&body)?;
        let p = self.peoples.iter().find(|p| p.id == pid)?;
        Some((pid, p.name.clone(), p.chief == Some(body)))
    }

    pub fn overlay(&self) -> Option<&Overlay> {
        self.overlay.as_ref()
    }

    pub fn keyframe_near(&self, tick: u64) -> Option<&Overlay> {
        self.keyframes.iter().min_by_key(|k| k.tick.abs_diff(tick))
    }

    pub fn lineage_history(&self, from: u64, to: u64) -> Vec<tank_proto::observe::LineageSample> {
        self.lineage_history
            .iter()
            .filter(|(t, _)| *t >= from && *t <= to)
            .cloned()
            .collect()
    }

    pub fn latest_sample(&self) -> Option<&Sample> {
        self.history.latest()
    }

    fn people_name(&self, id: u64) -> String {
        self.peoples
            .iter()
            .find(|p| p.id == id)
            .map(|p| p.name.clone())
            .unwrap_or_else(|| "a people now gone".into())
    }

    /// Feed one tick. Call after `World::step`.
    pub fn observe(&mut self, w: &World, ev: &TickEvents) {
        let cfg = w.config.observatory.clone();
        let tpd = w.config.calendar.ticks_per_day.max(1) as u64;
        let tie_hl = cfg.tie_half_life_days * tpd as f32;
        let now = w.tick;
        if self.places.is_none() {
            self.places = Some(Places::new(&static_world(w)));
        }
        let mut sampled_signals = 0;
        // Bodies removed this tick, by id, for death bookkeeping.
        let mut died: Vec<(u64, DeathCause, u64, (u16, u16))> = Vec::new();
        // Bounty workers this tick by (people, bounty position), for "first worked together".
        let mut bounty_crews: BTreeMap<(u64, (u16, u16)), Vec<u64>> = BTreeMap::new();
        for e in &ev.events {
            match &e.kind {
                EventKind::Born { parents, .. } => {
                    self.day.births += 1;
                    if !parents[1].is_none() {
                        self.day.births_two_parent += 1;
                        self.ties.add(parents[0].0, parents[1].0, 5.0, now, tie_hl);
                    }
                }
                EventKind::Died {
                    id,
                    cause,
                    killer,
                    pos,
                    ..
                } => {
                    let k = match cause {
                        DeathCause::Hunger => 0,
                        DeathCause::Violence => 1,
                        DeathCause::OldAge => 2,
                    };
                    self.day.deaths[k] += 1;
                    if k == 0 {
                        self.season_hunger += 1;
                        if let Some(o) = w.obituaries.iter().find(|o| o.id == *id) {
                            let days = (now - o.born) as f32 / tpd as f32;
                            if days < w.childhood_of(&o.traits) {
                                self.day.dependents_starved += 1;
                            }
                        }
                    }
                    died.push((id.0, *cause, killer.0, *pos));
                }
                EventKind::MigrantArrived { .. } => {
                    self.day.migrants += 1;
                    self.season_migrants += 1;
                }
                EventKind::WorkedBounty {
                    id, pos, amount, ..
                } => {
                    self.day.bounty_taken += amount;
                    if let Some(&p) = self.member_of.get(&id.0) {
                        bounty_crews.entry((p, *pos)).or_default().push(id.0);
                    }
                }
                EventKind::BountyGone { left, .. } => self.day.bounty_lost += left,
                EventKind::Gave {
                    from,
                    to,
                    item,
                    amount,
                    ..
                } => {
                    self.recent_gifts.push_back((now, to.0));
                    self.on_give(w, from.0, to.0, *item, *amount, now, tie_hl);
                }
                EventKind::PutDown {
                    id,
                    pos,
                    item,
                    amount,
                } => {
                    let tile = w.terrain.idx(pos.0 as u32, pos.1 as u32);
                    if *item != Item::Ore
                        && w.terrain.kind[tile] == Kind::Mountain
                        && let Some(&p) = self.member_of.get(&id.0)
                    {
                        let e = self.season_kept.entry(p).or_insert((0.0, *pos));
                        e.0 += amount;
                    }
                }
                EventKind::Attacked {
                    attacker,
                    target,
                    target_pos,
                    ..
                } => {
                    self.ties.add(attacker.0, target.0, -4.0, now, tie_hl);
                    self.recent_attacks
                        .push_back((now, target_pos.0, target_pos.1, target.0));
                    let (pa, pb) = (
                        self.member_of.get(&attacker.0).copied(),
                        self.member_of.get(&target.0).copied(),
                    );
                    match (pa, pb) {
                        (Some(a), Some(b)) if a != b => {
                            self.day.attacks_between += 1;
                            let key = if a < b { (a, b) } else { (b, a) };
                            self.relations.entry(key).or_default().attacks.add(1.0);
                            self.recent_violence.push((
                                target_pos.0,
                                target_pos.1,
                                key.0,
                                key.1,
                                now,
                            ));
                            let r = self.season_raids.entry(key).or_insert((0, *target_pos));
                            r.0 += 1;
                        }
                        _ => self.day.attacks_within += 1,
                    }
                }
                EventKind::Signalled { id, token, .. } => {
                    if sampled_signals < 100 {
                        sampled_signals += 1;
                        self.on_signal(w, id.0, *token, now);
                    }
                }
                EventKind::PlentyBegan => {
                    let d = calendar::Date::from_tick(now, &w.config.calendar);
                    self.record(
                        w,
                        EntryKind::PlentyBegan,
                        Importance::Notable,
                        format!(
                            "In {} {} of Year {}, the world began, in an Age of Plenty.",
                            d.part.name(),
                            d.season.name(),
                            d.year
                        ),
                        vec![],
                        vec![],
                        None,
                    );
                }
                EventKind::PlentyEnded => {
                    let d = calendar::Date::from_tick(now, &w.config.calendar);
                    self.record(
                        w,
                        EntryKind::PlentyEnded,
                        Importance::Notable,
                        format!(
                            "In {} {} of Year {}, the Age of Plenty came to an end.",
                            d.part.name(),
                            d.season.name(),
                            d.year
                        ),
                        vec![],
                        vec![],
                        None,
                    );
                }
                _ => {}
            }
        }
        // Peoples whose members first worked a bounty together.
        for ((p, pos), crew) in bounty_crews {
            if crew.len() < 2 || self.bounty_peoples.contains(&p) {
                continue;
            }
            if !self
                .peoples
                .iter()
                .any(|x| x.id == p && x.dissolved.is_none())
            {
                continue;
            }
            let first = self.bounty_peoples.is_empty();
            self.bounty_peoples.insert(p);
            let date = calendar::Date::from_tick(now, &w.config.calendar);
            let where_ = self.places(w).describe(pos.0, pos.1);
            let name = self.people_name(p);
            let text = if first {
                format!(
                    "In {} {} of Year {}, {name} worked a bounty together, {where_}: the first on the island to do so.",
                    date.part.name(),
                    date.season.name(),
                    date.year
                )
            } else {
                format!(
                    "In {} {} of Year {}, {name} first worked a bounty together, {where_}.",
                    date.part.name(),
                    date.season.name(),
                    date.year
                )
            };
            let imp = if first {
                Importance::Notable
            } else {
                Importance::Minor
            };
            self.record(
                w,
                EntryKind::FirstBounty,
                imp,
                text,
                vec![p],
                crew,
                Some(pos),
            );
        }
        for (id, cause, killer, pos) in died {
            self.on_death(w, id, cause, killer, pos);
        }
        while self.recent_attacks.front().is_some_and(|a| now - a.0 > 3) {
            self.recent_attacks.pop_front();
        }
        while self.recent_gifts.front().is_some_and(|g| now - g.0 > 3) {
            self.recent_gifts.pop_front();
        }
        if now.is_multiple_of(10) {
            self.expire_pending(now, cfg.exchange_window_ticks as u64);
        }
        self.process_watches(w, now);
        if now.is_multiple_of(10) {
            self.adjacency(w, now, tie_hl);
        }
        if now.is_multiple_of(tpd) {
            self.end_of_day(w);
        }
        let part_every = cfg.partition_every_days.max(1) as u64 * tpd;
        if now.is_multiple_of(part_every) && now > 0 {
            self.partition(w);
        }
    }

    fn expire_pending(&mut self, now: u64, window: u64) {
        let mut expired = 0u32;
        self.pending.retain(|_, q| {
            while q.front().is_some_and(|g| now - g.0 > window) {
                q.pop_front();
                expired += 1;
            }
            !q.is_empty()
        });
        self.day.sharing += expired;
    }
}

/// Keep every keyframe from the last two years, one per year back to 50 years, one per
/// decade before that.
fn thin_keyframes(k: &mut Vec<Overlay>, now: u64, tpy: u64) {
    let mut seen: BTreeSet<(u8, u64)> = BTreeSet::new();
    k.retain(|o| {
        let age = now.saturating_sub(o.tick);
        let key = if age <= 2 * tpy {
            (0, o.tick)
        } else if age <= 50 * tpy {
            (1, o.tick / tpy)
        } else {
            (2, o.tick / (10 * tpy))
        };
        seen.insert(key)
    });
}

/// Mean genetic distance over `pairs` seeded random pairs of living bodies (RMS gene
/// difference). Disjoint pairs, not all pairs: the same mean at a fraction of the cost.
fn diversity(w: &World, pairs: usize) -> f32 {
    let living: Vec<u32> = w.bodies.living().collect();
    if living.len() < 2 {
        return 0.0;
    }
    let mut rng = Rng::stream(w.seed, w.tick, Purpose::Observe, 2);
    let mut sum = 0.0f64;
    let mut n = 0u32;
    for _ in 0..pairs {
        let a = living[rng.below(living.len() as u32) as usize];
        let b = living[rng.below(living.len() as u32) as usize];
        if a == b {
            continue;
        }
        let (ga, gb) = (
            &w.bodies.genome[a as usize].mind,
            &w.bodies.genome[b as usize].mind,
        );
        if ga.len() != gb.len() || ga.is_empty() {
            continue;
        }
        let d: f64 = ga
            .iter()
            .zip(gb)
            .map(|(x, y)| ((x - y) as f64).powi(2))
            .sum::<f64>()
            / ga.len() as f64;
        sum += d.sqrt();
        n += 1;
    }
    if n == 0 { 0.0 } else { (sum / n as f64) as f32 }
}

#[cfg(test)]
mod tests;
