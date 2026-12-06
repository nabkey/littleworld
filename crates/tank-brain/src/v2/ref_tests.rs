//! Optimized vs. naive dense reference forward pass for `neural2` (`Mind2`).
//!
//! Verifies that `encode_tile`, `PATCH5` spatial pooling, and `Mind2::step` match a
//! dead-simple, unoptimized reference reading raw genome weights directly (with `bf16`
//! quantization matching the slabs).

use super::*;
use tank_sim::observe::CH_OCCUPIED;

fn lab_cfg() -> Config {
    let mut c = Config::default();
    c.engine.controller = "neural2".into();
    c.engine.alphabet = 4;
    c.brain.plastic_skip = true;
    c.brain.relief_learning = true;
    c
}

fn encode_tile_ref(
    genes: &[f32],
    l: &Layout2,
    m_soc: &[f32; SOC_VAL * SOC_KEY],
    tile: &[f32],
) -> [f32; TILE_K] {
    let tc = l.tile_ch;
    let tile_in = l.tile_in();
    let w_tile = &genes[l.w_tile.clone()];
    let b_tile = &genes[l.b_tile.clone()];
    let mut out = [0.0f32; TILE_K];
    let key = if tile[CH_OCCUPIED] > 0.5 {
        Mind2::identity_key(tile)
    } else {
        [0.0; SOC_KEY]
    };
    let mut soc = [0.0f32; SOC_VAL];
    if tile[CH_OCCUPIED] > 0.5 {
        for v in 0..SOC_VAL {
            let mut dot = 0.0f32;
            for c in 0..SOC_KEY {
                dot += m_soc[v * SOC_KEY + c] * key[c];
            }
            soc[v] = fast_tanh(dot);
        }
    }
    for k in 0..TILE_K {
        let mut sum = b_tile[k];
        // Dense unconditional loop over ALL 0..tc channels (no skipping!).
        for c in 0..tc {
            sum += w_tile[k * tile_in + c] * tile[c];
        }
        if tile[CH_OCCUPIED] > 0.5 {
            for v in 0..SOC_VAL {
                sum += w_tile[k * tile_in + tc + v] * soc[v];
            }
        }
        out[k] = fast_tanh(sum);
    }
    out
}

struct RefStepOut {
    h_new: Vec<f32>,
    probs_act: [f32; 7],
    probs_dir: [f32; 4],
    probs_item: [f32; 3],
    probs_sig: [f32; 9],
    last_mod: f32,
}

fn ref_step(
    genes: &[f32],
    mind_before: &Mind2,
    obs: &[f32],
    l: &Layout2,
    cfg: &BrainConfig,
) -> RefStepOut {
    let ol = l.obs_layout();
    let hn = l.hidden;
    let tc = l.tile_ch;
    let r = l.radius as i32;
    let s0 = ol.self_offset();

    // 1. Naive (dx, dy) spatial pooling (never uses PATCH5).
    let mut center = [0.0f32; TILE_K];
    let mut adj = [[0.0f32; TILE_K]; 4];
    let mut cone = [[0.0f32; TILE_K]; 4];
    let mut cone_n = [0.0f32; 4];
    for dy in -r..=r {
        for dx in -r..=r {
            let off = ol.tile_offset(dx, dy);
            let feat = encode_tile_ref(genes, l, &mind_before.m_soc, &obs[off..off + tc]);
            if dx == 0 && dy == 0 {
                center = feat;
            } else {
                let adx = dx.abs();
                let ady = dy.abs();
                if adx + ady == 1 {
                    let d = match (dx, dy) {
                        (0, -1) => 0,
                        (1, 0) => 1,
                        (0, 1) => 2,
                        (-1, 0) => 3,
                        _ => unreachable!(),
                    };
                    adj[d] = feat;
                } else {
                    if dy < 0 && adx <= -dy {
                        for k in 0..TILE_K {
                            cone[0][k] += feat[k];
                        }
                        cone_n[0] += 1.0;
                    }
                    if dx > 0 && ady <= dx {
                        for k in 0..TILE_K {
                            cone[1][k] += feat[k];
                        }
                        cone_n[1] += 1.0;
                    }
                    if dy > 0 && adx <= dy {
                        for k in 0..TILE_K {
                            cone[2][k] += feat[k];
                        }
                        cone_n[2] += 1.0;
                    }
                    if dx < 0 && ady <= -dx {
                        for k in 0..TILE_K {
                            cone[3][k] += feat[k];
                        }
                        cone_n[3] += 1.0;
                    }
                }
            }
        }
    }
    for d in 0..4 {
        if cone_n[d] > 0.0 {
            for v in &mut cone[d] {
                *v /= cone_n[d];
            }
        }
    }

    // 2. Rotation-invariant trunk input.
    let tin = l.trunk_in();
    let mut trunk_in = vec![0.0f32; tin];
    trunk_in[0..TILE_K].copy_from_slice(&center);
    for k in 0..TILE_K {
        let mut am = 0.0f32;
        let mut ax = f32::NEG_INFINITY;
        let mut cm = 0.0f32;
        for d in 0..4 {
            am += adj[d][k];
            ax = ax.max(adj[d][k]);
            cm += cone[d][k];
        }
        trunk_in[TILE_K + k] = am * 0.25;
        trunk_in[2 * TILE_K + k] = ax;
        trunk_in[3 * TILE_K + k] = cm * 0.25;
    }
    let sd = 4 * TILE_K;
    trunk_in[sd..sd + SELF_LEN].copy_from_slice(&obs[s0..s0 + SELF_LEN]);
    for &c in &[
        SELF_GIFT_DX,
        SELF_GIFT_DY,
        SELF_ATTACK_DX,
        SELF_ATTACK_DY,
        SELF_HEAR_DX,
        SELF_HEAR_DY,
        SELF_LAST_DIR_DX,
        SELF_LAST_DIR_DY,
    ] {
        trunk_in[sd + c] = 0.0;
    }
    let hor = &obs[s0 + SELF_HORIZON..s0 + SELF_HORIZON + HORIZON_LEN];
    for t in 0..4 {
        trunk_in[sd + SELF_HORIZON + t] = 0.25 * (hor[t] + hor[4 + t] + hor[8 + t] + hor[12 + t]);
    }
    trunk_in[sd + SELF_HORIZON + 4..sd + SELF_HORIZON + HORIZON_LEN].fill(0.0);

    // 3. Gated recurrent core (bf16-quantized w_in, w_rec, w_gate, w_out).
    let w_in = &genes[l.w_in.clone()];
    let w_rec = &genes[l.w_rec.clone()];
    let w_gate = &genes[l.w_gate.clone()];
    let b_h = &genes[l.b_h.clone()];
    let gate_in = &genes[l.gate_in.clone()];
    let b_gate = &genes[l.b_gate.clone()];
    let h_old = mind_before.h();
    let f_rec = &mind_before.live_f32[..hn * hn];

    let mut h_new = vec![0.0f32; hn];
    for j in 0..hn {
        let mut p = b_h[j];
        for i in 0..tin {
            p += trunk_in[i] * from_bf16(to_bf16(w_in[i * hn + j]));
        }
        let mut g = b_gate[j];
        for i in 0..hn {
            p += (from_bf16(to_bf16(w_rec[j * hn + i])) + f_rec[i * hn + j]) * h_old[i];
            g += from_bf16(to_bf16(w_gate[j * hn + i])) * h_old[i];
        }
        let z = sigmoid(g + gate_in[j] * p);
        h_new[j] = h_old[j] + z * (fast_tanh(p) - h_old[j]);
    }

    // 4. Trunk outputs + reflex skips.
    let w_out = &genes[l.w_out.clone()];
    let b_out = &genes[l.b_out.clone()];
    let f_out =
        &mind_before.live_f32[mind_before.off_f_out..mind_before.off_f_out + hn * TRUNK_OUT];
    let mut y = [0.0f32; TRUNK_OUT];
    for o in 0..TRUNK_OUT {
        let mut sum = b_out[o];
        for i in 0..hn {
            sum += (from_bf16(to_bf16(w_out[o * hn + i])) + f_out[i * TRUNK_OUT + o]) * h_new[i];
        }
        y[o] = sum;
    }
    let need_in = [
        ((l.comfort_share - obs[s0 + SELF_GRAIN]) / l.comfort_share).clamp(0.0, 1.0),
        ((l.comfort_share - obs[s0 + SELF_FRUIT]) / l.comfort_share).clamp(0.0, 1.0),
        (1.0 - obs[s0 + SELF_HEALTH]).clamp(0.0, 1.0),
    ];
    let skip_say = &genes[l.skip_say.clone()];
    for (i, &x) in need_in.iter().enumerate() {
        for j in 0..SAY_OUT {
            let k = i * SAY_OUT + j;
            y[OUT_SIG.start + j] += x * (skip_say[k] + mind_before.f_skip_say[k]);
        }
    }

    // 5. Directional scorer.
    let din = l.dir_in();
    let w_dq = &genes[l.w_dir_q.clone()];
    let b_dq = &genes[l.b_dir_q.clone()];
    let w_dk = &genes[l.w_dir_k.clone()];
    let b_dk = &genes[l.b_dir_k.clone()];
    let w_dd = &genes[l.w_dir_direct.clone()];
    let f_dd = &mind_before.live_f32[mind_before.off_f_dir..mind_before.off_f_dir + din];
    let gain = genes[l.dir_gain.start].clamp(-2.0, 2.5).exp();
    let mut q = [0.0f32; DIR_K];
    for k in 0..DIR_K {
        let mut s = b_dq[k];
        for i in 0..hn {
            s += w_dq[k * hn + i] * h_new[i];
        }
        q[k] = fast_tanh(s);
    }
    let mut dir_logits = [0.0f32; 4];
    for (d, dir) in Dir::ALL.iter().enumerate() {
        let (ddx, ddy) = dir.delta();
        let mut f = vec![0.0f32; din];
        f[0..TILE_K].copy_from_slice(&adj[d]);
        f[TILE_K..2 * TILE_K].copy_from_slice(&cone[d]);
        f[2 * TILE_K] =
            (obs[s0 + SELF_GIFT_DX] * ddx as f32 + obs[s0 + SELF_GIFT_DY] * ddy as f32).max(0.0);
        f[2 * TILE_K + 1] = (obs[s0 + SELF_ATTACK_DX] * ddx as f32
            + obs[s0 + SELF_ATTACK_DY] * ddy as f32)
            .max(0.0);
        f[2 * TILE_K + 2] = (mind_before.has_stepped && *dir == mind_before.last.dir) as u8 as f32;
        f[2 * TILE_K + 3] =
            (mind_before.has_stepped && *dir == mind_before.last.dir.opposite()) as u8 as f32;
        f[2 * TILE_K + 4..2 * TILE_K + 8].copy_from_slice(&hor[4 * d..4 * d + 4]);
        let mut score = 0.0f32;
        for i in 0..din {
            score += (w_dd[i] + f_dd[i]) * f[i];
        }
        for k in 0..DIR_K {
            let mut kv = b_dk[k];
            for i in 0..din {
                kv += w_dk[k * din + i] * f[i];
            }
            score += q[k] * fast_tanh(kv);
        }
        dir_logits[d] = score * gain;
    }

    let mut probs_act = [0.0f32; 7];
    let mut probs_dir = [0.0f32; 4];
    let mut probs_item = [0.0f32; 3];
    let mut probs_sig = [0.0f32; 9];
    softmax(&y[OUT_ACT], cfg.temperature, &mut probs_act);
    softmax(&dir_logits, cfg.temperature, &mut probs_dir);
    softmax(&y[OUT_ITEM], cfg.temperature, &mut probs_item);
    let mut sig_masked = [0.0f32; 9];
    sig_masked.copy_from_slice(&y[OUT_SIG]);
    if l.words < 8 {
        for v in &mut sig_masked[1 + l.words..] {
            *v = f32::NEG_INFINITY;
        }
    }
    softmax(&sig_masked, cfg.temperature, &mut probs_sig);

    RefStepOut {
        h_new,
        probs_act,
        probs_dir,
        probs_item,
        probs_sig,
        last_mod: y[OUT_MOD].tanh(),
    }
}

#[test]
fn encode_tile_and_step_match_naive_reference() {
    for (name, cfg) in [("default", Config::default()), ("lab", lab_cfg())] {
        let l = Layout2::for_config(&cfg);
        let ol = l.obs_layout();
        let mut rng = Rng::from_seed(9001);

        // Part A: fuzz encode_tile across 20 random minds on empty & occupied tiles.
        for seed in 0..20u64 {
            let genes = random_genes(&l, &cfg.brain, &mut rng);
            let mut mind = Mind2::new(&genes, &l, &cfg.brain);
            for v in &mut mind.m_soc {
                *v = rng.f32() * 2.0 - 1.0;
            }

            let mut empty = vec![0.0f32; l.tile_ch];
            for &(s, e) in TILE_ENV_RANGES {
                for v in &mut empty[s..e.min(l.tile_ch)] {
                    *v = rng.f32() * 2.0 - 1.0;
                }
            }
            let got_e = mind.encode_tile(&empty);
            let exp_e = encode_tile_ref(&genes, &l, &mind.m_soc, &empty);
            for k in 0..TILE_K {
                assert!(
                    (got_e[k] - exp_e[k]).abs() < 1e-5,
                    "[{name}] seed {seed} empty tile k={k}: got {} vs ref {}",
                    got_e[k],
                    exp_e[k]
                );
            }

            let mut occ = vec![0.0f32; l.tile_ch];
            for v in &mut occ {
                *v = rng.f32() * 2.0 - 1.0;
            }
            occ[CH_OCCUPIED] = 1.0;
            let got_o = mind.encode_tile(&occ);
            let exp_o = encode_tile_ref(&genes, &l, &mind.m_soc, &occ);
            for k in 0..TILE_K {
                assert!(
                    (got_o[k] - exp_o[k]).abs() < 1e-5,
                    "[{name}] seed {seed} occ tile k={k}: got {} vs ref {}",
                    got_o[k],
                    exp_o[k]
                );
            }
        }

        // Part B: full step reference on tick 0 (fresh) and tick 1 (populated live state).
        let genes = random_genes(&l, &cfg.brain, &mut rng);
        let mut mind = Mind2::new(&genes, &l, &cfg.brain);
        let mut obs = vec![0.0f32; ol.len()];
        let r = l.radius as i32;
        for dy in -r..=r {
            for dx in -r..=r {
                let off = ol.tile_offset(dx, dy);
                let occ = (dx + dy).rem_euclid(3) == 0;
                if occ {
                    for c in 0..l.tile_ch {
                        obs[off + c] = rng.f32() * 0.8 - 0.4;
                    }
                    obs[off + CH_OCCUPIED] = 1.0;
                } else {
                    for &(s, e) in TILE_ENV_RANGES {
                        for c in s..e.min(l.tile_ch) {
                            obs[off + c] = rng.f32() * 0.8;
                        }
                    }
                }
            }
        }
        let s0 = ol.self_offset();
        for c in 0..SELF_LEN {
            obs[s0 + c] = rng.f32() * 0.8;
        }

        for tick in 0..2 {
            if tick == 1 {
                for v in &mut mind.live_f32[..] {
                    *v = (rng.f32() - 0.5) * 0.2;
                }
                for v in &mut mind.m_soc {
                    *v = (rng.f32() - 0.5) * 0.4;
                }
                for v in &mut mind.f_skip_say {
                    *v = (rng.f32() - 0.5) * 0.2;
                }
                mind.has_stepped = true;
                mind.last.dir = Dir::E;
            }
            let expected = ref_step(&genes, &mind, &obs, &l, &cfg.brain);
            let mut step_rng = Rng::from_seed(55 + tick);
            mind.step(&obs, &l, &cfg.brain, &mut step_rng);

            for (j, (&got, &exp)) in mind.h().iter().zip(&expected.h_new).enumerate() {
                assert!(
                    (got - exp).abs() < 1e-5,
                    "[{name}] tick {tick} h[{j}] mismatch: {got} vs {exp}"
                );
            }
            for (label, a, b) in [
                ("act", &mind.probs_act[..], &expected.probs_act[..]),
                ("dir", &mind.probs_dir[..], &expected.probs_dir[..]),
                ("item", &mind.probs_item[..], &expected.probs_item[..]),
                ("sig", &mind.probs_sig[..], &expected.probs_sig[..]),
            ] {
                for (i, (&x, &y)) in a.iter().zip(b).enumerate() {
                    assert!(
                        (x - y).abs() < 1e-5,
                        "[{name}] tick {tick} {label}[{i}] mismatch: {x} vs {y}"
                    );
                }
            }
            assert!((mind.last_mod - expected.last_mod).abs() < 1e-5);
        }
    }
}
