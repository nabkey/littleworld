//! The forward pass: encoding tiles, thinking, acting and learning within a life.

use super::*;

impl Mind2 {
    /// Extract normalized 4D identity key `[face(3), kin(1)]` from a tile slice.
    #[inline]
    pub(super) fn identity_key(tile: &[f32]) -> [f32; SOC_KEY] {
        let raw = [
            tile[CH_FACE],
            tile[CH_FACE + 1],
            tile[CH_FACE + 2],
            tile[CH_KIN],
        ];
        let norm2 = raw[0] * raw[0] + raw[1] * raw[1] + raw[2] * raw[2] + raw[3] * raw[3];
        if norm2 > 1e-6 {
            let inv = 1.0 / norm2.sqrt();
            [raw[0] * inv, raw[1] * inv, raw[2] * inv, raw[3] * inv]
        } else {
            [0.0; SOC_KEY]
        }
    }

    /// Encode one tile through the shared channel-major encoder `W_tile_t` (branchless
    /// 8-wide SIMD FMA over terrain channels, with `M_soc` lookup when occupied).
    #[inline(always)]
    pub(super) fn encode_tile(&self, tile: &[f32]) -> [f32; TILE_K] {
        let mut out = self.fixed.b_tile;
        let w = &self.fixed.w_f32[..];
        let tc = tile.len();
        debug_assert_eq!(tc, TILE_CHANNELS, "unexpected tile channel count {tc}");
        // Environment channels (terrain, stock/cache/bounty, landscape fields): always read on
        // ALL tiles (empty and occupied). First range is dense/branchless; sparse fields skip 0.0.
        for &(start, end) in TILE_ENV_RANGES {
            let end = end.min(tc);
            if start == 0 {
                for c in start..end {
                    let x = tile[c];
                    let row = &w[c * TILE_K..(c + 1) * TILE_K];
                    for k in 0..TILE_K {
                        out[k] += row[k] * x;
                    }
                }
            } else {
                for c in start..end {
                    let x = tile[c];
                    if x != 0.0 {
                        let row = &w[c * TILE_K..(c + 1) * TILE_K];
                        for k in 0..TILE_K {
                            out[k] += row[k] * x;
                        }
                    }
                }
            }
        }
        if tile[CH_OCCUPIED] > 0.5 {
            // Occupant-only channels (defined in tank_sim::observe::TILE_OCC_RANGES).
            for &(start, end) in TILE_OCC_RANGES {
                for c in start..end.min(tc) {
                    let x = tile[c];
                    let row = &w[c * TILE_K..(c + 1) * TILE_K];
                    for k in 0..TILE_K {
                        out[k] += row[k] * x;
                    }
                }
            }
            let key = Self::identity_key(tile);
            for v in 0..SOC_VAL {
                let mrow = &self.m_soc[v * SOC_KEY..(v + 1) * SOC_KEY];
                let sv = fast_tanh(
                    mrow[0] * key[0] + mrow[1] * key[1] + mrow[2] * key[2] + mrow[3] * key[3],
                );
                let row = &w[(tc + v) * TILE_K..(tc + v + 1) * TILE_K];
                for k in 0..TILE_K {
                    out[k] += row[k] * sv;
                }
            }
        } else {
            #[cfg(debug_assertions)]
            for &(start, end) in TILE_OCC_RANGES {
                for c in start..end.min(tc) {
                    debug_assert_eq!(
                        tile[c], 0.0,
                        "encode_tile skipped non-zero occupant channel {c} ({}) with CH_OCCUPIED={}",
                        tile[c], tile[CH_OCCUPIED]
                    );
                }
            }
        }
        for o in &mut out {
            *o = fast_tanh(*o);
        }
        out
    }

    /// Think once: encode patch equivariantly, step gated RNN, score directions,
    /// sample 4 heads, and apply unified 3-factor plasticity.
    pub fn step(&mut self, obs: &[f32], l: &Layout2, cfg: &BrainConfig, rng: &mut Rng) -> Choice {
        match l.hidden {
            32 => self.step_n(32, obs, l, cfg, rng),
            16 => self.step_n(16, obs, l, cfg, rng),
            64 => self.step_n(64, obs, l, cfg, rng),
            hn => self.step_n(hn, obs, l, cfg, rng),
        }
    }

    #[inline(always)]
    pub(super) fn step_n(
        &mut self,
        hn: usize,
        obs: &[f32],
        l: &Layout2,
        cfg: &BrainConfig,
        rng: &mut Rng,
    ) -> Choice {
        let ol = l.obs_layout();
        debug_assert_eq!(obs.len(), ol.len());
        let s0 = ol.self_offset();
        let child = obs[s0 + SELF_DEPENDENT] > 0.5;
        if child {
            self.was_child = true;
        } else if self.was_child && !self.locked_in {
            self.lock_in(cfg);
        }
        let boost = if child { cfg.child_learning_boost } else { 1.0 };
        // An optional record of this think's intermediate values.
        let mut trace = self.trace.take();
        if let Some(tr) = trace.as_deref_mut() {
            *tr = Trace2::default();
        }

        // 1. Shared per-tile encoding + 4-way equivariant spatial pooling.
        let r = l.radius as i32;
        let tc = l.tile_ch;

        let mut center = [0.0f32; TILE_K];
        let mut adj = [[0.0f32; TILE_K]; 4];
        let mut cone = [[0.0f32; TILE_K]; 4];

        if l.radius == 2 {
            // Fast path for the standard 5×5 patch: linear walk with precomputed PATCH5 table.
            debug_assert_eq!(ol.tiles(), PATCH5.len());
            for (t, &(role, mask)) in PATCH5.iter().enumerate() {
                let off = t * tc;
                let feat = self.encode_tile(&obs[off..off + tc]);
                if let Some(tr) = trace.as_deref_mut() {
                    tr.tile_features.push(feat);
                }
                match role {
                    0 => center = feat,
                    1 => adj[0] = feat,
                    2 => adj[1] = feat,
                    3 => adj[2] = feat,
                    4 => adj[3] = feat,
                    _ => {
                        if mask & 1 != 0 {
                            for k in 0..TILE_K {
                                cone[0][k] += feat[k];
                            }
                        }
                        if mask & 2 != 0 {
                            for k in 0..TILE_K {
                                cone[1][k] += feat[k];
                            }
                        }
                        if mask & 4 != 0 {
                            for k in 0..TILE_K {
                                cone[2][k] += feat[k];
                            }
                        }
                        if mask & 8 != 0 {
                            for k in 0..TILE_K {
                                cone[3][k] += feat[k];
                            }
                        }
                    }
                }
            }
            for c in &mut cone {
                for v in c.iter_mut() {
                    *v *= INV_CONE_R2;
                }
            }
        } else {
            let mut cone_n = [0.0f32; 4];
            for dy in -r..=r {
                for dx in -r..=r {
                    let off = ol.tile_offset(dx, dy);
                    let feat = self.encode_tile(&obs[off..off + tc]);
                    if let Some(tr) = trace.as_deref_mut() {
                        tr.tile_features.push(feat);
                    }
                    match (dx, dy) {
                        (0, 0) => center = feat,
                        (0, -1) => adj[Dir::N as usize] = feat,
                        (1, 0) => adj[Dir::E as usize] = feat,
                        (0, 1) => adj[Dir::S as usize] = feat,
                        (-1, 0) => adj[Dir::W as usize] = feat,
                        _ => {
                            if dy < 0 && -dy >= dx.abs() {
                                for k in 0..TILE_K {
                                    cone[0][k] += feat[k];
                                }
                                cone_n[0] += 1.0;
                            }
                            if dx > 0 && dx >= dy.abs() {
                                for k in 0..TILE_K {
                                    cone[1][k] += feat[k];
                                }
                                cone_n[1] += 1.0;
                            }
                            if dy > 0 && dy >= dx.abs() {
                                for k in 0..TILE_K {
                                    cone[2][k] += feat[k];
                                }
                                cone_n[2] += 1.0;
                            }
                            if dx < 0 && -dx >= dy.abs() {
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
                    let inv = 1.0 / cone_n[d];
                    for c in cone[d].iter_mut() {
                        *c *= inv;
                    }
                }
            }
        }

        // 2. Build rotation-invariant trunk input (87 floats).
        let mut trunk_in = [0.0f32; 4 * TILE_K + SELF_LEN];
        let tin = l.trunk_in();
        // center, adj_mean, adj_max, cone_mean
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
        let self_dst = 4 * TILE_K;
        trunk_in[self_dst..self_dst + SELF_LEN].copy_from_slice(&obs[s0..s0 + SELF_LEN]);
        // Strip raw world-axis (dx, dy) vectors and directional horizon from the
        // rotation-invariant trunk; directional alignment and per-direction horizon enter
        // the equivariant directional scorer instead.
        trunk_in[self_dst + SELF_GIFT_DX] = 0.0;
        trunk_in[self_dst + SELF_GIFT_DY] = 0.0;
        trunk_in[self_dst + SELF_ATTACK_DX] = 0.0;
        trunk_in[self_dst + SELF_ATTACK_DY] = 0.0;
        trunk_in[self_dst + SELF_HEAR_DX] = 0.0;
        trunk_in[self_dst + SELF_HEAR_DY] = 0.0;
        trunk_in[self_dst + SELF_LAST_DIR_DX] = 0.0;
        trunk_in[self_dst + SELF_LAST_DIR_DY] = 0.0;
        // Replace directional 16-float horizon in trunk with 4-way rotation-invariant mean.
        let hor = &obs[s0 + SELF_HORIZON..s0 + SELF_HORIZON + HORIZON_LEN];
        for t in 0..4 {
            trunk_in[self_dst + SELF_HORIZON + t] =
                0.25 * (hor[t] + hor[4 + t] + hor[8 + t] + hor[12 + t]);
        }
        trunk_in[self_dst + SELF_HORIZON + 4..self_dst + SELF_HORIZON + HORIZON_LEN].fill(0.0);

        // 3. Gated recurrent core (stack scratch for H <= 64: zero heap allocs per tick).
        const STACK_H: usize = 64;
        let (mut buf0, mut buf1, mut buf2, mut buf3, mut buf4, mut buf5) = (
            [0.0f32; STACK_H],
            [0.0f32; STACK_H],
            [0.0f32; STACK_H],
            [0.0f32; STACK_H],
            [0.0f32; STACK_H],
            [0.0f32; STACK_H],
        );
        let mut heap;
        let [pre, gate_acc, h_new, eta_m, rk1, rk2]: [&mut [f32]; 6] = if hn <= STACK_H {
            [
                &mut buf0[..hn],
                &mut buf1[..hn],
                &mut buf2[..hn],
                &mut buf3[..hn],
                &mut buf4[..hn],
                &mut buf5[..hn],
            ]
        } else {
            heap = vec![0.0f32; 6 * hn];
            let (a, r) = heap.split_at_mut(hn);
            let (b, r) = r.split_at_mut(hn);
            let (c, r) = r.split_at_mut(hn);
            let (d, r) = r.split_at_mut(hn);
            let (e, f) = r.split_at_mut(hn);
            [a, b, c, d, e, f]
        };
        let f_sl = &self.fixed.w_f32[..];
        let b_sl = &self.fixed.w_bf16[..];
        pre.copy_from_slice(&f_sl[self.fixed.off_b_h..self.fixed.off_b_h + hn]);
        let w_in = &b_sl[..tin * hn];
        // Dense visual summary (0..32): branchless bf16 FMA.
        for i in 0..4 * TILE_K {
            let x = trunk_in[i];
            let row = &w_in[i * hn..(i + 1) * hn];
            for (p, &w) in pre.iter_mut().zip(row) {
                *p += x * from_bf16(w);
            }
        }
        // Self & hearing summary (32..tin): skip zeros (feedback/hearing are mostly zero).
        for i in 4 * TILE_K..tin {
            let x = trunk_in[i];
            if x != 0.0 {
                let row = &w_in[i * hn..(i + 1) * hn];
                for (p, &w) in pre.iter_mut().zip(row) {
                    *p += x * from_bf16(w);
                }
            }
        }
        // Fused recurrent + gate pass over h_old (reads h_old once).
        let h_old = &self.live_f32[self.off_h..self.off_h + hn];
        let w_rec_t = &b_sl[self.fixed.off_rec..self.fixed.off_rec + hn * hn];
        let w_gate_t = &b_sl[self.fixed.off_gate..self.fixed.off_gate + hn * hn];
        let f_rec = &self.live_f32[..hn * hn];
        gate_acc.copy_from_slice(&f_sl[self.fixed.off_b_gate..self.fixed.off_b_gate + hn]);
        for i in 0..hn {
            let hi = h_old[i];
            let w = &w_rec_t[i * hn..(i + 1) * hn];
            let f = &f_rec[i * hn..(i + 1) * hn];
            for ((p, &wv), &fv) in pre.iter_mut().zip(w).zip(f) {
                *p += (from_bf16(wv) + fv) * hi;
            }
            let gw = &w_gate_t[i * hn..(i + 1) * hn];
            for (g, &w) in gate_acc.iter_mut().zip(gw) {
                *g += from_bf16(w) * hi;
            }
        }
        let gate_in = &f_sl[self.fixed.off_gate_in..self.fixed.off_gate_in + hn];
        for j in 0..hn {
            let z = sigmoid(gate_acc[j] + gate_in[j] * pre[j]);
            h_new[j] = h_old[j] + z * (fast_tanh(pre[j]) - h_old[j]);
            gate_acc[j] = z;
        }
        if let Some(tr) = trace.as_deref_mut() {
            tr.centre = center;
            tr.adjacent = adj;
            tr.cones = cone;
            tr.summary = trunk_in[..tin].to_vec();
            tr.gate = gate_acc.to_vec();
            tr.h_before = h_old.to_vec();
            tr.h = h_new.to_vec();
        }

        // 4. Trunk outputs (Action, Item, Signal, MOD, SOC_WRITE).
        let mut y = self.fixed.b_out;
        let w_out_t = &b_sl[self.fixed.off_out..self.fixed.off_out + hn * TRUNK_OUT];
        let f_out = &self.live_f32[self.off_f_out..self.off_f_out + hn * TRUNK_OUT];
        for i in 0..hn {
            let hi = h_new[i];
            let w = &w_out_t[i * TRUNK_OUT..(i + 1) * TRUNK_OUT];
            let f = &f_out[i * TRUNK_OUT..(i + 1) * TRUNK_OUT];
            for ((yv, &wv), &fv) in y.iter_mut().zip(w).zip(f) {
                *yv += (from_bf16(wv) + fv) * hi;
            }
        }

        // 5. First-class reflex skip (need → signal).
        let short_g = ((l.comfort_share - obs[s0 + SELF_GRAIN]) / l.comfort_share).clamp(0.0, 1.0);
        let short_f = ((l.comfort_share - obs[s0 + SELF_FRUIT]) / l.comfort_share).clamp(0.0, 1.0);
        let hurt = (1.0 - obs[s0 + SELF_HEALTH]).clamp(0.0, 1.0);
        let need_in = [short_g, short_f, hurt];
        let before_skip = y;
        for (i, &x) in need_in.iter().enumerate() {
            if x != 0.0 {
                for j in 0..SAY_OUT {
                    let k = i * SAY_OUT + j;
                    y[OUT_SIG.start + j] += x * (self.fixed.skip_say[k] + self.f_skip_say[k]);
                }
            }
        }
        if let Some(tr) = trace.as_deref_mut() {
            tr.out = y;
            tr.need = need_in;
            for j in 0..SAY_OUT {
                tr.need_speech[j] = y[OUT_SIG.start + j] - before_skip[OUT_SIG.start + j];
            }
        }

        // 6. 4-Way Equivariant Directional Scorer (8-wide SIMD query/key + fast_tanh).
        let din = l.dir_in();
        let mut q = self.fixed.b_dir_q;
        let w_dq = &f_sl[self.fixed.off_dir_q..self.fixed.off_dir_q + hn * DIR_K];
        for i in 0..hn {
            let hi = h_new[i];
            let row = &w_dq[i * DIR_K..(i + 1) * DIR_K];
            for k in 0..DIR_K {
                q[k] += row[k] * hi;
            }
        }
        for qv in &mut q {
            *qv = fast_tanh(*qv);
        }
        let gdx = obs[s0 + SELF_GIFT_DX];
        let gdy = obs[s0 + SELF_GIFT_DY];
        let adx = obs[s0 + SELF_ATTACK_DX];
        let ady = obs[s0 + SELF_ATTACK_DY];

        let mut dir_feats = [[0.0f32; 2 * TILE_K + 8]; 4];
        let mut dir_logits = [0.0f32; 4];
        let w_dk = &f_sl[self.fixed.off_dir_k..self.fixed.off_dir_k + din * DIR_K];
        let w_dd = &f_sl[self.fixed.off_dir_direct..self.fixed.off_dir_direct + din];
        let f_dd = &self.live_f32[self.off_f_dir..self.off_f_dir + din];
        let gain = self.fixed.dir_gain;
        let opp_last = self.last.dir.opposite();
        let hor = &obs[s0 + SELF_HORIZON..s0 + SELF_HORIZON + HORIZON_LEN];
        for (d, dir) in Dir::ALL.iter().enumerate() {
            let (ddx, ddy) = dir.delta();
            let f = &mut dir_feats[d];
            f[0..TILE_K].copy_from_slice(&adj[d]);
            f[TILE_K..2 * TILE_K].copy_from_slice(&cone[d]);
            f[2 * TILE_K] = (gdx * ddx as f32 + gdy * ddy as f32).max(0.0);
            f[2 * TILE_K + 1] = (adx * ddx as f32 + ady * ddy as f32).max(0.0);
            // Equivariant heading inputs: straight ahead (same as last dir) and U-turn (opposite).
            f[2 * TILE_K + 2] = (self.has_stepped && *dir == self.last.dir) as u8 as f32;
            f[2 * TILE_K + 3] = (self.has_stepped && *dir == opp_last) as u8 as f32;
            // Coarse terrain horizon for direction d (plains, forest, mountain, water).
            f[2 * TILE_K + 4..2 * TILE_K + 8].copy_from_slice(&hor[4 * d..4 * d + 4]);
            let mut score = 0.0f32;
            let mut kv = self.fixed.b_dir_k;
            for i in 0..din {
                let fi = f[i];
                score += (w_dd[i] + f_dd[i]) * fi;
                let row = &w_dk[i * DIR_K..(i + 1) * DIR_K];
                for k in 0..DIR_K {
                    kv[k] += row[k] * fi;
                }
            }
            for k in 0..DIR_K {
                kv[k] = fast_tanh(kv[k]);
                score += q[k] * kv[k];
            }
            dir_logits[d] = score * gain;
            if let Some(tr) = trace.as_deref_mut() {
                tr.dir_keys[d] = kv;
            }
        }

        // 7. Sample all 4 heads.
        softmax(&y[OUT_ACT], cfg.temperature, &mut self.probs_act);
        softmax(&dir_logits, cfg.temperature, &mut self.probs_dir);
        softmax(&y[OUT_ITEM], cfg.temperature, &mut self.probs_item);

        let mut sig_masked = [0.0f32; 9];
        sig_masked.copy_from_slice(&y[OUT_SIG]);
        if l.words < 8 {
            for v in &mut sig_masked[1 + l.words..] {
                *v = f32::NEG_INFINITY;
            }
        }
        softmax(&sig_masked, cfg.temperature, &mut self.probs_sig);

        if let Some(tr) = trace.as_deref_mut() {
            tr.dir_feats = dir_feats;
            tr.dir_query = q;
            tr.dir_scores = dir_logits;
            tr.probs_act = self.probs_act;
            tr.probs_dir = self.probs_dir;
            tr.probs_item = self.probs_item;
            tr.probs_say = self.probs_sig;
        }
        self.trace = trace;

        let p_act = sample(&self.probs_act, rng);
        let p_dir = sample(&self.probs_dir, rng);
        let p_item = sample(&self.probs_item, rng);
        let p_sig = sample(&self.probs_sig, rng);

        let choice = Choice {
            action: Action::from_index(p_act),
            dir: Dir::from_index(p_dir),
            item: Item::from_index(p_item),
            signal: p_sig as u8,
        };
        let prev_action = self.last.action;
        let prev_dir = self.last.dir;
        self.last = choice;
        self.has_stepped = true;

        // 8. Unified 3-Factor Plasticity (credits traces from BEFORE this tick's choice!).
        let m = y[OUT_MOD].tanh();
        self.last_mod = m;
        let bound = cfg.fast_bound;

        // 8a. Recurrent trace-gated Hebbian plasticity (hoisted per-j factors -> AVX2 FMA).
        let rr = self.fixed.rec_rule;
        let mb = m * boost;
        let eta_rec = &self.fixed.w_f32[self.fixed.off_eta_rec..self.fixed.off_eta_rec + hn];
        for j in 0..hn {
            let post_j = h_new[j];
            eta_m[j] = eta_rec[j] * mb;
            rk1[j] = rr.a * post_j + rr.b;
            rk2[j] = rr.c * post_j + rr.d;
        }
        let (f_rec_part, rest_live) = self.live_f32.split_at_mut(self.off_f_out);
        let (f_out_part, rest_live2) = rest_live.split_at_mut(self.off_h - self.off_f_out);
        let (h_part, tail_live) = rest_live2.split_at_mut(self.off_f_dir - self.off_h);
        let h_slice = &mut h_part[..hn];
        let (e_rec_part, e_out_part) = self.traces_bf16.split_at_mut(self.off_e_out);

        let f_rec = &mut f_rec_part[..hn * hn];
        let e_rec = &mut e_rec_part[..hn * hn];
        for i in 0..hn {
            let pre_i = h_slice[i];
            let frow = &mut f_rec[i * hn..(i + 1) * hn];
            let erow = &mut e_rec[i * hn..(i + 1) * hn];
            for j in 0..hn {
                let e = from_bf16(erow[j]);
                frow[j] = clamp(rr.keep * frow[j] + eta_m[j] * e, bound);
                erow[j] = to_bf16(rr.lam * e + rk1[j] * pre_i + rk2[j]);
            }
        }

        // 8b. Output policy-gradient eligibility traces (head-gated for Item; 24 = 3×8 SIMD).
        let or = self.fixed.out_rule;
        let item_active = matches!(choice.action, Action::Eat | Action::Give);
        let mut surprise_out = [0.0f32; TRUNK_OUT];
        for j in 0..7 {
            surprise_out[OUT_ACT.start + j] = (p_act == j) as u8 as f32 - self.probs_act[j];
        }
        if item_active {
            for j in 0..3 {
                surprise_out[OUT_ITEM.start + j] = (p_item == j) as u8 as f32 - self.probs_item[j];
            }
        }
        let sig_lim = if l.words < 8 { 1 + l.words } else { 9 };
        for j in 0..sig_lim {
            surprise_out[OUT_SIG.start + j] = (p_sig == j) as u8 as f32 - self.probs_sig[j];
        }
        let mut eta_out_m = [0.0f32; TRUNK_OUT];
        for j in 0..TRUNK_OUT {
            eta_out_m[j] = self.fixed.eta_out[j] * mb;
        }
        let f_out = &mut f_out_part[..hn * TRUNK_OUT];
        let e_out = &mut e_out_part[..hn * TRUNK_OUT];
        for i in 0..hn {
            let hi = h_new[i];
            let frow = &mut f_out[i * TRUNK_OUT..(i + 1) * TRUNK_OUT];
            let erow = &mut e_out[i * TRUNK_OUT..(i + 1) * TRUNK_OUT];
            for j in 0..TRUNK_OUT {
                let e = from_bf16(erow[j]);
                frow[j] = clamp(or.keep * frow[j] + eta_out_m[j] * e, bound);
                erow[j] = to_bf16(or.lam * e + hi * surprise_out[j]);
            }
        }

        // Commit h_new now that h_old is no longer needed.
        h_slice.copy_from_slice(h_new);

        // 8c. Equivariant directional direct-weight trace (head-gated to directional actions!).
        let dr = self.fixed.dir_rule;
        let dir_active = matches!(
            choice.action,
            Action::Move | Action::Gather | Action::Give | Action::Attack
        );
        let dir_step = dr.eta * mb;
        let (f_dir, tail_rest) = tail_live.split_at_mut(din);
        let e_dir = &mut tail_rest[..din];
        for i in 0..din {
            f_dir[i] = clamp(dr.keep * f_dir[i] + dir_step * e_dir[i], bound);
            let mut grad = 0.0f32;
            if dir_active {
                for d in 0..4 {
                    let s = (p_dir == d) as u8 as f32 - self.probs_dir[d];
                    grad += s * dir_feats[d][i];
                }
            }
            e_dir[i] = dr.lam * e_dir[i] + grad;
        }

        // 8d. Social face-memory write (`M_soc`) on contact / gift / attack.
        let contact: Option<(i32, i32)> = if obs[s0 + SELF_ATTACKED] > 0.5 {
            Some((adx.round() as i32, ady.round() as i32))
        } else if obs[s0 + SELF_GIFT] > 0.5 {
            Some((gdx.round() as i32, gdy.round() as i32))
        } else if matches!(prev_action, Action::Give | Action::Attack)
            && obs[s0 + SELF_LAST_OK] > 0.5
        {
            Some(prev_dir.delta())
        } else {
            None
        };
        if let Some((cdx, cdy)) = contact
            && cdx.abs() <= r
            && cdy.abs() <= r
        {
            let off = ol.tile_offset(cdx, cdy);
            let tile = &obs[off..off + tc];
            // semantic-guard: contact may have moved away or died since last tick.
            if tile[CH_OCCUPIED] > 0.5 {
                let key = Self::identity_key(tile);
                let mut u = [0.0f32; SOC_VAL];
                for v in 0..SOC_VAL {
                    u[v] = fast_tanh(y[OUT_SOC.start + v]);
                }
                let step = self.fixed.soc_eta * mb;
                for v in 0..SOC_VAL {
                    let row = &mut self.m_soc[v * SOC_KEY..(v + 1) * SOC_KEY];
                    for c in 0..SOC_KEY {
                        row[c] = clamp(self.fixed.soc_keep * row[c] + step * u[v] * key[c], bound);
                    }
                }
            }
        }

        // 8e. Reflex skip plasticity (mood-driven, or fixed relief learning on hunger).
        if cfg.plastic_skip {
            let hunger = short_g * short_g + short_f * short_f;
            let relief = (self.hunger_prev - hunger).max(0.0);
            let was_hungry = self.hunger_prev > 0.0;
            self.hunger_prev = hunger;

            let ate = prev_action == Action::Eat && obs[s0 + SELF_LAST_OK] > 0.5;
            // Only treat solo Eat as a relief meal when actually hungry
            // below comfort, so eating between 30-100 to breed never unlearns food words.
            let meal = cfg.relief_learning && ((ate && was_hungry) || obs[s0 + SELF_GIFT] > 0.0);
            let mut relief_step = 0.0f32;
            if meal {
                let adv = relief - self.relief_base;
                self.relief_base += cfg.relief_baseline_rate * adv;
                relief_step =
                    cfg.relief_eta * (0.25 + 0.75 * sigmoid(self.fixed.skip_eta_gene)) * adv;
            }
            let mood_eta = self.fixed.skip_eta_gene.tanh() * cfg.max_eta * mb;
            let keep = self.fixed.skip_keep;
            let lam = cfg.trace_lambda;

            // Need → Signal (grain & fruit use relief when enabled; health uses mood).
            for (i, &x) in need_in.iter().enumerate() {
                let use_relief = cfg.relief_learning && i < 2;
                for j in 0..SAY_OUT {
                    let k = i * SAY_OUT + j;
                    let surp = (p_sig == j) as u8 as f32 - self.probs_sig[j];
                    if use_relief {
                        if meal {
                            self.f_skip_say[k] = clamp(
                                cfg.relief_keep * self.f_skip_say[k]
                                    + relief_step * self.e_skip_say[k],
                                cfg.relief_bound,
                            );
                        }
                        self.e_skip_say[k] = cfg.relief_lambda * self.e_skip_say[k] + x * surp;
                    } else {
                        self.f_skip_say[k] = clamp(
                            keep * self.f_skip_say[k] + mood_eta * self.e_skip_say[k],
                            bound,
                        );
                        self.e_skip_say[k] = lam * self.e_skip_say[k] + x * surp;
                    }
                }
            }
        }

        choice
    }
}
