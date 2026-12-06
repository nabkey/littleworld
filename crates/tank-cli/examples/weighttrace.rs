//! Trace what evolution does to a run's minds, checkpoint by checkpoint, as JSON for the
//! weights animation. Only quantities that mean the same thing in every mind are traced
//! (hidden units and encoder features have no fixed order, so their raw weights can't be
//! averaged across minds):
//! - eye: for each tile channel, how strongly minds read it, relative to random founders;
//! - neural2: its named direction inputs (keep going, turn back, gift side, ...) and
//!   reflex tests (hand-made situations fed straight to the mind);
//! - neural: its compass habit (spread of its four direction biases);
//! - population and the Age of Plenty's level.
//!
//! weighttrace --run DIR [--sample N] > trace.json

use tank_brain::v2::{Layout2, Mind2, TILE_K};
use tank_sim::observe::*;
use tank_sim::rng::Rng;
use tank_sim::{Action, Config, Dir, Item, World};

const CHANNELS: [&str; 25] = [
    "deep water",
    "plains",
    "forest",
    "mountain",
    "wet",
    "growing food",
    "cached grain",
    "cached fruit",
    "cached ore",
    "bounty",
    "someone there",
    "kinship",
    "their health",
    "a child",
    "facing me",
    "their action 1",
    "their action 2",
    "their action 3",
    "face 1",
    "face 2",
    "face 3",
    "courting",
    "their word 1",
    "their word 2",
    "their word 3",
];

fn rms(v: impl Iterator<Item = f32>) -> f32 {
    let (s, n) = v.fold((0.0f64, 0usize), |(s, n), x| {
        (s + (x as f64).powi(2), n + 1)
    });
    if n == 0 {
        0.0
    } else {
        (s / n as f64).sqrt() as f32
    }
}

/// Per tile channel (plus face memory): RMS weight reading that channel.
fn eye(cfg: &Config, genes: &[f32]) -> Vec<f32> {
    let l = Layout2::for_config(cfg);
    let tin = l.tile_in();
    let w = &genes[l.w_tile.clone()];
    let mut out: Vec<f32> = (0..l.tile_ch)
        .map(|c| rms((0..TILE_K).map(|k| w[k * tin + c])))
        .collect();
    out.push(rms(
        (l.tile_ch..tin).flat_map(|c| (0..TILE_K).map(move |k| w[k * tin + c]))
    ));
    out
}

struct Reflex {
    turn_back: f32,
    keep_going: f32,
    gift_side: f32,
    attack_side: f32,
    horizon: [f32; 4],
    gain: f32,
    mate_turn: f32,
    mate_breed: f32,
    scarce_food: f32,
    food_turn: f32,
}

fn reflex(cfg: &Config, genes: &[f32]) -> Reflex {
    let l = Layout2::for_config(cfg);
    let ol = l.obs_layout();
    let base = |fed: f32| {
        let mut o = vec![0.0f32; ol.len()];
        let r = l.radius as i32;
        for dy in -r..=r {
            for dx in -r..=r {
                o[ol.tile_offset(dx, dy) + CH_PLAINS] = 1.0;
            }
        }
        let s = ol.self_offset();
        o[s + SELF_GRAIN] = fed;
        o[s + SELF_FRUIT] = fed;
        o[s + SELF_HEALTH] = 1.0;
        o[s + SELF_AGE] = 0.3;
        o[s + SELF_BIAS] = 1.0;
        for d in 0..4 {
            o[s + SELF_HORIZON + 4 * d] = 1.0;
        }
        o
    };
    let run = |obs: &[f32]| {
        let mut m = Mind2::new(genes, &l, &cfg.brain);
        m.was_child = false;
        m.locked_in = true;
        let mut r = Rng::from_seed(9);
        let (mut act, mut dir, mut item) = ([0f32; 7], [0f32; 4], [0f32; 3]);
        for _ in 0..6 {
            m.step(obs, &l, &cfg.brain, &mut r);
            for k in 0..7 {
                act[k] += m.probs_act[k] / 6.0;
            }
            for k in 0..4 {
                dir[k] += m.probs_dir[k] / 6.0;
            }
            for k in 0..3 {
                item[k] += m.probs_item[k] / 6.0;
            }
        }
        (act, dir, item)
    };
    let wd = &genes[l.w_dir_direct.clone()];
    let d0 = 2 * TILE_K;
    let mut o = base(0.85);
    let t = ol.tile_offset(1, 0);
    o[t + CH_OCCUPIED] = 1.0;
    o[t + CH_KIN] = 0.2;
    o[t + CH_HEALTH] = 1.0;
    o[t + CH_FACING_ME] = 1.0;
    o[t + CH_COURTING] = 1.0;
    let (a_m, d_m, _) = run(&o);
    let mut o = base(0.6);
    let s = ol.self_offset();
    o[s + SELF_GRAIN] = 0.1;
    o[s + SELF_INV_GRAIN] = 0.3;
    o[s + SELF_INV_FRUIT] = 0.3;
    let (_, _, i_h) = run(&o);
    let mut o = base(0.6);
    o[ol.tile_offset(1, 0) + CH_STOCK] = 0.9;
    let (_, d_f, _) = run(&o);
    Reflex {
        gift_side: wd[d0],
        attack_side: wd[d0 + 1],
        keep_going: wd[d0 + 2],
        turn_back: wd[d0 + 3],
        horizon: [wd[d0 + 4], wd[d0 + 5], wd[d0 + 6], wd[d0 + 7]],
        gain: genes[l.dir_gain.start].clamp(-2.0, 2.5).exp(),
        mate_turn: d_m[Dir::E as usize],
        mate_breed: a_m[Action::Reproduce as usize],
        scarce_food: i_h[Item::Grain as usize],
        food_turn: d_f[Dir::E as usize],
    }
}

fn mean(v: &[f32]) -> f32 {
    v.iter().sum::<f32>() / v.len().max(1) as f32
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let get = |k: &str| a.iter().position(|x| x == k).map(|i| a[i + 1].clone());
    let dir = std::path::PathBuf::from(get("--run").unwrap());
    let sample: usize = get("--sample").map(|s| s.parse().unwrap()).unwrap_or(200);
    let mut paths: Vec<_> = std::fs::read_dir(dir.join("checkpoints"))
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .collect();
    paths.sort();
    let mut frames = Vec::new();
    let mut header: Option<(String, Vec<String>, Vec<f32>)> = None;
    for p in &paths {
        let Ok(payload) = tank_server::run::read_checkpoint(p) else {
            continue;
        };
        let w: World = payload.world;
        let tpy = w.ticks_per_year();
        let year = w.tick as f64 / tpy as f64;
        // Keep whole decades plus the last checkpoint.
        if !(year.round() as u64).is_multiple_of(10) && p != paths.last().unwrap() {
            continue;
        }
        let cfg = &w.config;
        if header.is_none() {
            // Random founders' eye, for scale.
            let ctrl = tank_brain::controller_by_name(&cfg.engine.controller, cfg).unwrap();
            let mut rng = Rng::from_seed(77);
            let rnd: Vec<Vec<f32>> = (0..60)
                .map(|_| eye(cfg, &ctrl.random_mind(&mut rng)))
                .collect();
            let n = rnd[0].len();
            let base: Vec<f32> = (0..n)
                .map(|c| mean(&rnd.iter().map(|e| e[c]).collect::<Vec<_>>()))
                .collect();
            let mut names: Vec<String> = CHANNELS
                .iter()
                .take(Layout2::for_config(cfg).tile_ch)
                .map(|s| s.to_string())
                .collect();
            names.push("face memory".into());
            header = Some((cfg.engine.controller.clone(), names, base));
        }
        let base = &header.as_ref().unwrap().2;
        let living: Vec<u32> = w.bodies.living().collect();
        let step = (living.len() / sample).max(1);
        let minds: Vec<&[f32]> = living
            .iter()
            .step_by(step)
            .take(sample)
            .map(|&s| w.bodies.genome[s as usize].mind.as_slice())
            .collect();
        let eyes: Vec<Vec<f32>> = minds.iter().map(|g| eye(cfg, g)).collect();
        let eye_rel: Vec<f32> = (0..base.len())
            .map(|c| mean(&eyes.iter().map(|e| e[c]).collect::<Vec<_>>()) / base[c].max(1e-6))
            .collect();
        let mut f = serde_json::json!({
            "year": (year * 10.0).round() / 10.0,
            "population": w.population(),
            "plenty": w.plenty.level,
            "eye": eye_rel.iter().map(|x| (x * 1000.0).round() / 1000.0).collect::<Vec<_>>(),
        });
        if !minds.is_empty() {
            let rs: Vec<Reflex> = minds.iter().map(|g| reflex(cfg, g)).collect();
            let m = |f: &dyn Fn(&Reflex) -> f32| {
                (mean(&rs.iter().map(f).collect::<Vec<_>>()) * 1000.0).round() / 1000.0
            };
            f["direction"] = serde_json::json!({
                "keep going": m(&|r| r.keep_going), "turn back": m(&|r| r.turn_back),
                "toward a gift": m(&|r| r.gift_side), "toward a blow": m(&|r| r.attack_side),
                "plains ahead": m(&|r| r.horizon[0]), "forest ahead": m(&|r| r.horizon[1]),
                "mountains ahead": m(&|r| r.horizon[2]), "water ahead": m(&|r| r.horizon[3]),
            });
            f["gain"] = serde_json::json!(m(&|r| r.gain));
            f["reflex"] = serde_json::json!({
                "turns to a courting mate": m(&|r| r.mate_turn), "breeds with them": m(&|r| r.mate_breed),
                "eats the scarcer food": m(&|r| r.scarce_food), "turns to food": m(&|r| r.food_turn),
            });
        }
        eprintln!("{} year {:.0} pop {}", dir.display(), year, w.population());
        frames.push(f);
    }
    let (controller, channels, _) = header.unwrap();
    println!(
        "{}",
        serde_json::json!({ "run": dir.file_name().unwrap().to_string_lossy(), "controller": controller, "channels": channels, "frames": frames })
    );
}
