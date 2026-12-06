//! Terrain, seasons, growth and food keeping.

use super::*;

#[test]
fn winter_is_lean() {
    let mut cfg = quiet_config();
    cfg.world.grain_regrowth = 0.0005;
    let tps = 600;
    let mut summer = world(cfg.clone(), Kind::Plains);
    let mut winter = world(cfg, Kind::Plains);
    let tile = summer.terrain.idx(5, 5);
    summer.stock[tile] = 0.0;
    winter.stock[tile] = 0.0;
    summer.tick = tps; // start of summer
    winter.tick = 3 * tps; // start of winter
    for _ in 0..tps {
        summer.regrow();
        winter.regrow();
        summer.tick += 1;
        winter.tick += 1;
    }
    assert!(summer.stock[tile] > winter.stock[tile] * 2.0);
}

#[test]
fn ore_is_slow() {
    let mut w = world(quiet_config(), Kind::Mountain);
    let tile = w.terrain.idx(5, 5);
    w.stock[tile] = 0.0;
    for _ in 0..2400 {
        w.regrow();
        w.tick += 1;
    }
    assert!(w.stock[tile] < w.cap[tile]);
    assert!(w.stock[tile] > 0.0);
}

#[test]
fn riverside_farms_grow_faster() {
    let cfg = quiet_config();
    let mut t = flat(32, 16, Kind::Plains);
    let r = t.idx(3, 8);
    t.river[r] = true;
    t.compute_growth_boost(cfg.world.river_boost, cfg.world.river_boost_radius);
    let mut w = World::empty(cfg, t);
    let near = w.terrain.idx(4, 8);
    let far = w.terrain.idx(25, 8);
    w.stock[near] = 0.0;
    w.stock[far] = 0.0;
    for _ in 0..300 {
        w.regrow();
        w.tick += 1;
    }
    assert!(w.stock[near] > w.stock[far]);
}

#[test]
fn plains_grow_grain_only_and_stocks_respect_caps() {
    let mut ctrl = RandomController;
    let mut cfg = Config::default();
    cfg.world.width = 96;
    cfg.world.height = 96;
    cfg.engine.founders = 100;
    let mut w = World::new(cfg, &mut ctrl).unwrap();
    for _ in 0..200 {
        w.step(&mut ctrl);
    }
    for i in 0..w.terrain.len() {
        assert!(w.stock[i] <= w.cap[i] + 1e-4);
        if w.terrain.river[i] || !w.terrain.kind[i].is_land() {
            assert_eq!(w.cap[i], 0.0);
        }
    }
    assert!(w.cap.iter().any(|&c| c > 0.0));
}

#[test]
fn food_rots_ore_keeps() {
    let mut s = Script::default();
    let mut cfg = quiet_config();
    cfg.body.metabolism_cost = 0.0;
    let mut w = world(cfg, Kind::Plains);
    let id = w.place(5, 5, genome(0.5), &mut s).unwrap();
    {
        let k = slot(&w, id);
        w.bodies.inv[k] = [5.0, 5.0, 5.0];
    }
    for _ in 0..600 {
        w.step(&mut s);
    }
    let inv = w.bodies.inv[slot(&w, id)];
    assert!(inv[0] < 5.0 && inv[1] < 5.0);
    assert_eq!(inv[2], 5.0);
}

#[test]
fn founders_are_placed_on_land() {
    let mut ctrl = RandomController;
    let cfg = Config::default();
    let w = World::new(cfg, &mut ctrl).unwrap();
    assert_eq!(w.population(), 500);
    let tiles: BTreeSet<u32> = w
        .bodies
        .living()
        .map(|s| w.bodies.pos[s as usize])
        .collect();
    assert_eq!(tiles.len(), 500);
    for &t in &tiles {
        assert!(w.terrain.kind[t as usize].is_land());
    }
}

#[test]
fn putting_food_down() {
    let mut s = Script::default();
    let mut w = world(quiet_config(), Kind::Plains);
    let a = w.place(5, 5, genome(0.5), &mut s).unwrap();
    let k = slot(&w, a);
    w.bodies.inv[k] = [5.0, 0.0, 0.0];
    s.set(a, Action::Give, Dir::E, Item::Grain, 0);
    let ev = w.step(&mut s);
    let tile = w.terrain.idx(6, 5);
    let cache = w.cache_at(tile).expect("a cache on the tile");
    assert!(cache[0] > 0.9 && cache[0] <= 1.0);
    assert!((w.bodies.inv[slot(&w, a)][0] - 4.0).abs() < 0.1);
    assert!(ev.events.iter().any(|e| matches!(
        e.kind,
        EventKind::PutDown { id, item: Item::Grain, .. } if id == a
    )));
}

#[test]
fn nobody_there_on_deep_water() {
    let mut s = Script::default();
    let mut w = world(quiet_config(), Kind::Plains);
    let a = w.place(1, 5, genome(0.5), &mut s).unwrap();
    let k = slot(&w, a);
    w.bodies.inv[k] = [5.0, 0.0, 0.0];
    s.set(a, Action::Give, Dir::W, Item::Grain, 0);
    let ev = w.step(&mut s);
    assert!(w.caches.is_empty());
    assert!(ev.events.iter().any(|e| matches!(
        e.kind,
        EventKind::Failed {
            reason: FailReason::NobodyThere,
            ..
        }
    )));
}

#[test]
fn a_glut() {
    let mut s = Script::default();
    let mut w = world(quiet_config(), Kind::Plains);
    let a = w.place(5, 5, genome(0.5), &mut s).unwrap();
    let b = w.place(9, 9, genome(0.5), &mut s).unwrap();
    s.set(a, Action::Gather, Dir::N, Item::Grain, 0);
    let spring = gathered(&w.step(&mut s));
    // The first day of summer: the grain glut.
    w.tick = crate::calendar::ticks_per_season(&w.config.calendar);
    s.clear();
    s.set(b, Action::Gather, Dir::N, Item::Grain, 0);
    let summer = gathered(&w.step(&mut s));
    assert!(spring > 0.0);
    let f = w.config.world.glut_factor;
    assert!(
        (summer / spring - f).abs() < 0.05,
        "spring {spring} summer {summer}"
    );
}

#[test]
fn the_hills_keep_food() {
    let mut w = world(quiet_config(), Kind::Plains);
    let hill = w.terrain.idx(8, 8);
    w.terrain.kind[hill] = Kind::Mountain;
    let plain = w.terrain.idx(4, 4) as u32;
    w.caches = vec![(plain, [10.0, 0.0, 0.0]), (hill as u32, [10.0, 0.0, 0.0])];
    w.caches.sort_by_key(|c| c.0);
    for _ in 0..10 * w.config.calendar.ticks_per_day {
        w.metabolise();
    }
    let p = w.cache_at(plain as usize).map_or(0.0, |c| c[0]);
    let h = w.cache_at(hill).map_or(0.0, |c| c[0]);
    assert!(p < 6.0, "plains cache {p}");
    assert!(h > 9.0, "mountain cache {h}");
}
