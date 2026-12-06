//! Senses and communication: observation, faces, words and hearing.

use super::*;

#[test]
fn neighbours_hear_the_signal() {
    let mut s = Script::default();
    let mut w = world(quiet_config(), Kind::Plains);
    let a = w.place(5, 5, genome(0.5), &mut s).unwrap();
    let b = w.place(7, 6, genome(0.5), &mut s).unwrap();
    s.set(a, Action::Rest, Dir::N, Item::Grain, 3);
    w.step(&mut s);
    s.clear();
    w.step(&mut s);
    let o = &s.last_obs[&b.0];
    let l = w.layout();
    let off = l.tile_offset(-2, -1) + observe::CH_WORD;
    assert_eq!(&o[off..off + 3], &observe::word(3)[..]);
}

#[test]
fn observation_is_egocentric() {
    let mut s = Script::default();
    let cfg = quiet_config();
    let mut w = World::empty(cfg, flat(36, 36, Kind::Plains));
    let a = w.place(12, 12, genome(0.5), &mut s).unwrap();
    let b = w.place(20, 22, genome(0.5), &mut s).unwrap();
    w.step(&mut s);
    assert_eq!(s.last_obs[&a.0], s.last_obs[&b.0]);
}

#[test]
fn layout_is_consistent() {
    let l = ObsLayout::new(2);
    assert_eq!(l.len(), 25 * observe::TILE_CHANNELS + observe::SELF_LEN);
    assert_eq!(l.tile_offset(-2, -2), 0);
    assert_eq!(l.tile_offset(2, 2), 24 * observe::TILE_CHANNELS);
}

#[test]
fn faces_are_individual_and_fixed() {
    use crate::body::face;
    let a = face(7, BodyId(10));
    assert_eq!(a, face(7, BodyId(10)));
    assert!(a.iter().all(|v| (-1.0..1.0).contains(v)));
    // Distinct people look distinct, and faces spread over the whole range.
    let faces: Vec<[f32; 3]> = (0..2000).map(|k| face(7, BodyId(k))).collect();
    let mean: f32 = faces.iter().map(|f| f[0]).sum::<f32>() / faces.len() as f32;
    assert!(mean.abs() < 0.05, "mean {mean}");
    let close = faces
        .windows(2)
        .filter(|p| (0..3).all(|k| (p[0][k] - p[1][k]).abs() < 0.01))
        .count();
    assert_eq!(close, 0);
}

#[test]
fn a_neighbours_face_is_seen() {
    let mut s = Script::default();
    let mut w = world(quiet_config(), Kind::Plains);
    let a = w.place(5, 5, genome(0.5), &mut s).unwrap();
    let b = w.place(6, 5, genome(0.5), &mut s).unwrap();
    w.step(&mut s);
    let o = &s.last_obs[&a.0];
    let off = w.layout().tile_offset(1, 0) + observe::CH_FACE;
    assert_eq!(&o[off..off + 3], &crate::body::face(w.seed, b)[..]);
    // An empty tile shows no face.
    let off = w.layout().tile_offset(-1, 0) + observe::CH_FACE;
    assert_eq!(&o[off..off + 3], &[0.0; 3]);
}

#[test]
fn every_token_is_an_equally_distinct_word() {
    use crate::observe::word;
    assert_eq!(word(0), [0.0; 3]);
    let words: Vec<[f32; 3]> = (1..=8).map(word).collect();
    for (a, wa) in words.iter().enumerate() {
        assert!(wa.iter().all(|v| v.abs() == 1.0));
        for wb in &words[a + 1..] {
            assert_ne!(wa, wb);
        }
    }
    // Opposite corners: token 1 and token 8 differ in all three numbers.
    assert_eq!(word(1), [-1.0, -1.0, -1.0]);
    assert_eq!(word(8), [1.0, 1.0, 1.0]);
}

#[test]
fn a_neighbours_word_is_heard() {
    let mut s = Script::default();
    let mut w = world(quiet_config(), Kind::Plains);
    let a = w.place(5, 5, genome(0.5), &mut s).unwrap();
    let b = w.place(6, 5, genome(0.5), &mut s).unwrap();
    s.set(b, Action::Rest, Dir::N, Item::Grain, 6);
    w.step(&mut s);
    s.clear();
    w.step(&mut s);
    let o = &s.last_obs[&a.0];
    let off = w.layout().tile_offset(1, 0) + observe::CH_WORD;
    assert_eq!(&o[off..off + 3], &observe::word(6)[..]);
}

#[test]
fn a_call_is_heard_from_afar() {
    let mut s = Script::default();
    let mut w = World::empty(quiet_config(), flat(24, 24, Kind::Plains));
    let a = w.place(5, 5, genome(0.5), &mut s).unwrap();
    // Five tiles east and two south: beyond the 5x5 patch, within hearing.
    let b = w.place(10, 7, genome(0.5), &mut s).unwrap();
    s.set(b, Action::Rest, Dir::N, Item::Grain, 7);
    w.step(&mut s);
    s.clear();
    w.step(&mut s);
    let o = &s.last_obs[&a.0];
    let so = w.layout().self_offset();
    let h = &o[so + observe::SELF_HEAR_WORD..so + observe::SELF_HEAR_WORD + 3];
    assert_eq!(h, &observe::word(7)[..]);
    assert!(o[so + observe::SELF_HEAR_DX] > 0.8 && o[so + observe::SELF_HEAR_DY] > 0.3);
    assert!(o[so + observe::SELF_HEAR_NEAR] > 0.0 && o[so + observe::SELF_HEAR_NEAR] < 1.0);
    // Out of range: silence.
    let mut w = World::empty(quiet_config(), flat(24, 24, Kind::Plains));
    let mut s = Script::default();
    let a = w.place(2, 2, genome(0.5), &mut s).unwrap();
    let b = w.place(20, 20, genome(0.5), &mut s).unwrap();
    s.set(b, Action::Rest, Dir::N, Item::Grain, 7);
    w.step(&mut s);
    s.clear();
    w.step(&mut s);
    let o = &s.last_obs[&a.0];
    assert!(
        o[so + observe::SELF_HEAR_WORD..=so + observe::SELF_HEAR_KIN]
            .iter()
            .all(|v| *v == 0.0)
    );
}

#[test]
fn voice_field_diffuses_words_across_empty_tiles_and_fades_with_distance() {
    let mut s = Script::default();
    let mut cfg = quiet_config();
    cfg.world.landscape_fields = true;
    let mut w = World::empty(cfg, flat(32, 32, Kind::Plains));
    // Listener at (10, 10), speaker 4 tiles east at (14, 10) — outside 5x5 sight!
    let a = w.place(10, 10, genome(0.5), &mut s).unwrap();
    let e = w.place(14, 10, genome(0.5), &mut s).unwrap();
    let target = observe::word(3);
    for _ in 0..4 {
        s.clear();
        s.set(e, Action::Rest, Dir::N, Item::Grain, 3);
        s.set(a, Action::Rest, Dir::N, Item::Grain, 0);
        w.step(&mut s);
    }
    let l = w.layout();
    assert_eq!(l.len(), 25 * observe::TILE_CHANNELS + observe::SELF_LEN);
    let o = &s.last_obs[&a.0];
    // East edge empty tile (dx=+2, dy=0) is 2 tiles from speaker; center (0, 0) is 4 tiles away.
    let east_off = l.tile_offset(2, 0);
    let ctr_off = l.tile_offset(0, 0);
    assert_eq!(o[east_off + observe::CH_OCCUPIED], 0.0);
    let ve = [
        o[east_off + observe::CH_WORD],
        o[east_off + observe::CH_WORD + 1],
        o[east_off + observe::CH_WORD + 2],
    ];
    let vc = [
        o[ctr_off + observe::CH_WORD],
        o[ctr_off + observe::CH_WORD + 1],
        o[ctr_off + observe::CH_WORD + 2],
    ];
    // Signs match word(3) on the east empty tile, and amplitude is stronger closer to speaker.
    for k in 0..3 {
        assert!(
            ve[k] * target[k] > 0.01,
            "voice plane {k} should carry word(3) sign on empty tile: ve={ve:?} target={target:?}"
        );
        assert!(
            ve[k].abs() > vc[k].abs(),
            "voice should fade with distance: east={ve:?} vs center={vc:?}"
        );
    }
}

#[test]
fn calls_cost_food_and_fold_to_four_words() {
    let mut s = Script::default();
    let mut cfg = lab_config();
    cfg.engine.call_cost = 0.5;
    cfg.engine.alphabet = 4;
    let mut w = World::empty(cfg, flat(16, 16, Kind::Plains));
    let a = w.place(5, 5, genome(0.5), &mut s).unwrap();
    let b = w.place(9, 9, genome(0.5), &mut s).unwrap();
    s.set(a, Action::Rest, Dir::N, Item::Grain, 7);
    s.set(b, Action::Rest, Dir::N, Item::Grain, 0);
    w.step(&mut s);
    let (ia, ib) = (slot(&w, a), slot(&w, b));
    assert_eq!(w.bodies.last_signal[ia], 3, "word 7 sounds like 3");
    assert!((w.bodies.grain[ib] - w.bodies.grain[ia] - 0.5).abs() < 1e-4);
}

#[test]
fn deaf_listeners_hear_no_words() {
    let mut s = Script::default();
    let mut cfg = lab_config();
    cfg.world.landscape_fields = true;
    cfg.engine.deaf = true;
    let mut w = World::empty(cfg, flat(16, 16, Kind::Plains));
    let a = w.place(5, 5, genome(0.5), &mut s).unwrap();
    let b = w.place(7, 5, genome(0.5), &mut s).unwrap();
    s.set(a, Action::Rest, Dir::N, Item::Grain, 1);
    s.set(b, Action::Rest, Dir::N, Item::Grain, 2);
    w.step(&mut s);
    s.clear();
    w.step(&mut s);
    let l = w.layout();
    let o = &s.last_obs[&a.0];
    let t = l.tile_offset(2, 0);
    assert_eq!(
        &o[t + observe::CH_WORD..t + observe::CH_WORD + 3],
        &[0.0; 3]
    );
    let me = &o[l.self_offset()..];
    assert_eq!(me[observe::SELF_HEAR_NEAR], 0.0);
}

#[test]
fn hide_health_zeroes_neighbour_health_channel() {
    let mut s = Script::default();
    let mut cfg = lab_config();
    cfg.engine.hide_health = true;
    let mut w = World::empty(cfg, flat(16, 16, Kind::Plains));
    let a = w.place(5, 5, genome(0.5), &mut s).unwrap();
    let _b = w.place(6, 5, genome(0.5), &mut s).unwrap();
    w.step(&mut s);
    let l = w.layout();
    assert_eq!(l.tc(), observe::TILE_CHANNELS);
    let o = &s.last_obs[&a.0];
    let t = l.tile_offset(1, 0);
    assert_eq!(o[t + observe::CH_OCCUPIED], 1.0);
    assert_eq!(o[t + observe::CH_HEALTH], 0.0);
}

#[test]
fn infants_are_slow_cheap_to_hear_and_can_be_muted() {
    let mut s = Script::default();
    let mut cfg = lab_config();
    cfg.engine.childhood = true;
    cfg.body.childhood_min_days = 60.0;
    cfg.engine.child_move_every = 3;
    cfg.engine.call_cost = 0.5;
    cfg.engine.child_call_cost = 0.0;
    let mut w = World::empty(cfg.clone(), flat(16, 16, Kind::Plains));
    let c = w.place(5, 5, genome(0.5), &mut s).unwrap();
    assert!(w.is_dependent(slot(&w, c) as u32));
    let mut moved = 0;
    let g0 = w.bodies.grain[slot(&w, c)];
    for _ in 0..6 {
        s.clear();
        s.set(
            c,
            Action::Move,
            if moved % 2 == 0 { Dir::E } else { Dir::W },
            Item::Grain,
            2,
        );
        let ev = w.step(&mut s);
        moved += ev
            .events
            .iter()
            .filter(|e| matches!(e.kind, EventKind::Moved { .. }))
            .count();
    }
    assert_eq!(moved, 2, "a child moves only every third tick");
    // Calling was free for the child: it paid only metabolism and moves.
    let i = slot(&w, c);
    assert_eq!(w.bodies.last_signal[i], 2);
    assert!(g0 - w.bodies.grain[i] < 6.0 * 0.2);
    // Muted infants are silent.
    cfg.engine.child_mute = true;
    let mut w = World::empty(cfg, flat(16, 16, Kind::Plains));
    let c = w.place(5, 5, genome(0.5), &mut s).unwrap();
    s.clear();
    s.set(c, Action::Rest, Dir::N, Item::Grain, 3);
    w.step(&mut s);
    assert_eq!(w.bodies.last_signal[slot(&w, c)], 0);
}

#[test]
fn five_new_sensory_inputs_are_populated() {
    // 24x24 world: west half plains, east half forest (so center at x=10 sees forest on E horizon).
    let mut kind = vec![Kind::Plains; 24 * 24];
    for y in 0..24 {
        for x in 14..24 {
            kind[y * 24 + x] = Kind::Forest;
        }
    }
    let terrain = Terrain::from_kinds(24, 24, kind, vec![false; 24 * 24]);
    let mut cfg = quiet_config();
    cfg.engine.childhood = true;
    cfg.body.childhood_min_days = 60.0;
    let mut w = World::empty(cfg, terrain);
    let mut s = Script::default();

    // Place adult `a` at (10, 12) and newborn dependent `b` at (11, 12).
    let a = w.place(10, 12, genome(0.5), &mut s).unwrap();
    w.tick = 1000;
    let b = w.place(11, 12, genome(0.5), &mut s).unwrap();
    // Drop a grain+ore cache at (9, 12) (west of `a`).
    let cache_tile = w.terrain.idx(9, 12) as u32;
    w.caches.push((cache_tile, [5.0, 0.0, 2.0]));

    // Tick 1: `a` chooses Give/Fruit/E; `b` faces W (directly toward `a`).
    s.set(a, Action::Give, Dir::E, Item::Fruit, 0);
    s.set(b, Action::Rest, Dir::W, Item::Grain, 0);
    w.step(&mut s);
    // Tick 2: observe results of Tick 1.
    s.clear();
    w.step(&mut s);

    let l = w.layout();
    let o = &s.last_obs[&a.0];
    let so = l.self_offset();

    // 1. Efference copy of `a`'s last action (Give), item (Fruit), dir (E = (+1, 0)).
    assert_eq!(
        &o[so + observe::SELF_LAST_ACTION..so + observe::SELF_LAST_ACTION + 3],
        &observe::word(Action::Give as u8)
    );
    assert_eq!(o[so + observe::SELF_LAST_ITEM + Item::Fruit as usize], 1.0);
    assert_eq!(o[so + observe::SELF_LAST_ITEM + Item::Grain as usize], 0.0);
    assert_eq!(o[so + observe::SELF_LAST_DIR_DX], 1.0);
    assert_eq!(o[so + observe::SELF_LAST_DIR_DY], 0.0);

    // 2 & 3. Neighbour `b` at (+1, 0) is dependent and facing `a` (+1.0).
    let east = l.tile_offset(1, 0);
    assert_eq!(o[east + observe::CH_DEPENDENT], 1.0);
    assert!((o[east + observe::CH_FACING_ME] - 1.0).abs() < 1e-5);

    // 4. Per-item cache at (-1, 0): grain > 0, fruit == 0, ore > 0.
    let west = l.tile_offset(-1, 0);
    assert!(o[west + observe::CH_CACHE_GRAIN] > 0.0);
    assert_eq!(o[west + observe::CH_CACHE_FRUIT], 0.0);
    assert!(o[west + observe::CH_CACHE_ORE] > 0.0);

    // 5. Coarse terrain horizon: E cone sees forest, W cone sees 0 forest.
    let e_forest = o[so + observe::SELF_HORIZON + 4 * Dir::E as usize + 1];
    let w_forest = o[so + observe::SELF_HORIZON + 4 * Dir::W as usize + 1];
    assert!(
        e_forest > 0.5,
        "expected forest on E horizon, got {e_forest}"
    );
    assert_eq!(w_forest, 0.0);
}
