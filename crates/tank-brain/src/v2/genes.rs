//! Genome operations for neural2: random founders, crossover, mutation and distance.

use super::*;

pub fn random_genes(l: &Layout2, cfg: &BrainConfig, rng: &mut Rng) -> Vec<f32> {
    let mut g = vec![0.0f32; l.len()];
    // Each tile has only ~2-4 non-zero channels (terrain one-hot + stock), so scale `w_tile`
    // for ~3 active inputs rather than all `tile_in` channels.
    let s_tile = 0.6;
    let s_in = 1.0 / (l.trunk_in() as f32).sqrt();
    let s_h = 1.0 / (l.hidden as f32).sqrt();

    for v in &mut g[l.w_tile.clone()] {
        *v = rng.normal() * s_tile;
    }
    for v in &mut g[l.w_dir_q.clone()] {
        *v = rng.normal() * (2.0 * s_h);
    }
    for v in &mut g[l.w_dir_k.clone()] {
        *v = rng.normal() * 0.5;
    }
    for v in &mut g[l.w_dir_direct.clone()] {
        *v = rng.normal() * 0.6;
    }
    // Evolvable directional sharpness: starts around exp(0.5) ≈ 1.65 so founders have
    // genuine directional preferences (food, persistence, obstacles) for selection to act on.
    g[l.dir_gain.start] = 0.5 + rng.normal() * 0.4;
    for v in &mut g[l.w_in.clone()] {
        *v = rng.normal() * s_in;
    }
    for v in &mut g[l.w_rec.clone()] {
        *v = rng.normal() * s_h * 0.5;
    }
    for v in &mut g[l.w_gate.clone()] {
        *v = rng.normal() * s_h * 0.5;
    }
    for v in &mut g[l.gate_in.clone()] {
        *v = rng.normal() * 0.5;
    }
    // Gates start mostly open (z ≈ 0.73) so founders act like plain RNNs.
    for v in &mut g[l.b_gate.clone()] {
        *v = 1.0 + rng.normal() * 0.5;
    }
    for v in &mut g[l.w_out.clone()] {
        *v = rng.normal() * s_h;
    }
    for v in &mut g[l.skip_say.clone()] {
        *v = rng.normal() * 0.05;
    }
    for r in [
        &l.rec_rule,
        &l.out_rule,
        &l.dir_rule,
        &l.soc_rule,
        &l.skip_rule,
        &l.eta_rec,
        &l.eta_out,
    ] {
        for v in &mut g[r.clone()] {
            *v = rng.normal() * 0.5;
        }
    }
    // Founder silence bias on the signal head's silence logit.
    g[l.b_out.start + OUT_SIG.start] += cfg.founder_silence_bias;

    // Self-adaptive mutation strengths (always last). Spatial owns the Dir output head, so it
    // starts at `sigma_init_out` just like Output.
    let si = l.sigmas.start;
    g[si + MutGroup::Spatial as usize] = cfg.sigma_init_out;
    g[si + MutGroup::Core as usize] = cfg.sigma_init;
    g[si + MutGroup::Output as usize] = cfg.sigma_init_out;
    g[si + MutGroup::Plasticity as usize] = cfg.sigma_init;
    g[si + MutGroup::Audio as usize] = cfg.sigma_init_audio;
    g
}

pub fn crossover(a: &[f32], b: &[f32], l: &Layout2, rng: &mut Rng) -> Vec<f32> {
    let mut c = a.to_vec();
    let hn = l.hidden;
    let tin = l.trunk_in();

    // 1. Neuron-whole hidden units.
    for j in 0..hn {
        if rng.chance(0.5) {
            for i in 0..tin {
                c[l.w_in.start + i * hn + j] = b[l.w_in.start + i * hn + j];
            }
            c[l.b_h.start + j] = b[l.b_h.start + j];
            c[l.w_rec.start + j * hn..l.w_rec.start + (j + 1) * hn]
                .copy_from_slice(&b[l.w_rec.start + j * hn..l.w_rec.start + (j + 1) * hn]);
            c[l.w_gate.start + j * hn..l.w_gate.start + (j + 1) * hn]
                .copy_from_slice(&b[l.w_gate.start + j * hn..l.w_gate.start + (j + 1) * hn]);
            c[l.gate_in.start + j] = b[l.gate_in.start + j];
            c[l.b_gate.start + j] = b[l.b_gate.start + j];
            c[l.eta_rec.start + j] = b[l.eta_rec.start + j];
        }
    }

    // 2. Neuron-whole trunk outputs.
    for j in 0..TRUNK_OUT {
        if rng.chance(0.5) {
            c[l.w_out.start + j * hn..l.w_out.start + (j + 1) * hn]
                .copy_from_slice(&b[l.w_out.start + j * hn..l.w_out.start + (j + 1) * hn]);
            c[l.b_out.start + j] = b[l.b_out.start + j];
            c[l.eta_out.start + j] = b[l.eta_out.start + j];
        }
    }

    // 3. Every remaining block from the declarative table (cannot miss a block).
    for blk in l.blocks() {
        match blk.crossover {
            CrossoverMode::PerHidden | CrossoverMode::PerTrunkOut => {}
            CrossoverMode::WholeBlock => {
                if !blk.range.is_empty() && rng.chance(0.5) {
                    c[blk.range.clone()].copy_from_slice(&b[blk.range]);
                }
            }
            CrossoverMode::PerGene => {
                for k in blk.range {
                    if rng.chance(0.5) {
                        c[k] = b[k];
                    }
                }
            }
        }
    }

    // 4. Sigmas.
    for k in l.sigmas.clone() {
        if rng.chance(0.5) {
            c[k] = b[k];
        }
    }
    c
}

pub fn mutate(g: &mut [f32], l: &Layout2, cfg: &BrainConfig, rng: &mut Rng) {
    let si = l.sigmas.start;
    let shared = cfg.tau * rng.normal();
    let mut sigma = [0.0f32; MUT_GROUPS];
    for (k, s) in sigma.iter_mut().enumerate() {
        *s = (g[si + k] * (shared + cfg.tau_block * rng.normal()).exp())
            .clamp(cfg.sigma_min, cfg.sigma_max);
        g[si + k] = *s;
    }

    // Mutate every block (plus eta_out) using geometric jumps.
    let mut mutate_range = |r: Range<usize>, s: f32| {
        if r.is_empty() {
            return;
        }
        let mut i = r.start + rng.geometric(cfg.mutation_prob) as usize;
        while i < r.end {
            g[i] += rng.normal() * s;
            i = i
                .saturating_add(1)
                .saturating_add(rng.geometric(cfg.mutation_prob) as usize);
        }
    };

    for blk in l.blocks() {
        mutate_range(blk.range, sigma[blk.mut_group as usize]);
    }
}

/// RMS genetic distance across ALL non-sigma genes, scaled by the input weights' spread.
/// Measured: two unrelated random founders are about 1.95 apart (not 1).
pub fn distance(a: &[f32], b: &[f32], l: &Layout2) -> f32 {
    let n = l.sigmas.start;
    if n == 0 {
        return 0.0;
    }
    let s: f32 = a[..n]
        .iter()
        .zip(&b[..n])
        .map(|(x, y)| (x - y) * (x - y))
        .sum();
    let scale = 2.0 / l.trunk_in().max(1) as f32;
    ((s / n as f32) / scale).sqrt()
}
