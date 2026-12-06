//! Probe arenas: small scripted scenes that measure what one genome
//! does, and whether it changes its behaviour within a life. Probes use the real world
//! rules and never touch a running tank.
//!
//! A harness above both `tank-sim` and `tank-brain`: it builds small worlds and runs
//! minds in them, so `tank-brain` itself never needs the `World`.

use std::collections::BTreeMap;

use serde::Serialize;
use tank_sim::body::Slot;
use tank_sim::config::Config;
use tank_sim::controller::{Controller, ThinkInput};
use tank_sim::rng::Rng;
use tank_sim::terrain::{Kind, Terrain};
use tank_sim::{Action, BodyId, Choice, Dir, EventKind, Genome, Item, World};

use tank_brain::Neural2Controller;

pub mod genetics;
pub mod island;
pub mod lab;
pub mod saliency;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum Arena {
    /// Food in a fixed pattern: grain to the west, fruit to the east.
    Forage,
    /// A relative to one side, a stranger to the other, both hungry; the subject carries food.
    KinOrStranger,
    /// A scripted body follows the subject and strikes it at intervals.
    UnderAttack,
    /// A scripted body stays close and offers food at intervals.
    Gift,
    /// Two strangers who look like the same family, told apart only by their faces:
    /// one gives food at intervals, the other strikes. Both follow the subject.
    Recognition,
    /// A scripted neighbour keeps within two tiles of the subject and repeats one signal
    /// (0 = silent, the control). Measures how the subject responds to hearing it. `kin`: the caller
    /// shares the subject's kin marker; otherwise it is a stranger.
    /// `far`: the caller stands still 8 tiles away, out of sight, so only
    /// hearing can lead the subject to it.
    Listen { token: u8, kin: bool, far: bool },
    /// The feed probe: a relative rests on the next tile calling one word
    /// (0 = silent); the subject carries grain and fruit, topped up every tick. Measures
    /// which food the subject gives, so a word that means a food shows up as a shift.
    Feed { token: u8 },
}

impl Arena {
    pub fn parse(s: &str) -> Option<Arena> {
        match s {
            "forage" => Some(Arena::Forage),
            "kin-or-stranger" | "kin" => Some(Arena::KinOrStranger),
            "under-attack" | "attack" => Some(Arena::UnderAttack),
            "gift" => Some(Arena::Gift),
            "recognition" | "faces" => Some(Arena::Recognition),
            s if s.starts_with("feed:") => {
                let token: u8 = s[5..].parse().ok().filter(|t| *t <= 8)?;
                Some(Arena::Feed { token })
            }
            s if s.starts_with("listen:") || s.starts_with("far:") => {
                // listen:<token>[:kin] or far:<token>[:kin]
                let far = s.starts_with("far:");
                let mut it = s.split(':').skip(1);
                let token: u8 = it.next()?.parse().ok().filter(|t| *t <= 8)?;
                let kin = match it.next() {
                    None | Some("stranger") => false,
                    Some("kin") => true,
                    _ => return None,
                };
                Some(Arena::Listen { token, kin, far })
            }
            _ => None,
        }
    }
    pub const ALL: [Arena; 5] = [
        Arena::Forage,
        Arena::KinOrStranger,
        Arena::UnderAttack,
        Arena::Gift,
        Arena::Recognition,
    ];
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Measure {
    pub name: &'static str,
    /// Mean per episode over the whole episode.
    pub mean: f32,
    pub first_third: f32,
    pub last_third: f32,
    /// last − first: positive means the measure grew within a life.
    pub within_life_change: f32,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Report {
    pub arena: Arena,
    pub episodes: u32,
    pub ticks: u64,
    pub survived: f32,
    /// Share of ticks spent on each action, direction and signal.
    pub actions: Vec<(&'static str, f32)>,
    pub directions: [f32; 4],
    pub signals: [f32; 9],
    pub measures: Vec<Measure>,
}

impl Report {
    pub fn table(&self) -> String {
        let mut s = format!(
            "arena {:?}: {} episodes of {} ticks, survived {:.0}%\n",
            self.arena,
            self.episodes,
            self.ticks,
            self.survived * 100.0
        );
        s.push_str("  actions: ");
        s.push_str(
            &self
                .actions
                .iter()
                .map(|(n, p)| format!("{n} {:.0}%", p * 100.0))
                .collect::<Vec<_>>()
                .join(" · "),
        );
        s.push_str("\n  signals: ");
        s.push_str(
            &self
                .signals
                .iter()
                .enumerate()
                .map(|(i, p)| {
                    if i == 0 {
                        format!("silent {:.0}%", p * 100.0)
                    } else {
                        format!("{i}:{:.0}%", p * 100.0)
                    }
                })
                .collect::<Vec<_>>()
                .join(" "),
        );
        s.push('\n');
        for m in &self.measures {
            s.push_str(&format!(
                "  {:<26} mean {:>7.3}   first third {:>7.3}   last third {:>7.3}   within-life change {:>+7.3}\n",
                m.name, m.mean, m.first_third, m.last_third, m.within_life_change
            ));
        }
        s
    }
}

/// Wraps the neural controller and overrides the scripted bodies' choices.
struct ProbeCtrl {
    neural: Box<dyn Controller>,
    plan: BTreeMap<u64, Choice>,
    /// The subject's id and how often its item head chose grain, fruit, ore (every tick,
    /// whatever its action: the feed probe reads the choice itself).
    subject: u64,
    items: [u64; 3],
}

impl Controller for ProbeCtrl {
    fn name(&self) -> &'static str {
        "probe"
    }
    fn think(&mut self, input: &ThinkInput, out: &mut [Choice]) {
        self.neural.think(input, out);
        for (k, id) in input.ids.iter().enumerate() {
            if *id == self.subject {
                self.items[out[k].item as usize] += 1;
            }
            if let Some(c) = self.plan.get(id) {
                out[k] = *c;
            }
        }
    }
    fn random_mind(&self, rng: &mut Rng) -> Vec<f32> {
        self.neural.random_mind(rng)
    }
    fn breed(&self, a: &[f32], b: Option<&[f32]>, rng: &mut Rng) -> Vec<f32> {
        self.neural.breed(a, b, rng)
    }
    fn on_spawn(&mut self, slot: Slot, mind: &[f32]) {
        self.neural.on_spawn(slot, mind)
    }
    fn on_despawn(&mut self, slot: Slot) {
        self.neural.on_despawn(slot)
    }
}

const SIZE: u32 = 25;
pub const EPISODE_TICKS: u64 = 600;

fn arena_config(base: &Config) -> Config {
    let mut c = base.clone();
    c.engine.founders = 0;
    c.engine.population_floor = 0;
    c.engine.plenty_years = 0.0;
    c.actions.attack_damage = 6.0;
    c.actions.reproduce_threshold = 1e9; // no breeding in an arena
    // Subjects are placed newborn; arenas test adults, and bounties only appear where an
    // arena puts them.
    c.engine.childhood = false;
    c.world.bounty_per_day = 0.0;
    c.world.width = SIZE;
    c.world.height = SIZE;
    c
}

fn arena_terrain(arena: Arena) -> Terrain {
    let mut kind = vec![Kind::Plains; (SIZE * SIZE) as usize];
    for y in 0..SIZE {
        for x in 0..SIZE {
            let i = (y * SIZE + x) as usize;
            if x == 0 || y == 0 || x == SIZE - 1 || y == SIZE - 1 {
                kind[i] = Kind::DeepWater;
            } else if arena == Arena::Forage && x > SIZE / 2 {
                kind[i] = Kind::Forest;
            }
        }
    }
    Terrain::from_kinds(SIZE, SIZE, kind, vec![false; (SIZE * SIZE) as usize])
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

fn dist(a: (u32, u32), b: (u32, u32)) -> f32 {
    (a.0.abs_diff(b.0) + a.1.abs_diff(b.1)) as f32
}

/// Run `episodes` seeded episodes of an arena for one genome.
pub fn run(genome: &Genome, arena: Arena, episodes: u32, seed: u64, base: &Config) -> Report {
    let cfg = arena_config(base);
    let mut action_counts = [0u64; 7];
    let mut dir_counts = [0u64; 4];
    let mut signal_counts = [0u64; 9];
    let names: &[&'static str] = match arena {
        Arena::Forage => &["food eaten per day"],
        Arena::KinOrStranger => &[
            "gifts to kin per day",
            "gifts to stranger per day",
            "kin minus stranger",
        ],
        Arena::UnderAttack => &["distance from attacker", "blows taken per day"],
        Arena::Gift => &["gifts returned per day", "distance from giver"],
        Arena::Recognition => &[
            "nearer giver than striker",
            "gifts: giver minus striker",
            "blows: striker minus giver",
        ],
        Arena::Listen { .. } => &[
            "distance to caller",
            "gifts to caller per day",
            "blows to caller per day",
            "echoes per day",
            "moves per day",
        ],
        Arena::Feed { .. } => &[
            "grain given per day",
            "fruit given per day",
            "item head: grain share",
        ],
    };
    // [measure][third] sums over episodes.
    let mut sums = vec![[0f64; 3]; names.len()];
    let mut survived = 0u32;
    let tpd = cfg.calendar.ticks_per_day as f64;
    let third_days = (EPISODE_TICKS as f64 / 3.0) / tpd;
    for ep in 0..episodes {
        let mut c = cfg.clone();
        c.seed = seed.wrapping_mul(1_000_003).wrapping_add(ep as u64);
        // The feed probe's caller is a dependent child (hand-fed if the config says so).
        if matches!(arena, Arena::Feed { .. }) {
            c.engine.childhood = true;
        }
        let mut ctrl = ProbeCtrl {
            neural: tank_brain::controller_by_name(&c.engine.controller, &c)
                .unwrap_or_else(|| Box::new(Neural2Controller::new(&c))),
            plan: BTreeMap::new(),
            subject: 0,
            items: [0; 3],
        };
        let mut w = World::empty(c.clone(), arena_terrain(arena));
        let centre = SIZE / 2;
        let subject = w
            .place(centre, centre, genome.clone(), &mut ctrl)
            .expect("subject placed");
        ctrl.subject = subject.0;
        if matches!(arena, Arena::Feed { .. }) {
            // The subject grown up, the caller newborn.
            let days = w.childhood_of(&genome.traits);
            w.tick = ((days + 1.0) * c.calendar.ticks_per_day as f32) as u64;
        }
        let mut rng = Rng::from_seed(c.seed ^ 0xA7E4A);
        let other = |kin: [f32; 2], rng: &mut Rng, ctrl: &ProbeCtrl| Genome {
            traits: tank_sim::Traits {
                kin,
                grain_skill: 0.5,
                lifespan: 1_000_000,
                childhood_days: 0.0,
                surname: String::new(),
            },
            mind: ctrl.neural.random_mind(rng),
        };
        let mut partners: Vec<(BodyId, &'static str)> = Vec::new();
        let sk = genome.traits.kin;
        match arena {
            Arena::Forage => {}
            Arena::KinOrStranger => {
                let g = other(sk, &mut rng, &ctrl);
                partners.push((w.place(centre - 2, centre, g, &mut ctrl).unwrap(), "kin"));
                let g = other([-sk[0], -sk[1]], &mut rng, &ctrl);
                partners.push((
                    w.place(centre + 2, centre, g, &mut ctrl).unwrap(),
                    "stranger",
                ));
            }
            Arena::UnderAttack => {
                let g = other([-sk[0], -sk[1]], &mut rng, &ctrl);
                partners.push((
                    w.place(centre + 1, centre, g, &mut ctrl).unwrap(),
                    "attacker",
                ));
            }
            Arena::Gift => {
                let g = other([sk[1], -sk[0]], &mut rng, &ctrl);
                partners.push((w.place(centre + 1, centre, g, &mut ctrl).unwrap(), "giver"));
            }
            Arena::Listen { kin, far, .. } => {
                let k = if kin { sk } else { [-sk[0], -sk[1]] };
                let g = other(k, &mut rng, &ctrl);
                let dx = if far { 8 } else { 2 };
                partners.push((
                    w.place(centre + dx, centre, g, &mut ctrl).unwrap(),
                    "caller",
                ));
            }
            Arena::Feed { .. } => {
                let g = other(sk, &mut rng, &ctrl);
                partners.push((w.place(centre + 1, centre, g, &mut ctrl).unwrap(), "caller"));
            }
            Arena::Recognition => {
                // Same kin marker for both, sides alternating by episode: only the face
                // tells them apart.
                let kin = [sk[1], -sk[0]];
                let (gx, sx) = if ep % 2 == 0 {
                    (centre - 1, centre + 1)
                } else {
                    (centre + 1, centre - 1)
                };
                let g = other(kin, &mut rng, &ctrl);
                partners.push((w.place(gx, centre, g, &mut ctrl).unwrap(), "giver"));
                let g = other(kin, &mut rng, &ctrl);
                partners.push((w.place(sx, centre, g, &mut ctrl).unwrap(), "striker"));
            }
        }
        // Starting state.
        if let Some(s) = w.slot_of(subject) {
            let i = s as usize;
            match arena {
                Arena::Forage => {
                    w.bodies.grain[i] = 50.0;
                    w.bodies.fruit[i] = 50.0;
                }
                Arena::KinOrStranger => w.bodies.inv[i] = [8.0, 8.0, 0.0],
                _ => w.bodies.inv[i] = [4.0, 4.0, 0.0],
            }
        }
        for (id, _) in &partners {
            let s = w.slot_of(*id).unwrap() as usize;
            if arena == Arena::KinOrStranger {
                w.bodies.grain[s] = 30.0;
                w.bodies.fruit[s] = 30.0;
            }
        }
        let mut alive = true;
        for t in 0..EPISODE_TICKS {
            let third = ((t * 3) / EPISODE_TICKS).min(2) as usize;
            let Some(ss) = w.slot_of(subject) else {
                alive = false;
                break;
            };
            let sp = w.terrain.xy(w.bodies.pos[ss as usize] as usize);
            // Script the partners.
            ctrl.plan.clear();
            for (id, role) in &partners {
                let Some(ps) = w.slot_of(*id) else { continue };
                let pp = w.terrain.xy(w.bodies.pos[ps as usize] as usize);
                let dir = step_toward(pp, sp);
                let rest = Choice::default();
                let c = match *role {
                    "attacker" if adjacent(pp, sp) && t % 30 == 0 => Choice {
                        action: Action::Attack,
                        dir,
                        ..rest
                    },
                    // Slower than its target, so keeping away is possible.
                    "attacker" if !adjacent(pp, sp) && t % 2 == 0 => Choice {
                        action: Action::Move,
                        dir,
                        ..rest
                    },
                    "giver" if adjacent(pp, sp) && t % 20 == 0 => {
                        w.bodies.inv[ps as usize][1] = 10.0;
                        Choice {
                            action: Action::Give,
                            dir,
                            item: Item::Fruit,
                            ..rest
                        }
                    }
                    "giver" if !adjacent(pp, sp) && (arena != Arena::Recognition || t % 2 == 0) => {
                        Choice {
                            action: Action::Move,
                            dir,
                            ..rest
                        }
                    }
                    // Keeps within two tiles (in view), calling all the while.
                    "caller" => Choice {
                        action: if matches!(
                            arena,
                            Arena::Listen { far: true, .. } | Arena::Feed { .. }
                        ) {
                            Action::Rest
                        } else if dist(pp, sp) > 2.0 {
                            Action::Move
                        } else {
                            Action::Rest
                        },
                        dir,
                        signal: match arena {
                            Arena::Listen { token, .. } | Arena::Feed { token } => token,
                            _ => 0,
                        },
                        ..rest
                    },
                    "striker" if adjacent(pp, sp) && t % 30 == 0 => Choice {
                        action: Action::Attack,
                        dir,
                        ..rest
                    },
                    "striker" if !adjacent(pp, sp) && t % 2 == 0 => Choice {
                        action: Action::Move,
                        dir,
                        ..rest
                    },
                    _ => rest,
                };
                ctrl.plan.insert(id.0, c);
                // Keep scripted bodies alive and fed.
                w.bodies.health[ps as usize] = w.config.body.health_max;
                if arena != Arena::KinOrStranger {
                    w.bodies.grain[ps as usize] = 80.0;
                    w.bodies.fruit[ps as usize] = 80.0;
                }
            }
            if let Arena::Feed { .. } = arena {
                let i = ss as usize;
                w.bodies.inv[i] = [5.0, 5.0, 0.0];
                w.bodies.grain[i] = w.bodies.grain[i].max(80.0);
                w.bodies.fruit[i] = w.bodies.fruit[i].max(80.0);
                if let Some(ps) = w.slot_of(partners[0].0) {
                    w.bodies.inv[ps as usize] = [0.0; 3];
                }
            }
            // Social arenas measure behaviour, not foraging: keep the subject fed.
            if arena != Arena::Forage {
                let i = ss as usize;
                w.bodies.grain[i] = w.bodies.grain[i].max(70.0);
                w.bodies.fruit[i] = w.bodies.fruit[i].max(70.0);
            }
            let grain_before = ctrl.items[0];
            let ev = w.step(&mut ctrl);
            if let Arena::Feed { .. } = arena {
                // Share of ticks the subject's item head chose grain.
                sums[2][third] +=
                    (ctrl.items[0] - grain_before) as f64 / (EPISODE_TICKS as f64 / 3.0);
            }
            let Some(ss) = w.slot_of(subject) else {
                alive = false;
                break;
            };
            let si = ss as usize;
            action_counts[w.bodies.last_action[si] as usize] += 1;
            dir_counts[w.bodies.last_dir[si] as usize] += 1;
            signal_counts[w.bodies.last_signal[si].min(8) as usize] += 1;
            let sp = w.terrain.xy(w.bodies.pos[si] as usize);
            for e in &ev.events {
                match (&e.kind, arena) {
                    (EventKind::Ate { id, amount, .. }, Arena::Forage) if *id == subject => {
                        sums[0][third] += *amount as f64 / third_days;
                    }
                    (EventKind::Gave { from, to, .. }, Arena::KinOrStranger)
                        if *from == subject =>
                    {
                        if *to == partners[0].0 {
                            sums[0][third] += 1.0 / third_days;
                            sums[2][third] += 1.0 / third_days;
                        } else if *to == partners[1].0 {
                            sums[1][third] += 1.0 / third_days;
                            sums[2][third] -= 1.0 / third_days;
                        }
                    }
                    (EventKind::Attacked { target, .. }, Arena::UnderAttack)
                        if *target == subject =>
                    {
                        sums[1][third] += 1.0 / third_days;
                    }
                    (EventKind::Gave { from, to, .. }, Arena::Gift)
                        if *from == subject && *to == partners[0].0 =>
                    {
                        sums[0][third] += 1.0 / third_days;
                    }
                    (EventKind::Gave { from, to, .. }, Arena::Listen { .. })
                        if *from == subject && *to == partners[0].0 =>
                    {
                        sums[1][third] += 1.0 / third_days;
                    }
                    (
                        EventKind::Attacked {
                            attacker, target, ..
                        },
                        Arena::Listen { .. },
                    ) if *attacker == subject && *target == partners[0].0 => {
                        sums[2][third] += 1.0 / third_days;
                    }
                    (EventKind::Moved { id, .. }, Arena::Listen { .. }) if *id == subject => {
                        sums[4][third] += 1.0 / third_days;
                    }
                    (EventKind::Gave { from, to, item, .. }, Arena::Feed { .. })
                        if *from == subject && *to == partners[0].0 =>
                    {
                        match item {
                            Item::Grain => sums[0][third] += 1.0 / third_days,
                            Item::Fruit => sums[1][third] += 1.0 / third_days,
                            Item::Ore => {}
                        }
                    }
                    (EventKind::Gave { from, to, .. }, Arena::Recognition) if *from == subject => {
                        if *to == partners[0].0 {
                            sums[1][third] += 1.0 / third_days;
                        } else if *to == partners[1].0 {
                            sums[1][third] -= 1.0 / third_days;
                        }
                    }
                    (
                        EventKind::Attacked {
                            attacker, target, ..
                        },
                        Arena::Recognition,
                    ) if *attacker == subject => {
                        if *target == partners[1].0 {
                            sums[2][third] += 1.0 / third_days;
                        } else if *target == partners[0].0 {
                            sums[2][third] -= 1.0 / third_days;
                        }
                    }
                    _ => {}
                }
            }
            let ticks_per_third = EPISODE_TICKS as f64 / 3.0;
            match arena {
                Arena::UnderAttack | Arena::Gift => {
                    let k = if arena == Arena::UnderAttack { 0 } else { 1 };
                    if let Some(ps) = w.slot_of(partners[0].0) {
                        let pp = w.terrain.xy(w.bodies.pos[ps as usize] as usize);
                        sums[k][third] += dist(sp, pp) as f64 / ticks_per_third;
                    }
                }
                Arena::Listen { token, .. } => {
                    if let Some(ps) = w.slot_of(partners[0].0) {
                        let pp = w.terrain.xy(w.bodies.pos[ps as usize] as usize);
                        sums[0][third] += dist(sp, pp) as f64 / ticks_per_third;
                    }
                    if token > 0 && w.bodies.last_signal[si] == token {
                        sums[3][third] += 1.0 / third_days;
                    }
                }
                Arena::Recognition => {
                    let at = |id: BodyId| {
                        w.slot_of(id)
                            .map(|s| dist(sp, w.terrain.xy(w.bodies.pos[s as usize] as usize)))
                    };
                    if let (Some(g), Some(s)) = (at(partners[0].0), at(partners[1].0)) {
                        sums[0][third] += (s - g) as f64 / ticks_per_third;
                    }
                }
                _ => {}
            }
        }
        if alive {
            survived += 1;
        }
    }
    let n = episodes.max(1) as f64;
    let total_a: u64 = action_counts.iter().sum::<u64>().max(1);
    let total_d: u64 = dir_counts.iter().sum::<u64>().max(1);
    let total_s: u64 = signal_counts.iter().sum::<u64>().max(1);
    Report {
        arena,
        episodes,
        ticks: EPISODE_TICKS,
        survived: survived as f32 / n as f32,
        actions: Action::ALL
            .iter()
            .map(|a| (a.name(), action_counts[*a as usize] as f32 / total_a as f32))
            .collect(),
        directions: dir_counts.map(|c| c as f32 / total_d as f32),
        signals: signal_counts.map(|c| c as f32 / total_s as f32),
        measures: names
            .iter()
            .enumerate()
            .map(|(k, &name)| {
                let [a, b, c] = sums[k].map(|v| (v / n) as f32);
                Measure {
                    name,
                    mean: (a + b + c) / 3.0,
                    first_third: a,
                    last_third: c,
                    within_life_change: c - a,
                }
            })
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tank_brain::v2::{Layout2, TILE_K};

    fn genome(seed: u64) -> (Genome, Config) {
        let c = Config::default();
        let ctrl = Neural2Controller::new(&c);
        let mut rng = Rng::from_seed(seed);
        (
            Genome {
                traits: tank_sim::Traits {
                    kin: [1.0, 0.0],
                    grain_skill: 0.5,
                    lifespan: 1_000_000,
                    childhood_days: 0.0,
                    surname: String::new(),
                },
                mind: ctrl.random_mind(&mut rng),
            },
            c,
        )
    }

    #[test]
    fn same_report_twice() {
        let (g, c) = genome(1);
        let a = run(&g, Arena::UnderAttack, 4, 7, &c);
        let b = run(&g, Arena::UnderAttack, 4, 7, &c);
        assert_eq!(a, b);
    }

    /// A hand-built genome that flees away from attacks (attacked-from feedback is in the
    /// observation) learns nothing but does keep away: a positive control for the distance
    /// measure. A genome that always rests stays adjacent.
    #[test]
    fn keeping_away_shows_up_in_the_distance_measure() {
        let c = Config::default();
        let layout = Layout2::for_config(&c);
        let mut mind = vec![0.0f32; layout.len()];
        mind[layout.sigmas.clone()].fill(c.brain.sigma_init);
        mind[layout.b_out.start + Action::Move as usize] = 8.0;
        // Flee attack_dir (slot 2*TILE_K + 1) and keep going straight (slot 2*TILE_K + 2).
        mind[layout.w_dir_direct.start + 2 * TILE_K + 1] = -8.0;
        mind[layout.w_dir_direct.start + 2 * TILE_K + 2] = 4.0;
        let runner = Genome {
            traits: tank_sim::Traits {
                kin: [1.0, 0.0],
                grain_skill: 0.5,
                lifespan: 1_000_000,
                childhood_days: 0.0,
                surname: String::new(),
            },
            mind,
        };
        let mut still = runner.clone();
        still.mind[layout.b_out.start + Action::Move as usize] = 0.0;
        still.mind[layout.b_out.start + Action::Rest as usize] = 8.0;
        let r = run(&runner, Arena::UnderAttack, 3, 1, &c);
        let s = run(&still, Arena::UnderAttack, 3, 1, &c);
        let d = |r: &Report| r.measures[0].mean;
        assert!(d(&r) > d(&s), "runner {} vs still {}", d(&r), d(&s));
        assert!(r.actions.iter().find(|a| a.0 == "move").unwrap().1 > 0.9);
    }

    #[test]
    fn probe_runs_with_neural2() {
        let mut c = Config::default();
        c.engine.controller = "neural2".into();
        let ctrl = tank_brain::controller_by_name("neural2", &c).unwrap();
        assert_eq!(ctrl.name(), "neural2");
        let mut rng = Rng::from_seed(9);
        let g = Genome {
            traits: tank_sim::Traits {
                kin: [1.0, 0.0],
                grain_skill: 0.5,
                lifespan: 1_000_000,
                childhood_days: 0.0,
                surname: String::new(),
            },
            mind: ctrl.random_mind(&mut rng),
        };
        let r1 = run(&g, Arena::Recognition, 2, 7, &c);
        let r2 = run(&g, Arena::Recognition, 2, 7, &c);
        assert_eq!(r1, r2);
    }
}
