//! Second-generation minds (`"neural2"`): spatially equivariant, cache-compact
//! recurrent networks with position-invariant face memory and unified 3-factor
//! eligibility-trace plasticity.
//!
//! Key architectural highlights:
//! - **Shared tile encoder + 4-way directional equivariance:** Every tile in the
//!   local patch passes through one shared encoder (`W_tile`), then pools into
//!   `center`, 4 cardinal adjacent tiles (`N, E, S, W`), and 4 cardinal far cones.
//!   A shared directional scorer evaluates all four directions identically, cutting
//!   the genome by ~4–5× and giving instant 4-way spatial generalization.
//! - **Position-invariant face memory (`M_soc`):** A 4×4 fast-weight associative
//!   matrix keyed by `[face(3), kin(1)]` is read for every occupied tile *before*
//!   the tile encoder and written on social contact (`gift_from`, `attacked_from`,
//!   or adjacent `Give`/`Attack`), persisting across adulthood.
//! - **Unified 3-factor plasticity:** Output (`f_out`), directional (`f_dir`),
//!   recurrent (`f_rec`), and reflex skip (`f_skip`) weights all learn via
//!   eligibility traces (head-gated for `Item` and `Dir` so phantom choices never
//!   corrupt weights). Optional relief learning is gated on `hunger_prev > 0.0` so
//!   routine full-stomach eating never unlearns food words.
//! - **Declarative genome block table:** One `BlockSpec` list drives initialization,
//!   crossover, mutation, and distance; all `sigmas` live at the end of the genome.
//! - **No duplicated `genes` in live minds:** `Mind2` compiles its genome into
//!   compact typed buffers and drops the raw `Vec<f32>`.

use std::ops::Range;

use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use tank_sim::body::Slot;
use tank_sim::config::{BrainConfig, Config};
use tank_sim::controller::{Controller, MindState, ThinkInput};
use tank_sim::observe::{
    CH_FACE, CH_KIN, CH_OCCUPIED, HORIZON_LEN, ObsLayout, SELF_ATTACK_DX, SELF_ATTACK_DY,
    SELF_ATTACKED, SELF_DEPENDENT, SELF_FRUIT, SELF_GIFT, SELF_GIFT_DX, SELF_GIFT_DY, SELF_GRAIN,
    SELF_HEALTH, SELF_HEAR_DX, SELF_HEAR_DY, SELF_HORIZON, SELF_LAST_DIR_DX, SELF_LAST_DIR_DY,
    SELF_LAST_OK, SELF_LEN, TILE_CHANNELS, TILE_ENV_RANGES, TILE_OCC_RANGES,
};
use tank_sim::rng::{Purpose, Rng};
use tank_sim::{Action, Choice, Dir, Genome, Item};

use crate::math::{SAY_OUT, from_bf16, sample, softmax, to_bf16, transpose};

mod controller;
mod genes;
mod layout;
mod slab;
mod step;
mod trace;

pub use genes::{crossover, distance, mutate, random_genes};
use slab::{Aligned16, Aligned32};
pub use trace::{Trace2, patch5_pools, unused_self_inputs};

/// Features emitted by the shared per-tile encoder.
pub const TILE_K: usize = 8;
/// Dimension of the directional query/key bilinear scorer.
pub const DIR_K: usize = 8;
/// Associative face-memory key `[face(3), kin(1)]` and retrieved value sizes.
pub const SOC_KEY: usize = 4;
pub const SOC_VAL: usize = 4;

/// Non-directional trunk outputs:
/// `action(7) · item(3) · signal(9) · mod(1) · soc_write(4) = 24`.
pub const TRUNK_OUT: usize = 7 + 3 + 9 + 1 + SOC_VAL;
pub const OUT_ACT: Range<usize> = 0..7;
pub const OUT_ITEM: Range<usize> = 7..10;
pub const OUT_SIG: Range<usize> = 10..19;
pub const OUT_MOD: usize = 19;
pub const OUT_SOC: Range<usize> = 20..24;

/// Number of self-adaptive mutation groups (always stored last in the genome).
pub const MUT_GROUPS: usize = 5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MutGroup {
    Spatial = 0,
    Core = 1,
    Output = 2,
    Plasticity = 3,
    Audio = 4,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CrossoverMode {
    /// Genes are grouped per hidden unit (handled in the neuron-whole hidden pass).
    PerHidden,
    /// Genes are grouped per trunk output unit (handled in the output pass).
    PerTrunkOut,
    /// Inherit the whole block atomically from one parent.
    WholeBlock,
    /// Independent 50/50 coin flip per gene.
    PerGene,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlockSpec {
    pub name: &'static str,
    pub range: Range<usize>,
    pub crossover: CrossoverMode,
    pub mut_group: MutGroup,
}

/// Complete, declarative layout of a `"neural2"` genome.
#[derive(Clone, Debug, PartialEq)]
pub struct Layout2 {
    pub radius: u32,
    pub tile_ch: usize,
    pub hidden: usize,
    pub words: usize,
    /// `body.comfort / body.meter_max`, read from `Config` (never hardcoded).
    pub comfort_share: f32,

    // --- Declarative block ranges (all weights/rules first, sigmas last) ---
    /// Shared tile encoder weights: `[TILE_K * tile_in]` (post-major: `[k * tile_in + c]`).
    pub w_tile: Range<usize>,
    pub b_tile: Range<usize>,

    /// Equivariant directional scorer:
    /// query `W_dir_q`: `[DIR_K * H]`, `b_dir_q`: `[DIR_K]`,
    /// key `W_dir_k`: `[DIR_K * dir_in]`, `b_dir_k`: `[DIR_K]`,
    /// direct linear score `w_dir_direct`: `[dir_in]`,
    /// and evolvable sharpness/gain `dir_gain`: `[1]` (`exp(g)`).
    pub w_dir_q: Range<usize>,
    pub b_dir_q: Range<usize>,
    pub w_dir_k: Range<usize>,
    pub b_dir_k: Range<usize>,
    pub w_dir_direct: Range<usize>,
    pub dir_gain: Range<usize>,

    /// Core trunk input weights: `[trunk_in * H]` (input-major `[i * H + j]`).
    pub w_in: Range<usize>,
    pub b_h: Range<usize>,
    /// Recurrent weights: `[H * H]` (post-major `[j * H + i]`).
    pub w_rec: Range<usize>,
    /// Gate recurrent weights: `[H * H]` (post-major `[j * H + i]`).
    pub w_gate: Range<usize>,
    /// Gate input drive per hidden unit: `[H]`.
    pub gate_in: Range<usize>,
    pub b_gate: Range<usize>,

    /// Trunk output weights: `[TRUNK_OUT * H]` (post-major `[j * H + i]`).
    pub w_out: Range<usize>,
    pub b_out: Range<usize>,

    /// First-class reflex skip:
    /// - `skip_say`: `[3 * SAY_OUT]` (`grain_short, fruit_short, 1 - health` → `silence, w1..w4`)
    pub skip_say: Range<usize>,

    /// Plasticity rules:
    /// - `rec_rule`: `[A, B, C, D, decay, trace_lambda]` (6)
    /// - `out_rule`: `[eta_out, decay_out, trace_lambda_out]` (3)
    /// - `dir_rule`: `[eta_dir, decay_dir, trace_lambda_dir]` (3)
    /// - `soc_rule`: `[eta_soc, decay_soc]` (2)
    /// - `skip_rule`: `[eta_skip, decay_skip]` (2)
    pub rec_rule: Range<usize>,
    pub out_rule: Range<usize>,
    pub dir_rule: Range<usize>,
    pub soc_rule: Range<usize>,
    pub skip_rule: Range<usize>,

    /// Per-unit recurrent learning rates `[H]` and per-output rates `[TRUNK_OUT]`.
    pub eta_rec: Range<usize>,
    pub eta_out: Range<usize>,

    /// Self-adaptive mutation strengths `[MUT_GROUPS]` — ALWAYS LAST.
    pub sigmas: Range<usize>,
}

#[inline(always)]
fn sigmoid(x: f32) -> f32 {
    1.0 / (1.0 + (-x).exp())
}

#[inline(always)]
fn clamp(x: f32, bound: f32) -> f32 {
    let lo = if x < -bound { -bound } else { x };
    if lo > bound { bound } else { lo }
}

/// Fast, branchless, strictly odd rational tanh (Padé [5/4]), test-verified to stay
/// within `0.002` of `f32::tanh` across the entire real line (`< 0.0005` for `|x| <= 3`).
/// Vectorises cleanly across 8-wide SIMD lanes.
#[inline(always)]
fn fast_tanh(x: f32) -> f32 {
    let x = clamp(x, 4.0);
    let x2 = x * x;
    let y = x * (945.0 + x2 * (105.0 + x2)) / (945.0 + x2 * (420.0 + 15.0 * x2));
    clamp(y, 1.0)
}

#[inline(always)]
#[allow(unsafe_code)]
fn prefetch<T>(s: &[T]) {
    #[cfg(target_arch = "x86_64")]
    // SAFETY: `_mm_prefetch` is only a cache hint: it never faults or reads memory into
    // the program, whatever the address, and SSE is part of the x86-64 baseline.
    unsafe {
        use core::arch::x86_64::{_MM_HINT_T0, _mm_prefetch};
        _mm_prefetch::<_MM_HINT_T0>(s.as_ptr() as *const i8);
    }
    #[cfg(not(target_arch = "x86_64"))]
    let _ = s;
}

#[inline(always)]
fn prefetch_all<T>(s: &[T]) {
    let per_line = (64 / std::mem::size_of::<T>().max(1)).max(1);
    let mut k = 0;
    while k < s.len() {
        prefetch(&s[k..]);
        k += per_line;
    }
    if let Some(last) = s.last() {
        prefetch(std::slice::from_ref(last));
    }
}

#[inline]
const fn align_up(n: usize, align: usize) -> usize {
    (n + align - 1) & !(align - 1)
}

/// Precomputed spatial pooling map for the standard 5×5 patch (`radius == 2`).
/// Each entry `(role, cone_mask)` corresponds to row-major tile `t = (dy + 2) * 5 + (dx + 2)`:
/// `role`: 0 = center, 1..=4 = cardinal adjacent (N, E, S, W), 5 = far cone;
/// `cone_mask`: bit 0=N, 1=E, 2=S, 3=W. Every cone has exactly 7 tiles (`1/7` scale).
const PATCH5: [(u8, u8); 25] = {
    let mut t = [(5u8, 0u8); 25];
    let mut row = 0usize;
    while row < 5 {
        let dy = row as i32 - 2;
        let mut col = 0usize;
        while col < 5 {
            let dx = col as i32 - 2;
            let idx = row * 5 + col;
            let adx = dx.abs();
            let ady = dy.abs();
            if dx == 0 && dy == 0 {
                t[idx] = (0, 0);
            } else if dx == 0 && dy == -1 {
                t[idx] = (1, 0);
            } else if dx == 1 && dy == 0 {
                t[idx] = (2, 0);
            } else if dx == 0 && dy == 1 {
                t[idx] = (3, 0);
            } else if dx == -1 && dy == 0 {
                t[idx] = (4, 0);
            } else {
                let mut m = 0u8;
                if dy < 0 && -dy >= adx {
                    m |= 1;
                }
                if dx > 0 && dx >= ady {
                    m |= 2;
                }
                if dy > 0 && dy >= adx {
                    m |= 4;
                }
                if dx < 0 && -dx >= ady {
                    m |= 8;
                }
                t[idx] = (5, m);
            }
            col += 1;
        }
        row += 1;
    }
    t
};
const INV_CONE_R2: f32 = 1.0 / 7.0;

// ---------------------------------------------------------------------------
// Genetics (all driven by Layout2)
// ---------------------------------------------------------------------------

// ---------------------------------------------------------------------------
// Compact Runtime Mind (no duplicate `genes` vector!)
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
struct RecRule {
    a: f32,
    b: f32,
    c: f32,
    d: f32,
    keep: f32,
    lam: f32,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
struct TraceRule {
    eta: f32,
    keep: f32,
    lam: f32,
}

/// Compiled fixed parameters extracted once from a genome into TWO 64-byte-aligned slabs:
/// `w_bf16` (all large matrices) and `w_f32` (all small weight/bias vectors).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Fixed {
    /// Single 64-byte-aligned bfloat16 slab: `[w_in | w_rec_t | w_gate_t | w_out_t]`.
    w_bf16: Aligned16,
    off_rec: usize,
    off_gate: usize,
    off_out: usize,

    /// Single 64-byte-aligned f32 slab:
    /// `[w_tile_t | w_dir_q_t | w_dir_k_t | w_dir_direct | b_h | gate_in | b_gate | eta_rec]`.
    w_f32: Aligned32,
    off_dir_q: usize,
    off_dir_k: usize,
    off_dir_direct: usize,
    off_b_h: usize,
    off_gate_in: usize,
    off_b_gate: usize,
    off_eta_rec: usize,

    b_tile: [f32; TILE_K],
    b_dir_q: [f32; DIR_K],
    b_dir_k: [f32; DIR_K],
    dir_gain: f32,
    b_out: [f32; TRUNK_OUT],
    skip_say: [f32; 3 * SAY_OUT],

    rec_rule: RecRule,
    out_rule: TraceRule,
    dir_rule: TraceRule,
    soc_eta: f32,
    soc_keep: f32,
    skip_eta_gene: f32,
    skip_keep: f32,

    eta_out: [f32; TRUNK_OUT],
}

/// One body's live `"neural2"` mind (only 4 cache-line-aligned heap slabs total!).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Mind2 {
    fixed: Fixed,

    /// Single 64-byte-aligned live f32 slab:
    /// `[f_rec | f_out | h | f_dir | e_dir]`.
    live_f32: Aligned32,
    off_f_out: usize,
    off_h: usize,
    off_f_dir: usize,
    off_e_dir: usize,
    hn: usize,
    din: usize,

    /// Single 64-byte-aligned bfloat16 trace slab: `[e_rec | e_out]` (saves ~16% DRAM bandwidth).
    traces_bf16: Aligned16,
    off_e_out: usize,

    /// Position-invariant associative face memory `[SOC_VAL * SOC_KEY]` (16 floats).
    /// Persists across adulthood!
    pub m_soc: [f32; SOC_VAL * SOC_KEY],

    /// Plastic reflex skip weights & traces (reset at adulthood).
    pub f_skip_say: [f32; 3 * SAY_OUT],
    pub e_skip_say: [f32; 3 * SAY_OUT],

    /// Childhood lock-in tracking & norms (for introspection).
    pub was_child: bool,
    pub locked_in: bool,
    pub locked_norm: f32,

    /// Relief learning state (gated on `hunger_prev > 0.0`).
    pub hunger_prev: f32,
    pub relief_base: f32,

    /// Last outputs & head probabilities (inline, zero heap Vecs for fixed sizes).
    pub last_mod: f32,
    pub probs_act: [f32; 7],
    pub probs_dir: [f32; 4],
    pub probs_item: [f32; 3],
    pub probs_sig: [f32; 9],
    pub last: Choice,
    /// False on tick 0 so the heading inputs start symmetric (0) before any move is made.
    #[serde(default)]
    pub has_stepped: bool,
    /// Set to `Some` to have the next step record its intermediate values (never saved).
    #[serde(skip)]
    pub trace: Option<Box<Trace2>>,
}

impl Mind2 {
    pub fn new(genes: &[f32], l: &Layout2, cfg: &BrainConfig) -> Mind2 {
        let hn = l.hidden;
        let din = l.dir_in();
        let tin = l.trunk_in();

        let rr = &genes[l.rec_rule.clone()];
        let rec_rule = RecRule {
            a: rr[0].tanh(),
            b: rr[1].tanh(),
            c: rr[2].tanh(),
            d: rr[3].tanh(),
            keep: 1.0 - sigmoid(rr[4]) * cfg.max_decay,
            lam: sigmoid(rr[5]) * 0.95,
        };
        let decode_tr = |sl: &[f32]| TraceRule {
            eta: sl[0].tanh() * cfg.max_eta,
            keep: 1.0 - sigmoid(sl[1]) * cfg.max_decay,
            lam: sigmoid(sl[2]) * 0.95,
        };
        let out_rule = decode_tr(&genes[l.out_rule.clone()]);
        let dir_rule = decode_tr(&genes[l.dir_rule.clone()]);
        let sr = &genes[l.soc_rule.clone()];
        let soc_eta = sr[0].tanh() * cfg.max_eta * 4.0;
        let soc_keep = 1.0 - sigmoid(sr[1]) * (cfg.max_decay * 0.25);
        let skr = &genes[l.skip_rule.clone()];
        let skip_eta_gene = skr[0];
        let skip_keep = 1.0 - sigmoid(skr[1]) * cfg.max_decay;

        let mut b_tile = [0.0; TILE_K];
        b_tile.copy_from_slice(&genes[l.b_tile.clone()]);
        let mut b_dir_q = [0.0; DIR_K];
        b_dir_q.copy_from_slice(&genes[l.b_dir_q.clone()]);
        let mut b_dir_k = [0.0; DIR_K];
        b_dir_k.copy_from_slice(&genes[l.b_dir_k.clone()]);
        let mut b_out = [0.0; TRUNK_OUT];
        b_out.copy_from_slice(&genes[l.b_out.clone()]);
        let mut skip_say = [0.0; 3 * SAY_OUT];
        skip_say.copy_from_slice(&genes[l.skip_say.clone()]);
        let mut eta_out = [0.0; TRUNK_OUT];
        for (o, &g) in eta_out[..OUT_MOD]
            .iter_mut()
            .zip(&genes[l.eta_out.start..l.eta_out.start + OUT_MOD])
        {
            *o = g.tanh() * cfg.max_eta;
        }

        // 1. Pack fixed bfloat16 matrices into one 64-byte-aligned slab.
        let off_rec = align_up(tin * hn, 32);
        let off_gate = align_up(off_rec + hn * hn, 32);
        let off_out = align_up(off_gate + hn * hn, 32);
        let bf16_len = off_out + hn * TRUNK_OUT;
        let mut w_bf16 = Aligned16::zeros(bf16_len);
        for (dst, &v) in w_bf16[..tin * hn].iter_mut().zip(&genes[l.w_in.clone()]) {
            *dst = to_bf16(v);
        }
        let rec_t = transpose(&genes[l.w_rec.clone()], hn, hn);
        for (dst, v) in w_bf16[off_rec..off_rec + hn * hn].iter_mut().zip(rec_t) {
            *dst = to_bf16(v);
        }
        let gate_t = transpose(&genes[l.w_gate.clone()], hn, hn);
        for (dst, v) in w_bf16[off_gate..off_gate + hn * hn].iter_mut().zip(gate_t) {
            *dst = to_bf16(v);
        }
        let out_t = transpose(&genes[l.w_out.clone()], TRUNK_OUT, hn);
        for (dst, v) in w_bf16[off_out..off_out + hn * TRUNK_OUT]
            .iter_mut()
            .zip(out_t)
        {
            *dst = to_bf16(v);
        }

        // 2. Pack small fixed f32 arrays into one 64-byte-aligned slab.
        let w_tile_t = transpose(&genes[l.w_tile.clone()], TILE_K, l.tile_in());
        let w_dir_q_t = transpose(&genes[l.w_dir_q.clone()], DIR_K, hn);
        let w_dir_k_t = transpose(&genes[l.w_dir_k.clone()], DIR_K, din);
        let off_dir_q = align_up(w_tile_t.len(), 16);
        let off_dir_k = align_up(off_dir_q + w_dir_q_t.len(), 16);
        let off_dir_direct = align_up(off_dir_k + w_dir_k_t.len(), 16);
        let off_b_h = align_up(off_dir_direct + din, 16);
        let off_gate_in = align_up(off_b_h + hn, 16);
        let off_b_gate = align_up(off_gate_in + hn, 16);
        let off_eta_rec = align_up(off_b_gate + hn, 16);
        let f32_len = off_eta_rec + hn;
        let mut w_f32 = Aligned32::zeros(f32_len);
        w_f32[..w_tile_t.len()].copy_from_slice(&w_tile_t);
        w_f32[off_dir_q..off_dir_q + w_dir_q_t.len()].copy_from_slice(&w_dir_q_t);
        w_f32[off_dir_k..off_dir_k + w_dir_k_t.len()].copy_from_slice(&w_dir_k_t);
        w_f32[off_dir_direct..off_dir_direct + din].copy_from_slice(&genes[l.w_dir_direct.clone()]);
        w_f32[off_b_h..off_b_h + hn].copy_from_slice(&genes[l.b_h.clone()]);
        w_f32[off_gate_in..off_gate_in + hn].copy_from_slice(&genes[l.gate_in.clone()]);
        w_f32[off_b_gate..off_b_gate + hn].copy_from_slice(&genes[l.b_gate.clone()]);
        for (dst, &g) in w_f32[off_eta_rec..off_eta_rec + hn]
            .iter_mut()
            .zip(&genes[l.eta_rec.clone()])
        {
            *dst = g.tanh() * cfg.max_eta;
        }

        let fixed = Fixed {
            w_bf16,
            off_rec,
            off_gate,
            off_out,
            w_f32,
            off_dir_q,
            off_dir_k,
            off_dir_direct,
            off_b_h,
            off_gate_in,
            off_b_gate,
            off_eta_rec,
            b_tile,
            b_dir_q,
            b_dir_k,
            dir_gain: genes[l.dir_gain.start].clamp(-2.0, 2.5).exp(),
            b_out,
            skip_say,
            rec_rule,
            out_rule,
            dir_rule,
            soc_eta,
            soc_keep,
            skip_eta_gene,
            skip_keep,
            eta_out,
        };

        // 3. Pack live f32 plastic state into one 64-byte-aligned slab.
        let off_f_out = align_up(hn * hn, 16);
        let off_h = align_up(off_f_out + hn * TRUNK_OUT, 16);
        let off_f_dir = align_up(off_h + hn, 16);
        let off_e_dir = off_f_dir + din;
        let live_len = off_e_dir + din;

        // 4. Pack bf16 traces into one 64-byte-aligned slab.
        let off_e_out = align_up(hn * hn, 32);
        let trace_len = off_e_out + hn * TRUNK_OUT;

        Mind2 {
            fixed,
            live_f32: Aligned32::zeros(live_len),
            off_f_out,
            off_h,
            off_f_dir,
            off_e_dir,
            hn,
            din,
            traces_bf16: Aligned16::zeros(trace_len),
            off_e_out,
            m_soc: [0.0; SOC_VAL * SOC_KEY],
            f_skip_say: [0.0; 3 * SAY_OUT],
            e_skip_say: [0.0; 3 * SAY_OUT],
            was_child: false,
            locked_in: false,
            locked_norm: 0.0,
            hunger_prev: 0.0,
            relief_base: cfg.relief_baseline_init,
            last_mod: 0.0,
            probs_act: [0.0; 7],
            probs_dir: [0.0; 4],
            probs_item: [0.0; 3],
            probs_sig: [0.0; 9],
            last: Choice::default(),
            has_stepped: false,
            trace: None,
        }
    }

    #[inline(always)]
    pub fn h(&self) -> &[f32] {
        &self.live_f32[self.off_h..self.off_h + self.hn]
    }

    pub fn fast_norm(&self) -> f32 {
        let f_rec = &self.live_f32[..self.hn * self.hn];
        let f_out = &self.live_f32[self.off_f_out..self.off_f_out + self.hn * TRUNK_OUT];
        let f_dir = &self.live_f32[self.off_f_dir..self.off_f_dir + self.din];
        let n = (f_rec.len() + f_out.len() + f_dir.len() + self.m_soc.len()).max(1) as f32;
        let s: f32 = f_rec
            .iter()
            .chain(f_out)
            .chain(f_dir)
            .chain(&self.m_soc)
            .map(|v| v * v)
            .sum();
        (s / n).sqrt()
    }

    /// End of childhood: fold `f_rec` and `f_out` into fixed weights, keep `m_soc`
    /// (family/neighbour memory persists for life), and reset reflex skips.
    fn lock_in(&mut self, cfg: &BrainConfig) {
        let hn = self.hn;
        let n_rec = hn * hn;
        let n_out = hn * TRUNK_OUT;
        let n = (n_rec + n_out).max(1) as f32;
        let s: f32 = self.live_f32[..n_rec]
            .iter()
            .chain(&self.live_f32[self.off_f_out..self.off_f_out + n_out])
            .map(|v| v * v)
            .sum();
        self.locked_norm = (s / n).sqrt();

        let or = self.fixed.off_rec;
        for (w, f) in self.fixed.w_bf16[or..or + n_rec]
            .iter_mut()
            .zip(&mut self.live_f32[..n_rec])
        {
            *w = to_bf16(from_bf16(*w) + *f);
            *f = 0.0;
        }
        let oo = self.fixed.off_out;
        for (w, f) in self.fixed.w_bf16[oo..oo + n_out]
            .iter_mut()
            .zip(&mut self.live_f32[self.off_f_out..self.off_f_out + n_out])
        {
            *w = to_bf16(from_bf16(*w) + *f);
            *f = 0.0;
        }
        self.traces_bf16.fill(0);
        let od = self.fixed.off_dir_direct;
        for (w, f) in self.fixed.w_f32[od..od + self.din]
            .iter_mut()
            .zip(&mut self.live_f32[self.off_f_dir..self.off_f_dir + self.din])
        {
            *w += *f;
            *f = 0.0;
        }
        self.live_f32[self.off_e_dir..self.off_e_dir + self.din].fill(0.0);

        // Reset begging reflex skip & relief baseline at adulthood.
        self.f_skip_say.fill(0.0);
        self.e_skip_say.fill(0.0);
        self.relief_base = cfg.relief_baseline_init;
        self.locked_in = true;
    }

    /// Prefetch this mind's 4 contiguous cache-aligned slabs ahead of its turn.
    #[inline(always)]
    pub fn prefetch(&self) {
        prefetch_all(&self.fixed.w_bf16);
        prefetch_all(&self.fixed.w_f32);
        prefetch_all(&self.live_f32);
        prefetch_all(&self.traces_bf16);
    }
}

// ---------------------------------------------------------------------------
// Controller Implementation
// ---------------------------------------------------------------------------

const THINK_CHUNK: usize = 32;

/// Second-generation neural controller (`engine.controller = "neural2"`).
pub struct Neural2Controller {
    pub layout: Layout2,
    pub cfg: BrainConfig,
    minds: Vec<Option<Mind2>>,
}

impl Neural2Controller {
    pub fn new(config: &Config) -> Neural2Controller {
        Neural2Controller {
            layout: Layout2::for_config(config),
            cfg: config.brain.clone(),
            minds: Vec::new(),
        }
    }

    pub fn mind(&self, slot: Slot) -> Option<&Mind2> {
        self.minds.get(slot as usize).and_then(|m| m.as_ref())
    }

    pub fn mind_mut(&mut self, slot: Slot) -> Option<&mut Mind2> {
        self.minds.get_mut(slot as usize).and_then(|m| m.as_mut())
    }

    pub fn distance(&self, a: &Genome, b: &Genome) -> f32 {
        distance(&a.mind, &b.mind, &self.layout)
    }
}

#[cfg(test)]
#[allow(
    clippy::disallowed_types,
    reason = "integration tests run minds in a real World"
)]
mod tests;

#[cfg(test)]
mod liveness_tests;

#[cfg(test)]
mod ref_tests;
