//! Read-only views of the observatory for the viewer and the CLI.

use super::*;

impl Observatory {
    pub fn peoples(&self) -> Vec<PeopleView> {
        let hl = 30.0;
        self.peoples
            .iter()
            .map(|p| {
                let pop = p.members.len().max(1) as f32;
                let mut relations: Vec<RelationView> = self
                    .relations
                    .iter()
                    .filter(|((a, b), _)| *a == p.id || *b == p.id)
                    .filter(|(_, r)| r.state != RelationState::Neutral)
                    .map(|((a, b), r)| RelationView {
                        other: if *a == p.id { *b } else { *a },
                        state: r.state,
                        since: r.since,
                    })
                    .collect();
                relations.sort_by_key(|r| r.other);
                PeopleView {
                    id: p.id,
                    name: p.name.clone(),
                    hue: p.hue,
                    population: p.members.len() as u32,
                    territory_cells: self
                        .overlay
                        .as_ref()
                        .and_then(|o| o.peoples.iter().position(|&x| x == p.id).map(|k| (k, o)))
                        .map(|(k, o)| {
                            o.owner.iter().filter(|&&v| v as usize == k + 1).count() as u32
                        })
                        .unwrap_or(0),
                    founded: p.founded,
                    origin: p.origin,
                    relations,
                    chief: p.chief,
                    wealth_per_head: p.wealth_per_head,
                    gini: p.gini,
                    sharing_rate: p.sharing.rate(hl) / pop,
                    exchange_rate: p.exchanges.rate(hl) / pop,
                    lineages: p.lineages.clone(),
                    centre: p.centre,
                    dissolved: p.dissolved,
                    absorbed_into: p.absorbed_into,
                    population_history: p.population_history.clone(),
                }
            })
            .collect()
    }

    pub fn lexicon(&self, cfg: &ObservatoryConfig) -> Vec<LexiconEntry> {
        let lx = &self.lexicon;
        (1..=8u8)
            .map(|t| {
                let k = t as usize;
                let uses = lx.uses[k];
                let mut assoc: Vec<(String, f32, f32)> = Vec::new();
                if uses >= cfg.lexicon_min_count as f32 && lx.all > 0.0 {
                    for (s, name) in SITUATIONS.iter().enumerate() {
                        let p_s = lx.base[s] / lx.all;
                        let p_s_t = lx.with[k][s] / uses;
                        if p_s <= 0.0 {
                            continue;
                        }
                        let lift = p_s_t / p_s;
                        // Mutual information between "token used" and "situation present".
                        let p_t = uses / lx.all;
                        let mut mi = 0.0f32;
                        for (ts, ss) in [(true, true), (true, false), (false, true), (false, false)]
                        {
                            let pt = if ts { p_t } else { 1.0 - p_t };
                            let ps = if ss { p_s } else { 1.0 - p_s };
                            let joint = match (ts, ss) {
                                (true, true) => lx.with[k][s] / lx.all,
                                (true, false) => (uses - lx.with[k][s]) / lx.all,
                                (false, true) => (lx.base[s] - lx.with[k][s]) / lx.all,
                                (false, false) => {
                                    1.0 - (lx.base[s] + uses - lx.with[k][s]) / lx.all
                                }
                            };
                            if joint > 0.0 && pt > 0.0 && ps > 0.0 {
                                mi += joint * (joint / (pt * ps)).log2();
                            }
                        }
                        if lift >= cfg.lexicon_lift && lx.with[k][s] >= 5.0 {
                            assoc.push((name.to_string(), lift, mi.max(0.0)));
                        }
                    }
                }
                assoc.sort_by(|a, b| b.1.total_cmp(&a.1));
                LexiconEntry {
                    token: t,
                    uses_per_day: lx.per_day[k].rate(30.0),
                    associations: assoc,
                }
            })
            .collect()
    }

    pub(super) fn build_overlay(&self, w: &World) -> Overlay {
        let cfg = &w.config.observatory;
        let cell = cfg.territory_cell.max(1);
        let cols = w.terrain.width.div_ceil(cell) as usize;
        let rows = w.terrain.height.div_ceil(cell) as usize;
        let live: Vec<&People> = self
            .peoples
            .iter()
            .filter(|p| p.dissolved.is_none() && p.occupancy.len() == cols * rows)
            .collect();
        let mut owner = vec![0u16; cols * rows];
        let mut strength = vec![0u8; cols * rows];
        let peaks: Vec<f32> = live
            .iter()
            .map(|p| p.occupancy.iter().cloned().fold(0.0, f32::max).max(1e-6))
            .collect();
        for c in 0..cols * rows {
            let mut best = (0usize, 0.0f32);
            let mut second = 0.0f32;
            for (k, p) in live.iter().enumerate() {
                let v = p.occupancy[c];
                if v > best.1 {
                    second = best.1;
                    best = (k, v);
                } else if v > second {
                    second = v;
                }
            }
            if best.1 > 0.0
                && best.1 >= cfg.territory_threshold * peaks[best.0]
                && best.1 >= cfg.territory_dominance * second
            {
                owner[c] = best.0 as u16 + 1;
                strength[c] = ((best.1 / peaks[best.0]).min(1.0) * 255.0) as u8;
            }
        }
        let hl = cfg.relation_half_life_days;
        let centre = |id: u64| {
            self.peoples
                .iter()
                .find(|p| p.id == id)
                .map(|p| p.centre)
                .unwrap_or((0.0, 0.0))
        };
        let routes = self
            .relations
            .iter()
            .filter(|(k, _)| live.iter().any(|p| p.id == k.0) && live.iter().any(|p| p.id == k.1))
            .filter(|(_, r)| r.exchanges.v > 0.5)
            .map(|(&(a, b), r)| Route {
                a,
                b,
                a_to_b: [
                    r.flow[0][0].rate(hl),
                    r.flow[0][1].rate(hl),
                    r.flow[0][2].rate(hl),
                ],
                b_to_a: [
                    r.flow[1][0].rate(hl),
                    r.flow[1][1].rate(hl),
                    r.flow[1][2].rate(hl),
                ],
                from: centre(a),
                to: centre(b),
            })
            .collect();
        Overlay {
            tick: w.tick,
            cell: cell as u16,
            cols: cols as u16,
            rows: rows as u16,
            owner,
            strength,
            peoples: live.iter().map(|p| p.id).collect(),
            routes,
            violence: {
                let day = w.config.calendar.ticks_per_day as u64;
                let at_war = |a: u64, b: u64| {
                    self.relations
                        .get(&(a, b))
                        .is_some_and(|r| r.state == RelationState::War)
                };
                self.recent_violence
                    .iter()
                    .filter(|v| w.tick - v.4 <= day || at_war(v.2, v.3))
                    .copied()
                    .collect()
            },
            bounties: w
                .bounties
                .iter()
                .map(|bn| {
                    let (x, y) = w.terrain.xy(bn.tile as usize);
                    (
                        x as u16,
                        y as u16,
                        bn.food.min(u16::MAX as f32) as u16,
                        (bn.item == Item::Fruit) as u8,
                    )
                })
                .collect(),
            stores: w
                .caches
                .iter()
                .filter(|(t, _)| w.terrain.kind[*t as usize] == Kind::Mountain)
                .filter_map(|(t, items)| {
                    let food = items[0] + items[1];
                    (food >= 3.0).then(|| {
                        let (x, y) = w.terrain.xy(*t as usize);
                        (x as u16, y as u16, food.min(u16::MAX as f32) as u16)
                    })
                })
                .collect(),
        }
    }
}
