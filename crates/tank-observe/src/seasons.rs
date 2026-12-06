//! The observatory's daily and seasonal bookkeeping.

use super::*;

impl Observatory {
    pub(super) fn end_of_day(&mut self, w: &World) {
        let cfg = w.config.observatory.clone();
        let tps = calendar::ticks_per_season(&w.config.calendar);
        let tpy = calendar::ticks_per_year(&w.config.calendar);
        let now = w.tick;
        let b = &w.bodies;
        // Prices: medians over the last season.
        while self.prices.front().is_some_and(|p| now - p.0 > tps) {
            self.prices.pop_front();
        }
        let mut pf: Vec<f32> = self
            .prices
            .iter()
            .filter(|p| p.1 == 1)
            .map(|p| p.2)
            .collect();
        let mut po: Vec<f32> = self
            .prices
            .iter()
            .filter(|p| p.1 == 2)
            .map(|p| p.2)
            .collect();
        if let Some(m) = median(&mut pf) {
            self.price_fruit = m;
        }
        self.price_ore = median(&mut po).unwrap_or(0.0);
        // Wealth and inequality.
        let value = |inv: [f32; 3]| inv[0] + inv[1] * self.price_fruit + inv[2] * self.price_ore;
        let mut all = Vec::new();
        let mut by_people: BTreeMap<u64, Vec<f32>> = BTreeMap::new();
        let mut age_sum = 0.0f64;
        let mut gen_sum = 0.0f64;
        let mut lineages: BTreeMap<u64, u32> = BTreeMap::new();
        let mut lineage_kin: BTreeMap<u64, (f32, f32)> = BTreeMap::new();
        let mut eldest: Option<(u64, u64)> = None;
        for s in b.living() {
            let i = s as usize;
            let v = value(b.inv[i]);
            all.push(v);
            if let Some(&p) = self.member_of.get(&b.id[i].0) {
                by_people.entry(p).or_default().push(v);
            }
            age_sum += (now - b.born[i]) as f64;
            gen_sum += b.generation[i] as f64;
            *lineages.entry(b.lineage_root[i].0).or_default() += 1;
            let k = b.genome[i].traits.kin;
            let e = lineage_kin.entry(b.lineage_root[i].0).or_default();
            e.0 += k[0];
            e.1 += k[1];
            if eldest.is_none_or(|(_, born)| b.born[i] < born) {
                eldest = Some((b.id[i].0, b.born[i]));
            }
        }
        if self.eldest.is_none() {
            self.eldest = eldest;
        }
        let pop = all.len() as f32;
        let wealth = if pop > 0.0 {
            all.iter().sum::<f32>() / pop
        } else {
            0.0
        };
        let decile_shares = deciles(&all);
        let g = gini(all);
        for p in self.peoples.iter_mut() {
            if let Some(v) = by_people.remove(&p.id) {
                p.wealth_per_head = v.iter().sum::<f32>() / v.len().max(1) as f32;
                p.gini = gini(v);
            }
            p.sharing.day(30.0);
            p.exchanges.day(30.0);
        }
        // Money index: share of exchanges with ore on one side, boosted by re-giving.
        let d = std::mem::take(&mut self.day);
        let ore_share = if d.exchanges > 0 {
            d.ore_exchanges as f32 / d.exchanges as f32
        } else {
            0.0
        };
        let regive = if d.ore_exchanges > 0 {
            (d.ore_regives as f32 / d.ore_exchanges as f32).min(1.0)
        } else {
            0.0
        };
        self.money_index = self.money_index * 0.97 + 0.03 * ore_share * (1.0 + regive);
        if !self.money_announced && self.money_index >= cfg.money_threshold {
            self.money_announced = true;
            let date = calendar::Date::from_tick(now, &w.config.calendar);
            self.record(w, EntryKind::MoneyEmerged, Importance::Major,
                format!("By {} {} of Year {}, ore, which nobody can eat, had begun to change hands as payment.", date.part.name(), date.season.name(), date.year),
                vec![], vec![], None);
        }
        // Diversity every ten days.
        if (now / w.config.calendar.ticks_per_day.max(1) as u64).is_multiple_of(10) {
            self.diversity = diversity(w, cfg.diversity_sample as usize);
        }
        let unaffiliated = if pop > 0.0 {
            1.0 - self.member_of.len() as f32 / pop
        } else {
            0.0
        };
        let mean_age = if pop > 0.0 {
            (age_sum / pop as f64) as f32 / tpy as f32
        } else {
            0.0
        };
        let values = vec![
            pop,
            d.births as f32,
            d.deaths[0] as f32,
            d.deaths[1] as f32,
            d.deaths[2] as f32,
            d.migrants as f32,
            mean_age,
            if pop > 0.0 {
                (gen_sum / pop as f64) as f32
            } else {
                0.0
            },
            g,
            wealth,
            d.exchanges as f32,
            d.sharing as f32,
            self.price_fruit,
            self.price_ore,
            self.money_index,
            if pop > 0.0 {
                d.attacks_within as f32 / pop
            } else {
                0.0
            },
            if pop > 0.0 {
                d.attacks_between as f32 / pop
            } else {
                0.0
            },
            self.diversity,
            self.peoples
                .iter()
                .filter(|p| p.dissolved.is_none())
                .count() as f32,
            unaffiliated.max(0.0),
        ];
        let mut values = values;
        values.extend_from_slice(&decile_shares);
        let (mut kept, mut cached) = (0.0f32, 0.0f32);
        for (tile, items) in &w.caches {
            let food = items[0] + items[1];
            if w.terrain.kind[*tile as usize] == Kind::Mountain {
                kept += food;
            } else {
                cached += food;
            }
        }
        values.push(kept);
        values.push(cached);
        values.push(d.bounty_taken);
        values.push(d.bounty_lost);
        values.push(w.bodies.living().filter(|&s| w.is_dependent(s)).count() as f32);
        values.push(d.dependents_starved as f32);
        values.push(if pop > 0.0 {
            w.bodies
                .living()
                .map(|s| w.bodies.genome[s as usize].traits.childhood_days)
                .sum::<f32>()
                / pop
        } else {
            0.0
        });
        values.push(d.births_two_parent as f32);
        values.push(w.weaned_today as f32);
        debug_assert_eq!(values.len(), METRICS.len());
        self.history.push(Sample { tick: now, values }, tps);
        // Lexicon per-day rates.
        for k in 0..9 {
            self.lexicon.per_day[k].add(self.lexicon.today[k] as f32);
            self.lexicon.per_day[k].day(30.0);
            self.lexicon.today[k] = 0;
        }
        // Yearly decay of lexicon counts (applied daily).
        let kl = 0.5f32.powf(1.0 / 240.0);
        for row in self.lexicon.with.iter_mut() {
            row.iter_mut().for_each(|v| *v *= kl);
        }
        self.lexicon.uses.iter_mut().for_each(|v| *v *= kl);
        self.lexicon.base.iter_mut().for_each(|v| *v *= kl);
        self.lexicon.all *= kl;
        // Tribute and influence decay (a season).
        for e in self.tribute.values_mut().chain(self.influence.values_mut()) {
            e.day(60.0);
        }
        self.update_relations(w);
        self.update_chiefs(w);
        // Lineages: peaks and extinctions.
        let big = cfg.big_lineage;
        let mut ended = Vec::new();
        for (&root, peak) in self.lineage_peak.iter_mut() {
            let n = lineages.get(&root).copied().unwrap_or(0);
            if n == 0 && *peak >= big {
                ended.push((root, *peak));
            }
            *peak = (*peak).max(n);
        }
        for (root, peak) in ended {
            self.lineage_peak.remove(&root);
            let date = calendar::Date::from_tick(now, &w.config.calendar);
            self.record(w, EntryKind::LineageEnded, Importance::Notable,
                format!("In {} {} of Year {}, the last of the {} line died; at its height it had numbered {peak}.", date.part.name(), date.season.name(), date.year, names::family(root)),
                vec![], vec![root], None);
        }
        for (&root, &n) in &lineages {
            if n >= 5 {
                let e = self.lineage_peak.entry(root).or_insert(0);
                *e = (*e).max(n);
            }
        }
        // Season boundary: famine, boom, raids summary, lineage history, people histories.
        if now.is_multiple_of(tps) {
            let hues: BTreeMap<u64, f32> = lineage_kin
                .iter()
                .map(|(&r, &(x, y))| (r, y.atan2(x)))
                .collect();
            self.end_of_season(w, pop as u32, &lineages, &hues);
        }
        // Overlay (daily) and keyframes.
        self.overlay = Some(self.build_overlay(w));
        let kf_every =
            cfg.keyframe_every_days.max(1) as u64 * w.config.calendar.ticks_per_day.max(1) as u64;
        if now.is_multiple_of(kf_every)
            && let Some(o) = &self.overlay
        {
            self.keyframes.push(o.clone());
            thin_keyframes(&mut self.keyframes, now, tpy);
        }
        // Kept a season, for war fronts and for where a war began.
        let season = calendar::ticks_per_season(&w.config.calendar);
        self.recent_violence.retain(|v| now - v.4 <= season);
        if self.recent_violence.len() > MAX_VIOLENCE {
            let n = self.recent_violence.len() - MAX_VIOLENCE;
            self.recent_violence.drain(..n);
        }
    }

    pub(super) fn end_of_season(
        &mut self,
        w: &World,
        pop: u32,
        lineages: &BTreeMap<u64, u32>,
        hues: &BTreeMap<u64, f32>,
    ) {
        let cfg = w.config.observatory.clone();
        let date = calendar::Date::from_tick(w.tick.saturating_sub(1), &w.config.calendar);
        let start = self.season_pop_start.max(1);
        let share = self.season_hunger as f32 / start as f32;
        let usual = if self.hunger_shares.is_empty() {
            0.0
        } else {
            self.hunger_shares.iter().sum::<f32>() / self.hunger_shares.len() as f32
        };
        self.hunger_shares.push(share);
        if self.hunger_shares.len() > 4 {
            self.hunger_shares.remove(0);
        }
        if share >= cfg.famine_share && share >= cfg.famine_anomaly * usual {
            self.record(
                w,
                EntryKind::Famine,
                Importance::Major,
                format!(
                    "The {} of Year {} was a hungry one: {} died for want of food.",
                    date.season.name(),
                    date.year,
                    words::thousands(self.season_hunger as u64)
                ),
                vec![],
                vec![],
                None,
            );
        } else if pop as f32 >= start as f32 * (1.0 + cfg.boom_growth) && start >= 20 {
            self.record(
                w,
                EntryKind::Boom,
                Importance::Notable,
                format!(
                    "In the {} of Year {}, the island's numbers grew from {} to {}.",
                    date.season.name(),
                    date.year,
                    words::thousands(start as u64),
                    words::thousands(pop as u64)
                ),
                vec![],
                vec![],
                None,
            );
        }
        if self.season_migrants > 0 {
            let n = self.season_migrants;
            self.record(
                w,
                EntryKind::MigrantsArrived,
                Importance::Minor,
                format!(
                    "In the {} of Year {}, {n} {} came ashore from the sea.",
                    date.season.name(),
                    date.year,
                    if n == 1 { "stranger" } else { "strangers" }
                ),
                vec![],
                vec![],
                None,
            );
        }
        // Raids, folded into one entry per pair per season.
        let raids = std::mem::take(&mut self.season_raids);
        for ((a, b), (n, pos)) in raids {
            if n >= 3 {
                let at_war = self
                    .relations
                    .get(&(a, b))
                    .is_some_and(|r| r.state == RelationState::War);
                let where_ = self.places(w).describe(pos.0, pos.1);
                let (na, nb) = (self.people_name(a), self.people_name(b));
                let text = if n >= 10 {
                    format!(
                        "Through the {} of Year {}, {na} and {nb} raided each other again and again, {where_}.",
                        date.season.name(),
                        date.year
                    )
                } else {
                    format!(
                        "In the {} of Year {}, {na} and {nb} came to blows {where_}.",
                        date.season.name(),
                        date.year
                    )
                };
                let imp = if at_war {
                    Importance::Notable
                } else {
                    Importance::Minor
                };
                self.record(
                    w,
                    EntryKind::Raids,
                    imp,
                    text,
                    vec![a, b],
                    vec![],
                    Some(pos),
                );
            }
        }
        // Peoples who kept food in the hills for the first time.
        let kept = std::mem::take(&mut self.season_kept);
        for (p, (amount, pos)) in kept {
            if amount < cfg.kept_min || self.keepers.contains(&p) {
                continue;
            }
            if !self
                .peoples
                .iter()
                .any(|x| x.id == p && x.dissolved.is_none())
            {
                continue;
            }
            let first = self.keepers.is_empty();
            self.keepers.insert(p);
            let where_ = self.places(w).describe(pos.0, pos.1);
            let name = self.people_name(p);
            let text = if first {
                format!(
                    "In the {} of Year {}, {name} began to keep food in the hills, {where_}: the first on the island to put food by.",
                    date.season.name(),
                    date.year
                )
            } else {
                format!(
                    "In the {} of Year {}, {name} began to keep food in the hills, {where_}.",
                    date.season.name(),
                    date.year
                )
            };
            let imp = if first {
                Importance::Notable
            } else {
                Importance::Minor
            };
            self.record(
                w,
                EntryKind::FoodKept,
                imp,
                text,
                vec![p],
                vec![],
                Some(pos),
            );
        }
        self.season_hunger = 0;
        self.season_migrants = 0;
        self.minor_this_season = 0;
        self.season_pop_start = pop;
        let mut top: Vec<(u64, u32, f32)> = lineages
            .iter()
            .map(|(&r, &n)| (r, n, hues.get(&r).copied().unwrap_or(0.0)))
            .collect();
        top.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        top.truncate(16);
        self.lineage_history.push((w.tick, top));
        for p in self.peoples.iter_mut().filter(|p| p.dissolved.is_none()) {
            p.population_history.push(p.members.len() as u32);
            if p.population_history.len() > 80 {
                p.population_history.remove(0);
            }
        }
    }
}
