//! Birth, inheritance, courting, childhood and dependents.

use super::*;

#[test]
fn siblings_look_alike() {
    let cfg = quiet_config();
    let mut rng = Rng::from_seed(9);
    let mut wins = 0;
    let n = 200;
    for _ in 0..n {
        let parent = Traits::random(&mut rng, &cfg.body, 2400);
        let a = Traits::inherit(&parent, None, &mut rng, &cfg.body, 2400);
        let b = Traits::inherit(&parent, None, &mut rng, &cfg.body, 2400);
        let stranger = Traits::random(&mut rng, &cfg.body, 2400);
        if kin_similarity(a.kin, b.kin) > kin_similarity(a.kin, stranger.kin) {
            wins += 1;
        }
    }
    assert!(wins > n * 9 / 10, "{wins}/{n}");

    // And the observation exposes it.
    let mut s = Script::default();
    let mut w = world(cfg, Kind::Plains);
    let me = w.place(5, 5, genome(0.5), &mut s).unwrap();
    let mut sib = genome(0.5);
    sib.traits.kin = [0.99, 0.14];
    let mut strange = genome(0.5);
    strange.traits.kin = [-0.5, 0.86];
    w.place(6, 5, sib, &mut s).unwrap();
    w.place(4, 5, strange, &mut s).unwrap();
    w.step(&mut s);
    let o = &s.last_obs[&me.0];
    let l = w.layout();
    assert!(o[l.tile_offset(1, 0) + observe::CH_KIN] > o[l.tile_offset(-1, 0) + observe::CH_KIN]);
}

#[test]
fn two_parent_birth_and_too_hungry() {
    let mut s = Script::default();
    let mut w = world(quiet_config(), Kind::Plains);
    let a = w.place(5, 5, genome(0.5), &mut s).unwrap();
    let b = w.place(6, 5, genome(0.5), &mut s).unwrap();
    let (ga, gb) = (w.bodies.grain[slot(&w, a)], w.bodies.grain[slot(&w, b)]);
    s.set(a, Action::Reproduce, Dir::E, Item::Grain, 0);
    s.set(b, Action::Reproduce, Dir::W, Item::Grain, 0);
    let ev = w.step(&mut s);
    let born: Vec<_> = ev
        .events
        .iter()
        .filter_map(|e| match e.kind {
            EventKind::Born { id, parents, .. } => Some((id, parents)),
            _ => None,
        })
        .collect();
    assert_eq!(born.len(), 1);
    let (_, parents) = born[0];
    assert!(parents.contains(&a) && parents.contains(&b));
    let e = w.config.actions.endowment;
    assert!(w.bodies.grain[slot(&w, a)] < ga - e / 2.0 + 0.5);
    assert!(w.bodies.grain[slot(&w, b)] < gb - e / 2.0 + 0.5);

    // Too hungry.
    let c = w.place(10, 10, genome(0.5), &mut s).unwrap();
    {
        let k = slot(&w, c);
        w.bodies.grain[k] = 10.0;
    }
    s.clear();
    s.set(c, Action::Reproduce, Dir::E, Item::Grain, 0);
    let ev = w.step(&mut s);
    assert!(
        !ev.events
            .iter()
            .any(|e| matches!(e.kind, EventKind::Born { .. }))
    );
    assert!(ev.events.iter().any(|e| matches!(
        e.kind,
        EventKind::Failed {
            reason: FailReason::TooHungry,
            ..
        }
    )));
}

#[test]
fn too_young_to_breed() {
    let mut s = Script::default();
    let mut cfg = quiet_config();
    cfg.actions.maturity_days = 2.0;
    let mut w = world(cfg, Kind::Plains);
    let a = w.place(5, 5, genome(0.5), &mut s).unwrap();
    let breed = |w: &mut World, s: &mut Script| {
        let k = slot(w, a);
        w.bodies.grain[k] = 100.0;
        w.bodies.fruit[k] = 100.0;
        s.clear();
        s.set(a, Action::Reproduce, Dir::E, Item::Grain, 0);
        w.step(s)
    };
    let ev = breed(&mut w, &mut s);
    assert!(ev.events.iter().any(|e| matches!(
        e.kind,
        EventKind::Failed {
            reason: FailReason::TooYoung,
            ..
        }
    )));
    while w.tick < 2 * w.config.calendar.ticks_per_day as u64 {
        s.clear();
        w.step(&mut s);
    }
    let ev = breed(&mut w, &mut s);
    assert!(
        ev.events
            .iter()
            .any(|e| matches!(e.kind, EventKind::Born { .. }))
    );
}

#[test]
fn births_appear_after_resolution() {
    let mut s = Script::default();
    let mut w = world(quiet_config(), Kind::Plains);
    let a = w.place(5, 5, genome(0.5), &mut s).unwrap();
    s.set(a, Action::Reproduce, Dir::E, Item::Grain, 0);
    let ev = w.step(&mut s);
    let child = ev
        .events
        .iter()
        .find_map(|e| match e.kind {
            EventKind::Born { id, .. } => Some(id),
            _ => None,
        })
        .expect("born");
    s.clear();
    w.step(&mut s);
    assert!(!s.seen[0].1.contains(&child.0));
    assert!(s.seen[1].1.contains(&child.0));
}

#[test]
fn lineage_root_passes_down() {
    let mut s = Script::default();
    let mut w = world(quiet_config(), Kind::Plains);
    let founder = w.place(5, 5, genome(0.5), &mut s).unwrap();
    assert_eq!(w.bodies.lineage_root[slot(&w, founder)], founder);
    s.set(founder, Action::Reproduce, Dir::E, Item::Grain, 0);
    let child = born_in(&w.step(&mut s)).expect("child");
    s.clear();
    let ci = slot(&w, child);
    w.bodies.grain[ci] = 95.0;
    w.bodies.fruit[ci] = 95.0;
    s.set(child, Action::Reproduce, Dir::S, Item::Grain, 0);
    let grandchild = born_in(&w.step(&mut s)).expect("grandchild");
    assert_eq!(w.bodies.lineage_root[slot(&w, grandchild)], founder);
}

#[test]
fn two_parent_child_takes_the_initiators_root() {
    // Over many seeded ticks, the root always matches whichever parent was resolved first.
    let mut first_root_counts = [0, 0];
    for t in 0..40u64 {
        let mut s = Script::default();
        let mut w = world(quiet_config(), Kind::Plains);
        w.tick = t * 97;
        let a = w.place(5, 5, genome(0.5), &mut s).unwrap();
        let b = w.place(6, 5, genome(0.5), &mut s).unwrap();
        s.set(a, Action::Reproduce, Dir::E, Item::Grain, 0);
        s.set(b, Action::Reproduce, Dir::W, Item::Grain, 0);
        let ev = w.step(&mut s);
        let (child, parents) = ev
            .events
            .iter()
            .find_map(|e| match e.kind {
                EventKind::Born { id, parents, .. } => Some((id, parents)),
                _ => None,
            })
            .unwrap();
        // parents[0] is the initiator (resolved first).
        let root = w.bodies.lineage_root[slot(&w, child)];
        assert_eq!(root, parents[0]);
        first_root_counts[(root == a) as usize] += 1;
        let _ = b;
    }
    assert!(
        first_root_counts[0] > 5 && first_root_counts[1] > 5,
        "{first_root_counts:?}"
    );
}

#[test]
fn dependents_cannot_gather_but_can_eat() {
    let mut s = Script::default();
    let mut cfg = quiet_config();
    cfg.engine.childhood = true;
    let mut w = world(cfg, Kind::Plains);
    let mut g = genome(0.5);
    g.traits.childhood_days = 2.0;
    let a = w.place(5, 5, g, &mut s).unwrap();
    let k = slot(&w, a);
    w.bodies.inv[k] = [3.0, 0.0, 0.0];
    w.bodies.grain[k] = 10.0;
    s.set(a, Action::Gather, Dir::N, Item::Grain, 0);
    let ev = w.step(&mut s);
    assert!(ev.events.iter().any(|e| matches!(
        e.kind,
        EventKind::Failed {
            reason: FailReason::TooYoung,
            ..
        }
    )));
    s.clear();
    s.set(a, Action::Eat, Dir::N, Item::Grain, 0);
    let before = w.bodies.grain[slot(&w, a)];
    w.step(&mut s);
    assert!(w.bodies.grain[slot(&w, a)] > before);
    let o = &s.last_obs[&a.0];
    let so = w.layout().self_offset();
    assert_eq!(o[so + observe::SELF_DEPENDENT], 1.0);
}

#[test]
fn childhood_is_inherited_within_bounds() {
    use crate::body::Traits;
    let cfg = Config::default().body;
    let mut rng = Rng::from_seed(4);
    let founders: Vec<Traits> = (0..500)
        .map(|_| Traits::random(&mut rng, &cfg, 2400))
        .collect();
    assert!(
        founders
            .iter()
            .all(|t| (0.0..=cfg.childhood_founder_days).contains(&t.childhood_days))
    );
    // A long line drifts but stays within bounds, and children resemble parents.
    let mut t = founders[0].clone();
    t.childhood_days = 60.0;
    let mut diffs = 0.0;
    for _ in 0..2000 {
        let c = Traits::inherit(&t, None, &mut rng, &cfg, 2400);
        assert!((0.0..=cfg.childhood_max_days).contains(&c.childhood_days));
        diffs += (c.childhood_days - t.childhood_days).abs();
        t = c;
    }
    let mean = diffs / 2000.0;
    assert!(mean > 1.0 && mean < 6.0, "mean step {mean}");
}

#[test]
fn hand_fed_children_take_gifts_onto_their_meters() {
    let mut s = Script::default();
    let mut cfg = lab_config();
    cfg.engine.childhood = true;
    cfg.body.childhood_min_days = 60.0;
    cfg.engine.child_hand_fed = true;
    let mut w = World::empty(cfg, flat(16, 16, Kind::Plains));
    let p = w.place(5, 5, genome(0.5), &mut s).unwrap();
    w.tick = 2000;
    let c = w.place(6, 5, genome(0.5), &mut s).unwrap();
    let (ip, ic) = (slot(&w, p), slot(&w, c));
    assert!(!w.is_dependent(ip as u32) && w.is_dependent(ic as u32));
    w.bodies.inv[ip] = [5.0, 5.0, 0.0];
    w.bodies.fruit[ic] = 95.0;
    w.bodies.grain[ic] = 50.0;
    let g0 = w.bodies.grain[ic];
    // Grain: onto the grain meter, not the pack.
    s.set(p, Action::Give, Dir::E, Item::Grain, 0);
    w.step(&mut s);
    assert!(
        w.bodies.grain[ic] > g0 + 9.0,
        "{} -> {}",
        g0,
        w.bodies.grain[ic]
    );
    assert_eq!(w.bodies.inv[ic][0], 0.0);
    // Fruit to a nearly full fruit meter: the excess is lost.
    s.clear();
    s.set(p, Action::Give, Dir::E, Item::Fruit, 0);
    w.step(&mut s);
    assert!(w.bodies.fruit[ic] <= 100.0 && w.bodies.inv[ic][1] == 0.0);
    assert!(
        w.bodies.inv[ip][1] < 4.0 && w.bodies.inv[ip][1] > 3.8,
        "the giver still spent it (less spoilage)"
    );
}

#[test]
fn children_can_starve_faster() {
    let mut s = Script::default();
    let mut cfg = lab_config();
    cfg.engine.childhood = true;
    cfg.body.childhood_min_days = 60.0;
    cfg.engine.child_starve_damage = 0.45;
    let mut w = World::empty(cfg, flat(16, 16, Kind::Plains));
    let c = w.place(5, 5, genome(0.5), &mut s).unwrap();
    let i = slot(&w, c);
    w.bodies.grain[i] = 0.0;
    let h0 = w.bodies.health[i];
    w.step(&mut s);
    assert!((h0 - w.bodies.health[i] - 0.45).abs() < 1e-4);
}

#[test]
fn hand_feeding_stops_at_the_childs_cap_and_ignores_its_pack() {
    let mut s = Script::default();
    let mut cfg = lab_config();
    cfg.engine.childhood = true;
    cfg.body.childhood_min_days = 60.0;
    cfg.engine.child_hand_fed = true;
    cfg.engine.child_meter_cap = 35.0;
    let mut w = World::empty(cfg, flat(16, 16, Kind::Plains));
    let p = w.place(5, 5, genome(0.5), &mut s).unwrap();
    w.tick = 2000;
    let c = w.place(6, 5, genome(0.5), &mut s).unwrap();
    let (ip, ic) = (slot(&w, p), slot(&w, c));
    w.bodies.inv[ip] = [5.0, 5.0, 0.0];
    w.bodies.inv[ic] = [0.0, 0.0, 20.0]; // a full pack of ore
    w.bodies.grain[ic] = 30.0;
    s.set(p, Action::Give, Dir::E, Item::Grain, 0);
    w.step(&mut s);
    assert!(
        (w.bodies.grain[ic] - 35.0).abs() < 0.2,
        "capped at 35: {}",
        w.bodies.grain[ic]
    );
    assert!(
        w.bodies.inv[ip][0] < 4.1,
        "the giver still spent a whole unit"
    );
}

#[test]
fn hand_fed_children_can_be_fed_in_small_bites() {
    let mut s = Script::default();
    let mut cfg = lab_config();
    cfg.engine.childhood = true;
    cfg.body.childhood_min_days = 60.0;
    cfg.engine.child_hand_fed = true;
    cfg.engine.child_give_amount = 0.3;
    let mut w = World::empty(cfg, flat(16, 16, Kind::Plains));
    let p = w.place(5, 5, genome(0.5), &mut s).unwrap();
    w.tick = 2000;
    let c = w.place(6, 5, genome(0.5), &mut s).unwrap();
    let (ip, ic) = (slot(&w, p), slot(&w, c));
    w.bodies.inv[ip] = [5.0, 5.0, 0.0];
    w.bodies.grain[ic] = 10.0;
    w.bodies.fruit[ic] = 50.0;
    let g0 = w.bodies.grain[ic];
    s.set(p, Action::Give, Dir::E, Item::Grain, 0);
    w.step(&mut s);
    let gained = w.bodies.grain[ic] - g0;
    // 0.3 units = 3 food, less a tick's metabolism.
    assert!(gained > 2.5 && gained < 3.01, "gained {gained}");
}

#[test]
fn courting_channel_and_contact_completion() {
    let mut cfg = quiet_config();
    cfg.engine.asexual_taper = true;
    cfg.engine.plenty_years = 0.0;
    cfg.actions.courting_ticks = 10;
    let mut s = Script::default();
    let mut w = world(cfg, Kind::Plains);
    // Two bodies two tiles apart (within 5x5 sight, not adjacent).
    let a = w.place(5, 5, genome(0.5), &mut s).unwrap();
    let b = w.place(7, 5, genome(0.5), &mut s).unwrap();

    // Tick 0: both press Reproduce while apart — no asexual birth, both start courting.
    s.set(a, Action::Reproduce, Dir::N, Item::Grain, 0);
    s.set(b, Action::Reproduce, Dir::S, Item::Grain, 0);
    let ev0 = w.step(&mut s);
    assert!(
        !ev0.events
            .iter()
            .any(|e| matches!(e.kind, EventKind::Born { .. })),
        "no solo birth after Age of Plenty"
    );
    assert_eq!(w.bodies.courting[slot(&w, a)], 10);
    assert_eq!(w.bodies.courting[slot(&w, b)], 10);

    // Tick 1: `a` observes `b` at (+2, 0) with CH_COURTING == 1.0, and walks E into contact.
    s.clear();
    s.set(a, Action::Move, Dir::E, Item::Grain, 0);
    let ev1 = w.step(&mut s);
    let l = w.layout();
    let obs_a = &s.last_obs[&a.0];
    assert!(
        (obs_a[l.tile_offset(2, 0) + observe::CH_COURTING] - 1.0).abs() < 1e-5,
        "courting neighbour must be visible on CH_COURTING"
    );
    // Moving adjacent completes conception automatically.
    let born: Vec<_> = ev1
        .events
        .iter()
        .filter_map(|e| match e.kind {
            EventKind::Born { id, parents, .. } => Some((id, parents)),
            _ => None,
        })
        .collect();
    assert_eq!(
        born.len(),
        1,
        "contact completion must produce a two-parent child"
    );
    assert!(born[0].1.contains(&a) && born[0].1.contains(&b));
    assert_eq!(w.bodies.courting[slot(&w, a)], 0);
    assert_eq!(w.bodies.courting[slot(&w, b)], 0);
}
