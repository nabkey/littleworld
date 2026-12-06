use super::*;
use tank_sim::World;
use tank_sim::observe::{CH_PLAINS, CH_STOCK, SELF_BIAS};

fn small(seed: u64) -> Config {
    let mut c = Config {
        seed,
        ..Config::default()
    };
    c.world.width = 64;
    c.world.height = 64;
    c.engine.founders = 120;
    c.engine.controller = "neural2".into();
    c
}

fn lab_cfg() -> Config {
    let mut c = Config::default();
    c.engine.controller = "neural2".into();
    c.engine.alphabet = 4;
    c.brain.plastic_skip = true;
    c.brain.relief_learning = true;
    c
}

#[test]
fn blocks_partition_the_genome_without_gaps_or_overlaps() {
    for cfg in [Config::default(), lab_cfg()] {
        let l = Layout2::for_config(&cfg);
        let mut at = 0usize;
        for blk in l.blocks() {
            assert_eq!(blk.range.start, at, "gap/overlap before {}", blk.name);
            at = blk.range.end;
        }
        assert_eq!(at, l.sigmas.start, "blocks must end right at sigmas");
        assert_eq!(l.sigmas.end, l.len());
    }
}

#[test]
fn fast_tanh_accuracy() {
    let mut max_err = 0.0f32;
    for i in -1000..=1000 {
        let x = i as f32 * 0.01;
        let approx = fast_tanh(x);
        let exact = x.tanh();
        assert!((-1.0..=1.0).contains(&approx));
        let err = (approx - exact).abs();
        if err > max_err {
            max_err = err;
        }
    }
    assert!(max_err < 0.002, "max fast_tanh error was {max_err}");
}

#[test]
fn random_founders_have_real_directional_preferences() {
    let c = Config::default();
    let l = Layout2::for_config(&c);
    let ol = l.obs_layout();
    let mut obs = vec![0.0f32; ol.len()];
    // Open plains everywhere except a prior heading (N) and rich food to the east.
    let r = l.radius as i32;
    for dy in -r..=r {
        for dx in -r..=r {
            let off = ol.tile_offset(dx, dy);
            obs[off + CH_PLAINS] = 1.0;
            if dx > 0 {
                obs[off + CH_STOCK] = 0.9;
            }
        }
    }
    obs[ol.self_offset() + SELF_BIAS] = 1.0;

    let mut entropy_sum = 0.0f32;
    let n = 64;
    for seed in 0..n {
        let mut rng = Rng::from_seed(1000 + seed);
        let genes = random_genes(&l, &c.brain, &mut rng);
        let mut m = Mind2::new(&genes, &l, &c.brain);
        m.has_stepped = true;
        m.last.dir = Dir::N;
        m.step(&obs, &l, &c.brain, &mut rng);
        let h: f32 = m
            .probs_dir
            .iter()
            .filter(|&&p| p > 1e-7)
            .map(|&p| -p * p.log2())
            .sum();
        entropy_sum += h;
    }
    let mean_h = entropy_sum / n as f32;
    assert!(
        mean_h < 1.65,
        "random founders should have real directional variation (mean entropy {mean_h:.3} bits)"
    );
}

#[test]
fn genome_is_compact() {
    let c = Config::default();
    let v2 = Layout2::for_config(&c).len();
    assert!(v2 < 8_000, "v2 ({v2}) should stay compact");
}

/// Rotating the 5×5 visual patch, feedback vectors, and directional hearing 90° clockwise
/// must rotate `probs_dir` by 90° (N→E→S→W→N) and leave Action, Item, and Signal identical.
#[test]
fn four_way_rotational_equivariance() {
    let c = lab_cfg();
    let l = Layout2::for_config(&c);
    let ol = l.obs_layout();
    let mut rng = Rng::from_seed(42);
    let genes = random_genes(&l, &c.brain, &mut rng);

    // Build an asymmetric observation: rich plains at (1, -2), an occupied tile at (0, -1),
    // attacked from N (0, -1), and kin calling word 2 from N.
    let mut obs = vec![0.0f32; ol.len()];
    let t1 = ol.tile_offset(1, -2);
    obs[t1 + CH_PLAINS] = 1.0;
    obs[t1 + CH_STOCK] = 0.9;
    let t2 = ol.tile_offset(0, -1);
    obs[t2 + CH_OCCUPIED] = 1.0;
    obs[t2 + CH_KIN] = -0.6;
    obs[t2 + CH_FACE] = 0.5;
    obs[t2 + CH_FACE + 1] = -0.5;
    obs[t2 + CH_FACE + 2] = 0.5;
    let s0 = ol.self_offset();
    obs[s0 + SELF_GRAIN] = 0.4;
    obs[s0 + SELF_FRUIT] = 0.8;
    obs[s0 + SELF_HEALTH] = 0.9;
    obs[s0 + SELF_ATTACKED] = 1.0;
    obs[s0 + SELF_ATTACK_DX] = 0.0;
    obs[s0 + SELF_ATTACK_DY] = -1.0;
    obs[s0 + SELF_BIAS] = 1.0;
    // Asymmetric terrain horizon: forest to the N, mountains to the E.
    obs[s0 + SELF_HORIZON + 1] = 0.8; // N forest
    obs[s0 + SELF_HORIZON + 4 + 2] = 0.6; // E mountain

    // Rotate obs 90° clockwise: (dx, dy) -> (-dy, dx), dir d -> (d + 1) % 4.
    let mut obs_rot = obs.clone();
    let r = l.radius as i32;
    let tc = ol.tc();
    for dy in -r..=r {
        for dx in -r..=r {
            let src = ol.tile_offset(dx, dy);
            let dst = ol.tile_offset(-dy, dx);
            obs_rot[dst..dst + tc].copy_from_slice(&obs[src..src + tc]);
        }
    }
    obs_rot[s0 + SELF_ATTACK_DX] = -obs[s0 + SELF_ATTACK_DY];
    obs_rot[s0 + SELF_ATTACK_DY] = obs[s0 + SELF_ATTACK_DX];
    for d in 0..4 {
        let nd = (d + 1) % 4;
        for k in 0..4 {
            obs_rot[s0 + SELF_HORIZON + 4 * nd + k] = obs[s0 + SELF_HORIZON + 4 * d + k];
        }
    }

    let mut m1 = Mind2::new(&genes, &l, &c.brain);
    let mut m2 = Mind2::new(&genes, &l, &c.brain);
    // Also test with an active prior heading (N rotated 90° CW -> E).
    m1.has_stepped = true;
    m1.last.dir = Dir::N;
    m2.has_stepped = true;
    m2.last.dir = Dir::E;
    m1.step(&obs, &l, &c.brain, &mut Rng::from_seed(1));
    m2.step(&obs_rot, &l, &c.brain, &mut Rng::from_seed(1));

    for i in 0..7 {
        assert!((m1.probs_act[i] - m2.probs_act[i]).abs() < 1e-5, "act {i}");
    }
    for i in 0..3 {
        assert!(
            (m1.probs_item[i] - m2.probs_item[i]).abs() < 1e-5,
            "item {i}"
        );
    }
    for i in 0..9 {
        assert!((m1.probs_sig[i] - m2.probs_sig[i]).abs() < 1e-5, "sig {i}");
    }
    #[allow(clippy::needless_range_loop)] // compares d with its rotation
    for d in 0..4 {
        let nd = (d + 1) % 4;
        assert!(
            (m1.probs_dir[d] - m2.probs_dir[nd]).abs() < 1e-5,
            "dir {d} ({}) vs rotated {nd} ({})",
            m1.probs_dir[d],
            m2.probs_dir[nd]
        );
    }
}

#[test]
fn face_memory_writes_on_attack_and_persists_across_adulthood() {
    let c = Config::default();
    let l = Layout2::for_config(&c);
    let ol = l.obs_layout();
    let mut rng = Rng::from_seed(7);
    let mut genes = random_genes(&l, &c.brain, &mut rng);
    // Strong positive modulation and social-memory learning rate.
    genes[l.b_out.start + OUT_MOD] = 4.0;
    genes[l.soc_rule.start] = 3.0;
    genes[l.b_out.start + OUT_SOC.start] = 3.0;

    let mut m = Mind2::new(&genes, &l, &c.brain);
    let mut obs = vec![0.0f32; ol.len()];
    let s0 = ol.self_offset();
    obs[s0 + SELF_DEPENDENT] = 1.0;
    obs[s0 + SELF_ATTACKED] = 1.0;
    obs[s0 + SELF_ATTACK_DX] = 1.0;
    obs[s0 + SELF_ATTACK_DY] = 0.0;
    obs[s0 + SELF_BIAS] = 1.0;
    let east = ol.tile_offset(1, 0);
    obs[east + CH_OCCUPIED] = 1.0;
    obs[east + CH_FACE..east + CH_FACE + 3].copy_from_slice(&[1.0, -1.0, 1.0]);

    for t in 0..20 {
        m.step(&obs, &l, &c.brain, &mut Rng::from_seed(t));
    }
    let soc_norm: f32 = m.m_soc.iter().map(|v| v * v).sum();
    assert!(
        soc_norm > 1e-3,
        "m_soc should learn from attack ({soc_norm})"
    );
    let saved_soc = m.m_soc;

    // End of childhood: f_rec/f_out lock in, but m_soc persists!
    obs[s0 + SELF_DEPENDENT] = 0.0;
    obs[s0 + SELF_ATTACKED] = 0.0;
    m.step(&obs, &l, &c.brain, &mut Rng::from_seed(99));
    assert!(m.locked_in);
    assert_eq!(m.m_soc, saved_soc, "m_soc must persist across adulthood");
}

#[test]
fn relief_learning_ignores_full_stomach_eating_and_learns_when_hungry() {
    let c = lab_cfg();
    let l = Layout2::for_config(&c);
    let ol = l.obs_layout();
    let s0 = ol.self_offset();
    let mut rng = Rng::from_seed(11);
    let genes = random_genes(&l, &c.brain, &mut rng);

    // Part 1: Eating while comfortable (grain=0.6, fruit=0.6) must NOT corrupt relief_base
    // or push f_skip_say!
    let mut m = Mind2::new(&genes, &l, &c.brain);
    let mut obs = vec![0.0f32; ol.len()];
    obs[s0 + SELF_GRAIN] = 0.6;
    obs[s0 + SELF_FRUIT] = 0.6;
    obs[s0 + SELF_HEALTH] = 1.0;
    obs[s0 + SELF_BIAS] = 1.0;
    let base_init = m.relief_base;
    for t in 0..200 {
        let ch = m.step(&obs, &l, &c.brain, &mut Rng::from_seed(t));
        obs[s0 + SELF_LAST_OK] = (ch.action == Action::Eat) as u8 as f32;
    }
    assert_eq!(
        m.relief_base, base_init,
        "full-stomach eating must not shift relief_base"
    );
    assert!(
        m.f_skip_say.iter().all(|&v| v == 0.0),
        "full-stomach eating must not update f_skip_say"
    );

    // Part 2: Hungry below comfort (grain=0.05, fruit=0.6) -> eating grain relieves hunger
    // and trains f_skip_say (grain-shortfall -> spoken word).
    let mut m2 = Mind2::new(&genes, &l, &c.brain);
    let mut obs2 = vec![0.0f32; ol.len()];
    obs2[s0 + SELF_HEALTH] = 1.0;
    obs2[s0 + SELF_BIAS] = 1.0;
    let mut r2 = Rng::from_seed(2);
    for t in 0..2000 {
        if t % 3 == 0 {
            obs2[s0 + SELF_GRAIN] = 0.05;
            obs2[s0 + SELF_FRUIT] = 0.6;
        }
        let ch = m2.step(&obs2, &l, &c.brain, &mut r2);
        obs2[s0 + SELF_LAST_OK] = 0.0;
        if ch.action == Action::Eat {
            obs2[s0 + SELF_LAST_OK] = 1.0;
            match ch.item {
                Item::Grain => obs2[s0 + SELF_GRAIN] = 0.25,
                Item::Fruit => obs2[s0 + SELF_FRUIT] = 0.7,
                Item::Ore => obs2[s0 + SELF_LAST_OK] = 0.0,
            }
        }
    }
    let norm: f32 = m2.f_skip_say[..SAY_OUT].iter().map(|v| v * v).sum();
    assert!(
        norm > 1e-3,
        "hungry grain relief should train grain f_skip_say ({norm})"
    );
}

#[test]
fn crossover_covers_skip_rule_and_keeps_neurons_whole() {
    let c = lab_cfg();
    let l = Layout2::for_config(&c);
    let mut rng = Rng::from_seed(3);
    let a = random_genes(&l, &c.brain, &mut rng);
    let b = random_genes(&l, &c.brain, &mut rng);

    // Verify skip_rule can be inherited from b.
    let mut saw_b_skip_rule = false;
    for s in 0..32 {
        let child = crossover(&a, &b, &l, &mut Rng::from_seed(100 + s));
        if child[l.skip_rule.clone()] == b[l.skip_rule.clone()] {
            saw_b_skip_rule = true;
        }
        // Verify every hidden neuron stayed whole.
        let hn = l.hidden;
        for j in 0..hn {
            let row_a = &a[l.w_rec.start + j * hn..l.w_rec.start + (j + 1) * hn];
            let row_b = &b[l.w_rec.start + j * hn..l.w_rec.start + (j + 1) * hn];
            let row_c = &child[l.w_rec.start + j * hn..l.w_rec.start + (j + 1) * hn];
            assert!(row_c == row_a || row_c == row_b);
        }
    }
    assert!(saw_b_skip_rule, "skip_rule must participate in crossover");
}

fn hashes(threads: usize) -> Vec<u64> {
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(threads)
        .build()
        .unwrap();
    pool.install(|| {
        let cfg = small(3);
        let mut ctrl = Neural2Controller::new(&cfg);
        let mut w = World::new(cfg, &mut ctrl).unwrap();
        (0..300)
            .map(|_| {
                w.step(&mut ctrl);
                w.state_hash()
            })
            .collect()
    })
}

#[test]
fn neural2_is_deterministic_across_threads_and_checkpoints() {
    assert_eq!(hashes(1), hashes(8));

    let cfg = small(5);
    let mut ctrl = Neural2Controller::new(&cfg);
    let mut w = World::new(cfg.clone(), &mut ctrl).unwrap();
    for _ in 0..40 {
        w.step(&mut ctrl);
    }
    let bytes = ctrl.save_state();
    let mut back = Neural2Controller::new(&cfg);
    back.load_state(&bytes, &w.bodies.living_minds()).unwrap();
    let mut w2 = w.clone();
    for _ in 0..40 {
        w.step(&mut ctrl);
        w2.step(&mut back);
    }
    assert_eq!(w.state_hash(), w2.state_hash());
}

#[test]
#[ignore]
#[allow(
    clippy::disallowed_methods,
    reason = "timing benchmark; clocks never feed sim state"
)]
fn bench_neural2_2000() {
    use std::time::{Duration, Instant};
    struct Timed<'a> {
        inner: &'a mut Neural2Controller,
        think: Duration,
    }
    impl Controller for Timed<'_> {
        fn name(&self) -> &'static str {
            "timed2"
        }
        fn think(&mut self, input: &ThinkInput, out: &mut [Choice]) {
            let t = Instant::now();
            self.inner.think(input, out);
            self.think += t.elapsed();
        }
        fn random_mind(&self, rng: &mut Rng) -> Vec<f32> {
            self.inner.random_mind(rng)
        }
        fn breed(&self, a: &[f32], b: Option<&[f32]>, rng: &mut Rng) -> Vec<f32> {
            self.inner.breed(a, b, rng)
        }
        fn on_spawn(&mut self, s: Slot, m: &[f32]) {
            self.inner.on_spawn(s, m);
        }
        fn on_despawn(&mut self, s: Slot) {
            self.inner.on_despawn(s);
        }
    }
    let mut cfg = Config::default();
    cfg.engine.founders = 2000;
    cfg.engine.population_floor = 2000;
    cfg.engine.controller = "neural2".into();
    let mut nc = Neural2Controller::new(&cfg);
    let mut w = World::new(cfg, &mut nc).unwrap();
    let mut t = Timed {
        inner: &mut nc,
        think: Duration::ZERO,
    };
    for _ in 0..200 {
        w.step(&mut t);
    }
    t.think = Duration::ZERO;
    let start = Instant::now();
    let n = 500;
    let mut pop = 0;
    for _ in 0..n {
        w.step(&mut t);
        pop += w.population();
    }
    let total = start.elapsed();
    eprintln!(
        "neural2 per tick: total {:.3} ms, think {:.3} ms, mean pop {}",
        total.as_secs_f64() * 1e3 / n as f64,
        t.think.as_secs_f64() * 1e3 / n as f64,
        pop / n
    );
}
