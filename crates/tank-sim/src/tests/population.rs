//! Population: determinism, extinction, the Age of Plenty, migrants and the hall of fame.

use super::*;

#[test]
fn thread_count_does_not_matter() {
    let a = hash_run(1, 5000);
    let b = hash_run(8, 5000);
    assert_eq!(a, b);
}

#[test]
fn random_controller_drives_bodies_for_ten_thousand_ticks() {
    let mut ctrl = RandomController;
    let mut cfg = Config::default();
    cfg.world.width = 96;
    cfg.world.height = 96;
    let mut w = World::new(cfg, &mut ctrl).unwrap();
    for _ in 0..10_000 {
        w.step(&mut ctrl);
    }
    assert!(w.population() >= w.config.engine.population_floor);
}

#[test]
fn extinction_is_prevented() {
    let mut s = Script::default();
    let mut cfg = quiet_config();
    cfg.engine.population_floor = 50;
    let mut w = World::empty(cfg, flat(32, 32, Kind::Plains));
    let ev = w.step(&mut s);
    let arrivals = ev
        .events
        .iter()
        .filter(|e| matches!(e.kind, EventKind::MigrantArrived { .. }))
        .count();
    assert_eq!(arrivals, 50);
    assert_eq!(w.population(), 50);
}

#[test]
fn extinction_is_allowed() {
    let mut s = Script::default();
    let mut w = World::empty(quiet_config(), flat(32, 32, Kind::Plains));
    for _ in 0..5 {
        w.step(&mut s);
    }
    assert_eq!(w.population(), 0);
}

#[test]
fn plenty_eases_out() {
    let mut cfg = quiet_config();
    cfg.engine.plenty_years = 4.0;
    cfg.engine.plenty_taper_years = 2.0;
    cfg.engine.plenty_factor = 0.4;
    cfg.engine.plenty_mode = "fixed".into();
    let mut w = world(cfg, Kind::Plains);
    let y = w.ticks_per_year();
    let at = |w: &mut World, t: u64| {
        w.tick = t;
        w.plenty.tick(&w.config.engine, t, y);
        w.metabolism_factor()
    };
    assert_eq!(at(&mut w, y), 0.4);
    assert!(
        (at(&mut w, 3 * y) - 0.7).abs() < 1e-3,
        "halfway through the taper"
    );
    assert!(at(&mut w, 4 * y - 1) > 0.99);
    assert_eq!(at(&mut w, 4 * y), 1.0);
}

#[test]
fn asexual_taper_follows_age_of_plenty() {
    let mut cfg = quiet_config();
    cfg.engine.asexual_taper = true;
    cfg.engine.plenty_years = 10.0;
    cfg.engine.plenty_taper_years = 4.0;
    cfg.engine.plenty_mode = "fixed".into();
    let mut w = world(cfg, Kind::Plains);
    let tpy = w.ticks_per_year();
    let at = |w: &mut World, t: u64| {
        w.tick = t;
        w.plenty.tick(&w.config.engine, t, tpy);
        w.asexual_chance()
    };

    assert_eq!(at(&mut w, 0), 1.0);
    assert!((at(&mut w, 6 * tpy) - 1.0).abs() < 1e-5); // start of taper
    assert!((at(&mut w, 8 * tpy) - 0.5).abs() < 1e-5); // midpoint of taper
    assert_eq!(at(&mut w, 10 * tpy), 0.0); // end of Age of Plenty
    assert_eq!(at(&mut w, 20 * tpy), 0.0);
}

/// an earned fade waits for `plenty_years`, then for a streak of good years;
/// a bad year pauses it without reversing it; the cap forces it.
#[test]
fn earned_plenty_fades_only_when_people_cope() {
    use crate::plenty::{Change, Plenty};
    let e = crate::config::EngineConfig {
        plenty_mode: "earned".into(),
        plenty_years: 6.0,
        plenty_taper_years: 2.0,
        plenty_streak_years: 3,
        plenty_max_years: 40.0,
        ..Default::default()
    };
    let tpy = 100u64;
    let mut p = Plenty::new(&e);
    // One year: `adults` living all year, `hunger` adult hunger deaths, births, deaths, migrants.
    let year = |p: &mut Plenty,
                y: u64,
                adults: u64,
                hunger: u32,
                births: u32,
                deaths: u32,
                migrants: u32| {
        for _ in 0..hunger {
            p.note_death(true);
        }
        for _ in hunger..deaths {
            p.note_death(false);
        }
        for _ in 0..births {
            p.note_birth();
        }
        for _ in 0..migrants {
            p.note_migrant();
        }
        let mut changes = Vec::new();
        for t in (y - 1) * tpy + 1..=y * tpy {
            if t % 10 == 0 {
                p.note_adults(adults, 10);
            }
            changes.push(p.tick(&e, t, tpy));
        }
        changes
    };
    // Years 1-4 are hard: baseline adult hunger 1.0 per adult-year, no replacement.
    for y in 1..=4 {
        year(&mut p, y, 50, 50, 10, 100, 90);
    }
    assert!(
        (p.baseline.unwrap() - 1.0).abs() < 0.05,
        "baseline {:?}",
        p.baseline
    );
    // Years 5-7 are good, but plenty_years (6) is not yet reached at year 5: the fade begins
    // at the end of year 7, the third good year in a row.
    for y in 5..=6 {
        year(&mut p, y, 50, 10, 100, 100, 5);
        assert_eq!(p.level, 1.0, "year {y}");
    }
    let ch = year(&mut p, 7, 50, 10, 100, 100, 5);
    assert!(ch.contains(&Change::BeganToFade));
    assert!(p.level < 1.0);
    // A bad year (hunger back up) pauses the fade but never raises the level.
    let before = p.level;
    year(&mut p, 8, 50, 50, 100, 100, 5);
    let paused = p.level;
    assert!(paused <= before);
    year(&mut p, 9, 50, 50, 100, 100, 5);
    assert_eq!(p.level, paused, "a failed year holds the level");
    // Three good years restart it; it then runs to the end.
    for y in 10..=12 {
        year(&mut p, y, 50, 10, 100, 100, 5);
    }
    let mut ended = false;
    for y in 13..=16 {
        ended |= year(&mut p, y, 50, 10, 100, 100, 5).contains(&Change::Ended);
    }
    assert!(ended && p.level == 0.0 && p.ended.is_some());

    // The cap: a world that never copes still leaves plenty at `plenty_max_years`.
    let mut q = Plenty::new(&e);
    for y in 1..=39 {
        year(&mut q, y, 50, 50, 10, 100, 90);
    }
    assert_eq!(q.level, 1.0);
    for y in 40..=43 {
        year(&mut q, y, 50, 50, 10, 100, 90);
    }
    assert_eq!(q.level, 0.0, "forced at the cap");
}

#[test]
fn hall_of_fame_migrants_prefer_fertile_and_avoid_celibate_lock() {
    let mut cfg = quiet_config();
    cfg.engine.population_floor = 20;
    cfg.engine.hall_of_fame = 8;
    let mut s = Script::default();
    let mut w = world(cfg, Kind::Plains);

    // Seed hall with only infertile (children == 0) entries.
    w.hall.push(crate::world::HallEntry {
        score: 5000.0,
        id: BodyId(1),
        children: 0,
        raised: 0,
        genome: genome(0.2),
    });
    w.hall.push(crate::world::HallEntry {
        score: 4000.0,
        id: BodyId(2),
        children: 0,
        raised: 0,
        genome: genome(0.8),
    });
    let ev = w.step(&mut s);
    let arrived: Vec<bool> = ev
        .events
        .iter()
        .filter_map(|e| match e.kind {
            EventKind::MigrantArrived { from_hall, .. } => Some(from_hall),
            _ => None,
        })
        .collect();
    assert_eq!(arrived.len(), 20);
    assert!(
        arrived.iter().any(|&f| !f),
        "infertile hall must still inject fresh random migrants"
    );

    // Now add fertile entries and respawn at the floor: all migrants should come from hall.
    let mut cfg2 = quiet_config();
    cfg2.engine.population_floor = 10;
    let mut w2 = world(cfg2, Kind::Plains);
    w2.hall.push(crate::world::HallEntry {
        score: 9000.0,
        id: BodyId(1),
        children: 0,
        raised: 0,
        genome: genome(0.05),
    });
    w2.hall.push(crate::world::HallEntry {
        score: 5000.0,
        id: BodyId(2),
        children: 3,
        raised: 0,
        genome: genome(0.95),
    });
    w2.hall.push(crate::world::HallEntry {
        score: 4500.0,
        id: BodyId(3),
        children: 2,
        raised: 0,
        genome: genome(0.95),
    });
    let ev2 = w2.step(&mut s);
    let arrived2: Vec<bool> = ev2
        .events
        .iter()
        .filter_map(|e| match e.kind {
            EventKind::MigrantArrived { from_hall, .. } => Some(from_hall),
            _ => None,
        })
        .collect();
    assert_eq!(arrived2.len(), 10);
    assert!(
        arrived2.iter().all(|&f| f),
        "fertile hall should supply all migrants"
    );
    // All migrants should inherit from the fertile entries (grain_skill ~ 0.95), not the celibate 0.05 entry.
    for sl in w2.bodies.living() {
        let g = w2.bodies.genome[sl as usize].traits.grain_skill;
        assert!(
            g > 0.6,
            "expected fertile hall grain_skill near 0.95, got {g}"
        );
    }
}

#[test]
fn hall_clears_on_plenty_end_decays_and_prefers_raised() {
    let mut cfg = quiet_config();
    cfg.engine.plenty_mode = "fixed".into();
    cfg.engine.plenty_years = 1.0;
    cfg.engine.plenty_taper_years = 0.0;
    let mut s = Script::default();
    let mut w = world(cfg, Kind::Plains);
    let tpy = w.ticks_per_year();
    w.hall.push(crate::world::HallEntry {
        score: 1000.0,
        id: BodyId(1),
        children: 10,
        raised: 0,
        genome: genome(0.1),
    });
    // Stepping across the end of Age of Plenty clears the hall.
    w.tick = tpy;
    w.step(&mut s);
    assert!(
        w.hall.is_empty(),
        "hall should clear when Age of Plenty ends"
    );

    // Yearly decay reduces existing hall scores by 10%.
    w.hall.push(crate::world::HallEntry {
        score: 1000.0,
        id: BodyId(2),
        children: 10,
        raised: 0,
        genome: genome(0.1),
    });
    w.tick = 2 * tpy;
    w.step(&mut s);
    assert!((w.hall[0].score - 900.0).abs() < 1e-3);

    // Migrants prefer entries with raised > 0 over entries with only births (raised == 0).
    let mut cfg2 = quiet_config();
    cfg2.engine.population_floor = 8;
    let mut w2 = world(cfg2, Kind::Plains);
    w2.hall.push(crate::world::HallEntry {
        score: 9000.0,
        id: BodyId(1),
        children: 50,
        raised: 0,
        genome: genome(0.05),
    });
    w2.hall.push(crate::world::HallEntry {
        score: 2000.0,
        id: BodyId(2),
        children: 2,
        raised: 2,
        genome: genome(0.95),
    });
    w2.step(&mut s);
    for sl in w2.bodies.living() {
        let g = w2.bodies.genome[sl as usize].traits.grain_skill;
        assert!(
            g > 0.6,
            "expected raised-parent grain_skill near 0.95, got {g}"
        );
    }
}
