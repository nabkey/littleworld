//! The autopsy report for one window of a run.

use super::*;

pub(super) fn report(win: &mut Win, from: u64, to: u64, tpy: u64, tpd: u64, w: &World) {
    for (t, items) in &w.caches {
        let k = (w.terrain.kind[*t as usize] == Kind::Mountain) as usize;
        win.stores_end[k] += (items[0] + items[1]) as f64;
    }
    let y0 = from as f64 / tpy as f64 + 1.0;
    let y1 = to as f64 / tpy as f64 + 1.0;
    let yrs = (to - from) as f64 / tpy as f64;
    let pop = win.pop_sum as f64 / win.ticks as f64;
    let d: Vec<usize> = win.ages.iter().map(|v| v.len()).collect();
    let deaths = d.iter().sum::<usize>().max(1);
    let mut all: Vec<u32> = win.ages.iter().flatten().copied().collect();
    println!(
        "=== years {:.1}–{:.1}  (metab factor now {:.2})",
        y0,
        y1,
        w.metabolism_factor()
    );
    {
        let p = &w.plenty;
        let tpy = w.ticks_per_year() as f64;
        let yr = |t: Option<u64>| {
            t.map(|t| format!("{:.1}", t as f64 / tpy))
                .unwrap_or_else(|| "-".into())
        };
        let last = p.years.last();
        println!(
            "plenty ({}): level {:.2}{}; fade began year {}, ended year {}; streak {}; adult hunger baseline {} last {}",
            w.config.engine.plenty_mode,
            p.level,
            if p.fading { " (fading)" } else { "" },
            yr(p.fade_began),
            yr(p.ended),
            p.streak,
            p.baseline
                .map(|b| format!("{b:.2}"))
                .unwrap_or_else(|| "-".into()),
            last.map(|l| format!(
                "{:.2} (births {} deaths {} migrants {}{})",
                l.adult_hunger_rate,
                l.births,
                l.deaths,
                l.migrants,
                if l.earned { ", earned" } else { "" }
            ))
            .unwrap_or_else(|| "-".into()),
        );
    }
    println!(
        "pop mean {:.0}  births/yr {:.0}  deaths/yr {:.0} (turnover {:.2}×pop/yr)  migrants {}",
        pop,
        win.births as f64 / yrs,
        deaths as f64 / yrs,
        deaths as f64 / yrs / pop,
        win.migrants
    );
    println!(
        "deaths: hunger {:.0}% violence {:.0}% old {:.2}% ({} old-age deaths)",
        100.0 * d[0] as f64 / deaths as f64,
        100.0 * d[1] as f64 / deaths as f64,
        100.0 * d[2] as f64 / deaths as f64,
        d[2]
    );
    let mean_age = all.iter().map(|&a| a as f64).sum::<f64>() / all.len().max(1) as f64;
    let u30 = all.iter().filter(|&&a| a < 30).count() as f64 / all.len().max(1) as f64;
    println!(
        "age at death (days): mean {:.0} median {} p90 {} p99 {} max {} | <30d {:.0}% | hunger median {} violence median {}",
        mean_age,
        pct(&mut all, 0.5),
        pct(&mut all, 0.9),
        pct(&mut all, 0.99),
        all.last().copied().unwrap_or(0),
        100.0 * u30,
        pct(&mut win.ages[0], 0.5),
        pct(&mut win.ages[1], 0.5)
    );
    let kids =
        win.children.iter().map(|&c| c as f64).sum::<f64>() / win.children.len().max(1) as f64;
    let parents =
        win.children.iter().filter(|&&c| c > 0).count() as f64 / win.children.len().max(1) as f64;
    println!(
        "children per life {:.2}; ever a parent {:.0}%; age at first child median {} p10 {}",
        kids,
        100.0 * parents,
        pct(&mut win.first_child_ages, 0.5),
        pct(&mut win.first_child_ages, 0.1)
    );
    println!(
        "living: mean age {:.0}d; over 1 year {:.1}%; mean meters grain {:.0} fruit {:.0}; mean inv g {:.2} f {:.2} ore {:.2}; sigma {:.4}",
        win.age_sum / win.age_n.max(1) as f64,
        100.0 * win.over_1y as f64 / win.age_n.max(1) as f64,
        win.meters_sum[0] / win.age_n.max(1) as f64,
        win.meters_sum[1] / win.age_n.max(1) as f64,
        win.inv_sum[0] / win.age_n.max(1) as f64,
        win.inv_sum[1] / win.age_n.max(1) as f64,
        win.inv_sum[2] / win.age_n.max(1) as f64,
        win.sigma_sum / win.sigma_n.max(1) as f64
    );
    let sn = win.sigma_n.max(1) as f64;
    {
        let (mut c, mut n) = (0.0f64, 0.0f64);
        for s in w.bodies.living() {
            c += w.bodies.genome[s as usize].traits.childhood_days as f64;
            n += 1.0;
        }
        println!("childhood: mean {:.1} days", c / n.max(1.0));
    }
    println!(
        "sigma by block: input {:.4} recurrent {:.4} output {:.4} plasticity {:.4}",
        win.sigma_blocks[0] / sn,
        win.sigma_blocks[1] / sn,
        win.sigma_blocks[2] / sn,
        win.sigma_blocks[3] / sn
    );
    println!("age buckets (days)      0-30   30-60  60-120 120-240 240-480 480-960 960+");
    let line = |name: &str, f: &dyn Fn(usize) -> f64| {
        let s: Vec<String> = (0..7).map(|b| format!("{:7.2}", f(b))).collect();
        println!("{:<22}{}", name, s.join(" "));
    };
    let bd = win.body_days;
    line("share of living %", &|b| {
        100.0 * bd[b] as f64 / win.age_n.max(1) as f64
    });
    line("hunger hazard %/day", &|b| {
        100.0 * win.deaths_by_age[b][0] as f64 / bd[b].max(1) as f64
    });
    line("violence hazard %/day", &|b| {
        100.0 * win.deaths_by_age[b][1] as f64 / bd[b].max(1) as f64
    });
    line("births per 100 days", &|b| {
        100.0 * win.births_by_age[b] as f64 / bd[b].max(1) as f64
    });
    for a in Action::ALL {
        line(&format!("  {} %", a.name()), &|b| {
            100.0 * win.act_by_age[b][a as usize] as f64 / bd[b].max(1) as f64
        });
    }
    println!(
        "policy: action-head entropy {:.2} bits (uniform = 2.81), direction-head entropy {:.2} bits (uniform = 2.00), mean top-action prob {:.2}, mean P(attack) {:.3}",
        win.ent_act / win.ent_n.max(1) as f64,
        win.ent_dir / win.ent_n.max(1) as f64,
        win.pmax_act / win.ent_n.max(1) as f64,
        win.p_attack / win.ent_n.max(1) as f64,
    );
    println!(
        "bounties: {:.0}/yr appeared; food taken {:.0}/yr, lost {:.0}/yr ({:.0}% taken); solo attempts {:.0}/yr | dependents: {:.0} deaths/yr ({:.0} starved); gifts to dependents {:.0}/yr",
        win.bounties as f64 / yrs,
        win.bounty_taken / yrs,
        win.bounty_lost / yrs,
        100.0 * win.bounty_taken / (win.bounty_taken + win.bounty_lost).max(1e-9),
        win.bounty_alone as f64 / yrs,
        win.dependent_deaths as f64 / yrs,
        win.dependent_starved as f64 / yrs,
        win.gifts_to_dependents as f64 / yrs
    );
    println!(
        "space: birth-to-death displacement median {} p90 {} tiles; living within 6 tiles of both foods {:.1}%; starved bodies' distance to the food they lacked: median {} p90 {} tiles",
        pct(&mut win.displ, 0.5),
        pct(&mut win.displ, 0.9),
        100.0 * win.near_both as f64 / win.age_n.max(1) as f64,
        pct(&mut win.dist_other, 0.5),
        pct(&mut win.dist_other, 0.9)
    );
    let total_act: u64 = win.actions.iter().sum();
    let names: Vec<String> = Action::ALL
        .iter()
        .map(|a| {
            format!(
                "{} {:.1}%",
                a.name(),
                100.0 * win.actions[*a as usize] as f64 / total_act.max(1) as f64
            )
        })
        .collect();
    println!("actions overall: {}", names.join(", "));
    let fail = |a: Action| -> u64 {
        win.fails
            .iter()
            .filter(|(k, _)| k.0 == a as u8)
            .map(|(_, v)| *v)
            .sum()
    };
    let att_try = win.actions[Action::Attack as usize];
    println!(
        "attack: {} attempts ({:.2}/body/day), hit someone {:.1}%; a random direction holds a neighbour {:.1}% of the time",
        att_try,
        att_try as f64 / win.pop_sum.max(1) as f64 * tpd as f64,
        100.0 * win.attacks_hit as f64 / att_try.max(1) as f64,
        100.0 * win.nb_occ as f64 / win.nb_slots.max(1) as f64
    );
    println!(
        "relations [actor is parent | actor is child | sibling | same lineage | other lineage]"
    );
    println!("  neighbours (baseline): {}", shares(&win.nb_rel));
    println!("  attacks landed on:     {}", shares(&win.attack_on_rel));
    println!(
        "  kills:                 {} (unknown killer {})",
        shares(&win.kill_rel[..5]),
        win.kill_rel[5]
    );
    println!(
        "  gifts ({}/yr):      {}",
        (win.gives as f64 / yrs) as u64,
        shares(&win.give_rel)
    );
    println!(
        "food put down: {:.0}/yr on mountains, {:.0}/yr elsewhere; lying now: {:.0} on mountains, {:.0} elsewhere",
        win.put_down[1] / yrs,
        win.put_down[0] / yrs,
        win.stores_end[1],
        win.stores_end[0]
    );
    println!(
        "  food on killed victims: {:.2} units mean",
        win.kills_victim_inv / d[1].max(1) as f64
    );
    let rep_try = win.actions[Action::Reproduce as usize];
    println!(
        "reproduce: {} attempts, {:.1}% succeed; fails: {} | gather fails {:.0}% | eat fails {:.0}% | give fails {:.0}% | move fails {:.0}%",
        rep_try,
        100.0 * win.births as f64 / rep_try.max(1) as f64,
        fail(Action::Reproduce),
        100.0 * fail(Action::Gather) as f64 / win.actions[Action::Gather as usize].max(1) as f64,
        100.0 * fail(Action::Eat) as f64 / win.actions[Action::Eat as usize].max(1) as f64,
        100.0 * fail(Action::Give) as f64 / win.actions[Action::Give as usize].max(1) as f64,
        100.0 * fail(Action::Move) as f64 / win.actions[Action::Move as usize].max(1) as f64,
    );
    let mut fl: Vec<_> = win.fails.iter().collect();
    fl.sort_by_key(|(_, v)| std::cmp::Reverse(**v));
    let fl: Vec<String> = fl
        .iter()
        .take(10)
        .map(|((a, r), v)| format!("{}:{}={}", Action::from_index(*a as usize).name(), r, v))
        .collect();
    println!("  top fails (action:reason#): {}", fl.join(" "));
    println!(
        "starved: empty meter [grain only | fruit only | both] {}; carrying ≥1 unit of the missing food {:.1}%; never ate {:.1}%; died on [plains|forest|other] {}",
        shares(&win.starve_empty),
        100.0 * win.starve_inv as f64 / d[0].max(1) as f64,
        100.0 * win.starve_never_ate as f64 / d[0].max(1) as f64,
        shares(&win.starve_kind)
    );
    {
        let mut st = [0f64; 2];
        let mut cp = [0f64; 2];
        for i in 0..w.stock.len() {
            let k = match w.terrain.kind[i] {
                Kind::Plains => 0,
                Kind::Forest => 1,
                _ => continue,
            };
            st[k] += w.stock[i] as f64;
            cp[k] += w.cap[i] as f64;
        }
        println!(
            "food standing now: grain {:.0}% of cap, fruit {:.0}% of cap (caps {:.0} / {:.0} units); pop now {}",
            100.0 * st[0] / cp[0].max(1.0),
            100.0 * st[1] / cp[1].max(1.0),
            cp[0],
            cp[1],
            w.population()
        );
    }
    if win.peoples_n > 0 {
        let mut e: Vec<_> = win.entries.iter().collect();
        e.sort();
        let e: Vec<String> = e
            .iter()
            .map(|(k, v)| format!("{k}={:.1}/yr", **v as f64 / yrs))
            .collect();
        println!(
            "observatory: peoples mean {:.1}; {}",
            win.peoples_sum as f64 / win.peoples_n as f64,
            e.join(" ")
        );
    }
    println!();
}
