//! Lab correctness tests: random minds run under the bundled lab config.

use super::*;
use tank_sim::body::kin_similarity;
use tank_sim::observe::{CH_AROMA, CH_KIN, CH_OCCUPIED, ObsLayout};

fn site_config() -> Config {
    Config::from_toml(include_str!("../../../tank-lab/lab-config.toml")).unwrap()
}

fn random(seed: u64, kin: [f32; 2]) -> Genome {
    let mut g = crate::genetics::random_genome(&site_config(), seed);
    g.traits.kin = kin;
    g
}

fn top() -> Genome {
    random(1, [1.0, 0.0])
}

fn villager() -> Genome {
    random(2, [0.0, 1.0])
}

fn scene(g: Genome, id: &str, token: u8, seed: u64) -> Lab {
    let mut lab = Lab::new(g, &site_config(), seed);
    assert!(scenes::build(&mut lab, id, token));
    lab
}

fn run(lab: &mut Lab, ticks: u32) {
    for _ in 0..ticks {
        lab.step();
    }
}

fn observe_subject(lab: &Lab) -> Vec<f32> {
    let l = lab.world.layout();
    let mut o = vec![0.0; l.len()];
    observe::build(&lab.world, lab.subject_slot().unwrap(), &l, &mut o);
    o
}

/// On a busy scene, the lab's Deaf filter gives exactly what the sim's own
/// `engine.deaf` would have shown the subject.
#[test]
fn the_deaf_filter_equals_the_sims_own_deafness() {
    let mut lab = scene(top(), "hungry-child", 2, 3);
    let c = SIZE / 2;
    lab.add_source(c - 2, c + 1, SourceKind::Voice { token: 6 }, 1.0);
    lab.add_person(c, c - 2, Role::Idle, Kinship::Stranger, 5);
    run(&mut lab, 25);
    let l = lab.world.layout();
    let intact = observe_subject(&lab);
    let mut filtered = intact.clone();
    filter_hearing(&mut filtered, &l, Hearing::Deaf);
    lab.world.config.engine.deaf = true;
    let deaf = observe_subject(&lab);
    lab.world.config.engine.deaf = false;
    assert_eq!(filtered, deaf);
    let changed = intact.iter().zip(&deaf).filter(|(a, b)| a != b).count();
    assert!(changed > 20, "the scene was not busy enough: {changed}");
}

/// After the mind is swapped, everyone's family marker is what their
/// label says, as the new subject sees it; and the tallies start again.
#[test]
fn swapping_the_mind_redraws_family_markers_and_restarts_the_tallies() {
    let mut lab = scene(top(), "kin-or-stranger", 0, 2);
    lab.add_person(SIZE / 2, SIZE / 2 - 2, Role::Idle, Kinship::Neighbour, 0);
    lab.add_person(SIZE / 2, SIZE / 2 + 2, Role::Free, Kinship::Kin, 0);
    run(&mut lab, 40);
    assert!(lab.totals.ticks > 0);
    let new = villager();
    assert!(
        kin_similarity(top().traits.kin, new.traits.kin) < 0.9,
        "the two minds must have different markers for this test to mean anything"
    );
    lab.swap_subject(new.clone());
    assert_eq!(lab.totals, Totals::default());
    let me = lab.world.bodies.genome[lab.subject_slot().unwrap() as usize]
        .traits
        .kin;
    for a in &lab.actors {
        let s = lab.world.slot_of(BodyId(a.id)).unwrap() as usize;
        let sim = kin_similarity(me, lab.world.bodies.genome[s].traits.kin);
        let want = match a.kin {
            Kinship::Kin => 1.0,
            Kinship::Stranger => -1.0,
            Kinship::Neighbour => 0.0,
        };
        assert!((sim - want).abs() < 1e-4, "{:?}: {sim}", a.kin);
        if a.role == Role::Free {
            assert_eq!(
                lab.world.bodies.genome[s].mind, new.mind,
                "the twin is a twin again"
            );
        }
    }
    // And the subject's own senses agree.
    run(&mut lab, 1);
    let l = ObsLayout::new(2);
    let seen = lab.seen();
    let mut kin_seen = Vec::new();
    for dy in -2..=2 {
        for dx in -2..=2 {
            let o = l.tile_offset(dx, dy);
            if (dx, dy) != (0, 0) && seen[o + CH_OCCUPIED] > 0.5 {
                kin_seen.push(seen[o + CH_KIN]);
            }
        }
    }
    assert!(!kin_seen.is_empty());
    for k in kin_seen {
        assert!(
            (k - 1.0).abs() < 1e-3 || (k + 1.0).abs() < 1e-3 || k.abs() < 1e-3,
            "a marker in sight is not kin, stranger or neighbour: {k}"
        );
    }
}

/// The bounty's scent reaches the subject's sight, the bounty itself is
/// out of sight, and it does not expire.
#[test]
fn the_bounty_scent_reaches_sight_and_the_bounty_persists() {
    let mut lab = scene(top(), "bounty-scent", 2, 1);
    lab.settings.puppet = Some(Puppet::Rest);
    lab.settings.pin = Pin {
        grain: Some(0.7),
        fruit: Some(0.7),
        health: Some(1.0),
    };
    let c = SIZE / 2;
    let (bx, by) = lab.world.terrain.xy(lab.world.bounties[0].tile as usize);
    let cheb = bx.abs_diff(c).max(by.abs_diff(c));
    assert!((3..=4).contains(&cheb), "the bounty is {cheb} tiles off");
    let l = ObsLayout::new(2);
    let scent = |lab: &Lab| -> f32 {
        (0..25)
            .map(|t| lab.seen()[t * l.tc() + CH_AROMA])
            .fold(0.0f32, f32::max)
    };
    run(&mut lab, 60);
    assert!(scent(&lab) > 0.002, "scent in sight: {}", scent(&lab));
    assert!(
        (0..25).all(|t| lab.seen()[t * l.tc() + tank_sim::observe::CH_BOUNTY] == 0.0),
        "the bounty itself must be out of sight"
    );
    // The island's bounties last 15 days (150 ticks); a lab bounty is still there after 200.
    run(&mut lab, 2_000);
    assert_eq!(lab.world.bounties.len(), 1);
    assert!(scent(&lab) > 0.002);
}

/// Winter burns food, not health; shelter spares it; and the winter
/// scene holds nothing, so both show.
#[test]
fn winter_burns_food_faster_in_the_open_than_in_shelter() {
    let burn = |shelter: bool, winter: bool| -> (f32, f32) {
        let mut lab = scene(top(), if winter { "winter-cave" } else { "open" }, 0, 4);
        lab.settings.pin = Pin::default();
        lab.settings.puppet = Some(Puppet::Rest);
        lab.set_subject_meters(0.4, 0.4);
        if shelter {
            lab.apply(Tool::MoveSubject, 15, 5).unwrap();
        }
        run(&mut lab, 5);
        let s = lab.subject_slot().unwrap() as usize;
        let before = lab.world.bodies.grain[s];
        run(&mut lab, 100);
        let b = &lab.world.bodies;
        ((before - b.grain[s]) / 100.0, b.health[s])
    };
    let lab = scene(top(), "winter-cave", 0, 4);
    assert_eq!(
        lab.settings.pin,
        Pin::default(),
        "the winter scene holds no meter"
    );
    assert_eq!(lab.season(), 3);
    let (open, health) = burn(false, true);
    let (cave, _) = burn(true, true);
    let (spring, _) = burn(false, false);
    assert!(
        (spring - 0.05).abs() < 0.005,
        "spring costs {spring} a tick"
    );
    assert!(open > 1.6 * spring, "open winter {open} vs spring {spring}");
    assert!(cave < 0.7 * open, "cave {cave} vs open {open}");
    assert_eq!(health, 100.0, "cold costs food, never health");
}

/// `explain` is the real think: its dice are the ones the subject rolled, and `what_if`
/// on what it sensed gives them back exactly.
#[test]
fn explain_and_what_if_reproduce_the_step() {
    for (g, id) in [(top(), "hungry-child"), (villager(), "forage")] {
        let mut lab = scene(g, id, 2, 6);
        assert!(
            lab.explain().is_none(),
            "nothing to explain before the first think"
        );
        for tick in 0..40 {
            lab.step();
            let s = lab.stats();
            let e = lab.explain().unwrap();
            assert_eq!(e.probs.act[..], s[10..17], "{id} tick {tick}");
            assert_eq!(e.probs.dir[..], s[17..21]);
            assert_eq!(e.probs.item[..], s[21..24]);
            assert_eq!(e.probs.say[..], s[24..33]);
            assert_eq!(lab.what_if(lab.seen())[..], s[10..33]);
            assert_eq!(e.h, lab.hidden(), "its memory after the think");
            assert_eq!(e.tile_features.len(), 25);
            assert_eq!(e.summary.len(), 87);
            assert_eq!((e.gate.len(), e.h_before.len(), e.out.len()), (32, 32, 24));
            assert_eq!(e.pools.centre, e.tile_features[12]);
        }
        // Reading the mind changed nothing: a twin lab that was never read agrees.
        let mut twin = scene(lab.genome.clone(), id, 2, 6);
        run(&mut twin, 40);
        assert_eq!(lab.world.state_hash(), twin.world.state_hash());
        assert_eq!(lab.stats(), twin.stats());
    }
}

/// Turn the world a quarter: what to do, which item and which word do not change; the
/// direction dice turn with the world.
#[test]
fn turning_the_world_turns_only_the_direction_dice() {
    for g in [top(), villager()] {
        let mut lab = scene(g, "forage", 2, 8);
        let c = SIZE / 2;
        lab.add_person(c + 1, c - 1, Role::Idle, Kinship::Stranger, 3);
        lab.add_source(c - 2, c + 2, SourceKind::Aroma, 1.0);
        let mut checked = 0;
        for _ in 0..60 {
            lab.step();
            let base = lab.what_if(lab.seen());
            assert_eq!(lab.seen_rotated(0), lab.seen());
            assert_eq!(lab.seen_rotated(4), lab.seen());
            for k in 1..4u8 {
                let turned = lab.what_if(&lab.seen_rotated(k));
                for i in (0..7).chain(11..23) {
                    assert!(
                        (turned[i] - base[i]).abs() < 2e-3,
                        "output {i} moved under a turn: {} vs {}",
                        turned[i],
                        base[i]
                    );
                }
                for d in 0..4 {
                    let to = 7 + (d + k as usize) % 4;
                    assert!(
                        (turned[to] - base[7 + d]).abs() < 2e-3,
                        "direction {d} did not turn {k} quarters: {:?} vs {:?}",
                        &turned[7..11],
                        &base[7..11]
                    );
                }
                checked += 1;
            }
        }
        assert_eq!(checked, 180);
        // The test must have had something to turn: the direction dice were not flat.
        let p = lab.stats();
        let spread = p[17..21].iter().cloned().fold(0.0f32, f32::max)
            - p[17..21].iter().cloned().fold(1.0f32, f32::min);
        assert!(spread > 0.01);
    }
}

/// Token 0 is the silent control in every scene that has a caller or a voice.
#[test]
fn token_zero_is_a_silent_caller_or_no_voice() {
    let lab = scene(top(), "distant-voice", 0, 1);
    assert!(lab.sources.is_empty());
    let lab = scene(top(), "distant-voice", 2, 1);
    assert_eq!(
        (lab.sources[0].x, lab.sources[0].y),
        (SIZE / 2 + 3, SIZE / 2)
    );
    for id in ["kin-calls", "hungry-child"] {
        let mut lab = scene(top(), id, 0, 1);
        assert_eq!(lab.actors[0].token, 0);
        run(&mut lab, 10);
        let s = lab.world.slot_of(BodyId(lab.actors[0].id)).unwrap() as usize;
        assert_eq!(
            lab.world.bodies.last_signal[s], 0,
            "{id}: the caller is silent"
        );
    }
}

/// A puppet does what it is told while its mind keeps thinking; two workers at a bounty
/// take 7 each a tick where one alone takes 1.5.
#[test]
fn puppets_obey_and_a_helper_pays() {
    let mut lab = scene(top(), "open", 0, 2);
    lab.settings.puppet = Some(Puppet::Rest);
    run(&mut lab, 50);
    assert_eq!(lab.totals.actions[Action::Rest as usize], 50);
    assert_eq!(lab.totals.said[0], 50, "a puppet is silent");
    let p = lab.stats();
    assert!(
        (p[10..17].iter().sum::<f32>() - 1.0).abs() < 1e-4,
        "its mind still thinks"
    );

    let c = SIZE / 2;
    let mut lab = scene(top(), "open", 0, 2);
    lab.settings.puppet = Some(Puppet::Gather);
    lab.apply(Tool::Bounty(tank_sim::Item::Grain), c + 1, c)
        .unwrap();
    let s = lab.subject_slot().unwrap() as usize;
    run(&mut lab, 4);
    // 1.5 a tick alone, less the little that spoils in the pack.
    let alone = lab.world.bodies.inv[s][0];
    assert!(
        (5.8..=6.0).contains(&alone),
        "alone: 1.5 a tick, got {alone} in 4"
    );
    lab.apply(
        Tool::Person {
            role: Role::Helper,
            kin: Kinship::Neighbour,
            token: 0,
        },
        c + 2,
        c,
    )
    .unwrap();
    run(&mut lab, 1);
    let together = lab.world.bodies.inv[s][0] - alone;
    assert!(
        (6.8..=7.0).contains(&together),
        "together: 7 a tick, got {together}"
    );

    // Eat: from the pack, 2 units a bite, 10 points each.
    let mut lab = scene(top(), "open", 0, 2);
    lab.settings.pin = Pin::default();
    lab.settings.puppet = Some(Puppet::Eat);
    lab.set_subject_meters(0.2, 0.5);
    lab.world.bodies.inv[s] = [4.0, 4.0, 0.0];
    run(&mut lab, 1);
    assert!(
        lab.world.bodies.grain[s] > 35.0,
        "it ate the food it was shorter of"
    );
    assert!(lab.totals.ate > 0.0);
}

/// A shout is one word at one tile for one tick: the voice and its rustle, no body.
#[test]
fn a_shout_spreads_and_fades() {
    let mut lab = scene(top(), "open", 0, 2);
    lab.settings.puppet = Some(Puppet::Rest);
    let tile = lab.world.terrain.idx(4, 4);
    let bodies = lab.world.population();
    lab.apply(Tool::Shout { token: 2 }, 4, 4).unwrap();
    assert_eq!(lab.world.population(), bodies);
    let loud = |lab: &Lab, t: usize| lab.field("voice")[t];
    assert!(loud(&lab, tile) > 0.9);
    assert!(lab.field("sound")[tile] > 0.7);
    run(&mut lab, 1);
    let next = lab.world.terrain.idx(5, 4);
    assert!(loud(&lab, next) > 0.0, "it spreads");
    let now = loud(&lab, tile);
    run(&mut lab, 20);
    assert!(loud(&lab, tile) < 0.05 * now, "and it fades");
}

/// The Age of Plenty makes living cheaper (0.4×), and learning can be switched off.
#[test]
fn plenty_and_learning_switches_work() {
    let rest_cost = |plenty: f32| -> f32 {
        let mut lab = scene(top(), "open", 0, 2);
        lab.settings.pin = Pin::default();
        lab.settings.puppet = Some(Puppet::Rest);
        lab.settings.plenty = plenty;
        let s = lab.subject_slot().unwrap() as usize;
        run(&mut lab, 1);
        let before = lab.world.bodies.grain[s];
        run(&mut lab, 50);
        (before - lab.world.bodies.grain[s]) / 50.0
    };
    let (normal, easy) = (rest_cost(0.0), rest_cost(1.0));
    assert!((normal - 0.05).abs() < 1e-3, "{normal}");
    assert!((easy - 0.02).abs() < 1e-3, "{easy}");

    let mut cfg = site_config();
    cfg.brain.max_eta = 0.0;
    cfg.brain.relief_eta = 0.0;
    let mut frozen = Lab::new(top(), &cfg, 5);
    scenes::build(&mut frozen, "giver-striker", 0);
    let mut live = scene(top(), "giver-striker", 0, 5);
    run(&mut frozen, 300);
    run(&mut live, 300);
    assert_eq!(frozen.stats()[39], 0.0, "nothing learned with learning off");
    assert!(frozen.face_memory().iter().all(|&v| v == 0.0));
    assert!(
        live.stats()[39] > 0.0,
        "with learning on, the fast weights move"
    );
}

/// Every Give ends one of three ways, and the lab tells them apart.
#[test]
fn gives_are_split_into_gifts_put_downs_and_failures() {
    let mut total = Totals::default();
    for seed in 1..=4 {
        let mut lab = scene(top(), "hungry-child", 2, seed);
        run(&mut lab, 600);
        let t = &lab.totals;
        assert_eq!(
            t.actions[Action::Give as usize],
            t.gave_body + t.put_down + t.give_failed,
            "seed {seed}"
        );
        assert_eq!(t.gave, t.gave_body);
        let s = lab.stats();
        assert_eq!(
            (s[40], s[41], s[42]),
            (t.gave_body as f32, t.put_down as f32, t.give_failed as f32)
        );
        total.gave_body += t.gave_body;
        total.put_down += t.put_down;
        total.give_failed += t.give_failed;
    }
    assert!(total.gave_body + total.put_down + total.give_failed > 0);
}

/// Resetting the hidden state clears only the 32 memory values.
#[test]
fn reset_hidden_clears_memory_only() {
    let mut lab = scene(top(), "giver-striker", 0, 3);
    run(&mut lab, 200);
    let learned = lab.stats()[39];
    assert!(lab.hidden().iter().any(|&h| h != 0.0));
    lab.reset_hidden();
    assert!(lab.hidden().iter().all(|&h| h == 0.0));
    assert_eq!(lab.stats()[39], learned);
}
