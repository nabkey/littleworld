//! Looking inside one think: an optional record of the forward pass's intermediate
//! values, and the list of genes that
//! cannot change behaviour under a given config.

use super::*;

/// Everything one `Mind2::step` computed on the way from observation to dice. Filled only
/// when `Mind2::trace` is `Some` before the step; it never changes what the step does.
#[derive(Clone, Debug, PartialEq)]
pub struct Trace2 {
    /// The shared encoder's output for each tile, row-major over the patch.
    pub tile_features: Vec<[f32; TILE_K]>,
    pub centre: [f32; TILE_K],
    /// The four neighbouring tiles (N, E, S, W).
    pub adjacent: [[f32; TILE_K]; 4],
    /// The mean over each far cone (N, E, S, W).
    pub cones: [[f32; TILE_K]; 4],
    /// The direction-free input of the recurrent core (`4 * TILE_K + SELF_LEN`).
    pub summary: Vec<f32>,
    /// How much each hidden unit overwrote itself this think (0 keep .. 1 replace).
    pub gate: Vec<f32>,
    pub h_before: Vec<f32>,
    pub h: Vec<f32>,
    /// The 24 trunk outputs.
    pub out: [f32; TRUNK_OUT],
    /// Grain shortfall, fruit shortfall and injury (each 0..1) feeding that shortcut.
    pub need: [f32; 3],
    /// What the shortcut added to the scores of silence and words 1 to 4.
    pub need_speech: [f32; SAY_OUT],
    /// The direction scorer's 24 inputs for each direction (N, E, S, W).
    pub dir_feats: [[f32; 2 * TILE_K + 8]; 4],
    pub dir_query: [f32; DIR_K],
    pub dir_keys: [[f32; DIR_K]; 4],
    /// Direction scores (after the gain, before the dice).
    pub dir_scores: [f32; 4],
    pub probs_act: [f32; 7],
    pub probs_dir: [f32; 4],
    pub probs_item: [f32; 3],
    pub probs_say: [f32; 9],
}

impl Default for Trace2 {
    fn default() -> Self {
        Trace2 {
            tile_features: Vec::new(),
            centre: [0.0; TILE_K],
            adjacent: [[0.0; TILE_K]; 4],
            cones: [[0.0; TILE_K]; 4],
            summary: Vec::new(),
            gate: Vec::new(),
            h_before: Vec::new(),
            h: Vec::new(),
            out: [0.0; TRUNK_OUT],
            need: [0.0; 3],
            need_speech: [0.0; SAY_OUT],
            dir_feats: [[0.0; 2 * TILE_K + 8]; 4],
            dir_query: [0.0; DIR_K],
            dir_keys: [[0.0; DIR_K]; 4],
            dir_scores: [0.0; 4],
            probs_act: [0.0; 7],
            probs_dir: [0.0; 4],
            probs_item: [0.0; 3],
            probs_say: [0.0; 9],
        }
    }
}

/// Tiles of the standard 5×5 patch (row-major indices) by pooling role: the centre, the
/// four neighbours (N, E, S, W) and the four far cones (N, E, S, W; corners sit in two).
pub fn patch5_pools() -> (usize, [usize; 4], [Vec<usize>; 4]) {
    let mut centre = 0;
    let mut adjacent = [0usize; 4];
    let mut cones: [Vec<usize>; 4] = Default::default();
    for (t, &(role, mask)) in PATCH5.iter().enumerate() {
        match role {
            0 => centre = t,
            1..=4 => adjacent[role as usize - 1] = t,
            _ => {
                for (d, cone) in cones.iter_mut().enumerate() {
                    if mask & (1 << d) != 0 {
                        cone.push(t);
                    }
                }
            }
        }
    }
    (centre, adjacent, cones)
}

/// The self inputs the recurrent core never sees (`step_n` zeroes them): the four raw
/// direction pairs and 12 of the 16 horizon numbers.
pub fn unused_self_inputs() -> Vec<usize> {
    let mut v = vec![
        SELF_GIFT_DX,
        SELF_GIFT_DY,
        SELF_ATTACK_DX,
        SELF_ATTACK_DY,
        SELF_HEAR_DX,
        SELF_HEAR_DY,
        SELF_LAST_DIR_DX,
        SELF_LAST_DIR_DY,
    ];
    v.extend(SELF_HORIZON + 4..SELF_HORIZON + HORIZON_LEN);
    v.sort_unstable();
    v
}

impl Layout2 {
    /// Genes that cannot affect how a mind behaves under `cfg`, as sorted ranges: the
    /// input weights of the self inputs the core never sees, learning-rate genes the
    /// code does not read, and the mutation strengths (which only steer the next
    /// generation). `liveness_tests` checks this list gene by gene.
    pub fn dead_genes(&self, cfg: &BrainConfig) -> Vec<Range<usize>> {
        let hn = self.hidden;
        let mut dead: Vec<Range<usize>> = Vec::new();
        for i in unused_self_inputs() {
            let at = self.w_in.start + (4 * TILE_K + i) * hn;
            dead.push(at..at + hn);
        }
        // Only the first OUT_MOD per-output learning rates are decoded.
        dead.push(self.eta_out.start + OUT_MOD..self.eta_out.end);
        // The output rule's own rate is decoded but the per-output rates are used instead.
        dead.push(self.out_rule.start..self.out_rule.start + 1);
        if !cfg.plastic_skip {
            dead.push(self.skip_rule.clone());
        }
        dead.push(self.sigmas.clone());
        dead.sort_by_key(|r| r.start);
        // Merge neighbours so the list is short.
        let mut out: Vec<Range<usize>> = Vec::new();
        for r in dead {
            match out.last_mut() {
                Some(last) if last.end == r.start => last.end = r.end,
                _ => out.push(r),
            }
        }
        out
    }
}

impl Mind2 {
    /// Zero the short-term memory (the hidden state) only; everything learned stays.
    pub fn clear_hidden(&mut self) {
        let (o, hn) = (self.off_h, self.hn);
        self.live_f32[o..o + hn].fill(0.0);
    }
}
