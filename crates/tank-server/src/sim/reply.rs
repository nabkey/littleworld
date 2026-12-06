//! What the sim loop sends out: published frames, enriched body details, history replies and the record of the dead.

use super::*;

pub(super) fn remember_dead(world: &World, hist: &mut Histories, o: &tank_sim::world::Obituary) {
    let id = o.id.0;
    let recent = hist
        .living
        .remove(&id)
        .map(|q| q.into_iter().collect())
        .unwrap_or_default();
    let detail = BodyDetail {
        id,
        alive: false,
        x: o.pos.0,
        y: o.pos.1,
        grain: o.grain,
        fruit: o.fruit,
        health: 0.0,
        meter_max: world.config.body.meter_max,
        health_max: world.config.body.health_max,
        age: o.tick - o.born,
        lifespan: o.traits.lifespan,
        born: o.born,
        generation: o.generation,
        inv: o.inv,
        grain_skill: o.traits.grain_skill,
        kin: o.traits.kin,
        face: tank_sim::body::face(world.seed, tank_sim::BodyId(id)),
        childhood_days: world.childhood_of(&o.traits),
        parents: [o.parents[0].0, o.parents[1].0],
        children: o.children,
        raised: o.raised,
        surname: o.traits.surname.clone(),
        courting: false,
        last_action: o.last_action as u8,
        last_dir: o.last_dir as u8,
        last_signal: o.last_signal,
        death: Some(DeathInfo {
            tick: o.tick,
            cause: convert::cause(o.cause),
            killer: o.killer.0,
        }),
        recent,
        lineage_root: o.lineage_root.0,
        family: Vec::new(),
        roots: Vec::new(),
        surnames: Vec::new(),
        experience: hist
            .experience
            .remove(&id)
            .map(|q| q.into_iter().collect())
            .unwrap_or_default(),
        people: None,
        is_chief: false,
    };
    hist.dead.insert(id, detail);
    hist.dead_order.push_back(id);
    while hist.dead_order.len() > DEAD_CACHE {
        if let Some(old) = hist.dead_order.pop_front() {
            hist.dead.remove(&old);
            hist.children.remove(&old);
        }
    }
}

/// Fill in family links and the lineage roots of everyone a record mentions.
pub(super) fn enrich(mut d: BodyDetail, world: &World, hist: &Histories) -> BodyDetail {
    let alive = |id: u64| world.slot_of(tank_sim::BodyId(id)).is_some();
    let root = |id: u64| -> Option<u64> {
        world
            .slot_of(tank_sim::BodyId(id))
            .map(|s| world.bodies.lineage_root[s as usize].0)
            .or_else(|| hist.dead.get(&id).map(|x| x.lineage_root))
    };
    d.family.clear();
    for p in d.parents.into_iter().filter(|&p| p != 0) {
        d.family.push(Relative {
            id: p,
            relation: Relation::Parent,
            alive: alive(p),
        });
    }
    for &c in hist.children.get(&d.id).into_iter().flatten() {
        d.family.push(Relative {
            id: c,
            relation: Relation::Child,
            alive: alive(c),
        });
    }
    let mut ids: Vec<u64> = d.family.iter().map(|r| r.id).collect();
    for e in &d.recent {
        match e.kind {
            WireEventKind::Born { id, parents } => ids.extend([id, parents[0], parents[1]]),
            WireEventKind::Died { id, killer, .. } => ids.extend([id, killer]),
            WireEventKind::Gave { from, to, .. } => ids.extend([from, to]),
            WireEventKind::Attacked {
                attacker, target, ..
            } => ids.extend([attacker, target]),
            _ => {}
        }
    }
    ids.sort_unstable();
    ids.dedup();
    let surname = |id: u64| -> Option<String> {
        world
            .slot_of(tank_sim::BodyId(id))
            .map(|s| world.bodies.genome[s as usize].traits.surname.clone())
            .or_else(|| hist.dead.get(&id).map(|x| x.surname.clone()))
            .filter(|s| !s.is_empty())
    };
    d.roots = ids
        .iter()
        .copied()
        .filter(|&i| i != 0)
        .filter_map(|i| root(i).map(|r| (i, r)))
        .collect();
    d.surnames = ids
        .into_iter()
        .filter(|&i| i != 0)
        .filter_map(|i| surname(i).map(|s| (i, s)))
        .collect();
    d
}

pub(super) fn publish(
    world: &World,
    ctrl: &dyn Controller,
    watched: &Watched,
    speed: Speed,
    tps: f32,
    ring: &EventRing,
    tx: &watch::Sender<Arc<Snapshot>>,
) {
    let w = world.terrain.width as u16;
    let h = world.terrain.height as u16;
    let cw = w.div_ceil(CELL);
    let ch = h.div_ceil(CELL);
    let ncell = cw as usize * ch as usize;
    let mut counts = vec![0u32; ncell + 1];
    let views: Vec<BodyView> = world
        .bodies
        .living()
        .map(|s| convert::body_view(world, s))
        .collect();
    let cell_of = |b: &BodyView| (b.y / CELL) as usize * cw as usize + (b.x / CELL) as usize;
    for b in &views {
        counts[cell_of(b) + 1] += 1;
    }
    for c in 1..=ncell {
        counts[c] += counts[c - 1];
    }
    let mut fill = counts.clone();
    let mut bodies = vec![
        views.first().copied().unwrap_or(BodyView {
            id: 0,
            x: 0,
            y: 0,
            kin: [0, 0],
            packed: 0,
            health: 0,
        });
        views.len()
    ];
    for b in views {
        let c = cell_of(&b);
        bodies[fill[c] as usize] = b;
        fill[c] += 1;
    }
    let mut ids: Vec<u64> = watched
        .lock()
        .map(|w| w.values().flatten().copied().collect())
        .unwrap_or_default();
    ids.sort_unstable();
    ids.dedup();
    let minds = ids
        .into_iter()
        .filter_map(|id| {
            let s = world.slot_of(tank_sim::BodyId(id))?;
            let heard = tank_sim::observe::hear(world, s).map(|h| {
                (
                    h.token,
                    h.dx.clamp(-127, 127) as i8,
                    h.dy.clamp(-127, 127) as i8,
                )
            });
            let left = if world.is_dependent(s) {
                let tpd = world.config.calendar.ticks_per_day.max(1) as f32;
                let age = (world.tick - world.bodies.born[s as usize]) as f32 / tpd;
                (world.childhood_of(&world.bodies.genome[s as usize].traits) - age)
                    .ceil()
                    .max(1.0) as u16
            } else {
                0
            };
            ctrl.introspect(s)
                .map(|m| convert::mind_view(id, &m, heard, left))
        })
        .collect();
    let stock: Vec<u8> = world
        .stock
        .iter()
        .zip(&world.cap)
        .map(|(&s, &c)| if c > 0.0 { (s / c * 255.0) as u8 } else { 0 })
        .collect();
    let snap = Snapshot {
        tick: world.tick,
        date: convert::date(world.date()),
        population: world.population(),
        speed,
        tps,
        width: w,
        height: h,
        bodies,
        cell_start: counts,
        cells_w: cw,
        stock: Arc::new(stock),
        seq: ring.head(),
        plenty: world.plenty.level,
        minds,
        roots: world
            .bodies
            .living()
            .map(|s| {
                (
                    world.bodies.id[s as usize].0,
                    world.bodies.lineage_root[s as usize].0,
                )
            })
            .collect(),
    };
    let _ = tx.send(Arc::new(snap));
}

pub(super) fn history_reply(
    obs: &tank_observe::Observatory,
    world: &World,
    q: tank_proto::observe::HistoryQuery,
) -> tank_proto::observe::HistoryReply {
    use tank_proto::observe::{HistoryQuery as Q, HistoryReply as R};
    let tpy = world.ticks_per_year();
    match q {
        Q::Series {
            metric,
            from,
            to,
            resolution,
        } => {
            let samples = tank_proto::observe::metric_index(&metric)
                .map(|m| obs.history.series(m, from, to, resolution, tpy))
                .unwrap_or_default();
            R::Series {
                metric,
                resolution,
                samples,
            }
        }
        Q::Chronicle {
            from,
            to,
            min,
            people,
        } => R::Chronicle(
            obs.chronicle
                .iter()
                .filter(|e| e.tick >= from && e.tick <= to && e.importance >= min)
                .filter(|e| people.is_none_or(|p| e.peoples.contains(&p)))
                .cloned()
                .collect(),
        ),
        Q::Keyframe { tick } => R::Keyframe(obs.keyframe_near(tick).cloned().map(Box::new)),
        Q::Lineages { from, to } => R::Lineages(obs.lineage_history(from, to)),
    }
}
