//! Liveness tests for `neural2` (`Mind2`):
//! 1. Per-channel observation liveness sweep (empty tiles, occupied tiles, self, horizon, hearing),
//!    plus `#[should_panic]` verification of `encode_tile`'s fast-path `debug_assert!`.
//! 5. Dead-gene / weight-liveness sweep across every block in `Layout2::blocks()` and every
//!    channel column of `W_tile`.

use super::*;
use tank_sim::observe::{
    CH_AROMA, CH_COURTING, CH_DEATH, CH_PATH, CH_PLAINS, CH_SHELTER, CH_SOUND, CH_STOCK, CH_WORD,
    SELF_BIAS,
};

fn lab_cfg() -> Config {
    let mut c = Config::default();
    c.engine.controller = "neural2".into();
    c.engine.alphabet = 4;
    c.brain.plastic_skip = true;
    c.brain.relief_learning = true;
    c
}

fn probs_diff(a: &Mind2, b: &Mind2) -> f32 {
    let max_d = |xs: &[f32], ys: &[f32]| -> f32 {
        xs.iter()
            .zip(ys)
            .map(|(x, y)| (x - y).abs())
            .fold(0.0f32, f32::max)
    };
    max_d(&a.probs_act, &b.probs_act)
        .max(max_d(&a.probs_dir, &b.probs_dir))
        .max(max_d(&a.probs_item, &b.probs_item))
        .max(max_d(&a.probs_sig, &b.probs_sig))
}

fn state_diff(a: &Mind2, b: &Mind2) -> f32 {
    let max_d = |xs: &[f32], ys: &[f32]| -> f32 {
        xs.iter()
            .zip(ys)
            .map(|(x, y)| (x - y).abs())
            .fold(0.0f32, f32::max)
    };
    let trace_d = a
        .traces_bf16
        .iter()
        .zip(&b.traces_bf16[..])
        .map(|(&x, &y)| (from_bf16(x) - from_bf16(y)).abs())
        .fold(0.0f32, f32::max);
    probs_diff(a, b)
        .max(max_d(&a.live_f32, &b.live_f32))
        .max(max_d(&a.m_soc, &b.m_soc))
        .max(max_d(&a.f_skip_say, &b.f_skip_say))
        .max(max_d(&a.e_skip_say, &b.e_skip_say))
        .max(trace_d)
        .max((a.last_mod - b.last_mod).abs())
}

fn is_env_channel(c: usize) -> bool {
    TILE_ENV_RANGES.iter().any(|&(s, e)| c >= s && c < e)
}

fn base_obs(l: &Layout2) -> Vec<f32> {
    let ol = l.obs_layout();
    let mut obs = vec![0.0f32; ol.len()];
    let r = l.radius as i32;
    for dy in -r..=r {
        for dx in -r..=r {
            let off = ol.tile_offset(dx, dy);
            obs[off + CH_PLAINS] = 1.0;
        }
    }
    let s0 = ol.self_offset();
    obs[s0 + SELF_GRAIN] = 0.6;
    obs[s0 + SELF_FRUIT] = 0.6;
    obs[s0 + SELF_HEALTH] = 1.0;
    obs[s0 + SELF_BIAS] = 1.0;
    obs
}

fn step_once(mind: &Mind2, obs: &[f32], l: &Layout2, cfg: &BrainConfig) -> Mind2 {
    let mut m = mind.clone();
    let mut rng = Rng::from_seed(12345);
    m.step(obs, l, cfg, &mut rng);
    m
}

// ---------------------------------------------------------------------------
// 1. Per-channel observation liveness sweep + fast-path debug_assert! check
// ---------------------------------------------------------------------------

#[test]
fn input_channel_liveness_sweep() {
    for (name, cfg) in [("default", Config::default()), ("lab", lab_cfg())] {
        let l = Layout2::for_config(&cfg);
        let ol = l.obs_layout();
        let mut rng = Rng::from_seed(77);
        let genes = random_genes(&l, &cfg.brain, &mut rng);
        let mind = Mind2::new(&genes, &l, &cfg.brain);

        let empty_base = base_obs(&l);
        let empty_step = step_once(&mind, &empty_base, &l, &cfg.brain);
        let tile_off = ol.tile_offset(1, 0);
        let empty_enc = mind.encode_tile(&empty_base[tile_off..tile_off + l.tile_ch]);

        let mut occ_base = empty_base.clone();
        occ_base[tile_off + CH_OCCUPIED] = 1.0;
        let occ_step = step_once(&mind, &occ_base, &l, &cfg.brain);
        let occ_enc = mind.encode_tile(&occ_base[tile_off..tile_off + l.tile_ch]);

        for c in 0..ol.tc() {
            let env = is_env_channel(c);
            let mut obs = if env || c == CH_OCCUPIED {
                empty_base.clone()
            } else {
                occ_base.clone()
            };
            let base_enc = if env || c == CH_OCCUPIED {
                empty_enc
            } else {
                occ_enc
            };
            let base_st = if env || c == CH_OCCUPIED {
                &empty_step
            } else {
                &occ_step
            };

            let delta = if obs[tile_off + c] > 0.5 { -0.7 } else { 0.8 };
            obs[tile_off + c] += delta;
            let enc = mind.encode_tile(&obs[tile_off..tile_off + l.tile_ch]);
            let enc_diff = enc
                .iter()
                .zip(&base_enc)
                .map(|(a, b)| (a - b).abs())
                .fold(0.0f32, f32::max);
            assert!(
                enc_diff > 1e-5,
                "[{name}] tile channel {c} (env={env}) did not move encode_tile (diff={enc_diff})"
            );
            let st = step_once(&mind, &obs, &l, &cfg.brain);
            let pd = probs_diff(&st, base_st);
            assert!(
                pd > 1e-6,
                "[{name}] tile channel {c} (env={env}) did not move step outputs (diff={pd})"
            );
        }

        let s0 = ol.self_offset();
        let stripped = [
            SELF_HEAR_DX,
            SELF_HEAR_DY,
            SELF_LAST_DIR_DX,
            SELF_LAST_DIR_DY,
        ];
        for c in 0..SELF_LEN {
            let mut obs = empty_base.clone();
            let delta = if obs[s0 + c] > 0.5 { -0.5 } else { 0.7 };
            obs[s0 + c] += delta;
            let st = step_once(&mind, &obs, &l, &cfg.brain);
            let pd = probs_diff(&st, &empty_step);
            if stripped.contains(&c) {
                assert_eq!(
                    pd, 0.0,
                    "[{name}] stripped self channel {c} should not affect outputs (diff={pd})"
                );
            } else {
                assert!(
                    pd > 1e-6,
                    "[{name}] self channel {c} did not affect step outputs (diff={pd})"
                );
            }
        }
    }
}

#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "encode_tile skipped non-zero occupant channel")]
fn encode_tile_debug_assert_catches_nonzero_occupant_channel_on_empty_tile() {
    let cfg = Config::default();
    let l = Layout2::for_config(&cfg);
    let mut rng = Rng::from_seed(5);
    let genes = random_genes(&l, &cfg.brain, &mut rng);
    let mind = Mind2::new(&genes, &l, &cfg.brain);
    let mut tile = vec![0.0f32; l.tile_ch];
    tile[CH_PLAINS] = 1.0;
    tile[CH_OCCUPIED] = 0.0;
    tile[CH_KIN] = 0.75;
    let _ = mind.encode_tile(&tile);
}

// ---------------------------------------------------------------------------
// 5. Dead-gene / weight-liveness sweep across Layout2::blocks() and W_tile
// ---------------------------------------------------------------------------

fn realistic_sequence(l: &Layout2) -> Vec<Vec<f32>> {
    let ol = l.obs_layout();
    let s0 = ol.self_offset();
    let t_empty = ol.tile_offset(1, 0);
    let t_occ = ol.tile_offset(0, -1);

    (0..6)
        .map(|step| {
            let mut obs = base_obs(l);
            obs[t_empty + CH_STOCK] = 0.7;
            obs[t_empty + CH_SOUND] = 0.6;
            obs[t_empty + CH_AROMA] = 0.5;
            obs[t_empty + CH_PATH] = 0.8;
            obs[t_empty + CH_DEATH] = 0.3;
            obs[t_empty + CH_SHELTER] = 0.9;
            obs[t_empty + CH_WORD] = 0.5;
            obs[t_occ + CH_OCCUPIED] = 1.0;
            obs[t_occ + CH_KIN] = 0.8;
            obs[t_occ + CH_FACE] = 0.6;
            obs[t_occ + CH_FACE + 1] = -0.5;
            obs[t_occ + CH_FACE + 2] = 0.4;
            obs[t_occ + CH_COURTING] = 0.9;
            obs[t_occ + CH_WORD] = 1.0;
            obs[s0 + SELF_DEPENDENT] = 1.0;
            obs[s0 + SELF_GRAIN] = if step % 2 == 0 { 0.05 } else { 0.25 };
            obs[s0 + SELF_FRUIT] = if step % 2 == 0 { 0.05 } else { 0.20 };
            obs[s0 + SELF_HEALTH] = 0.5;
            obs[s0 + SELF_LAST_OK] = 1.0;
            if step % 2 == 0 {
                obs[s0 + SELF_ATTACKED] = 1.0;
                obs[s0 + SELF_ATTACK_DY] = -1.0;
            } else {
                obs[s0 + SELF_GIFT] = 1.0;
                obs[s0 + SELF_GIFT_DY] = -1.0;
            }
            for d in 0..4 {
                obs[s0 + SELF_HORIZON + 4 * d + (d % 4)] = 0.6;
            }
            obs
        })
        .collect()
}

fn run_seq(genes: &[f32], seq: &[Vec<f32>], l: &Layout2, cfg: &BrainConfig) -> (Mind2, bool) {
    let mut m = Mind2::new(genes, l, cfg);
    let mut rng = Rng::from_seed(31415);
    let mut saw_dir = false;
    for obs in seq {
        let ch = m.step(obs, l, cfg, &mut rng);
        if matches!(
            ch.action,
            Action::Move | Action::Gather | Action::Give | Action::Attack
        ) {
            saw_dir = true;
        }
    }
    (m, saw_dir)
}

#[test]
fn gene_blocks_and_tile_rows_are_live() {
    for (name, cfg) in [("default", Config::default()), ("lab", lab_cfg())] {
        let l = Layout2::for_config(&cfg);
        let seq = realistic_sequence(&l);
        let mut rng = Rng::from_seed(2026);
        let genes = random_genes(&l, &cfg.brain, &mut rng);
        let (base_mind, saw_dir) = run_seq(&genes, &seq, &l, &cfg.brain);
        assert!(
            saw_dir,
            "[{name}] baseline sequence must take at least one directional action"
        );

        for blk in l.blocks() {
            assert!(
                !blk.range.is_empty(),
                "[{name}] unexpected empty block {}",
                blk.name
            );
            let mut pert = genes.clone();
            for (idx, g) in pert[blk.range.clone()].iter_mut().enumerate() {
                let sign = if idx % 2 == 0 { 1.0 } else { -1.0 };
                if blk.name == "dir_gain" {
                    *g = if *g > 1.0 { *g - 0.5 } else { *g + 0.5 };
                } else if g.abs() < 0.2 {
                    *g += 0.5 * sign;
                } else {
                    *g = -*g;
                }
            }
            let (m_pert, _) = run_seq(&pert, &seq, &l, &cfg.brain);
            let diff = state_diff(&m_pert, &base_mind);
            if blk.name == "skip_rule" && !cfg.brain.plastic_skip {
                assert_eq!(
                    diff, 0.0,
                    "[{name}] skip_rule should be inactive when plastic_skip=false"
                );
            } else {
                assert!(
                    diff > 1e-6,
                    "[{name}] gene block '{}' appears dead (state_diff={diff})",
                    blk.name
                );
            }
        }

        let tile_in = l.tile_in();
        let mut empty_tile = vec![0.0f32; l.tile_ch];
        for &(s, e) in TILE_ENV_RANGES {
            empty_tile[s..e.min(l.tile_ch)].fill(0.6);
        }
        let mut occ_tile = vec![0.6f32; l.tile_ch];
        occ_tile[CH_OCCUPIED] = 1.0;

        let mut base_enc_mind = Mind2::new(&genes, &l, &cfg.brain);
        base_enc_mind.m_soc = [0.5; SOC_VAL * SOC_KEY];
        let base_e = base_enc_mind.encode_tile(&empty_tile);
        let base_o = base_enc_mind.encode_tile(&occ_tile);

        for c in 0..tile_in {
            let mut pert = genes.clone();
            for k in 0..TILE_K {
                let idx = l.w_tile.start + k * tile_in + c;
                pert[idx] = if pert[idx].abs() < 0.2 {
                    pert[idx] + 0.5
                } else {
                    -pert[idx]
                };
            }
            let mut m = Mind2::new(&pert, &l, &cfg.brain);
            m.m_soc = [0.5; SOC_VAL * SOC_KEY];
            let (got, exp) = if c < l.tile_ch && is_env_channel(c) {
                (m.encode_tile(&empty_tile), base_e)
            } else {
                (m.encode_tile(&occ_tile), base_o)
            };
            let diff = got
                .iter()
                .zip(&exp)
                .map(|(a, b)| (a - b).abs())
                .fold(0.0f32, f32::max);
            assert!(
                diff > 1e-5,
                "[{name}] W_tile column {c} appears dead in encode_tile (diff={diff})"
            );
        }
    }
}

// ---------------------------------------------------------------------------
// 6. Gene-by-gene liveness under the bundled lab config: `Layout2::dead_genes`
//    is exactly the set of genes whose nudge changes nothing.
// ---------------------------------------------------------------------------

/// 45 thinks that touch every input: a childhood (all channels busy, struck and fed in
/// turn), the end of childhood (lock-in), then adult life with the same variety.
fn full_life(l: &Layout2) -> Vec<Vec<f32>> {
    let ol = l.obs_layout();
    let s0 = ol.self_offset();
    let t_empty = ol.tile_offset(1, 0);
    let t_far = ol.tile_offset(-2, 1);
    let t_occ = ol.tile_offset(0, -1);
    (0..45)
        .map(|step| {
            let wob = 0.1 * ((step % 5) as f32 - 2.0);
            let mut obs = vec![0.0f32; ol.len()];
            for t in 0..ol.tiles() {
                obs[t * l.tile_ch + CH_PLAINS] = 1.0;
                obs[t * l.tile_ch + CH_STOCK] = 0.04 * ((t * 7 + step * 3) % 25) as f32;
            }
            for t in [t_empty, t_far] {
                for &(s, e) in TILE_ENV_RANGES {
                    for c in s..e {
                        obs[t + c] = 0.45 + wob + 0.01 * c as f32;
                    }
                }
            }
            for c in 0..l.tile_ch {
                obs[t_occ + c] = 0.5 - wob + 0.01 * c as f32;
            }
            obs[t_occ + CH_OCCUPIED] = 1.0;
            for i in 0..SELF_LEN {
                obs[s0 + i] = 0.35 + wob + 0.005 * i as f32;
            }
            obs[s0 + SELF_DEPENDENT] = (step < 15) as u8 as f32;
            obs[s0 + SELF_GRAIN] = if step % 2 == 0 { 0.05 } else { 0.25 };
            obs[s0 + SELF_FRUIT] = if step % 3 == 0 { 0.08 } else { 0.2 };
            obs[s0 + SELF_HEALTH] = 0.5 + wob;
            obs[s0 + SELF_LAST_OK] = 1.0;
            obs[s0 + SELF_BIAS] = 1.0;
            let (struck, fed) = (step % 3 == 0, step % 3 == 1);
            obs[s0 + SELF_ATTACKED] = struck as u8 as f32;
            obs[s0 + SELF_ATTACK_DX] = 0.0;
            obs[s0 + SELF_ATTACK_DY] = -(struck as u8 as f32);
            obs[s0 + SELF_GIFT] = fed as u8 as f32;
            obs[s0 + SELF_GIFT_DX] = 0.0;
            obs[s0 + SELF_GIFT_DY] = -(fed as u8 as f32);
            obs
        })
        .collect()
}

#[test]
fn dead_genes_are_exactly_the_genes_that_change_nothing() {
    let cfg = Config::from_toml(include_str!("../../../tank-lab/lab-config.toml")).unwrap();
    let l = Layout2::for_config(&cfg);
    assert_eq!(l.len(), 6581);
    let seq = full_life(&l);
    let mut rng = Rng::from_seed(2026);
    let genes = random_genes(&l, &cfg.brain, &mut rng);
    let (base, _) = run_seq(&genes, &seq, &l, &cfg.brain);
    assert!(
        base.locked_in,
        "the sequence must pass the end of childhood"
    );

    let mut claimed = vec![false; l.len()];
    for r in l.dead_genes(&cfg.brain) {
        claimed[r].fill(true);
    }
    assert_eq!(claimed.iter().filter(|&&d| d).count(), 653);

    let mut wrong = Vec::new();
    for k in 0..l.len() {
        let mut pert = genes.clone();
        pert[k] += if pert[k] > 0.0 { -0.37 } else { 0.37 };
        let (m, _) = run_seq(&pert, &seq, &l, &cfg.brain);
        let dead = state_diff(&m, &base) == 0.0 && m.fixed.dir_gain == base.fixed.dir_gain;
        if dead != claimed[k] {
            wrong.push((k, dead));
        }
    }
    assert!(
        wrong.is_empty(),
        "{} genes disagree with Layout2::dead_genes (index, measured dead): {:?}",
        wrong.len(),
        &wrong[..wrong.len().min(20)]
    );
}
