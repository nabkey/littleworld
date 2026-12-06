//! Reading the subject's mind without touching it: a cheap per-tick readout, its memory,
//! "what if it had sensed this instead", the world turned a quarter, and one think
//! unrolled into its intermediate values.

use serde::Serialize;
use tank_brain::v2::{Mind2, Trace2};
use tank_sim::Dir;
use tank_sim::observe::{
    HORIZON_LEN, ObsLayout, SELF_ATTACK_DX, SELF_GIFT_DX, SELF_HEAR_DX, SELF_HORIZON,
    SELF_LAST_DIR_DX, TILE_CHANNELS,
};
use tank_sim::rng::Rng;

use super::Lab;

/// Length of `Lab::stats`.
pub const STATS_LEN: usize = 48;

/// One think of the subject, unrolled (see `tank_brain::v2::Trace2`).
#[derive(Serialize)]
pub struct Explain {
    pub tile_features: Vec<[f32; 8]>,
    pub pools: Pools,
    pub summary: Vec<f32>,
    pub gate: Vec<f32>,
    pub h_before: Vec<f32>,
    pub h: Vec<f32>,
    pub out: Vec<f32>,
    pub need: [f32; 3],
    pub need_speech: [f32; 5],
    pub dir_feats: Vec<Vec<f32>>,
    pub dir_query: [f32; 8],
    pub dir_keys: [[f32; 8]; 4],
    pub dir_scores: [f32; 4],
    pub probs: Probs,
}

#[derive(Serialize)]
pub struct Pools {
    pub centre: [f32; 8],
    pub adjacent: [[f32; 8]; 4],
    pub cones: [[f32; 8]; 4],
}

#[derive(Serialize)]
pub struct Probs {
    pub act: [f32; 7],
    pub dir: [f32; 4],
    pub item: [f32; 3],
    pub say: [f32; 9],
}

/// Turn an observation clockwise by quarter turns: what the body would sense if the whole
/// world were rotated about it, so that what lay to its north now lies to its east. Tiles
/// move; every (dx, dy) pair and the per-direction horizon blocks turn with them.
pub fn rotate_obs(obs: &[f32], l: &ObsLayout, quarter_turns: u8) -> Vec<f32> {
    let mut cur = obs.to_vec();
    let r = l.radius as i32;
    let s = l.self_offset();
    for _ in 0..quarter_turns % 4 {
        let mut next = cur.clone();
        for dy in -r..=r {
            for dx in -r..=r {
                // North (0, -1) goes to east (1, 0): (dx, dy) -> (-dy, dx).
                let (from, to) = (l.tile_offset(dx, dy), l.tile_offset(-dy, dx));
                next[to..to + TILE_CHANNELS].copy_from_slice(&cur[from..from + TILE_CHANNELS]);
            }
        }
        for at in [SELF_GIFT_DX, SELF_ATTACK_DX, SELF_HEAR_DX, SELF_LAST_DIR_DX] {
            let (x, y) = (cur[s + at], cur[s + at + 1]);
            next[s + at] = -y;
            next[s + at + 1] = x;
        }
        for d in 0..4 {
            let (from, to) = (
                s + SELF_HORIZON + 4 * d,
                s + SELF_HORIZON + 4 * ((d + 1) % 4),
            );
            next[to..to + 4].copy_from_slice(&cur[from..from + 4]);
        }
        debug_assert_eq!(HORIZON_LEN, 16);
        cur = next;
    }
    cur
}

/// The "my last direction" input of an observation as a direction, if it has one.
fn last_dir_of(obs: &[f32], l: &ObsLayout) -> Option<Dir> {
    let s = l.self_offset();
    let (x, y) = (
        obs.get(s + SELF_LAST_DIR_DX).copied()?,
        obs.get(s + SELF_LAST_DIR_DX + 1).copied()?,
    );
    Dir::ALL
        .into_iter()
        .find(|d| d.delta() == (x.round() as i32, y.round() as i32) && (x != 0.0 || y != 0.0))
}

impl Lab {
    fn mind(&self) -> Option<&Mind2> {
        self.subject_slot().and_then(|s| self.ctrl.brain.mind(s))
    }

    /// The subject's mind as it stood just before its last think (now, if it has not
    /// thought yet).
    fn mind_before(&self) -> Option<&Mind2> {
        self.subject_slot()?;
        self.ctrl.before.as_ref().or_else(|| self.mind())
    }

    /// A cheap per-tick readout. All zero but the
    /// tick and the tallies once the subject is dead.
    pub fn stats(&self) -> [f32; STATS_LEN] {
        let mut o = [0.0f32; STATS_LEN];
        let w = &self.world;
        o[0] = w.tick as f32;
        if let Some(s) = self.subject_slot() {
            let i = s as usize;
            let b = &w.bodies;
            let (x, y) = w.terrain.xy(b.pos[i] as usize);
            o[1] = 1.0;
            o[2] = x as f32;
            o[3] = y as f32;
            o[4] = b.grain[i] / w.config.body.meter_max;
            o[5] = b.fruit[i] / w.config.body.meter_max;
            o[6] = b.health[i] / w.config.body.health_max;
            o[7..10].copy_from_slice(&b.inv[i]);
            if let Some(m) = self.ctrl.brain.mind(s) {
                o[10..17].copy_from_slice(&m.probs_act);
                o[17..21].copy_from_slice(&m.probs_dir);
                o[21..24].copy_from_slice(&m.probs_item);
                o[24..33].copy_from_slice(&m.probs_sig);
                o[33] = m.last.action as u8 as f32;
                o[34] = m.last.dir as u8 as f32;
                o[35] = m.last.item as u8 as f32;
                o[36] = m.last.signal as f32;
                o[38] = m.last_mod;
                o[39] = m.fast_norm();
            }
            o[37] = b.feedback[i].last_ok as u8 as f32;
        }
        let t = &self.totals;
        o[40] = t.gave_body as f32;
        o[41] = t.put_down as f32;
        o[42] = t.give_failed as f32;
        o[43] = t.struck as f32;
        o[44] = t.moved as f32;
        o[45] = t.ate;
        o[46] = t.gifts_in as f32;
        o[47] = t.blows_in as f32;
        o
    }

    /// The subject's short-term memory (its hidden state), empty if it is dead.
    pub fn hidden(&self) -> Vec<f32> {
        self.mind().map(|m| m.h().to_vec()).unwrap_or_default()
    }

    /// The subject's face memory (16 numbers), empty if it is dead.
    pub fn face_memory(&self) -> Vec<f32> {
        self.mind().map(|m| m.m_soc.to_vec()).unwrap_or_default()
    }

    /// Zero the subject's short-term memory only; what it learned in this life stays.
    pub fn reset_hidden(&mut self) {
        if let Some(s) = self.subject_slot()
            && let Some(m) = self.ctrl.brain.mind_mut(s)
        {
            m.clear_hidden();
        }
    }

    /// The subject's last observation with the world turned clockwise (see `rotate_obs`).
    pub fn seen_rotated(&self, quarter_turns: u8) -> Vec<f32> {
        rotate_obs(self.seen(), &self.world.layout(), quarter_turns)
    }

    /// A copy of the mind as it stood before its last think, with its remembered heading
    /// turned to match `obs` (the mind keeps its own last direction, and the observation
    /// carries a copy; a turned observation needs both turned).
    fn mind_for(&self, obs: &[f32]) -> Option<Mind2> {
        let l = self.world.layout();
        if obs.len() != l.len() {
            return None;
        }
        let mut m = self.mind_before()?.clone();
        if let (Some(was), Some(now)) = (last_dir_of(self.seen(), &l), last_dir_of(obs, &l)) {
            let turns = (now as usize + 4 - was as usize) % 4;
            m.last.dir = Dir::ALL[(m.last.dir as usize + turns) % 4];
        }
        Some(m)
    }

    /// "If it had sensed this instead": the dice of a copy of the subject's mind, taken as
    /// it stood before its last think (same memory, same learned state), on these inputs.
    /// `act[7], dir[4], item[3], say[9]`. With the last observation itself this returns
    /// exactly the odds the subject rolled. Nothing in the lab changes. Empty if the
    /// subject is dead or `obs` has the wrong length.
    pub fn what_if(&self, obs: &[f32]) -> Vec<f32> {
        let Some(mut m) = self.mind_for(obs) else {
            return Vec::new();
        };
        let brain = &self.ctrl.brain;
        m.step(obs, &brain.layout, &brain.cfg, &mut Rng::from_seed(0));
        let mut out = Vec::with_capacity(23);
        out.extend_from_slice(&m.probs_act);
        out.extend_from_slice(&m.probs_dir);
        out.extend_from_slice(&m.probs_item);
        out.extend_from_slice(&m.probs_sig);
        out
    }

    /// The subject's most recent think, unrolled: the same step run again on a copy of the
    /// mind as it stood, on what it sensed, with every intermediate value recorded.
    /// `None` before its first think or once it is dead.
    pub fn explain(&self) -> Option<Explain> {
        if self.seen().is_empty() {
            return None;
        }
        let mut m = self.mind_for(self.seen())?;
        m.trace = Some(Box::default());
        let brain = &self.ctrl.brain;
        m.step(
            self.seen(),
            &brain.layout,
            &brain.cfg,
            &mut Rng::from_seed(0),
        );
        let t: Trace2 = *m.trace.take()?;
        Some(Explain {
            tile_features: t.tile_features,
            pools: Pools {
                centre: t.centre,
                adjacent: t.adjacent,
                cones: t.cones,
            },
            summary: t.summary,
            gate: t.gate,
            h_before: t.h_before,
            h: t.h,
            out: t.out.to_vec(),
            need: t.need,
            need_speech: t.need_speech,
            dir_feats: t.dir_feats.iter().map(|f| f.to_vec()).collect(),
            dir_query: t.dir_query,
            dir_keys: t.dir_keys,
            dir_scores: t.dir_scores,
            probs: Probs {
                act: t.probs_act,
                dir: t.probs_dir,
                item: t.probs_item,
                say: t.probs_say,
            },
        })
    }
}
