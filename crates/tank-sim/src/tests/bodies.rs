//! Bodies: metabolism, death, actions and their outcomes.

use super::*;

#[test]
fn ids_are_never_reused_and_children_know_parents() {
    let mut ctrl = RandomController;
    let mut cfg = Config::default();
    cfg.world.width = 64;
    cfg.world.height = 64;
    cfg.engine.founders = 300;
    cfg.engine.population_floor = 100;
    cfg.body.lifespan_mean_years = 0.3;
    cfg.actions.maturity_days = 0.0;
    cfg.engine.childhood = false;
    let mut w = World::new(cfg, &mut ctrl).unwrap();
    let mut ids: BTreeSet<u64> = w
        .bodies
        .living()
        .map(|s| w.bodies.id[s as usize].0)
        .collect();
    let mut gens: BTreeMap<u64, u32> = BTreeMap::new();
    for s in w.bodies.living() {
        gens.insert(w.bodies.id[s as usize].0, 0);
    }
    let mut births = 0;
    for _ in 0..6000 {
        let ev = w.step(&mut ctrl);
        for e in ev.events {
            match e.kind {
                EventKind::Born { id, parents, .. } => {
                    assert!(ids.insert(id.0), "id {} reused", id.0);
                    births += 1;
                    let s = slot(&w, id);
                    assert_eq!(w.bodies.parents[s], parents);
                    let pg = parents
                        .iter()
                        .filter(|p| !p.is_none())
                        .map(|p| gens[&p.0])
                        .max()
                        .unwrap();
                    assert_eq!(w.bodies.generation[s], pg + 1);
                    gens.insert(id.0, pg + 1);
                }
                EventKind::MigrantArrived { id, .. } => {
                    assert!(ids.insert(id.0), "id {} reused", id.0);
                    assert_eq!(w.bodies.parents[slot(&w, id)], [BodyId::NONE; 2]);
                    gens.insert(id.0, 0);
                }
                _ => {}
            }
        }
    }
    assert!(births > 500, "only {births} births");
}

#[test]
fn metabolism_drains_both_meters() {
    let mut s = Script::default();
    let cfg = quiet_config();
    let cost = cfg.body.metabolism_cost;
    let mut w = world(cfg, Kind::Plains);
    let id = w.place(5, 5, genome(0.5), &mut s).unwrap();
    let (g0, f0) = (w.bodies.grain[0], w.bodies.fruit[0]);
    w.step(&mut s);
    let i = slot(&w, id);
    assert!((g0 - w.bodies.grain[i] - cost).abs() < 1e-5);
    assert!((f0 - w.bodies.fruit[i] - cost).abs() < 1e-5);
}

#[test]
fn effort_costs_more() {
    let mut s = Script::default();
    let mut w = world(quiet_config(), Kind::Plains);
    let attacker = w.place(5, 5, genome(0.5), &mut s).unwrap();
    let _victim = w.place(6, 5, genome(0.5), &mut s).unwrap();
    let rester = w.place(10, 10, genome(0.5), &mut s).unwrap();
    s.set(attacker, Action::Attack, Dir::E, Item::Grain, 0);
    w.step(&mut s);
    assert!(w.bodies.grain[slot(&w, attacker)] < w.bodies.grain[slot(&w, rester)]);
}

#[test]
fn starving_on_one_nutrient() {
    let mut s = Script::default();
    let mut w = world(quiet_config(), Kind::Plains);
    let id = w.place(5, 5, genome(0.5), &mut s).unwrap();
    let i = slot(&w, id);
    w.bodies.grain[i] = 100.0;
    w.bodies.fruit[i] = 0.0;
    let mut last = w.bodies.health[i];
    for _ in 0..20 {
        w.step(&mut s);
        let h = w.bodies.health[slot(&w, id)];
        assert!(h < last);
        last = h;
    }
}

#[test]
fn killed_in_a_fight() {
    let mut s = Script::default();
    let mut w = world(quiet_config(), Kind::Plains);
    let a = w.place(5, 5, genome(0.5), &mut s).unwrap();
    let v = w.place(6, 5, genome(0.5), &mut s).unwrap();
    let vi = slot(&w, v);
    w.bodies.health[vi] = w.config.actions.attack_damage * 0.5;
    w.bodies.inv[vi] = [2.0, 1.0, 0.5];
    s.set(a, Action::Attack, Dir::E, Item::Grain, 0);
    let ev = w.step(&mut s);
    assert!(w.slot_of(v).is_none());
    let died = ev
        .events
        .iter()
        .find_map(|e| match &e.kind {
            EventKind::Died {
                id, cause, killer, ..
            } if *id == v => Some((*cause, *killer)),
            _ => None,
        })
        .expect("death event");
    assert_eq!(died, (DeathCause::Violence, a));
    let cache = w.cache_at(w.terrain.idx(6, 5)).expect("cache dropped");
    assert!(cache[2] > 0.49 && cache[0] > 1.9);
}

#[test]
fn old_age() {
    let mut s = Script::default();
    let mut w = world(quiet_config(), Kind::Plains);
    let mut g = genome(0.5);
    g.traits.lifespan = 5;
    let id = w.place(5, 5, g, &mut s).unwrap();
    let mut cause = None;
    for _ in 0..10 {
        for e in w.step(&mut s).events {
            if let EventKind::Died {
                id: d, cause: c, ..
            } = e.kind
                && d == id
            {
                cause = Some(c);
            }
        }
    }
    assert_eq!(cause, Some(DeathCause::OldAge));
}

#[test]
fn capacity_is_enforced() {
    let mut s = Script::default();
    let mut w = world(quiet_config(), Kind::Plains);
    let id = w.place(5, 5, genome(0.5), &mut s).unwrap();
    let cap = w.config.body.inventory_capacity;
    {
        let k = slot(&w, id);
        w.bodies.inv[k] = [cap, 0.0, 0.0];
    }
    s.set(id, Action::Gather, Dir::N, Item::Grain, 0);
    let ev = w.step(&mut s);
    assert!(ev.events.iter().any(|e| matches!(
        e.kind,
        EventKind::Failed {
            reason: FailReason::NoSpace,
            ..
        }
    )));
    // Spoilage shrinks food; the point is nothing was added.
    assert!(w.bodies.inv[slot(&w, id)][0] <= cap);
}

#[test]
fn looting_the_fallen() {
    let mut s = Script::default();
    let mut w = world(quiet_config(), Kind::Plains);
    let a = w.place(5, 5, genome(0.5), &mut s).unwrap();
    let v = w.place(6, 5, genome(0.5), &mut s).unwrap();
    {
        let k = slot(&w, v);
        w.bodies.health[k] = 1.0;
    }
    {
        let k = slot(&w, v);
        w.bodies.inv[k] = [0.0, 0.0, 3.0];
    }
    s.set(a, Action::Attack, Dir::E, Item::Grain, 0);
    w.step(&mut s);
    s.set(a, Action::Move, Dir::E, Item::Grain, 0);
    w.step(&mut s);
    s.set(a, Action::Gather, Dir::N, Item::Grain, 0);
    let ev = w.step(&mut s);
    let from_cache = ev.events.iter().any(|e| {
        matches!(
            e.kind,
            EventKind::Gathered {
                from_cache: true,
                item: Item::Ore,
                ..
            }
        )
    });
    assert!(from_cache);
    assert!(w.bodies.inv[slot(&w, a)][2] > 2.9);
}

#[test]
fn unused_fields_are_ignored() {
    let mut s = Script::default();
    let mut w = world(quiet_config(), Kind::Plains);
    let id = w.place(5, 5, genome(0.5), &mut s).unwrap();
    {
        let k = slot(&w, id);
        w.bodies.inv[k] = [0.0, 0.0, 2.0];
    }
    s.set(id, Action::Rest, Dir::E, Item::Ore, 0);
    let ev = w.step(&mut s);
    let i = slot(&w, id);
    assert_eq!(w.terrain.xy(w.bodies.pos[i] as usize), (5, 5));
    assert_eq!(w.bodies.inv[i][2], 2.0);
    assert!(
        ev.events
            .iter()
            .all(|e| !matches!(e.kind, EventKind::Failed { .. } | EventKind::Moved { .. }))
    );
}

#[test]
fn contested_tile() {
    let mut s = Script::default();
    let mut w = world(quiet_config(), Kind::Plains);
    let a = w.place(4, 5, genome(0.5), &mut s).unwrap();
    let b = w.place(6, 5, genome(0.5), &mut s).unwrap();
    s.set(a, Action::Move, Dir::E, Item::Grain, 0);
    s.set(b, Action::Move, Dir::W, Item::Grain, 0);
    let ev = w.step(&mut s);
    let target = w.terrain.idx(5, 5) as u32;
    let pair = [a, b];
    let on: Vec<_> = pair
        .iter()
        .filter(|&&id| w.bodies.pos[slot(&w, id)] == target)
        .collect();
    assert_eq!(on.len(), 1);
    let fails = ev
        .events
        .iter()
        .filter(|e| {
            matches!(
                e.kind,
                EventKind::Failed {
                    reason: FailReason::Blocked,
                    ..
                }
            )
        })
        .count();
    assert_eq!(fails, 1);
}

#[test]
fn no_first_mover_privilege() {
    let mut s = Script::default();
    let mut w = world(quiet_config(), Kind::Plains);
    w.config.body.metabolism_cost = 0.0;
    let a = w.place(4, 5, genome(0.5), &mut s).unwrap();
    let b = w.place(6, 5, genome(0.5), &mut s).unwrap();
    s.set(a, Action::Move, Dir::E, Item::Grain, 0);
    s.set(b, Action::Move, Dir::W, Item::Grain, 0);
    let target = w.terrain.idx(5, 5) as u32;
    let mut a_wins = 0;
    let n = 1000;
    for _ in 0..n {
        w.step(&mut s);
        if w.bodies.pos[slot(&w, a)] == target {
            a_wins += 1;
        }
        // Put both back where they started.
        let (pa, pb) = (w.bodies.pos[slot(&w, a)], w.bodies.pos[slot(&w, b)]);
        w.occ[pa as usize] = World::EMPTY;
        w.occ[pb as usize] = World::EMPTY;
        let (ia, ib) = (slot(&w, a), slot(&w, b));
        w.bodies.pos[ia] = w.terrain.idx(4, 5) as u32;
        w.bodies.pos[ib] = w.terrain.idx(6, 5) as u32;
        w.occ[w.terrain.idx(4, 5)] = ia as u32;
        w.occ[w.terrain.idx(6, 5)] = ib as u32;
    }
    assert!((420..=580).contains(&a_wins), "a won {a_wins}/{n}");
}

#[test]
fn skill_matters() {
    let mut s = Script::default();
    let mut w = world(quiet_config(), Kind::Plains);
    let good = w.place(4, 5, genome(0.9), &mut s).unwrap();
    let bad = w.place(8, 5, genome(0.1), &mut s).unwrap();
    s.set(good, Action::Gather, Dir::N, Item::Grain, 0);
    s.set(bad, Action::Gather, Dir::N, Item::Grain, 0);
    w.step(&mut s);
    assert!(w.bodies.inv[slot(&w, good)][0] > w.bodies.inv[slot(&w, bad)][0]);
}

#[test]
fn eating_fruit_fills_the_fruit_meter() {
    let mut s = Script::default();
    let mut w = world(quiet_config(), Kind::Plains);
    let id = w.place(5, 5, genome(0.5), &mut s).unwrap();
    let i = slot(&w, id);
    w.bodies.fruit[i] = 20.0;
    w.bodies.grain[i] = 50.0;
    w.bodies.inv[i] = [0.0, 3.0, 0.0];
    s.set(id, Action::Eat, Dir::N, Item::Fruit, 0);
    w.step(&mut s);
    let cost = w.config.body.metabolism_cost;
    assert!(w.bodies.fruit[i] > 20.0);
    assert!((w.bodies.grain[i] - (50.0 - cost)).abs() < 1e-4);
    assert!(w.bodies.inv[i][1] < 3.0);
    // Ore is inedible.
    w.bodies.inv[i][2] = 1.0;
    s.set(id, Action::Eat, Dir::N, Item::Ore, 0);
    let ev = w.step(&mut s);
    assert!(ev.events.iter().any(|e| matches!(
        e.kind,
        EventKind::Failed {
            reason: FailReason::Inedible,
            ..
        }
    )));
}

#[test]
fn gift_to_a_neighbour_and_to_nobody() {
    let mut s = Script::default();
    let mut w = world(quiet_config(), Kind::Plains);
    let a = w.place(5, 5, genome(0.5), &mut s).unwrap();
    let b = w.place(6, 5, genome(0.5), &mut s).unwrap();
    {
        let k = slot(&w, a);
        w.bodies.inv[k] = [0.0, 0.0, 3.0];
    }
    s.set(a, Action::Give, Dir::E, Item::Ore, 0);
    let ev = w.step(&mut s);
    assert_eq!(w.bodies.inv[slot(&w, b)][2], 1.0);
    assert!(ev.events.iter().any(|e| matches!(
        e.kind,
        EventKind::Gave { from, to, item: Item::Ore, amount, .. } if from == a && to == b && amount == 1.0
    )));
    // The recipient feels the gift from the west next tick.
    s.clear();
    w.step(&mut s);
    let o = &s.last_obs[&b.0];
    let so = w.layout().self_offset();
    assert_eq!(o[so + observe::SELF_GIFT], 1.0);
    assert_eq!(o[so + observe::SELF_GIFT_DX], -1.0);
    // Giving to an empty tile puts the item down there.
    s.set(a, Action::Give, Dir::W, Item::Ore, 0);
    let ev = w.step(&mut s);
    assert_eq!(w.bodies.inv[slot(&w, a)][2], 1.0);
    assert_eq!(w.cache_at(w.terrain.idx(4, 5)).map(|c| c[2]), Some(1.0));
    assert!(
        ev.events
            .iter()
            .any(|e| matches!(e.kind, EventKind::PutDown { id, .. } if id == a))
    );
}

#[test]
fn a_blow_lands() {
    let mut s = Script::default();
    let mut w = world(quiet_config(), Kind::Plains);
    let a = w.place(5, 5, genome(0.5), &mut s).unwrap();
    let b = w.place(5, 6, genome(0.5), &mut s).unwrap();
    let before = w.bodies.health[slot(&w, b)];
    s.set(a, Action::Attack, Dir::S, Item::Grain, 0);
    let ev = w.step(&mut s);
    let dmg = w.config.actions.attack_damage;
    assert!(w.bodies.health[slot(&w, b)] <= before - dmg + 0.21);
    assert!(ev.events.iter().any(|e| matches!(
        e.kind,
        EventKind::Attacked { attacker, target, .. } if attacker == a && target == b
    )));
}

#[test]
fn failure_is_felt() {
    let mut s = Script::default();
    let mut w = world(quiet_config(), Kind::Plains);
    let id = w.place(1, 5, genome(0.5), &mut s).unwrap();
    s.set(id, Action::Move, Dir::W, Item::Grain, 0); // into deep water
    w.step(&mut s);
    w.step(&mut s);
    let o = &s.last_obs[&id.0];
    assert_eq!(o[w.layout().self_offset() + observe::SELF_LAST_OK], 0.0);
}

#[test]
fn observers_can_reconstruct_exchanges() {
    let mut s = Script::default();
    let mut w = world(quiet_config(), Kind::Plains);
    let a = w.place(5, 5, genome(0.5), &mut s).unwrap();
    let b = w.place(6, 5, genome(0.5), &mut s).unwrap();
    {
        let k = slot(&w, a);
        w.bodies.inv[k] = [3.0, 0.0, 0.0];
    }
    {
        let k = slot(&w, b);
        w.bodies.inv[k] = [0.0, 3.0, 0.0];
    }
    s.set(a, Action::Give, Dir::E, Item::Grain, 0);
    s.set(b, Action::Give, Dir::W, Item::Fruit, 0);
    let ev = w.step(&mut s);
    let gives: Vec<_> = ev
        .events
        .iter()
        .filter_map(|e| match e.kind {
            EventKind::Gave {
                from,
                to,
                item,
                amount,
                ..
            } => Some((from, to, item, amount)),
            _ => None,
        })
        .collect();
    assert!(gives.contains(&(a, b, Item::Grain, 1.0)));
    assert!(gives.contains(&(b, a, Item::Fruit, 1.0)));
}
