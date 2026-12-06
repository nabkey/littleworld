//! Bodies: state, heritable traits and lineage. Struct-of-arrays.

use serde::{Deserialize, Serialize};

use crate::actions::{Action, Dir, Item};
use crate::config::BodyConfig;
use crate::rng::Rng;

/// Unique, never reused within a run. Starts at 1; 0 means "none".
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct BodyId(pub u64);

impl BodyId {
    pub const NONE: BodyId = BodyId(0);
    pub fn is_none(self) -> bool {
        self.0 == 0
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Traits {
    /// Two-component kin marker. Its angle is the body's hue.
    pub kin: [f32; 2],
    /// Grain-gathering skill in [0, 1]. Fruit skill is `1 - grain_skill`.
    pub grain_skill: f32,
    /// Maximum lifespan in ticks.
    pub lifespan: u32,
    /// Days of childhood: too young to gather, so must be fed, but learning
    /// fast and keeping what was learned. Inherited, so its length can evolve.
    pub childhood_days: f32,
    /// Inherited family surname, which drifts phonologically and fuses across houses.
    #[serde(default)]
    pub surname: String,
}

impl Traits {
    pub fn fruit_skill(&self) -> f32 {
        1.0 - self.grain_skill
    }

    /// Kin marker angle in radians, in [-pi, pi].
    pub fn kin_angle(&self) -> f32 {
        self.kin[1].atan2(self.kin[0])
    }

    pub fn random(rng: &mut Rng, cfg: &BodyConfig, ticks_per_year: u64) -> Traits {
        let a = rng.f32() * std::f32::consts::TAU;
        Traits {
            kin: [a.cos(), a.sin()],
            grain_skill: rng.f32(),
            lifespan: lifespan_draw(rng, cfg, ticks_per_year),
            childhood_days: rng.f32() * cfg.childhood_founder_days,
            surname: String::new(),
        }
    }

    /// Inherit from one or two parents (each trait from either parent), then vary.
    pub fn inherit(
        a: &Traits,
        b: Option<&Traits>,
        rng: &mut Rng,
        cfg: &BodyConfig,
        ticks_per_year: u64,
    ) -> Traits {
        let pick = |rng: &mut Rng| -> bool { b.is_some() && rng.chance(0.5) };
        let kin_src = if pick(rng) { b.unwrap() } else { a };
        let skill_src = if pick(rng) { b.unwrap() } else { a };
        let life_src = if pick(rng) { b.unwrap() } else { a };
        let child_src = if pick(rng) { b.unwrap() } else { a };
        let kin = [
            kin_src.kin[0] + rng.normal() * cfg.kin_noise,
            kin_src.kin[1] + rng.normal() * cfg.kin_noise,
        ];
        let len = (kin[0] * kin[0] + kin[1] * kin[1]).sqrt().max(1e-3);
        let kin = [kin[0] / len, kin[1] / len];
        let grain_skill = (skill_src.grain_skill + rng.normal() * cfg.trait_noise).clamp(0.0, 1.0);
        let raw_life =
            (life_src.lifespan as f32 * (1.0 + rng.normal() * cfg.trait_noise)).max(100.0);
        let lifespan = if cfg.lifespan_max_years > 0.0 {
            let cap = (cfg.lifespan_max_years * ticks_per_year as f32).max(100.0);
            raw_life.min(cap) as u32
        } else {
            raw_life as u32
        };
        let childhood_days = (child_src.childhood_days + rng.normal() * cfg.childhood_noise_days)
            .clamp(0.0, cfg.childhood_max_days);
        let surname = crate::surname::inherit(&a.surname, b.map(|t| t.surname.as_str()), rng);
        Traits {
            kin,
            grain_skill,
            lifespan,
            childhood_days,
            surname,
        }
    }
}

fn lifespan_draw(rng: &mut Rng, cfg: &BodyConfig, tpy: u64) -> u32 {
    let mut years = (cfg.lifespan_mean_years + rng.normal() * cfg.lifespan_sd_years).max(0.5);
    if cfg.lifespan_max_years > 0.0 {
        years = years.min(cfg.lifespan_max_years);
    }
    (years * tpy as f32) as u32
}

/// A person's face: three numbers in [-1, 1], fixed for life, unique to the
/// person and unrelated to their parents' faces. Derived from the run's seed and the
/// body's id, so it needs no storage and is the same on every machine.
pub fn face(seed: u64, id: BodyId) -> [f32; 3] {
    let mut x = seed ^ id.0.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0xFACE_FACE_FACE_FACE;
    let mut out = [0.0f32; 3];
    for v in &mut out {
        x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = x;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^= z >> 31;
        *v = (z >> 40) as f32 / (1u64 << 24) as f32 * 2.0 - 1.0;
    }
    out
}

/// Kin similarity in [-1, 1]: cosine of the angle between two kin markers.
pub fn kin_similarity(a: [f32; 2], b: [f32; 2]) -> f32 {
    let d = a[0] * b[0] + a[1] * b[1];
    let na = (a[0] * a[0] + a[1] * a[1]).sqrt();
    let nb = (b[0] * b[0] + b[1] * b[1]).sqrt();
    (d / (na * nb).max(1e-6)).clamp(-1.0, 1.0)
}

/// Everything inherited. `mind` is opaque to the world and owned by the controller.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Genome {
    pub traits: Traits,
    pub mind: Vec<f32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DeathCause {
    Hunger,
    Violence,
    OldAge,
}

impl DeathCause {
    pub fn name(self) -> &'static str {
        match self {
            DeathCause::Hunger => "hunger",
            DeathCause::Violence => "violence",
            DeathCause::OldAge => "old age",
        }
    }
}

/// What a body felt last tick, fed back into its next observation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Feedback {
    pub last_ok: bool,
    pub gift_from: Option<Dir>,
    pub attacked_from: Option<Dir>,
    pub prev_grain: f32,
    pub prev_fruit: f32,
    pub prev_health: f32,
    /// Worked a bounty last tick (a passive sound).
    #[serde(default)]
    pub worked_bounty: bool,
}

/// Index into the body columns. Slots are reused; ids are not.
pub type Slot = u32;

/// Struct-of-arrays storage for all bodies.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Bodies {
    pub alive: Vec<bool>,
    pub id: Vec<BodyId>,
    /// Tile index.
    pub pos: Vec<u32>,
    pub grain: Vec<f32>,
    pub fruit: Vec<f32>,
    pub health: Vec<f32>,
    pub born: Vec<u64>,
    pub generation: Vec<u32>,
    pub parents: Vec<[BodyId; 2]>,
    pub lineage_root: Vec<BodyId>,
    pub children: Vec<u32>,
    /// Children that survived past childhood (weaned).
    #[serde(default)]
    pub raised: Vec<u32>,
    /// Whether this body has already been credited to its parents as weaned.
    #[serde(default)]
    pub weaned: Vec<bool>,
    /// Grain, fruit, ore.
    pub inv: Vec<[f32; 3]>,
    pub genome: Vec<Genome>,
    pub last_action: Vec<Action>,
    pub last_dir: Vec<Dir>,
    #[serde(default)]
    pub last_item: Vec<Item>,
    pub last_signal: Vec<u8>,
    pub feedback: Vec<Feedback>,
    /// Remaining ticks in the courting/receptive state (0 = not courting).
    #[serde(default)]
    pub courting: Vec<u16>,
    /// Extra metabolic cost incurred by this tick's action.
    pub effort: Vec<f32>,
    pub free: Vec<Slot>,
    pub count: u32,
    /// Living body id -> slot.
    pub index: std::collections::BTreeMap<BodyId, Slot>,
}

/// The data needed to create a body.
pub struct NewBody {
    pub id: BodyId,
    pub pos: u32,
    pub grain: f32,
    pub fruit: f32,
    pub health: f32,
    pub born: u64,
    pub generation: u32,
    pub parents: [BodyId; 2],
    pub lineage_root: BodyId,
    pub genome: Genome,
}

impl Bodies {
    pub fn capacity(&self) -> usize {
        self.alive.len()
    }

    pub fn insert(&mut self, b: NewBody) -> Slot {
        let fb = Feedback {
            last_ok: true,
            prev_grain: b.grain,
            prev_fruit: b.fruit,
            prev_health: b.health,
            ..Default::default()
        };
        let slot = if let Some(s) = self.free.pop() {
            let i = s as usize;
            self.alive[i] = true;
            self.id[i] = b.id;
            self.pos[i] = b.pos;
            self.grain[i] = b.grain;
            self.fruit[i] = b.fruit;
            self.health[i] = b.health;
            self.born[i] = b.born;
            self.generation[i] = b.generation;
            self.parents[i] = b.parents;
            self.lineage_root[i] = b.lineage_root;
            self.children[i] = 0;
            if self.raised.len() <= i {
                self.raised.resize(self.alive.len(), 0);
            }
            self.raised[i] = 0;
            if self.weaned.len() <= i {
                self.weaned.resize(self.alive.len(), false);
            }
            self.weaned[i] = false;
            self.inv[i] = [0.0; 3];
            self.genome[i] = b.genome;
            self.last_action[i] = Action::Rest;
            self.last_dir[i] = Dir::N;
            if self.last_item.len() <= i {
                self.last_item.resize(self.alive.len(), Item::Grain);
            }
            self.last_item[i] = Item::Grain;
            self.last_signal[i] = 0;
            self.feedback[i] = fb;
            if self.courting.len() <= i {
                self.courting.resize(self.alive.len(), 0);
            }
            self.courting[i] = 0;
            self.effort[i] = 0.0;
            s
        } else {
            self.alive.push(true);
            self.id.push(b.id);
            self.pos.push(b.pos);
            self.grain.push(b.grain);
            self.fruit.push(b.fruit);
            self.health.push(b.health);
            self.born.push(b.born);
            self.generation.push(b.generation);
            self.parents.push(b.parents);
            self.lineage_root.push(b.lineage_root);
            self.children.push(0);
            if self.raised.len() < self.alive.len() - 1 {
                self.raised.resize(self.alive.len() - 1, 0);
            }
            self.raised.push(0);
            if self.weaned.len() < self.alive.len() - 1 {
                self.weaned.resize(self.alive.len() - 1, false);
            }
            self.weaned.push(false);
            self.inv.push([0.0; 3]);
            self.genome.push(b.genome);
            self.last_action.push(Action::Rest);
            self.last_dir.push(Dir::N);
            self.last_item.push(Item::Grain);
            self.last_signal.push(0);
            self.feedback.push(fb);
            if self.courting.len() < self.alive.len() - 1 {
                self.courting.resize(self.alive.len() - 1, 0);
            }
            self.courting.push(0);
            self.effort.push(0.0);
            (self.alive.len() - 1) as Slot
        };
        self.count += 1;
        self.index.insert(self.id[slot as usize], slot);
        slot
    }

    pub fn remove(&mut self, slot: Slot) {
        let i = slot as usize;
        debug_assert!(self.alive[i]);
        self.alive[i] = false;
        if let Some(c) = self.courting.get_mut(i) {
            *c = 0;
        }
        self.index.remove(&self.id[i]);
        self.genome[i].mind = Vec::new();
        self.free.push(slot);
        self.count -= 1;
    }

    /// Living slots in ascending order (deterministic iteration).
    pub fn living(&self) -> impl Iterator<Item = Slot> + '_ {
        self.alive
            .iter()
            .enumerate()
            .filter(|(_, a)| **a)
            .map(|(i, _)| i as Slot)
    }

    /// Living slots with their minds, in ascending slot order: what a controller needs to
    /// rebuild itself from a checkpoint (`Controller::load_state`).
    pub fn living_minds(&self) -> Vec<(Slot, &[f32])> {
        self.living()
            .map(|s| (s, self.genome[s as usize].mind.as_slice()))
            .collect()
    }

    pub fn inv_total(&self, slot: Slot) -> f32 {
        self.inv[slot as usize].iter().sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn similarity_bounds() {
        assert!((kin_similarity([1.0, 0.0], [1.0, 0.0]) - 1.0).abs() < 1e-6);
        assert!((kin_similarity([1.0, 0.0], [-1.0, 0.0]) + 1.0).abs() < 1e-6);
    }

    #[test]
    fn specialisation_trade_off() {
        let t = Traits {
            kin: [1.0, 0.0],
            grain_skill: 0.8,
            lifespan: 1000,
            childhood_days: 0.0,
            surname: String::new(),
        };
        let u = Traits {
            grain_skill: 0.3,
            ..t.clone()
        };
        assert!(t.grain_skill > u.grain_skill);
        assert!(t.fruit_skill() < u.fruit_skill());
        assert!((t.grain_skill + t.fruit_skill() - 1.0).abs() < 1e-6);
    }

    #[test]
    fn children_resemble_parents() {
        let cfg = BodyConfig::default();
        let mut rng = Rng::from_seed(4);
        let parent = Traits::random(&mut rng, &cfg, 2400);
        let mut child_sim = 0.0;
        let mut random_sim = 0.0;
        let n = 500;
        for _ in 0..n {
            let c = Traits::inherit(&parent, None, &mut rng, &cfg, 2400);
            child_sim += kin_similarity(parent.kin, c.kin);
            let r = Traits::random(&mut rng, &cfg, 2400);
            random_sim += kin_similarity(parent.kin, r.kin);
        }
        assert!(child_sim / n as f32 > random_sim / n as f32 + 0.5);
    }

    #[test]
    fn inherited_lifespan_respects_max() {
        let cfg = BodyConfig {
            lifespan_max_years: 10.0,
            ..BodyConfig::default()
        };
        let tpy = 2400;
        let cap = (cfg.lifespan_max_years * tpy as f32) as u32;
        let mut rng = Rng::from_seed(9);
        let mut t = Traits::random(&mut rng, &cfg, tpy);
        t.lifespan = cap;
        for _ in 0..500 {
            let c = Traits::inherit(&t, None, &mut rng, &cfg, tpy);
            assert!(
                c.lifespan <= cap,
                "lifespan {} exceeded cap {cap}",
                c.lifespan
            );
        }
    }
}
