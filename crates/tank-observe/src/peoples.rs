//! Peoples: relations, chiefs, finding groups, following them over time and naming them.

use super::*;

impl Observatory {
    pub(super) fn update_relations(&mut self, w: &World) {
        let cfg = w.config.observatory.clone();
        let hl = cfg.relation_half_life_days;
        let now = w.tick;
        let sizes: BTreeMap<u64, f32> = self
            .peoples
            .iter()
            .filter(|p| p.dissolved.is_none())
            .map(|p| (p.id, p.members.len().max(1) as f32))
            .collect();
        let date = calendar::Date::from_tick(now, &w.config.calendar);
        let mut news: Vec<(EntryKind, Importance, (u64, u64))> = Vec::new();
        for (&(a, b), r) in self.relations.iter_mut() {
            let (Some(&sa), Some(&sb)) = (sizes.get(&a), sizes.get(&b)) else {
                continue;
            };
            let size = (sa + sb) / 2.0;
            let attack = r.attacks.rate(hl) / size;
            let gift = r.gifts.rate(hl) / size;
            let exch = r.exchanges.rate(hl) / size;
            r.attacks.day(hl);
            r.gifts.day(hl);
            r.exchanges.day(hl);
            for dir in r.flow.iter_mut() {
                dir.iter_mut().for_each(|e| e.day(hl));
            }
            if attack >= cfg.war_rate {
                r.hot_days += 1;
                r.calm_days = 0;
            } else if attack < cfg.war_rate * 0.5 {
                r.calm_days += 1;
                r.hot_days = 0;
            }
            // "No blows": the decaying attack rate never quite reaches zero after a blow.
            let peaceful = attack < cfg.war_rate * 0.1;
            if gift >= cfg.alliance_rate && peaceful {
                r.ally_days += 1;
            } else {
                r.ally_days = 0;
            }
            let old = r.state;
            let new = match old {
                RelationState::War if r.calm_days < cfg.war_exit_days => RelationState::War,
                _ if r.hot_days >= cfg.war_enter_days => RelationState::War,
                _ if r.ally_days >= cfg.alliance_days => RelationState::Allied,
                RelationState::Allied if gift >= cfg.alliance_rate * 0.5 && peaceful => {
                    RelationState::Allied
                }
                _ if exch >= cfg.trade_rate => RelationState::Trading,
                RelationState::Trading if exch >= cfg.trade_rate * 0.5 => RelationState::Trading,
                _ => RelationState::Neutral,
            };
            if new != old {
                r.state = new;
                r.since = now;
                match (old, new) {
                    (_, RelationState::War) => {
                        news.push((EntryKind::WarBegan, Importance::Major, (a, b)))
                    }
                    (RelationState::War, _) => {
                        news.push((EntryKind::WarEnded, Importance::Major, (a, b)))
                    }
                    (_, RelationState::Allied) => {
                        news.push((EntryKind::AllianceFormed, Importance::Notable, (a, b)))
                    }
                    (RelationState::Allied, _) => {
                        news.push((EntryKind::AllianceEnded, Importance::Notable, (a, b)))
                    }
                    _ => {}
                }
            }
        }
        for (kind, imp, (a, b)) in news {
            let (na, nb) = (self.people_name(a), self.people_name(b));
            let place = self
                .recent_violence
                .iter()
                .rev()
                .find(|v| (v.2, v.3) == (a, b) || (v.2, v.3) == (b, a))
                .map(|v| (v.0, v.1));
            let where_ = place
                .map(|(x, y)| format!(" {}", self.places(w).describe(x, y)))
                .unwrap_or_default();
            let when = format!(
                "{} {} of Year {}",
                date.part.name(),
                date.season.name(),
                date.year
            );
            let text = match kind {
                EntryKind::WarBegan if where_.is_empty() => {
                    format!("In {when}, war broke out between {na} and {nb}.")
                }
                EntryKind::WarBegan => format!(
                    "In {when}, war broke out between {na} and {nb}; the first blood was spilled{where_}."
                ),
                EntryKind::WarEnded => {
                    format!("In {when}, the war between {na} and {nb} died away.")
                }
                EntryKind::AllianceFormed => format!(
                    "In {when}, {na} and {nb} had come to share freely, and no blow passed between them."
                ),
                _ => format!("In {when}, the friendship between {na} and {nb} cooled."),
            };
            self.record(w, kind, imp, text, vec![a, b], vec![], place);
        }
    }

    pub(super) fn update_chiefs(&mut self, w: &World) {
        let cfg = w.config.observatory.clone();
        let date = calendar::Date::from_tick(w.tick, &w.config.calendar);
        let mut news = Vec::new();
        for p in self.peoples.iter_mut().filter(|p| p.dissolved.is_none()) {
            let members: Vec<u64> = p
                .members
                .iter()
                .copied()
                .filter(|m| w.slot_of(BodyId(*m)).is_some())
                .collect();
            if members.len() < 5 {
                continue;
            }
            let score = |m: &BTreeMap<u64, Ema>| -> Vec<f32> {
                members
                    .iter()
                    .map(|id| m.get(id).map(|e| e.v).unwrap_or(0.0))
                    .collect()
            };
            let (t, inf) = (score(&self.tribute), score(&self.influence));
            let z = |v: &[f32]| -> Vec<f32> {
                let n = v.len() as f32;
                let mean = v.iter().sum::<f32>() / n;
                let sd = (v.iter().map(|x| (x - mean).powi(2)).sum::<f32>() / n)
                    .sqrt()
                    .max(1e-6);
                v.iter().map(|x| (x - mean) / sd).collect()
            };
            let (zt, zi) = (z(&t), z(&inf));
            let best = (0..members.len())
                .max_by(|&a, &b| (zt[a] + zi[a]).total_cmp(&(zt[b] + zi[b])))
                .unwrap();
            let second = |zs: &[f32]| {
                zs.iter()
                    .enumerate()
                    .filter(|(k, _)| *k != best)
                    .map(|(_, v)| *v)
                    .fold(f32::MIN, f32::max)
            };
            let qualifies = zt[best] >= cfg.chief_z
                && zi[best] >= cfg.chief_z
                && zt[best] - second(&zt) >= cfg.chief_lead
                && zi[best] - second(&zi) >= cfg.chief_lead;
            let who = members[best];
            if qualifies {
                let days = match p.chief_candidate {
                    Some((c, d)) if c == who => d + 1,
                    _ => 1,
                };
                p.chief_candidate = Some((who, days));
                if days >= cfg.chief_days && p.chief != Some(who) {
                    p.chief = Some(who);
                    news.push((p.id, p.name.clone(), who));
                }
            } else {
                p.chief_candidate = None;
                if let Some(c) = p.chief
                    && c != who
                {
                    p.chief = None;
                }
            }
        }
        for (pid, pname, who) in news {
            let name = Self::body_name(w, who);
            let place = w.slot_of(BodyId(who)).map(|s| pos_of(w, s));
            self.record(w, EntryKind::ChiefEmerged, Importance::Notable,
                format!("By {} {} of Year {}, {pname} brought gifts to {name}, and moved when {name} called.", date.part.name(), date.season.name(), date.year),
                vec![pid], vec![who], place);
        }
    }

    pub(super) fn partition(&mut self, w: &World) {
        let cfg = w.config.observatory.clone();
        let tpd = w.config.calendar.ticks_per_day.max(1) as f32;
        let hl = cfg.tie_half_life_days * tpd;
        let now = w.tick;
        let living: BTreeSet<u64> = w
            .bodies
            .living()
            .map(|s| w.bodies.id[s as usize].0)
            .collect();
        // Prune and collect edges among the living.
        self.ties.map.retain(|&(a, b), t| {
            // Drop the dead and one-off brushes (a single adjacency sample, now faded).
            living.contains(&a) && living.contains(&b) && Ties::decayed(t, now, hl) >= 0.45
        });
        let mut index: BTreeMap<u64, u32> = BTreeMap::new();
        let mut nodes: Vec<u64> = Vec::new();
        let mut edges = Vec::new();
        for (&(a, b), t) in &self.ties.map {
            let wgt = Ties::decayed(t, now, hl) as f64;
            if wgt <= 0.0 {
                continue;
            }
            let mut id = |x: u64| -> u32 {
                *index.entry(x).or_insert_with(|| {
                    nodes.push(x);
                    (nodes.len() - 1) as u32
                })
            };
            let (ia, ib) = (id(a), id(b));
            edges.push((ia, ib, wgt));
        }
        let mut rng = Rng::stream(w.seed, now, Purpose::Observe, 1);
        let labels = louvain::louvain(nodes.len(), &edges, cfg.people_resolution as f64, &mut rng);
        let mut groups: BTreeMap<u32, BTreeSet<u64>> = BTreeMap::new();
        for (k, &l) in labels.iter().enumerate() {
            groups.entry(l).or_default().insert(nodes[k]);
        }
        let groups: Vec<BTreeSet<u64>> = groups
            .into_values()
            .filter(|g| g.len() >= cfg.min_people as usize)
            .collect();
        self.reconcile(w, groups);
    }

    /// Match new groups to existing peoples: continuity, splits, merges, dissolution.
    pub(super) fn reconcile(&mut self, w: &World, groups: Vec<BTreeSet<u64>>) {
        let cfg = w.config.observatory.clone();
        let now = w.tick;
        let date = calendar::Date::from_tick(now, &w.config.calendar);
        let live: Vec<usize> = (0..self.peoples.len())
            .filter(|&k| self.peoples[k].dissolved.is_none())
            .collect();
        // Overlaps.
        let mut pairs: Vec<(usize, usize, usize)> = Vec::new();
        for (gi, g) in groups.iter().enumerate() {
            for &pk in &live {
                let n = g.intersection(&self.peoples[pk].members).count();
                if n > 0 {
                    pairs.push((n, gi, pk));
                }
            }
        }
        pairs.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
        let mut group_people: Vec<Option<usize>> = vec![None; groups.len()];
        let mut people_taken: BTreeSet<usize> = BTreeSet::new();
        for &(n, gi, pk) in &pairs {
            if group_people[gi].is_some() || people_taken.contains(&pk) {
                continue;
            }
            let prev = self.peoples[pk].members.len().max(1);
            let (of_people, of_group) =
                (n as f32 / prev as f32, n as f32 / groups[gi].len() as f32);
            // A people unseen last time comes back only if half of it gathers again.
            let continues = if self.peoples[pk].missed > 0 {
                of_people >= 0.5 && of_group >= 0.5
            } else {
                of_people >= cfg.identity_overlap || of_group >= 0.5
            };
            if continues {
                group_people[gi] = Some(pk);
                people_taken.insert(pk);
            }
        }
        // Peoples not continued: absorbed into a group, or dissolved.
        let mut news: Vec<Entry> = Vec::new();
        let mut events: Vec<(EntryKind, Importance, String, Vec<u64>)> = Vec::new();
        for &pk in &live {
            if people_taken.contains(&pk) {
                continue;
            }
            // Not found this time: wait out the grace period before declaring it gone.
            self.peoples[pk].missed += 1;
            if self.peoples[pk].missed < cfg.people_grace {
                continue;
            }
            let p_members = self.peoples[pk].members.clone();
            let absorbed = pairs
                .iter()
                .filter(|&&(n, _, k)| k == pk && n * 2 >= p_members.len())
                .find_map(|&(_, gi, _)| group_people[gi]);
            let pname = self.peoples[pk].name.clone();
            let pid = self.peoples[pk].id;
            self.peoples[pk].dissolved = Some(now);
            let imp = if p_members.len() >= cfg.notable_people as usize {
                Importance::Notable
            } else {
                Importance::Minor
            };
            match absorbed {
                Some(into) => {
                    let into_id = self.peoples[into].id;
                    self.peoples[pk].absorbed_into = Some(into_id);
                    let into_name = self.peoples[into].name.clone();
                    events.push((
                        EntryKind::PeoplesMerged,
                        imp,
                        format!(
                            "In {} {} of Year {}, {pname} became one with {into_name}.",
                            date.part.name(),
                            date.season.name(),
                            date.year
                        ),
                        vec![into_id, pid],
                    ));
                }
                None => events.push((
                    EntryKind::PeopleDissolved,
                    imp,
                    format!(
                        "In {} {} of Year {}, {pname} scattered and were a people no more.",
                        date.part.name(),
                        date.season.name(),
                        date.year
                    ),
                    vec![pid],
                )),
            }
        }
        // Update continuing peoples; collect new groups.
        let mut fresh_groups: Vec<(BTreeSet<u64>, Option<u64>)> = Vec::new();
        for (gi, g) in groups.into_iter().enumerate() {
            match group_people[gi] {
                Some(pk) => {
                    self.peoples[pk].members = g;
                    self.peoples[pk].missed = 0;
                }
                None => {
                    // Mostly from one people (that continued)? Then it split from it.
                    let mut counts: BTreeMap<u64, usize> = BTreeMap::new();
                    for m in &g {
                        if let Some(&(pid, _)) = self.last_people.get(m) {
                            *counts.entry(pid).or_default() += 1;
                        }
                    }
                    let from = counts
                        .into_iter()
                        .filter(|&(pid, n)| {
                            n * 2 >= g.len()
                                && self
                                    .peoples
                                    .iter()
                                    .any(|p| p.id == pid && p.dissolved.is_none())
                        })
                        .max_by_key(|&(pid, n)| (n, std::cmp::Reverse(pid)))
                        .map(|(pid, _)| pid);
                    fresh_groups.push((g, from));
                }
            }
        }
        // Hysteresis for new groups.
        let mut still_pending = Vec::new();
        for (g, from) in fresh_groups {
            let mut matched = None;
            for (k, pend) in self.pending_peoples.iter().enumerate() {
                let n = g.intersection(&pend.members).count();
                if n * 2 >= g.len().min(pend.members.len()) {
                    matched = Some(k);
                    break;
                }
            }
            let seen = matched
                .map(|k| self.pending_peoples[k].seen + 1)
                .unwrap_or(1);
            let split_from =
                from.or_else(|| matched.and_then(|k| self.pending_peoples[k].split_from));
            if seen >= cfg.people_hysteresis {
                let id = self.next_people;
                self.next_people += 1;
                let (name, hue, centre) = self.name_people(w, &g);
                let origin = match split_from {
                    Some(f) => Origin::SplitFrom(f),
                    None => Origin::Founded,
                };
                let place = Some(((centre.0) as u16, (centre.1) as u16));
                let text = match split_from {
                    Some(f) => {
                        let fname = self.people_name(f);
                        format!(
                            "In {} {} of Year {}, {name} broke away from {fname}.",
                            date.part.name(),
                            date.season.name(),
                            date.year
                        )
                    }
                    None => format!(
                        "In {} {} of Year {}, {} came together as a people: {name}.",
                        date.part.name(),
                        date.season.name(),
                        date.year,
                        words::count(g.len())
                    ),
                };
                events.push((
                    if split_from.is_some() {
                        EntryKind::PeopleSplit
                    } else {
                        EntryKind::PeopleFounded
                    },
                    if g.len() >= cfg.notable_people as usize {
                        Importance::Notable
                    } else {
                        Importance::Minor
                    },
                    text,
                    split_from.into_iter().chain([id]).collect(),
                ));
                let _ = place;
                self.peoples.push(People {
                    id,
                    name,
                    hue,
                    members: g,
                    founded: now,
                    origin,
                    dissolved: None,
                    absorbed_into: None,
                    occupancy: Vec::new(),
                    chief: None,
                    chief_candidate: None,
                    missed: 0,
                    centre,
                    wealth_per_head: 0.0,
                    gini: 0.0,
                    sharing: Ema::default(),
                    exchanges: Ema::default(),
                    lineages: Vec::new(),
                    population_history: Vec::new(),
                });
            } else {
                still_pending.push(Pending {
                    members: g,
                    seen,
                    split_from,
                });
            }
        }
        self.pending_peoples = still_pending;
        // Membership index, hues, centres, lineage mix.
        // Peoples unseen this time first, so a body's current group wins.
        self.member_of.clear();
        let mut refresh = Vec::new();
        for pass in [true, false] {
            for (k, p) in self.peoples.iter().enumerate() {
                if p.dissolved.is_none() && (p.missed > 0) == pass {
                    for &m in &p.members {
                        self.member_of.insert(m, p.id);
                    }
                    refresh.push(k);
                }
            }
        }
        let memory = 2
            * cfg.people_grace.max(1) as u64
            * cfg.partition_every_days.max(1) as u64
            * w.config.calendar.ticks_per_day.max(1) as u64;
        for (&m, &pid) in &self.member_of {
            self.last_people.insert(m, (pid, now));
        }
        self.last_people
            .retain(|_, &mut (_, t)| now.saturating_sub(t) <= memory);
        for k in refresh {
            let members = self.peoples[k].members.clone();
            let (_, _, hue, centre) = self.describe_group(w, &members);
            let mut lin: BTreeMap<u64, u32> = BTreeMap::new();
            for &m in &members {
                if let Some(s) = w.slot_of(BodyId(m)) {
                    *lin.entry(w.bodies.lineage_root[s as usize].0).or_default() += 1;
                }
            }
            let mut lin: Vec<(u64, u32)> = lin.into_iter().collect();
            lin.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
            lin.truncate(5);
            let p = &mut self.peoples[k];
            p.hue = hue;
            p.centre = centre;
            p.lineages = lin;
        }
        for (kind, imp, text, peoples) in events {
            let place = peoples
                .last()
                .and_then(|id| self.peoples.iter().find(|p| p.id == *id))
                .map(|p| (p.centre.0 as u16, p.centre.1 as u16));
            self.record(w, kind, imp, text, peoples, vec![], place);
        }
        news.clear();
    }

    /// The group's leading lineage root, leading living surname, kin hue, and centre.
    pub(super) fn describe_group(
        &self,
        w: &World,
        g: &BTreeSet<u64>,
    ) -> (u64, String, f32, (f32, f32)) {
        let (mut sx, mut sy, mut kx, mut ky, mut n) = (0f64, 0f64, 0f64, 0f64, 0f64);
        let mut fam: BTreeMap<u64, u32> = BTreeMap::new();
        let mut surnames: BTreeMap<&str, u32> = BTreeMap::new();
        for &m in g {
            if let Some(s) = w.slot_of(BodyId(m)) {
                let i = s as usize;
                let (x, y) = pos_of(w, s);
                sx += x as f64;
                sy += y as f64;
                let k = w.bodies.genome[i].traits.kin;
                kx += k[0] as f64;
                ky += k[1] as f64;
                n += 1.0;
                *fam.entry(w.bodies.lineage_root[i].0).or_default() += 1;
                let sn = w.bodies.genome[i].traits.surname.as_str();
                if !sn.is_empty() {
                    *surnames.entry(sn).or_default() += 1;
                }
            }
        }
        let n = n.max(1.0);
        let root = fam
            .iter()
            .max_by(|a, b| a.1.cmp(b.1).then(b.0.cmp(a.0)))
            .map(|(r, _)| *r)
            .unwrap_or(0);
        let leading_surname = surnames
            .iter()
            .max_by(|a, b| a.1.cmp(b.1).then(b.0.cmp(a.0)))
            .map(|(s, _)| (*s).to_string())
            .unwrap_or_else(|| names::family(root));
        (
            root,
            leading_surname,
            ky.atan2(kx) as f32,
            ((sx / n) as f32, (sy / n) as f32),
        )
    }

    pub(super) fn name_people(
        &mut self,
        w: &World,
        g: &BTreeSet<u64>,
    ) -> (String, f32, (f32, f32)) {
        let (root, leading_surname, hue, centre) = self.describe_group(w, g);
        let region = self.places(w).region_name(centre.0 as u16, centre.1 as u16);
        let taken = |n: &str| self.peoples.iter().any(|p| p.name == n);
        // The leading surname's name, numbered up to IV; after that a branch of the line
        // takes a family name of its own, so names never run to "CXVIII".
        const MAX_NUMERAL: u32 = 4;
        let candidates = (0..64u64).flat_map(|branch| {
            let family = if branch == 0 {
                leading_surname.clone()
            } else {
                names::family(root.wrapping_add(branch.wrapping_mul(0x9E37_79B9_7F4A_7C15)))
            };
            let base = format!("the {family}-folk of {region}");
            (1..=MAX_NUMERAL).map(move |k| {
                if k == 1 {
                    base.clone()
                } else {
                    format!("{base} {}", words::ordinal(k))
                }
            })
        });
        let mut name = None;
        for c in candidates {
            if !taken(&c) {
                name = Some(c);
                break;
            }
        }
        let name = name.unwrap_or_else(|| {
            let base = format!("the {leading_surname}-folk of {region}");
            let mut k = MAX_NUMERAL + 1;
            while taken(&format!("{base} {}", words::ordinal(k))) {
                k += 1;
            }
            format!("{base} {}", words::ordinal(k))
        });
        (name, hue, centre)
    }
}
