//! The controller seam.
//!
//! Controllers see only observations and return choices. They never touch world state.

use crate::actions::{Action, Choice, Dir, Item, SIGNAL_TOKENS};
use crate::body::Slot;
use crate::observe::{self, ObsLayout};
use crate::rng::{Purpose, Rng};

/// One tick's batch of observations.
pub struct ThinkInput<'a> {
    pub tick: u64,
    pub seed: u64,
    pub slots: &'a [Slot],
    pub ids: &'a [u64],
    /// `slots.len() * layout.len()` floats.
    pub obs: &'a [f32],
    pub layout: &'a ObsLayout,
}

/// A look inside one body's mind, for observers (the viewer's Mind section).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MindState {
    /// Hidden activations, each in [-1, 1].
    pub hidden: Vec<f32>,
    /// Probability distributions for the action, direction, item and signal heads.
    pub heads: [Vec<f32>; 4],
    /// What was chosen last tick.
    pub choice: Choice,
    /// The neuromodulatory output in [-1, 1].
    pub modulation: f32,
    /// Size (RMS) of the fast weights: how much the body has learned in its life.
    pub fast_norm: f32,
    /// Size (RMS) of what was locked in at the end of childhood (0: none).
    pub locked_norm: f32,
}

pub trait Controller: Send {
    fn name(&self) -> &'static str;

    /// Fill one choice per body in `input.slots`, in the same order.
    fn think(&mut self, input: &ThinkInput, out: &mut [Choice]);

    /// A fresh random mind for a founder or migrant.
    fn random_mind(&self, _rng: &mut Rng) -> Vec<f32> {
        Vec::new()
    }

    /// A child's mind from one or two parents' minds.
    fn breed(&self, a: &[f32], _b: Option<&[f32]>, _rng: &mut Rng) -> Vec<f32> {
        a.to_vec()
    }

    /// A body was created in `slot` with this mind.
    fn on_spawn(&mut self, _slot: Slot, _mind: &[f32]) {}

    /// The body in `slot` died.
    fn on_despawn(&mut self, _slot: Slot) {}

    /// A view of the mind in `slot`, if this controller has one.
    fn introspect(&self, _slot: Slot) -> Option<MindState> {
        None
    }

    /// Serialise any per-body state (e.g. hidden activations) for a checkpoint.
    fn save_state(&self) -> Vec<u8> {
        Vec::new()
    }

    /// Restore state saved by `save_state`. The world has already been restored; `living`
    /// is its living bodies and their minds (`Bodies::living_minds`), for a controller that
    /// rebuilds from genomes when `bytes` is empty. Controllers never see the `World`.
    fn load_state(&mut self, _bytes: &[u8], _living: &[(Slot, &[f32])]) -> Result<(), String> {
        Ok(())
    }
}

/// Random choices, biased toward eating and gathering when hungry so the world has
/// people in it before brains exist. Not smart.
#[derive(Default)]
pub struct RandomController;

impl Controller for RandomController {
    fn name(&self) -> &'static str {
        "random"
    }

    fn think(&mut self, input: &ThinkInput, out: &mut [Choice]) {
        let l = input.layout;
        for (k, choice) in out.iter_mut().enumerate() {
            let obs = &input.obs[k * l.len()..(k + 1) * l.len()];
            let mut rng = Rng::stream(input.seed, input.tick, Purpose::Controller, input.ids[k]);
            *choice = random_choice(obs, l, &mut rng);
        }
    }
}

pub fn random_choice(obs: &[f32], l: &ObsLayout, rng: &mut Rng) -> Choice {
    let s = l.self_offset();
    let grain = obs[s + observe::SELF_GRAIN];
    let fruit = obs[s + observe::SELF_FRUIT];
    let inv_g = obs[s + observe::SELF_INV_GRAIN];
    let inv_f = obs[s + observe::SELF_INV_FRUIT];
    let free = 1.0 - (inv_g + inv_f + obs[s + observe::SELF_INV_ORE]);
    let center = l.tile_offset(0, 0);
    let stock = obs[center + observe::CH_STOCK]
        + obs[center + observe::CH_CACHE_GRAIN]
        + obs[center + observe::CH_CACHE_FRUIT]
        + obs[center + observe::CH_CACHE_ORE];

    let dir = Dir::from_index(rng.below(4) as usize);
    let item = Item::from_index(rng.below(3) as usize);
    let signal = if rng.chance(0.3) {
        1 + rng.below(SIGNAL_TOKENS as u32) as u8
    } else {
        0
    };
    let mk = |action| Choice {
        action,
        dir,
        item,
        signal,
    };
    if grain < 0.5 && inv_g > 0.0 {
        return Choice {
            item: Item::Grain,
            ..mk(Action::Eat)
        };
    }
    if fruit < 0.5 && inv_f > 0.0 {
        return Choice {
            item: Item::Fruit,
            ..mk(Action::Eat)
        };
    }
    if stock > 0.05 && free > 0.05 && rng.chance(0.6) {
        return mk(Action::Gather);
    }
    let r = rng.f32();
    let action = if r < 0.55 {
        Action::Move
    } else if r < 0.65 {
        Action::Rest
    } else if r < 0.75 {
        Action::Gather
    } else if r < 0.80 {
        Action::Give
    } else if r < 0.83 {
        Action::Attack
    } else if r < 0.93 {
        Action::Reproduce
    } else {
        Action::Eat
    };
    mk(action)
}

/// Picks controllers by configured name.
pub fn by_name(name: &str) -> Option<Box<dyn Controller>> {
    match name {
        "random" => Some(Box::new(RandomController)),
        _ => None,
    }
}
