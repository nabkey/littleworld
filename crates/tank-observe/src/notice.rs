//! What the observatory notices as a tick's events happen: gifts, signals, deaths, who stands near whom.

use super::*;

impl Observatory {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn record(
        &mut self,
        w: &World,
        kind: EntryKind,
        importance: Importance,
        text: String,
        peoples: Vec<u64>,
        bodies: Vec<u64>,
        place: Option<(u16, u16)>,
    ) {
        if importance == Importance::Minor {
            if self.minor_this_season >= w.config.observatory.minor_per_season {
                return;
            }
            self.minor_this_season += 1;
        }
        let e = Entry {
            id: self.next_entry,
            tick: w.tick,
            importance,
            kind,
            text,
            peoples,
            bodies,
            place,
        };
        self.next_entry += 1;
        self.chronicle.push(e.clone());
        self.fresh.push(e);
    }

    pub(super) fn body_name(w: &World, id: u64) -> String {
        match w.slot_of(BodyId(id)) {
            Some(s) => {
                let i = s as usize;
                names::full_with_surname(
                    id,
                    w.bodies.lineage_root[i].0,
                    &w.bodies.genome[i].traits.surname,
                )
            }
            None => names::given(id),
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn on_give(
        &mut self,
        w: &World,
        from: u64,
        to: u64,
        item: Item,
        amount: f32,
        now: u64,
        tie_hl: f32,
    ) {
        self.ties.add(from, to, amount, now, tie_hl);
        let (pf, pt) = (
            self.member_of.get(&from).copied(),
            self.member_of.get(&to).copied(),
        );
        if let (Some(a), Some(b)) = (pf, pt) {
            if a == b {
                if let Some(p) = self.peoples.iter_mut().find(|p| p.id == a) {
                    p.sharing.add(1.0);
                }
                if item == Item::Ore {
                    self.tribute.entry(to).or_default().add(0.5);
                } else {
                    self.tribute.entry(to).or_default().add(amount);
                }
                self.tribute.entry(from).or_default().add(-amount * 0.5);
            } else {
                let key = if a < b { (a, b) } else { (b, a) };
                self.relations.entry(key).or_default().gifts.add(1.0);
            }
        }
        // Ore passed on again by someone who got it in an exchange: velocity.
        if item == Item::Ore
            && let Some(&t) = self.ore_holders.get(&from)
            && now - t < 600
        {
            self.day.ore_regives += 1;
        }
        // A return gift within the window completes an exchange.
        let window = w.config.observatory.exchange_window_ticks as u64;
        let mut stale = 0;
        let back = self.pending.get_mut(&(to, from)).and_then(|q| {
            while q.front().is_some_and(|g| now - g.0 > window) {
                q.pop_front();
                stale += 1;
            }
            q.pop_front()
        });
        self.day.sharing += stale;
        if let Some((_, other_item, other_amount)) = back {
            self.day.exchanges += 1;
            self.ties.add(from, to, 3.0, now, tie_hl);
            // `to` gave other_amount of other_item first; `from` returns `amount` of `item`.
            let (ia, qa, ib, qb) = (other_item, other_amount, item as u8, amount);
            if ia != ib {
                // Price of the second item in units of the first.
                let price_of = |of: u8, in_: u8, q_of: f32, q_in: f32| -> Option<(u8, f32)> {
                    match (of, in_) {
                        (1, 0) => Some((1, q_in / q_of.max(1e-6))),
                        (2, 0) => Some((2, q_in / q_of.max(1e-6))),
                        _ => None,
                    }
                };
                if let Some((k, p)) = price_of(ib, ia, qb, qa).or_else(|| price_of(ia, ib, qa, qb))
                {
                    self.prices.push_back((now, k, p));
                }
                if ia == 2 || ib == 2 {
                    self.day.ore_exchanges += 1;
                    let receiver = if ib == 2 { to } else { from };
                    self.ore_holders.insert(receiver, now);
                }
            }
            if let (Some(a), Some(b)) = (pf, pt) {
                if a == b {
                    if let Some(p) = self.peoples.iter_mut().find(|p| p.id == a) {
                        p.exchanges.add(1.0);
                    }
                } else {
                    let key = if a < b { (a, b) } else { (b, a) };
                    let r = self.relations.entry(key).or_default();
                    r.exchanges.add(1.0);
                    let dir_ab = |giver: u64| (giver == from) == (pf == Some(key.0));
                    r.flow[if dir_ab(from) { 0 } else { 1 }][item.index()].add(amount);
                    r.flow[if dir_ab(from) { 1 } else { 0 }][ia as usize].add(qa);
                    if !r.traded {
                        r.traded = true;
                        let (na, nb) = (self.people_name(key.0), self.people_name(key.1));
                        let place = w.slot_of(BodyId(from)).map(|s| pos_of(w, s));
                        let where_ = place
                            .map(|(x, y)| self.places(w).describe(x, y))
                            .unwrap_or_default();
                        let text = words::first_trade(
                            &calendar::Date::from_tick(now, &w.config.calendar),
                            &na,
                            &nb,
                            &where_,
                            item,
                            Item::from_index(ia as usize),
                            now,
                        );
                        self.record(
                            w,
                            EntryKind::FirstTrade,
                            Importance::Notable,
                            text,
                            vec![key.0, key.1],
                            vec![from, to],
                            place,
                        );
                    }
                }
            }
        } else {
            self.pending
                .entry((from, to))
                .or_default()
                .push_back((now, item as u8, amount));
        }
    }

    pub(super) fn on_signal(&mut self, w: &World, id: u64, token: u8, now: u64) {
        let Some(s) = w.slot_of(BodyId(id)) else {
            return;
        };
        let i = s as usize;
        let b = &w.bodies;
        let (x, y) = pos_of(w, s);
        let tile = b.pos[i] as usize;
        let mut sit = [false; 8];
        sit[0] = self.recent_attacks.iter().any(|a| a.3 == id);
        sit[1] = self
            .recent_attacks
            .iter()
            .any(|&(_, ax, ay, t)| t != id && ax.abs_diff(x) + ay.abs_diff(y) <= 3);
        sit[2] = w.cap[tile] > 0.0 && w.stock[tile] / w.cap[tile] > 0.5;
        let mut neighbours = Vec::new();
        let kin = b.genome[i].traits.kin;
        let (tw, th) = (w.terrain.width as i32, w.terrain.height as i32);
        for dy in -2i32..=2 {
            for dx in -2i32..=2 {
                if dx == 0 && dy == 0 {
                    continue;
                }
                let (nx, ny) = (x as i32 + dx, y as i32 + dy);
                if nx < 0 || ny < 0 || nx >= tw || ny >= th {
                    continue;
                }
                let o = w.occ[w.terrain.idx(nx as u32, ny as u32)];
                if o != World::EMPTY {
                    let j = o as usize;
                    let sim = kin_similarity(kin, b.genome[j].traits.kin);
                    if sim > 0.8 {
                        sit[3] = true;
                    }
                    if sim < 0.0 {
                        sit[4] = true;
                    }
                    neighbours.push((o, b.id[j].0, b.last_action[j] as u8, false));
                }
            }
        }
        sit[5] = b.last_action[i] == Action::Give;
        sit[6] = self.recent_gifts.iter().any(|g| g.1 == id);
        sit[7] = b.last_action[i] == Action::Reproduce;
        let lx = &mut self.lexicon;
        let k = token.min(8) as usize;
        lx.uses[k] += 1.0;
        lx.all += 1.0;
        lx.today[k] += 1;
        for (s_i, &present) in sit.iter().enumerate() {
            if present {
                lx.with[k][s_i] += 1.0;
                lx.base[s_i] += 1.0;
            }
        }
        if let Some(&pid) = self.member_of.get(&id)
            && !neighbours.is_empty()
        {
            self.watches.push_back(Watch {
                due: now + 3,
                signaller: id,
                people: pid,
                neighbours,
            });
        }
    }

    pub(super) fn process_watches(&mut self, w: &World, now: u64) {
        // Note any neighbour whose action differs from when the call was made.
        let b = &w.bodies;
        for wt in self.watches.iter_mut() {
            for nb in wt.neighbours.iter_mut() {
                let s = nb.0 as usize;
                if s < b.alive.len()
                    && b.alive[s]
                    && b.id[s].0 == nb.1
                    && b.last_action[s] as u8 != nb.2
                {
                    nb.3 = true;
                }
            }
        }
        while self.watches.front().is_some_and(|x| x.due <= now) {
            let wt = self.watches.pop_front().unwrap();
            let mut changed = 0.0f32;
            let mut n = 0.0f32;
            for nb in &wt.neighbours {
                let s = nb.0 as usize;
                if s < b.alive.len() && b.alive[s] && b.id[s].0 == nb.1 {
                    n += 1.0;
                    if nb.3 {
                        changed += 1.0;
                    }
                }
            }
            if n > 0.0 {
                // Baseline: how often anyone's action changes over 3 ticks.
                let base = self.change_rate.v.clamp(0.0, 1.0);
                self.change_rate.v = self.change_rate.v * 0.999 + 0.001 * (changed / n);
                if self.member_of.get(&wt.signaller) == Some(&wt.people) {
                    self.influence
                        .entry(wt.signaller)
                        .or_default()
                        .add(changed - base * n);
                }
            }
        }
    }

    pub(super) fn adjacency(&mut self, w: &World, now: u64, tie_hl: f32) {
        let b = &w.bodies;
        let mut pairs = Vec::new();
        for s in b.living() {
            let tile = b.pos[s as usize];
            let (x, y) = w.terrain.xy(tile as usize);
            for (dx, dy) in [(1i32, 0i32), (0, 1), (1, 1), (1, -1)] {
                let (nx, ny) = (x as i32 + dx, y as i32 + dy);
                if nx < 0 || ny < 0 || nx >= w.terrain.width as i32 || ny >= w.terrain.height as i32
                {
                    continue;
                }
                let o = w.occ[w.terrain.idx(nx as u32, ny as u32)];
                if o != World::EMPTY {
                    pairs.push((b.id[s as usize].0, b.id[o as usize].0));
                }
            }
        }
        for (a, c) in pairs {
            self.ties.add(a, c, 0.5, now, tie_hl);
        }
        // Territory occupancy for each people.
        let cfg = &w.config.observatory;
        let cell = cfg.territory_cell.max(1);
        let cols = w.terrain.width.div_ceil(cell) as usize;
        let rows = w.terrain.height.div_ceil(cell) as usize;
        let tpd = w.config.calendar.ticks_per_day.max(1) as f32;
        let k = 0.5f32.powf(10.0 / (cfg.territory_half_life_days * tpd).max(1.0));
        let member_of = &self.member_of;
        for p in self.peoples.iter_mut().filter(|p| p.dissolved.is_none()) {
            if p.occupancy.len() != cols * rows {
                p.occupancy = vec![0.0; cols * rows];
            }
            p.occupancy.iter_mut().for_each(|v| *v *= k);
            for &m in &p.members {
                if member_of.get(&m) != Some(&p.id) {
                    continue;
                }
                if let Some(s) = w.slot_of(BodyId(m)) {
                    let (x, y) = w.terrain.xy(b.pos[s as usize] as usize);
                    p.occupancy[(y / cell) as usize * cols + (x / cell) as usize] += 10.0;
                }
            }
        }
    }

    pub(super) fn on_death(
        &mut self,
        w: &World,
        id: u64,
        cause: DeathCause,
        killer: u64,
        pos: (u16, u16),
    ) {
        let tpy = calendar::ticks_per_year(&w.config.calendar);
        let date = calendar::Date::from_tick(w.tick, &w.config.calendar);
        // A chief dies.
        if let Some(&pid) = self.member_of.get(&id)
            && let Some(p) = self.peoples.iter().find(|p| p.id == pid)
            && p.chief == Some(id)
        {
            let pname = p.name.clone();
            let name = names::given(id);
            let how = match cause {
                DeathCause::Hunger => "of hunger".to_string(),
                DeathCause::OldAge => "of old age".to_string(),
                DeathCause::Violence => format!("at the hands of {}", Self::body_name(w, killer)),
            };
            let where_ = self.places(w).describe(pos.0, pos.1);
            self.record(
                w,
                EntryKind::ChiefDied,
                Importance::Notable,
                format!(
                    "In {} {} of Year {}, {name}, held in esteem by {pname}, died {how} {where_}.",
                    date.part.name(),
                    date.season.name(),
                    date.year
                ),
                vec![pid],
                vec![id],
                Some(pos),
            );
            if let Some(p) = self.peoples.iter_mut().find(|p| p.id == pid) {
                p.chief = None;
                p.chief_candidate = None;
            }
        }
        // The eldest dies.
        if let Some((eid, born)) = self.eldest
            && eid == id
            && (w.tick - born) as f32 >= w.config.observatory.eldest_min_years * tpy.max(1) as f32
        {
            let age = (w.tick - born) / tpy.max(1);
            let where_ = self.places(w).describe(pos.0, pos.1);
            self.record(
                w,
                EntryKind::EldestDied,
                Importance::Minor,
                format!(
                    "In {} {} of Year {}, {}, eldest of all, died {where_}, aged {age}.",
                    date.part.name(),
                    date.season.name(),
                    date.year,
                    names::given(id)
                ),
                vec![],
                vec![id],
                Some(pos),
            );
            self.eldest = None;
        }
        self.member_of.remove(&id);
        self.tribute.remove(&id);
        self.influence.remove(&id);
        self.ore_holders.remove(&id);
    }
}
