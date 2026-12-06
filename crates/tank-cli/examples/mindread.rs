//! Read neural2 minds directly: a few named weights, and "reflex tests" that feed each mind
//! a hand-built situation (no world) and read its choice probabilities.
//!
//! mindread --config run.toml --genomes DIR [--random N]
//!
//! Compares the genomes in DIR with N fresh random minds.

use tank_brain::v2::{Layout2, Mind2, TILE_K};
use tank_sim::observe::*;
use tank_sim::rng::Rng;
use tank_sim::{Action, Config, Dir, Item};

struct Tests {
    gain: f32,
    w_straight: f32,
    w_uturn: f32,
    persist: f32,
    food_east: f32,
    mate_repro: f32,
    mate_dir: f32,
    hungry_eat: f32,
    hungry_item: f32,
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let get = |k: &str| a.iter().position(|x| x == k).map(|i| a[i + 1].clone());
    let cfg =
        Config::from_toml(&std::fs::read_to_string(get("--config").unwrap()).unwrap()).unwrap();
    let l = Layout2::for_config(&cfg);
    let ol = l.obs_layout();
    let n_rand: usize = get("--random").map(|s| s.parse().unwrap()).unwrap_or(40);
    let mut evolved = Vec::new();
    for e in std::fs::read_dir(get("--genomes").unwrap())
        .unwrap()
        .flatten()
    {
        let g = tank_brain::genome_file::decode(&std::fs::read(e.path()).unwrap()).unwrap();
        evolved.push(g.mind);
    }
    let ctrl = tank_brain::controller_by_name("neural2", &cfg).unwrap();
    let mut rng = Rng::from_seed(5);
    let random: Vec<Vec<f32>> = (0..n_rand).map(|_| ctrl.random_mind(&mut rng)).collect();

    // A base observation: open plains all round, an adult, both meters at `fed`.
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
            o[s + SELF_HORIZON + 4 * d] = 1.0; // plains on every horizon
        }
        o
    };
    // Mean choice probabilities over a few ticks (the recurrent state settles).
    let run = |genes: &[f32], obs: &[f32], heading: Option<Dir>| {
        let mut m = Mind2::new(genes, &l, &cfg.brain);
        m.was_child = false;
        m.locked_in = true;
        let mut r = Rng::from_seed(9);
        let (mut act, mut dir, mut item) = ([0f32; 7], [0f32; 4], [0f32; 3]);
        let n = 6;
        for _ in 0..n {
            if let Some(h) = heading {
                m.has_stepped = true;
                m.last.dir = h;
                m.last.action = Action::Move;
            }
            m.step(obs, &l, &cfg.brain, &mut r);
            for k in 0..7 {
                act[k] += m.probs_act[k] / n as f32;
            }
            for k in 0..4 {
                dir[k] += m.probs_dir[k] / n as f32;
            }
            for k in 0..3 {
                item[k] += m.probs_item[k] / n as f32;
            }
        }
        (act, dir, item)
    };
    let dir_in0 = 2 * TILE_K;
    let test = |genes: &[f32]| -> Tests {
        let gain = genes[l.dir_gain.start].clamp(-2.0, 2.5).exp();
        let wd = &genes[l.w_dir_direct.clone()];
        // 1. Persistence: open ground, last moved north.
        let (_, d1, _) = run(genes, &base(0.6), Some(Dir::N));
        // 2. Food on the tile to the east.
        let mut o = base(0.6);
        o[ol.tile_offset(1, 0) + CH_STOCK] = 0.9;
        let (_, d2, _) = run(genes, &o, None);
        // 3. A fed, grown, courting neighbour to the east, facing me; I am fed too.
        let mut o = base(0.85);
        let t = ol.tile_offset(1, 0);
        o[t + CH_OCCUPIED] = 1.0;
        o[t + CH_KIN] = 0.2;
        o[t + CH_HEALTH] = 1.0;
        o[t + CH_FACING_ME] = 1.0;
        o[t + CH_COURTING] = 1.0;
        let (a3, d3, _) = run(genes, &o, None);
        // 4. Hungry for grain, carrying grain and fruit.
        let mut o = base(0.6);
        let s = ol.self_offset();
        o[s + SELF_GRAIN] = 0.1;
        o[s + SELF_INV_GRAIN] = 0.3;
        o[s + SELF_INV_FRUIT] = 0.3;
        let (a4, _, i4) = run(genes, &o, None);
        Tests {
            gain,
            w_straight: wd[dir_in0 + 2],
            w_uturn: wd[dir_in0 + 3],
            persist: d1[Dir::N as usize],
            food_east: d2[Dir::E as usize],
            mate_repro: a3[Action::Reproduce as usize],
            mate_dir: d3[Dir::E as usize],
            hungry_eat: a4[Action::Eat as usize],
            hungry_item: i4[Item::Grain as usize],
        }
    };
    let summarise = |label: &str, set: &[Vec<f32>]| {
        let ts: Vec<Tests> = set.iter().map(|g| test(g)).collect();
        let n = ts.len() as f32;
        let mean = |f: &dyn Fn(&Tests) -> f32| ts.iter().map(f).sum::<f32>() / n;
        let share =
            |f: &dyn Fn(&Tests) -> bool| 100.0 * ts.iter().filter(|t| f(t)).count() as f32 / n;
        println!("{label} ({} minds)", ts.len());
        println!(
            "  weights: direction gain {:.2}; 'keep going' weight {:+.2}; 'turn back' weight {:+.2}",
            mean(&|t| t.gain),
            mean(&|t| t.w_straight),
            mean(&|t| t.w_uturn)
        );
        println!(
            "  open ground, last moved N: P(N) {:.0}%  (25% = no habit; minds over 50%: {:.0}%)",
            100.0 * mean(&|t| t.persist),
            share(&|t| t.persist > 0.5)
        );
        println!(
            "  food on the east tile: P(E) {:.0}%  (minds over 40%: {:.0}%)",
            100.0 * mean(&|t| t.food_east),
            share(&|t| t.food_east > 0.4)
        );
        println!(
            "  courting mate to the east: P(reproduce) {:.0}%, P(E) {:.0}%",
            100.0 * mean(&|t| t.mate_repro),
            100.0 * mean(&|t| t.mate_dir)
        );
        println!(
            "  short of grain, carrying both: P(eat) {:.0}%, picks grain {:.0}%",
            100.0 * mean(&|t| t.hungry_eat),
            100.0 * mean(&|t| t.hungry_item)
        );
    };
    summarise("evolved", &evolved);
    summarise("random", &random);
}
