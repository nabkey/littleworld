use super::*;
use tank_sim::observe::{
    CH_WORD, ObsLayout, SELF_HEAR_DX, SELF_HEAR_KIN, SELF_HEAR_NEAR, SELF_HEAR_WORD, word,
};

fn genome(seed: u64) -> (Genome, Config) {
    let c = Config::default();
    let ctrl = Neural2Controller::new(&c);
    let mut rng = Rng::from_seed(seed);
    (
        Genome {
            traits: tank_sim::Traits {
                kin: [1.0, 0.0],
                grain_skill: 0.5,
                lifespan: 1_000,
                childhood_days: 30.0,
                surname: String::new(),
            },
            mind: ctrl.random_mind(&mut rng),
        },
        c,
    )
}

fn run(lab: &mut Lab, ticks: u32) {
    for _ in 0..ticks {
        lab.step();
    }
}

#[test]
fn the_subject_is_a_grown_adult_and_children_are_dependent() {
    let (g, c) = genome(1);
    let mut lab = Lab::new(g, &c, 1);
    let s = lab.subject_slot().unwrap();
    assert!(!lab.world().is_dependent(s));
    let id = lab.add_person(3, 3, Role::Child, Kinship::Kin, 2).unwrap();
    let idle = lab
        .add_person(5, 5, Role::Idle, Kinship::Stranger, 0)
        .unwrap();
    run(&mut lab, 50);
    let w = lab.world();
    assert!(w.is_dependent(w.slot_of(BodyId(id)).unwrap()));
    assert!(!w.is_dependent(w.slot_of(BodyId(idle)).unwrap()));
    assert!(!w.is_dependent(lab.subject_slot().unwrap()));
    // The child calls its word every tick.
    assert_eq!(
        w.bodies.last_signal[w.slot_of(BodyId(id)).unwrap() as usize],
        2
    );
}

#[test]
fn every_scene_builds_and_runs_the_same_twice() {
    let (g, c) = genome(2);
    for (id, _) in scenes::SCENES {
        let mut a = Lab::new(g.clone(), &c, 5);
        let mut b = Lab::new(g.clone(), &c, 5);
        assert!(scenes::build(&mut a, id, 2), "{id}");
        scenes::build(&mut b, id, 2);
        run(&mut a, 60);
        run(&mut b, 60);
        assert_eq!(a.world().state_hash(), b.world().state_hash(), "{id}");
        assert!(a.subject_slot().is_some(), "{id}: subject died");
        assert_eq!(a.seen().len(), a.world().layout().len());
    }
    assert!(!scenes::build(&mut Lab::new(g, &c, 5), "nope", 2));
}

#[test]
fn hearing_filters_change_only_the_word_inputs() {
    let l = ObsLayout::new(2);
    let mut o: Vec<f32> = (0..l.len()).map(|i| (i % 7) as f32 * 0.1 - 0.3).collect();
    let at = l.tile_offset(1, 0) + CH_WORD;
    o[at..at + 3].copy_from_slice(&word(2));
    let intact = o.clone();
    let mut babel = o.clone();
    filter_hearing(&mut babel, &l, Hearing::Babel);
    let mut deaf = o.clone();
    filter_hearing(&mut deaf, &l, Hearing::Deaf);
    // Babel: w2 now sounds like w1, at the same loudness; nothing else changes.
    assert_eq!(&babel[at..at + 3], &word(1));
    let s = l.self_offset();
    for i in 0..l.len() {
        let in_word = (0..l.tiles()).any(|t| {
            let w = t * l.tc() + CH_WORD;
            (w..w + 3).contains(&i)
        }) || (s + SELF_HEAR_WORD..s + SELF_HEAR_WORD + 3).contains(&i);
        let in_hear = (s + SELF_HEAR_DX..=s + SELF_HEAR_KIN).contains(&i);
        if !in_word {
            assert_eq!(babel[i], intact[i], "babel changed input {i}");
        }
        if !in_word && !in_hear {
            assert_eq!(deaf[i], intact[i], "deaf changed input {i}");
        } else {
            assert_eq!(deaf[i], 0.0);
        }
    }
    assert_eq!(deaf[s + SELF_HEAR_NEAR], 0.0);
    // No word sounds like itself after the Babel rotation.
    for t in 1..=8u8 {
        let mut w = word(t);
        super::senses::babel(&mut w);
        assert_ne!(w, word(t), "w{t}");
        assert!((1..=8u8).any(|u| word(u) == w));
    }
}

#[test]
fn a_distant_voice_reaches_the_subject_only_through_the_field() {
    let (g, c) = genome(3);
    let mut lab = Lab::new(g, &c, 3);
    scenes::build(&mut lab, "distant-voice", 2);
    run(&mut lab, 20);
    let l = lab.world().layout();
    let seen = lab.seen();
    let east = l.tile_offset(2, 0) + CH_WORD;
    let west = l.tile_offset(-2, 0) + CH_WORD;
    let loud = |at: usize| seen[at..at + 3].iter().map(|v| v.abs()).sum::<f32>();
    assert!(
        loud(east) > 0.0,
        "the voice wave reaches the east edge of sight"
    );
    assert!(loud(east) > loud(west));
    assert_eq!(lab.view().subject.unwrap().home, (SIZE / 2, SIZE / 2));
    lab.settings.hearing = Hearing::Deaf;
    run(&mut lab, 1);
    assert_eq!(loud_of(lab.seen(), east), 0.0);
}

fn loud_of(seen: &[f32], at: usize) -> f32 {
    seen[at..at + 3].iter().map(|v| v.abs()).sum()
}

#[test]
fn hold_still_keeps_the_subject_home_and_tools_edit_tiles() {
    let (g, c) = genome(4);
    let mut lab = Lab::new(g, &c, 4);
    lab.settings.hold_still = true;
    run(&mut lab, 30);
    let v = lab.view();
    let s = v.subject.as_ref().unwrap();
    assert_eq!((s.x, s.y), (SIZE / 2, SIZE / 2));
    drop(v);
    let k = Kinship::Kin;
    assert!(
        lab.apply(Tool::parse("bounty-grain", 0, k, 1.0).unwrap(), 3, 3)
            .is_ok()
    );
    assert!(
        lab.apply(Tool::parse("bounty-grain", 0, k, 1.0).unwrap(), 3, 3)
            .is_err()
    );
    assert!(
        lab.apply(Tool::parse("water", 0, k, 1.0).unwrap(), 4, 4)
            .is_ok()
    );
    assert!(
        lab.apply(Tool::parse("idle", 0, k, 1.0).unwrap(), 4, 4)
            .is_err()
    );
    assert!(
        lab.apply(Tool::parse("idle", 3, k, 1.0).unwrap(), 6, 6)
            .is_ok()
    );
    assert!(
        lab.apply(Tool::parse("voice", 5, k, 0.5).unwrap(), 8, 8)
            .is_ok()
    );
    assert_eq!(lab.actors.len(), 1);
    assert_eq!(lab.sources.len(), 1);
    for (x, y) in [(3, 3), (6, 6), (8, 8)] {
        assert!(lab.apply(Tool::Erase, x, y).is_ok());
    }
    assert!(lab.actors.is_empty() && lab.sources.is_empty());
    assert!(lab.world().bounties.is_empty());
    assert!(lab.apply(Tool::Erase, 9, 9).is_err());
    assert!(lab.apply(Tool::MoveSubject, 2, 2).is_ok());
    run(&mut lab, 3);
    let s = lab.subject_slot().unwrap();
    assert_eq!(
        lab.world()
            .terrain
            .xy(lab.world().bodies.pos[s as usize] as usize),
        (2, 2)
    );
    assert_eq!(lab.terrain_codes()[lab.world().terrain.idx(4, 4)], 0);
    assert_eq!(lab.field("voice").len(), (SIZE * SIZE) as usize);
}

#[test]
fn swapping_or_resetting_the_mind_keeps_the_scene() {
    let (g, c) = genome(5);
    let mut lab = Lab::new(g, &c, 5);
    scenes::build(&mut lab, "giver-striker", 2);
    run(&mut lab, 120);
    let gifts: u32 = lab.actors.iter().map(|a| a.gifts_from).sum();
    assert!(gifts > 0, "the giver gave");
    lab.reset_mind();
    let (g2, _) = genome(6);
    lab.swap_subject(g2);
    run(&mut lab, 10);
    assert_eq!(lab.actors.len(), 2);
    assert!(lab.subject_slot().is_some());
    lab.reset_counts();
    assert_eq!(lab.totals, Totals::default());
}

#[test]
fn seasons_jump_forward() {
    let (g, c) = genome(7);
    let mut lab = Lab::new(g, &c, 7);
    assert_eq!(lab.season(), 0);
    let t = lab.world().tick;
    lab.jump_to_season(3);
    assert_eq!(lab.season(), 3);
    lab.jump_to_season(0);
    assert_eq!(lab.season(), 0);
    assert!(lab.world().tick > t);
}
