//! Communication lab: run a small island headless and watch whether calling
//! and listening evolve. Prints one line of metrics per window, then probes a sample of
//! the minds alive at the end in the far-caller arena (a caller 8 tiles away, out of
//! sight, repeating one word) against a silent caller.
//!
//! commlab --config arm.toml [--seed N] --years Y [--window W] [--probe-minds K]
//!         [--episodes E] [--save-genomes DIR] [--seed-genomes DIR]
//!
//! Also reports children's calling by age and need, whether gifts are the right food,
//! and a feed probe at the end.

use tank_sim::{Config, EventKind, World};

#[derive(Default)]
struct Win {
    ticks: u64,
    pop: u64,
    births: u64,
    deaths: u64,
    // Sampled body-ticks: calling or silent, and whether at a bounty.
    samples: u64,
    calls: u64,
    at_bounty: u64,
    calls_at_bounty: u64,
    band_at_bounty: [u64; 4],
    band_all: [u64; 4],
    // Bounty food.
    appeared: f64,
    taken: f64,
    taken_solo: f64,
    taken_multi: f64,
    // Begging.
    child_deaths: u64,
    gifts_to_children: u64,
    /// By age (days 0-20, 20-40, 40+): sampled ticks hungry (lower meter under 15) and
    /// calling, and fed (both meters at or above comfort, 30) and calling.
    kid_hungry: [u64; 3],
    kid_hungry_calls: [u64; 3],
    kid_fed: [u64; 3],
    kid_fed_calls: [u64; 3],
    /// Gifts to children of the food they were shorter of, and food wasted on full meters.
    gifts_matched: u64,
    /// The same, for gifts whose giver carried both foods (it had a choice), and for each
    /// child's first gift (before any gift could flip its shortage).
    gifts_choice: u64,
    gifts_choice_matched: u64,
    gifts_first: u64,
    gifts_first_matched: u64,
    food_given: f64,
    food_wasted: f64,
    /// Calls by children short of grain (row 0) or of fruit (row 1), by word.
    kid_bands: [[u64; 4]; 2],
    /// Adults: meals eaten while below comfort with both foods in the pack, and
    /// how many were of the food it was shorter of; and adults' calls by shortage and word.
    eat_choice: u64,
    eat_choice_matched: u64,
    adult_bands: [[u64; 4]; 2],
    /// The same hungry meals, split by whether the eater's own word was echoing as it
    /// chose (it called the tick before): with it, how many matched, and by word.
    eat_echo: u64,
    eat_echo_matched: u64,
    /// Echoed meals by shortage (row: grain-short, fruit-short) and word, counting grain
    /// eaten (`[.][w].0`) and all (`.1`).
    eat_echo_by_word: [[(u64, u64); 4]; 2],
}

/// Mutual information (bits) between the row and the column of a count table.
fn mi(t: &[[u64; 4]; 2]) -> f64 {
    let n: u64 = t.iter().flatten().sum();
    if n == 0 {
        return 0.0;
    }
    let n = n as f64;
    let rows: Vec<f64> = t.iter().map(|r| r.iter().sum::<u64>() as f64 / n).collect();
    let cols: Vec<f64> = (0..4).map(|c| (t[0][c] + t[1][c]) as f64 / n).collect();
    let mut m = 0.0;
    for r in 0..2 {
        for c in 0..4 {
            let p = t[r][c] as f64 / n;
            if p > 0.0 {
                m += p * (p / (rows[r] * cols[c])).log2();
            }
        }
    }
    m
}

/// "grain share%(n)" for each word.
fn share(row: &[(u64, u64); 4]) -> String {
    row.iter()
        .map(|&(g, n)| {
            if n == 0 {
                "-".to_string()
            } else {
                format!("{:.0}%({n})", 100.0 * g as f64 / n as f64)
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let get = |k: &str| {
        args.iter()
            .position(|a| a == k)
            .and_then(|i| args.get(i + 1))
            .cloned()
    };
    let mut cfg = match get("--config") {
        Some(p) => Config::from_toml(&std::fs::read_to_string(p).unwrap()).unwrap(),
        None => Config::default(),
    };
    if let Some(s) = get("--seed") {
        cfg.seed = s.parse().unwrap();
    }
    let years: f64 = get("--years").map(|s| s.parse().unwrap()).unwrap_or(50.0);
    let window: f64 = get("--window").map(|s| s.parse().unwrap()).unwrap_or(10.0);
    let k_minds: usize = get("--probe-minds")
        .map(|s| s.parse().unwrap())
        .unwrap_or(16);
    let episodes: u32 = get("--episodes").map(|s| s.parse().unwrap()).unwrap_or(30);

    let mut ctrl = tank_server::run::make_controller(&cfg).unwrap();
    // --seed-genomes DIR: founders descend from these genomes (must match this layout).
    let seeds: Vec<tank_sim::Genome> = match get("--seed-genomes") {
        None => Vec::new(),
        Some(d) => {
            let len = tank_brain::v2::Layout2::for_config(&cfg).len();
            let mut paths: Vec<_> = std::fs::read_dir(d)
                .unwrap()
                .flatten()
                .map(|e| e.path())
                .collect();
            paths.sort();
            paths
                .iter()
                .map(|p| {
                    let g = tank_brain::genome_file::decode(&std::fs::read(p).unwrap()).unwrap();
                    assert_eq!(
                        g.mind.len(),
                        len,
                        "seed genome {} has the wrong shape",
                        p.display()
                    );
                    g
                })
                .collect()
        }
    };
    let mut w = World::with_founders(cfg, ctrl.as_mut(), &seeds).unwrap();
    let tpy = w.ticks_per_year();
    let total = (years * tpy as f64) as u64;
    let win_ticks = (window * tpy as f64).max(1.0) as u64;
    let r = w.config.engine.sense_radius as i32;
    println!(
        "{:>5} {:>5} {:>6} {:>6} {:>7} {:>8} {:>9} {:>7} {:>7} {:>8}  bands at bounty (vs all calls)",
        "year",
        "pop",
        "births",
        "deaths",
        "silent",
        "call@bty",
        "call@else",
        "bty%",
        "multi%",
        "taken/yr"
    );
    let mut win = Win::default();
    let t0 = std::time::Instant::now();
    let mut prev: (Vec<f32>, Vec<f32>) = (Vec::new(), Vec::new());
    let mut prev_inv: Vec<[f32; 3]> = Vec::new();
    let mut prev_sig: Vec<u8> = Vec::new();
    let mut fed_once: std::collections::HashSet<u64> = std::collections::HashSet::new();
    let cap = match w.config.engine.child_meter_cap {
        c if c > 0.0 => c.min(w.config.body.meter_max),
        _ => w.config.body.meter_max,
    };
    // A giver "had a choice" if it carried at least one hand-fed bite of each food.
    let bite = match w.config.engine.child_give_amount {
        a if a > 0.0 => a,
        _ => w.config.actions.give_amount,
    };
    for _ in 0..total {
        prev.0.clone_from(&w.bodies.grain);
        prev.1.clone_from(&w.bodies.fruit);
        prev_inv.clone_from(&w.bodies.inv);
        prev_sig.clone_from(&w.bodies.last_signal);
        let ev = w.step(ctrl.as_mut());
        win.ticks += 1;
        win.pop += w.population() as u64;
        for e in &ev.events {
            match &e.kind {
                EventKind::Born { .. } => win.births += 1,
                EventKind::Died { age, .. } => {
                    win.deaths += 1;
                    let tpd = w.config.calendar.ticks_per_day as u64;
                    if *age < (w.config.body.childhood_min_days as u64) * tpd {
                        win.child_deaths += 1;
                    }
                }
                EventKind::Gave {
                    from,
                    to,
                    item,
                    amount,
                    ..
                } => {
                    if let Some(s) = w.slot_of(*to)
                        && w.is_dependent(s)
                        && (*item as usize) < 2
                    {
                        let i = s as usize;
                        let it = *item as usize;
                        win.gifts_to_children += 1;
                        let (g, f) = (
                            prev.0.get(i).copied().unwrap_or(0.0),
                            prev.1.get(i).copied().unwrap_or(0.0),
                        );
                        let short = if g <= f { 0 } else { 1 };
                        let matched = (it == short) as u64;
                        win.gifts_matched += matched;
                        if let Some(gs) = w.slot_of(*from)
                            && let Some(inv) = prev_inv.get(gs as usize)
                            && inv[0] >= bite
                            && inv[1] >= bite
                        {
                            win.gifts_choice += 1;
                            win.gifts_choice_matched += matched;
                        }
                        if fed_once.insert(to.0) {
                            win.gifts_first += 1;
                            win.gifts_first_matched += matched;
                        }
                        let food = *amount as f64 * w.config.body.nutrition_per_unit as f64;
                        win.food_given += food;
                        let before = if it == 0 { g } else { f };
                        if w.config.engine.child_hand_fed {
                            let room = (cap - before).max(0.0) as f64;
                            win.food_wasted += (food - room).max(0.0);
                        }
                        // A second gift this tick sees the meter after the first.
                        let after = (before + food as f32).min(cap.max(before));
                        if let Some(m) = if it == 0 {
                            prev.0.get_mut(i)
                        } else {
                            prev.1.get_mut(i)
                        } {
                            *m = after;
                        }
                    }
                }
                EventKind::Ate { id, item, .. } => {
                    if let Some(s) = w.slot_of(*id)
                        && !w.is_dependent(s)
                        && (*item as usize) < 2
                    {
                        let i = s as usize;
                        let (g, f) = (
                            prev.0.get(i).copied().unwrap_or(0.0),
                            prev.1.get(i).copied().unwrap_or(0.0),
                        );
                        let inv = prev_inv.get(i).copied().unwrap_or([0.0; 3]);
                        if g.min(f) < w.config.body.comfort && inv[0] >= 0.1 && inv[1] >= 0.1 {
                            let short = if g <= f { 0 } else { 1 };
                            let matched = (*item as usize == short) as u64;
                            win.eat_choice += 1;
                            win.eat_choice_matched += matched;
                            let sig = prev_sig.get(i).copied().unwrap_or(0);
                            if sig > 0 {
                                win.eat_echo += 1;
                                win.eat_echo_matched += matched;
                                let c = &mut win.eat_echo_by_word[short][((sig - 1) % 4) as usize];
                                c.0 += (*item as usize == 0) as u64;
                                c.1 += 1;
                            }
                        }
                    }
                }
                EventKind::BountyAppeared { food, .. } => win.appeared += *food as f64,
                EventKind::WorkedBounty {
                    amount, workers, ..
                } => {
                    win.taken += *amount as f64;
                    if *workers >= 2 {
                        win.taken_multi += *amount as f64;
                    } else {
                        win.taken_solo += *amount as f64;
                    }
                }
                _ => {}
            }
        }
        if w.tick.is_multiple_of(5) {
            let b = &w.bodies;
            for s in b.living() {
                let i = s as usize;
                let sig = b.last_signal[i];
                let (x, y) = w.terrain.xy(b.pos[i] as usize);
                let mut near = b.feedback[i].worked_bounty;
                if !near {
                    'look: for dy in -r..=r {
                        for dx in -r..=r {
                            let (tx, ty) = (x as i32 + dx, y as i32 + dy);
                            if tx < 0
                                || ty < 0
                                || tx >= w.terrain.width as i32
                                || ty >= w.terrain.height as i32
                            {
                                continue;
                            }
                            if w.bounty_at(w.terrain.idx(tx as u32, ty as u32)).is_some() {
                                near = true;
                                break 'look;
                            }
                        }
                    }
                }
                if w.is_dependent(s) {
                    let (g, f) = (b.grain[i], b.fruit[i]);
                    let calls = sig > 0;
                    let tpd = w.config.calendar.ticks_per_day as u64;
                    let age = ((w.tick - b.born[i]) / tpd / 20).min(2) as usize;
                    if g.min(f) < 15.0 {
                        win.kid_hungry[age] += 1;
                        win.kid_hungry_calls[age] += calls as u64;
                        if calls && (g - f).abs() > 8.0 {
                            let row = if g < f { 0 } else { 1 };
                            win.kid_bands[row][((sig - 1) % 4) as usize] += 1;
                        }
                    } else if g.min(f) >= w.config.body.comfort {
                        win.kid_fed[age] += 1;
                        win.kid_fed_calls[age] += calls as u64;
                    }
                } else if sig > 0 {
                    let (g, f) = (b.grain[i], b.fruit[i]);
                    if g.min(f) < w.config.body.comfort && (g - f).abs() > 8.0 {
                        let row = if g < f { 0 } else { 1 };
                        win.adult_bands[row][((sig - 1) % 4) as usize] += 1;
                    }
                }
                win.samples += 1;
                if near {
                    win.at_bounty += 1;
                }
                if sig > 0 {
                    let band = ((sig - 1) % 4) as usize;
                    win.calls += 1;
                    win.band_all[band] += 1;
                    if near {
                        win.calls_at_bounty += 1;
                        win.band_at_bounty[band] += 1;
                    }
                }
            }
        }
        if w.tick.is_multiple_of(win_ticks) || w.tick == total {
            let yrs = win.ticks as f64 / tpy as f64;
            let n = win.samples.max(1) as f64;
            let not_at = (win.samples - win.at_bounty).max(1) as f64;
            let p_bty = win.calls_at_bounty as f64 / win.at_bounty.max(1) as f64;
            let p_else = (win.calls - win.calls_at_bounty) as f64 / not_at;
            let ab: u64 = win.band_at_bounty.iter().sum::<u64>().max(1);
            let al: u64 = win.band_all.iter().sum::<u64>().max(1);
            let bands: Vec<String> = (0..4)
                .map(|k| {
                    format!(
                        "{}:{:.0}%({:.0}%)",
                        k + 1,
                        100.0 * win.band_at_bounty[k] as f64 / ab as f64,
                        100.0 * win.band_all[k] as f64 / al as f64
                    )
                })
                .collect();
            println!(
                "{:>5.0} {:>5.0} {:>6.0} {:>6.0} {:>6.1}% {:>7.1}% {:>8.1}% {:>6.2}% {:>6.1}% {:>8.0}  {}",
                w.tick as f64 / tpy as f64,
                win.pop as f64 / win.ticks as f64,
                win.births as f64 / yrs,
                win.deaths as f64 / yrs,
                100.0 * (1.0 - win.calls as f64 / n),
                100.0 * p_bty,
                100.0 * p_else,
                100.0 * win.taken / win.appeared.max(1.0),
                100.0 * win.taken_multi / win.taken.max(1e-9),
                win.taken / yrs,
                bands.join(" ")
            );
            let pct = |a: u64, b: u64| {
                if b == 0 {
                    "  -".to_string()
                } else {
                    format!("{:3.0}", 100.0 * a as f64 / b as f64)
                }
            };
            let by_age: Vec<String> = (0..3)
                .map(|k| {
                    format!(
                        "{}/{}",
                        pct(win.kid_hungry_calls[k], win.kid_hungry[k]),
                        pct(win.kid_fed_calls[k], win.kid_fed[k])
                    )
                })
                .collect();
            println!(
                "      children: deaths<60d/yr {:.0}, gifts/yr {:.0} (right food {:.0}%, with a choice {:.0}% of {}, first gift {:.0}% of {}, wasted {:.0}%), call hungry/fed % by age 0-20d {} 20-40d {} 40d+ {}, word|shortage MI {:.3} bits  grain-short {:?} fruit-short {:?}",
                win.child_deaths as f64 / yrs,
                win.gifts_to_children as f64 / yrs,
                100.0 * win.gifts_matched as f64 / win.gifts_to_children.max(1) as f64,
                100.0 * win.gifts_choice_matched as f64 / win.gifts_choice.max(1) as f64,
                win.gifts_choice,
                100.0 * win.gifts_first_matched as f64 / win.gifts_first.max(1) as f64,
                win.gifts_first,
                100.0 * win.food_wasted / win.food_given.max(1e-9),
                by_age[0],
                by_age[1],
                by_age[2],
                mi(&win.kid_bands),
                win.kid_bands[0],
                win.kid_bands[1]
            );
            println!(
                "      adults: hungry meals with both foods {:.0}% the scarcer of {}, word|shortage MI {:.3} bits  grain-short {:?} fruit-short {:?}",
                100.0 * win.eat_choice_matched as f64 / win.eat_choice.max(1) as f64,
                win.eat_choice,
                mi(&win.adult_bands),
                win.adult_bands[0],
                win.adult_bands[1]
            );
            println!(
                "      echo meals: {} of {} hungry meals with both foods, {:.0}% the scarcer; grain eaten by word when grain-short {} / fruit-short {}",
                win.eat_echo,
                win.eat_choice,
                100.0 * win.eat_echo_matched as f64 / win.eat_echo.max(1) as f64,
                share(&win.eat_echo_by_word[0]),
                share(&win.eat_echo_by_word[1])
            );
            win = Win::default();
            if w.population() == 0 {
                println!("extinct");
                return;
            }
        }
    }
    eprintln!("ran {years} years in {:.0}s", t0.elapsed().as_secs_f64());

    // Probe a sample of the living.
    let living: Vec<u32> = w.bodies.living().collect();
    if living.is_empty() {
        return;
    }
    let step = (living.len() / k_minds.max(1)).max(1);
    let picks: Vec<u32> = living.iter().step_by(step).take(k_minds).copied().collect();
    if let Some(dir) = get("--save-genomes") {
        std::fs::create_dir_all(&dir).unwrap();
        for &s in &picks {
            let g = &w.bodies.genome[s as usize];
            let id = w.bodies.id[s as usize].0;
            std::fs::write(
                format!("{dir}/{id}.bin"),
                tank_brain::genome_file::encode(g),
            )
            .unwrap();
        }
    }
    let words = if w.config.engine.alphabet == 4 { 4 } else { 8 };
    for kin in [false, true] {
        println!(
            "\nfar-caller probe ({}): {} minds × {episodes} episodes; caller starts 8 tiles away",
            if kin { "kin caller" } else { "stranger" },
            picks.len()
        );
        println!(
            "{:>5} {:>10} {:>10} {:>12} {:>14}",
            "word", "dist(last)", "Δ vs silent", "minds Δ<-0.5", "minds Δ>+0.5"
        );
        let mut base = vec![0f32; picks.len()];
        for t in 0..=words {
            let mut d = Vec::new();
            for (k, &s) in picks.iter().enumerate() {
                let g = &w.bodies.genome[s as usize];
                let arena = tank_probe::Arena::Listen {
                    token: t as u8,
                    kin,
                    far: true,
                };
                let rep = tank_probe::run(g, arena, episodes, 7, &w.config);
                let last = rep.measures[0].last_third;
                if t == 0 {
                    base[k] = last;
                }
                d.push(last);
            }
            let mean = d.iter().sum::<f32>() / d.len() as f32;
            let deltas: Vec<f32> = d.iter().zip(&base).map(|(a, b)| a - b).collect();
            let md = deltas.iter().sum::<f32>() / deltas.len() as f32;
            println!(
                "{:>5} {:>10.2} {:>10.2} {:>12} {:>14}",
                t,
                mean,
                md,
                deltas.iter().filter(|&&x| x < -0.5).count(),
                deltas.iter().filter(|&&x| x > 0.5).count()
            );
        }
    }

    // The feed probe: which food each mind gives a calling relative, by word.
    println!(
        "\nfeed probe: {} minds × {episodes} episodes; a relative calls from the next tile",
        picks.len()
    );
    println!(
        "{:>5} {:>10} {:>10} {:>12} {:>16}",
        "word", "gifts/day", "grain %", "minds giving", "item head grain"
    );
    let mut share = vec![[f32::NAN; 5]; picks.len()];
    let mut head_share = vec![[0f32; 5]; picks.len()];
    for t in 0..=words.min(4) {
        let (mut gifts, mut grain, mut giving, mut head) = (0f32, 0f32, 0, 0f32);
        for (k, &s) in picks.iter().enumerate() {
            let g = &w.bodies.genome[s as usize];
            let rep = tank_probe::run(
                g,
                tank_probe::Arena::Feed { token: t as u8 },
                episodes,
                7,
                &w.config,
            );
            let (gr, fr) = (rep.measures[0].mean, rep.measures[1].mean);
            head += rep.measures[2].mean;
            head_share[k][t] = rep.measures[2].mean;
            gifts += gr + fr;
            grain += gr;
            if gr + fr > 0.05 {
                giving += 1;
                share[k][t] = gr / (gr + fr);
            }
        }
        println!(
            "{:>5} {:>10.2} {:>9.0}% {:>12} {:>15.1}%",
            t,
            gifts / picks.len() as f32,
            100.0 * grain / gifts.max(1e-9),
            giving,
            100.0 * head / picks.len() as f32
        );
    }
    let shifted = share
        .iter()
        .filter(|s| {
            let v: Vec<f32> = s[1..].iter().copied().filter(|x| !x.is_nan()).collect();
            v.len() >= 2
                && v.iter().cloned().fold(0.0, f32::max) - v.iter().cloned().fold(1.0, f32::min)
                    >= 0.25
        })
        .count();
    println!(
        "minds whose grain share moves by 25 points or more between words: {shifted} of {}",
        picks.len()
    );
    // From the item head itself (every tick, given or not): how far each mind's grain
    // choice moves between words 1-4.
    let spread: Vec<f32> = head_share
        .iter()
        .map(|h| {
            let v = &h[1..=words.min(4)];
            v.iter().cloned().fold(0.0, f32::max) - v.iter().cloned().fold(1.0, f32::min)
        })
        .collect();
    let mean_spread = spread.iter().sum::<f32>() / spread.len().max(1) as f32;
    println!(
        "item head: mean spread of grain choice across words {:.1} points; minds with 10+ points: {} of {}",
        100.0 * mean_spread,
        spread.iter().filter(|&&x| x >= 0.10).count(),
        picks.len()
    );
}
