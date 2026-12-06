//! What the subject senses: the controller wrapper that filters its hearing and keeps a
//! copy of its observation, and the hearing filters themselves.

use std::collections::BTreeMap;

use tank_brain::Neural2Controller;
use tank_brain::v2::Mind2;
use tank_sim::Choice;
use tank_sim::body::Slot;
use tank_sim::controller::{Controller, MindState, ThinkInput};
use tank_sim::observe::{CH_WORD, ObsLayout, SELF_HEAR_DX, SELF_HEAR_KIN, SELF_HEAR_WORD};
use tank_sim::rng::Rng;

use super::Hearing;

/// Wraps the neural controller: filters the subject's hearing, keeps a copy of what it
/// sensed, and overrides the scripted bodies' choices.
pub(super) struct LabCtrl {
    pub(super) brain: Neural2Controller,
    pub(super) plan: BTreeMap<u64, Choice>,
    pub(super) subject: u64,
    pub(super) hearing: Hearing,
    pub(super) seen: Vec<f32>,
    pub(super) buf: Vec<f32>,
    /// The subject's mind as it was just before its last think (for `what_if`, `explain`).
    pub(super) before: Option<Mind2>,
    /// What the subject's body is made to do this tick instead of its mind's choice.
    pub(super) puppet: Option<Choice>,
}

impl Controller for LabCtrl {
    fn name(&self) -> &'static str {
        "lab"
    }
    fn think(&mut self, input: &ThinkInput, out: &mut [Choice]) {
        let len = input.layout.len();
        self.buf.clear();
        self.buf.extend_from_slice(input.obs);
        if let Some(k) = input.ids.iter().position(|&id| id == self.subject) {
            let o = &mut self.buf[k * len..(k + 1) * len];
            filter_hearing(o, input.layout, self.hearing);
            self.seen.clear();
            self.seen.extend_from_slice(o);
            self.before = self.brain.mind(input.slots[k]).cloned();
        }
        let filtered = ThinkInput {
            tick: input.tick,
            seed: input.seed,
            slots: input.slots,
            ids: input.ids,
            obs: &self.buf,
            layout: input.layout,
        };
        self.brain.think(&filtered, out);
        for (k, id) in input.ids.iter().enumerate() {
            if let Some(c) = self.plan.get(id) {
                out[k] = *c;
            }
            // A puppet: the mind has thought (and remembers its own choice), the body obeys us.
            if *id == self.subject
                && let Some(c) = self.puppet
            {
                out[k] = c;
            }
        }
    }
    fn random_mind(&self, rng: &mut Rng) -> Vec<f32> {
        self.brain.random_mind(rng)
    }
    fn breed(&self, a: &[f32], b: Option<&[f32]>, rng: &mut Rng) -> Vec<f32> {
        self.brain.breed(a, b, rng)
    }
    fn on_spawn(&mut self, slot: Slot, mind: &[f32]) {
        self.brain.on_spawn(slot, mind)
    }
    fn on_despawn(&mut self, slot: Slot) {
        self.brain.on_despawn(slot)
    }
    fn introspect(&self, slot: Slot) -> Option<MindState> {
        self.brain.introspect(slot)
    }
}

/// Babel: a fixed shuffle of the word cube with no fixed corner, `(x, y, z) → (z, −x, y)`
/// (a turn plus a mirror): w1→w3→w7→w8→w6→w2→w1 and w4↔w5.
pub(super) fn babel(w: &mut [f32]) {
    let [x, y, z] = [w[0], w[1], w[2]];
    w.copy_from_slice(&[z, -x, y]);
}

/// Apply a hearing filter to one body's observation.
pub fn filter_hearing(o: &mut [f32], l: &ObsLayout, hearing: Hearing) {
    if hearing == Hearing::Intact {
        return;
    }
    let r = l.radius as i32;
    let s = l.self_offset();
    let mut words: Vec<usize> = Vec::with_capacity(l.tiles() + 1);
    for dy in -r..=r {
        for dx in -r..=r {
            words.push(l.tile_offset(dx, dy) + CH_WORD);
        }
    }
    words.push(s + SELF_HEAR_WORD);
    for at in words {
        let w = &mut o[at..at + 3];
        match hearing {
            Hearing::Deaf => w.fill(0.0),
            Hearing::Babel => babel(w),
            Hearing::Intact => {}
        }
    }
    if hearing == Hearing::Deaf {
        o[s + SELF_HEAR_DX..=s + SELF_HEAR_KIN].fill(0.0);
    }
}
