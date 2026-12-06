//! Bounties: work that takes two.

use super::*;

#[test]
fn a_bounty_needs_two() {
    let mut s = Script::default();
    let mut w = with_bounty();
    // One worker alone: nothing.
    let a = w.place(7, 5, genome(0.5), &mut s).unwrap();
    s.set(a, Action::Gather, Dir::E, Item::Grain, 0);
    let ev = w.step(&mut s);
    assert!(ev.events.iter().any(|e| matches!(
        e.kind,
        EventKind::Failed {
            reason: FailReason::NeedsHelp,
            ..
        }
    )));
    assert_eq!(w.bounties[0].food, 60.0);
    // Two together: both take.
    let b = w.place(8, 4, genome(0.5), &mut s).unwrap();
    s.clear();
    s.set(a, Action::Gather, Dir::E, Item::Grain, 0);
    s.set(b, Action::Gather, Dir::S, Item::Grain, 0);
    let ev = w.step(&mut s);
    let worked = ev
        .events
        .iter()
        .filter(|e| matches!(e.kind, EventKind::WorkedBounty { workers: 2, .. }))
        .count();
    assert_eq!(worked, 2);
    let take = w.config.world.bounty_take;
    assert!((w.bounties[0].food - (60.0 - 2.0 * take)).abs() < 1e-4);
    // Carried food rots a little at the end of the tick.
    assert!(w.bodies.inv[slot(&w, a)][0] >= take * 0.99);
}

#[test]
fn a_bounty_blocks_its_tile() {
    let mut s = Script::default();
    let mut w = with_bounty();
    let a = w.place(7, 5, genome(0.5), &mut s).unwrap();
    s.set(a, Action::Move, Dir::E, Item::Grain, 0);
    w.step(&mut s);
    assert_eq!(w.terrain.xy(w.bodies.pos[slot(&w, a)] as usize), (7, 5));
    assert!(w.place(8, 5, genome(0.5), &mut s).is_none());
}

#[test]
fn bounties_appear_and_expire() {
    let mut s = Script::default();
    let mut cfg = quiet_config();
    cfg.world.bounty_per_day = 3.0;
    cfg.world.bounty_days = 2;
    let mut w = World::empty(cfg, flat(32, 32, Kind::Forest));
    let mut appeared = 0;
    let mut gone = 0;
    for _ in 0..(5 * w.config.calendar.ticks_per_day) {
        for e in w.step(&mut s).events {
            match e.kind {
                EventKind::BountyAppeared { item, .. } => {
                    assert_eq!(item, Item::Fruit);
                    appeared += 1;
                }
                EventKind::BountyGone { left, .. } => {
                    assert!(left > 0.0);
                    gone += 1;
                }
                _ => {}
            }
        }
    }
    assert_eq!(appeared, 15);
    assert!(gone >= 6, "gone {gone}");
    assert!(w.bounties.len() <= 6);
}

#[test]
fn bounty_workers_count_over_a_window() {
    let mut s = Script::default();
    let mut cfg = quiet_config();
    cfg.world.bounty_window = 5;
    cfg.world.bounty_solo_take = 1.0;
    cfg.world.bounty_take = 4.0;
    cfg.world.bounty_take3 = 7.0;
    let mut w = World::empty(cfg, flat(16, 16, Kind::Plains));
    let tile = w.terrain.idx(8, 5) as u32;
    w.bounties.push(crate::world::Bounty {
        tile,
        item: Item::Grain,
        food: 100.0,
        full: 100.0,
        until: 1_000_000,
        recent: Vec::new(),
    });
    let a = w.place(7, 5, genome(0.5), &mut s).unwrap();
    let b = w.place(8, 4, genome(0.5), &mut s).unwrap();
    let c = w.place(9, 5, genome(0.5), &mut s).unwrap();
    // a alone: 1.
    s.set(a, Action::Gather, Dir::E, Item::Grain, 0);
    w.step(&mut s);
    assert!((w.bounties[0].food - 99.0).abs() < 1e-4);
    // Two ticks later b works it: a counts (within the window), so b takes 4.
    s.clear();
    w.step(&mut s);
    s.set(b, Action::Gather, Dir::S, Item::Grain, 0);
    w.step(&mut s);
    assert!((w.bounties[0].food - 95.0).abs() < 1e-4);
    // Next tick c and a work it: three in the window, 7 each.
    s.clear();
    s.set(c, Action::Gather, Dir::W, Item::Grain, 0);
    s.set(a, Action::Gather, Dir::E, Item::Grain, 0);
    w.step(&mut s);
    assert!(
        (w.bounties[0].food - 81.0).abs() < 1e-4,
        "{}",
        w.bounties[0].food
    );
}

#[test]
fn a_gather_can_work_a_bounty_on_any_side() {
    for any in [false, true] {
        let mut s = Script::default();
        let mut cfg = quiet_config();
        cfg.world.bounty_solo_take = 1.0;
        cfg.world.bounty_any_side = any;
        let mut w = World::empty(cfg, flat(16, 16, Kind::Plains));
        let tile = w.terrain.idx(8, 5) as u32;
        w.bounties.push(crate::world::Bounty {
            tile,
            item: Item::Grain,
            food: 100.0,
            full: 100.0,
            until: 1_000_000,
            recent: Vec::new(),
        });
        let a = w.place(7, 5, genome(0.5), &mut s).unwrap();
        // Facing north, away from the bounty to the east.
        s.set(a, Action::Gather, Dir::N, Item::Grain, 0);
        w.step(&mut s);
        let took = 100.0 - w.bounties[0].food;
        assert_eq!(took > 0.5, any, "any side {any}: took {took}");
    }
}
