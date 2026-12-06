//! Life-history statistics for a headless run, per window of years: ages and causes of
//! death by age, action mix and policy entropy, who kills whom, starvation geography,
//! and observatory event rates.
//!
//! autopsy [--config c.toml] [--seed N] --years Y [--window W] [--load ckpt] [--save ckpt]
//!         [--overrides o.toml] [--observe]

use std::collections::HashMap;

use tank_sim::actions::FailReason;
use tank_sim::body::{BodyId, DeathCause};
use tank_sim::terrain::Kind;
use tank_sim::{Action, Config, EventKind, World};

mod report;

use report::report;

#[derive(Default, Clone)]
struct Life {
    born: u64,
    parents: [u64; 2],
    root: u64,
    eaten: f32,
    gathered: f32,
    first_child_age: Option<u64>,
    birth_pos: (u16, u16),
}

const AGE_EDGES: [u64; 7] = [0, 30, 60, 120, 240, 480, 960]; // days

fn bucket(age_days: u64) -> usize {
    AGE_EDGES.iter().rposition(|&e| age_days >= e).unwrap()
}

#[derive(Default)]
struct Win {
    ticks: u64,
    pop_sum: u64,
    births: u64,
    migrants: u64,
    ages: [Vec<u32>; 3], // by cause: hunger, violence, old
    children: Vec<u32>,
    // kills by relation: parent kills child, child kills parent, sibling, same root, other, unknown
    kill_rel: [u64; 6],
    // neighbour baseline (sampled daily): adjacent ordered pairs by relation (same idx as above, 0..5)
    nb_rel: [u64; 5],
    nb_slots: u64, // body * 4 directions sampled
    nb_occ: u64,
    actions: [u64; 7],
    act_by_age: [[u64; 7]; 7],
    fails: HashMap<(u8, u8), u64>,
    attacks_hit: u64,
    attack_on_rel: [u64; 5],
    body_days: [u64; 7],
    deaths_by_age: [[u64; 3]; 7],
    births_by_age: [u64; 7],
    starve_empty: [u64; 3], // grain only, fruit only, both
    starve_inv: u64,        // starved while carrying >=1 unit of the missing food
    starve_never_ate: u64,
    starve_kind: [u64; 3], // plains forest other
    first_child_ages: Vec<u32>,
    gives: u64,
    give_rel: [u64; 5],
    sigma_sum: f64,
    /// Food put down: [elsewhere, on mountains], units.
    put_down: [f64; 2],
    /// Food lying in mountain caches and other caches at the window's end.
    stores_end: [f64; 2],
    sigma_blocks: [f64; 4],
    sigma_n: u64,
    age_sum: f64,
    age_n: u64,
    over_1y: u64,
    meters_sum: [f64; 2],
    inv_sum: [f64; 3],
    kills_victim_inv: f64,
    entries: HashMap<String, u64>,
    peoples_sum: u64,
    peoples_n: u64,
    ent_act: f64,
    ent_dir: f64,
    pmax_act: f64,
    p_attack: f64,
    ent_n: u64,
    moves: u64,
    /// Bounties: food taken by working together, food lost to expiry, appeared,
    /// solo attempts that failed for want of help.
    bounty_taken: f64,
    bounty_lost: f64,
    bounties: u64,
    bounty_alone: u64,
    /// Deaths while still a dependent child (by hunger), and all deaths of dependents.
    dependent_starved: u64,
    dependent_deaths: u64,
    /// Gifts to dependent children.
    gifts_to_dependents: u64,
    displ: Vec<u32>,
    near_both: u64,
    dist_other: Vec<u32>,
}

fn rel(lives: &HashMap<u64, Life>, a: u64, b: u64) -> usize {
    // relation of a (actor) to b (target)
    let (Some(la), Some(lb)) = (lives.get(&a), lives.get(&b)) else {
        return 5;
    };
    if lb.parents.contains(&a) {
        0 // actor is target's parent
    } else if la.parents.contains(&b) {
        1 // actor is target's child
    } else if la.parents[0] != 0 && la.parents[0] == lb.parents[0] {
        2
    } else if la.root == lb.root {
        3
    } else {
        4
    }
}

fn pct(v: &mut [u32], p: f64) -> u32 {
    if v.is_empty() {
        return 0;
    }
    v.sort_unstable();
    v[((v.len() - 1) as f64 * p) as usize]
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let get = |k: &str| {
        args.iter()
            .position(|a| a == k)
            .and_then(|i| args.get(i + 1))
            .cloned()
    };
    let has = |k: &str| args.iter().any(|a| a == k);
    let mut cfg = match get("--config") {
        Some(p) => Config::from_toml(&std::fs::read_to_string(p).unwrap()).unwrap(),
        None => Config::default(),
    };
    if let Some(s) = get("--seed") {
        cfg.seed = s.parse().unwrap();
    }
    let years: f64 = get("--years").map(|s| s.parse().unwrap()).unwrap_or(10.0);
    let window: f64 = get("--window").map(|s| s.parse().unwrap()).unwrap_or(5.0);
    let observe = has("--observe");

    let (mut w, mut ctrl) = if let Some(p) = get("--load") {
        let payload = tank_server::run::read_checkpoint(std::path::Path::new(&p)).unwrap();
        let mut world = payload.world;
        if let Some(o) = get("--overrides") {
            let ov = std::fs::read_to_string(o).unwrap();
            world.config = tank_server::run::merge_config(&world.config, &ov).unwrap();
        }
        let mut ctrl = tank_server::run::make_controller(&world.config).unwrap();
        let living = world.bodies.living_minds();
        ctrl.load_state(&payload.controller, &living).unwrap();
        (world, ctrl)
    } else {
        let mut ctrl = tank_server::run::make_controller(&cfg).unwrap();
        // --seed-genomes DIR: founders descend from every genome file in DIR.
        let seeds: Vec<tank_sim::Genome> = get("--seed-genomes")
            .map(|d| {
                let mut paths: Vec<_> = std::fs::read_dir(d)
                    .unwrap()
                    .flatten()
                    .map(|e| e.path())
                    .collect();
                paths.sort();
                paths
                    .iter()
                    .map(|p| tank_brain::genome_file::decode(&std::fs::read(p).unwrap()).unwrap())
                    .collect()
            })
            .unwrap_or_default();
        let world = World::with_founders(cfg, ctrl.as_mut(), &seeds).unwrap();
        (world, ctrl)
    };
    let mut obs = observe.then(|| tank_observe::Observatory::new(&w));
    let mut seen_entries = 0usize;

    let tpd = w.config.calendar.ticks_per_day as u64;
    let tpy = w.ticks_per_year();
    let mut lives: HashMap<u64, Life> = HashMap::new();
    for s in w.bodies.living() {
        let i = s as usize;
        lives.insert(
            w.bodies.id[i].0,
            Life {
                born: w.bodies.born[i],
                parents: [w.bodies.parents[i][0].0, w.bodies.parents[i][1].0],
                root: w.bodies.lineage_root[i].0,
                ..Default::default()
            },
        );
    }
    // Distance (Manhattan-ish BFS over all tiles) to the nearest grain tile and fruit tile.
    let dist_to = |kind: Kind| -> Vec<u32> {
        let n = w.terrain.len();
        let mut d = vec![u32::MAX; n];
        let mut q = std::collections::VecDeque::new();
        for i in 0..n {
            if w.terrain.kind[i] == kind && w.cap[i] > 0.0 {
                d[i] = 0;
                q.push_back(i);
            }
        }
        let (wd, ht) = (w.terrain.width as usize, w.terrain.height as usize);
        while let Some(i) = q.pop_front() {
            let (x, y) = (i % wd, i / wd);
            let mut go = |j: usize| {
                if d[j] == u32::MAX {
                    d[j] = d[i] + 1;
                    q.push_back(j);
                }
            };
            if x > 0 {
                go(i - 1);
            }
            if x + 1 < wd {
                go(i + 1);
            }
            if y > 0 {
                go(i - wd);
            }
            if y + 1 < ht {
                go(i + wd);
            }
        }
        d
    };
    let dist = [dist_to(Kind::Plains), dist_to(Kind::Forest)];
    {
        let mut land = 0u64;
        let mut near = [0u64; 3];
        for i in 0..w.terrain.len() {
            if w.terrain.kind[i].is_land() {
                land += 1;
                let m = dist[0][i].max(dist[1][i]);
                for (k, r) in [3u32, 6, 12].iter().enumerate() {
                    if m <= *r {
                        near[k] += 1;
                    }
                }
            }
        }
        println!(
            "geography: land tiles {}; within 3 / 6 / 12 tiles of BOTH foods: {:.1}% / {:.1}% / {:.1}%",
            land,
            100.0 * near[0] as f64 / land as f64,
            100.0 * near[1] as f64 / land as f64,
            100.0 * near[2] as f64 / land as f64
        );
    }
    let start_tick = w.tick;
    let end_tick = start_tick + (years * tpy as f64) as u64;
    let win_ticks = (window * tpy as f64) as u64;
    let mut win = Win::default();
    let mut win_start = w.tick;
    let t0 = std::time::Instant::now();

    while w.tick < end_tick {
        let ev = w.step(ctrl.as_mut());
        if let Some(o) = obs.as_mut() {
            o.observe(&w, &ev);
            for e in &o.chronicle[seen_entries..] {
                *win.entries.entry(format!("{:?}", e.kind)).or_default() += 1;
            }
            seen_entries = o.chronicle.len();
            if w.tick % (tpd * 5) == 0 {
                win.peoples_sum += o.peoples().len() as u64;
                win.peoples_n += 1;
            }
        }
        win.ticks += 1;
        win.pop_sum += w.population() as u64;
        // events
        for e in &ev.events {
            match &e.kind {
                EventKind::Born { id, parents, pos } => {
                    win.births += 1;
                    let root = lives.get(&parents[0].0).map(|l| l.root).unwrap_or(id.0);
                    lives.insert(
                        id.0,
                        Life {
                            born: e.tick,
                            parents: [parents[0].0, parents[1].0],
                            root,
                            birth_pos: *pos,
                            ..Default::default()
                        },
                    );
                    for p in parents {
                        if let Some(l) = lives.get_mut(&p.0) {
                            let age = (e.tick - l.born) / tpd;
                            win.births_by_age[bucket(age)] += 1;
                            if l.first_child_age.is_none() {
                                l.first_child_age = Some(age);
                                win.first_child_ages.push(age as u32);
                            }
                        }
                    }
                }
                EventKind::MigrantArrived { id, .. } => {
                    win.migrants += 1;
                    lives.insert(
                        id.0,
                        Life {
                            born: e.tick,
                            root: id.0,
                            ..Default::default()
                        },
                    );
                }
                EventKind::Ate { id, amount, .. } => {
                    if let Some(l) = lives.get_mut(&id.0) {
                        l.eaten += amount;
                    }
                }
                EventKind::Gathered { id, amount, .. } => {
                    if let Some(l) = lives.get_mut(&id.0) {
                        l.gathered += amount;
                    }
                }
                EventKind::Attacked {
                    attacker, target, ..
                } => {
                    win.attacks_hit += 1;
                    let r = rel(&lives, attacker.0, target.0);
                    if r < 5 {
                        win.attack_on_rel[r] += 1;
                    }
                }
                EventKind::PutDown {
                    pos, item, amount, ..
                } => {
                    if *item != tank_sim::Item::Ore {
                        let t = w.terrain.idx(pos.0 as u32, pos.1 as u32);
                        let k = (w.terrain.kind[t] == Kind::Mountain) as usize;
                        win.put_down[k] += *amount as f64;
                    }
                }
                EventKind::Gave { from, to, .. } => {
                    win.gives += 1;
                    if w.slot_of(*to).is_some_and(|sl| w.is_dependent(sl)) {
                        win.gifts_to_dependents += 1;
                    }
                    let r = rel(&lives, from.0, to.0);
                    if r < 5 {
                        win.give_rel[r] += 1;
                    }
                }
                EventKind::Moved { .. } => {
                    win.moves += 1;
                }
                EventKind::WorkedBounty { amount, .. } => win.bounty_taken += *amount as f64,
                EventKind::BountyAppeared { .. } => win.bounties += 1,
                EventKind::BountyGone { left, .. } => win.bounty_lost += *left as f64,
                EventKind::Failed { action, reason, .. } => {
                    *win.fails.entry((*action as u8, *reason as u8)).or_default() += 1;
                    if *reason == FailReason::NeedsHelp {
                        win.bounty_alone += 1;
                    }
                }
                _ => {}
            }
        }
        for o in &w.obituaries {
            let age_days = (o.tick - o.born) / tpd;
            let c = match o.cause {
                DeathCause::Hunger => 0,
                DeathCause::Violence => 1,
                DeathCause::OldAge => 2,
            };
            win.ages[c].push(age_days as u32);
            if (age_days as f32) < w.childhood_of(&o.traits) {
                win.dependent_deaths += 1;
                if c == 0 {
                    win.dependent_starved += 1;
                }
            }
            if let Some(l) = lives.get(&o.id.0)
                && l.birth_pos != (0, 0)
            {
                let dx = (o.pos.0 as i32 - l.birth_pos.0 as i32).unsigned_abs();
                let dy = (o.pos.1 as i32 - l.birth_pos.1 as i32).unsigned_abs();
                win.displ.push(dx + dy);
            }
            if c == 0 {
                let ti = w.terrain.idx(o.pos.0 as u32, o.pos.1 as u32);
                // distance to the food whose meter ran out
                let k = if o.grain <= 0.0 { 0 } else { 1 };
                win.dist_other.push(dist[k][ti]);
            }
            win.children.push(o.children);
            win.deaths_by_age[bucket(age_days)][c] += 1;
            if c == 1 {
                win.kill_rel[rel(&lives, o.killer.0, o.id.0)] += 1;
                win.kills_victim_inv += (o.inv[0] + o.inv[1]) as f64;
            }
            if c == 0 {
                let (g0, f0) = (o.grain <= 0.0, o.fruit <= 0.0);
                let k = match (g0, f0) {
                    (true, false) => 0,
                    (false, true) => 1,
                    _ => 2,
                };
                win.starve_empty[k] += 1;
                if (g0 && o.inv[0] >= 1.0) || (f0 && o.inv[1] >= 1.0) {
                    win.starve_inv += 1;
                }
                let l = lives.get(&o.id.0);
                if l.is_some_and(|l| l.eaten < 0.01) {
                    win.starve_never_ate += 1;
                }
                let kind = w.terrain.kind[w.terrain.idx(o.pos.0 as u32, o.pos.1 as u32)];
                win.starve_kind[match kind {
                    Kind::Plains => 0,
                    Kind::Forest => 1,
                    _ => 2,
                }] += 1;
            }
        }
        for o in &w.obituaries {
            lives.remove(&o.id.0);
        }
        // per-tick action census
        for s in w.bodies.living() {
            let i = s as usize;
            let a = w.bodies.last_action[i] as usize;
            win.actions[a] += 1;
        }
        // daily census
        if w.tick % tpd == 0 {
            for s in w.bodies.living() {
                let i = s as usize;
                let age = (w.tick - w.bodies.born[i]) / tpd;
                let b = bucket(age);
                win.body_days[b] += 1;
                win.act_by_age[b][w.bodies.last_action[i] as usize] += 1;
                win.age_sum += age as f64;
                win.age_n += 1;
                if age >= 240 {
                    win.over_1y += 1;
                }
                win.meters_sum[0] += w.bodies.grain[i] as f64;
                win.meters_sum[1] += w.bodies.fruit[i] as f64;
                for k in 0..3 {
                    win.inv_sum[k] += w.bodies.inv[i][k] as f64;
                }
                if let Some(ms) = ctrl.introspect(s) {
                    let ent = |p: &[f32]| -> f64 {
                        p.iter()
                            .filter(|&&x| x > 0.0)
                            .map(|&x| -(x as f64) * (x as f64).log2())
                            .sum()
                    };
                    if ms.heads.len() >= 2 && ms.heads[0].len() == 7 {
                        win.ent_act += ent(&ms.heads[0]);
                        win.ent_dir += ent(&ms.heads[1]);
                        win.pmax_act += ms.heads[0].iter().cloned().fold(0.0f32, f32::max) as f64;
                        win.p_attack += ms.heads[0][5] as f64;
                        win.ent_n += 1;
                    }
                }
                let g = &w.bodies.genome[i].mind;
                // Mean of the per-block mutation strengths (the genome's last four genes).
                if g.len() >= 4 {
                    let t = &g[g.len() - 4..];
                    win.sigma_sum += t.iter().map(|&s| s as f64).sum::<f64>() / 4.0;
                    for k in 0..4 {
                        win.sigma_blocks[k] += t[k] as f64;
                    }
                    win.sigma_n += 1;
                }
                {
                    let ti = w.bodies.pos[i] as usize;
                    if dist[0][ti].max(dist[1][ti]) <= 6 {
                        win.near_both += 1;
                    }
                }
                let me = w.bodies.id[i].0;
                let (x, y) = w.terrain.xy(w.bodies.pos[i] as usize);
                for (dx, dy) in [(0i32, -1i32), (1, 0), (0, 1), (-1, 0)] {
                    win.nb_slots += 1;
                    let (nx, ny) = (x as i32 + dx, y as i32 + dy);
                    if nx < 0
                        || ny < 0
                        || nx >= w.terrain.width as i32
                        || ny >= w.terrain.height as i32
                    {
                        continue;
                    }
                    let o = w.occ[w.terrain.idx(nx as u32, ny as u32)];
                    if o != World::EMPTY {
                        win.nb_occ += 1;
                        let r = rel(&lives, me, w.bodies.id[o as usize].0);
                        if r < 5 {
                            win.nb_rel[r] += 1;
                        }
                    }
                }
            }
        }
        if w.tick - win_start >= win_ticks || w.tick == end_tick {
            report(&mut win, win_start, w.tick, tpy, tpd, &w);
            win = Win::default();
            win_start = w.tick;
        }
    }
    eprintln!(
        "{} ticks in {:.0}s, hash {:016x}",
        w.tick - start_tick,
        t0.elapsed().as_secs_f64(),
        w.state_hash()
    );
    if let Some(p) = get("--save") {
        let o = tank_observe::Observatory::new(&w);
        let bytes = tank_server::run::encode_checkpoint(w.tick, &w, &ctrl.save_state(), &o);
        std::fs::write(p, bytes).unwrap();
    }
    let _ = BodyId::NONE;
    let _ = FailReason::Blocked;
}

fn shares(v: &[u64]) -> String {
    let t: u64 = v.iter().sum::<u64>().max(1);
    v.iter()
        .map(|x| format!("{:.1}%", 100.0 * *x as f64 / t as f64))
        .collect::<Vec<_>>()
        .join(" ")
}
