//! Scenario tests for add-observatory, with scripted bodies on a flat island.

use std::collections::BTreeMap;

use tank_proto::observe::{EntryKind, Importance, RelationState, Resolution};
use tank_sim::controller::{Controller, ThinkInput};
use tank_sim::terrain::{Kind, Terrain};
use tank_sim::{Action, BodyId, Choice, Config, Dir, Genome, Item, Traits, World};

use super::*;

#[derive(Default)]
struct Script {
    plan: BTreeMap<u64, Choice>,
}

impl Controller for Script {
    fn name(&self) -> &'static str {
        "script"
    }
    fn think(&mut self, input: &ThinkInput, out: &mut [Choice]) {
        for (k, c) in out.iter_mut().enumerate() {
            *c = self.plan.get(&input.ids[k]).copied().unwrap_or_default();
        }
    }
}

fn config() -> Config {
    let mut c = Config::default();
    c.engine.founders = 0;
    c.engine.population_floor = 0;
    c.engine.plenty_years = 0.0;
    c.body.metabolism_cost = 0.0;
    c.body.spoil_rate = 0.0;
    c.actions.reproduce_threshold = 1e9;
    // The scenarios use small groups: let five count as a people.
    c.observatory.min_people = 5;
    c
}

fn island(size: u32) -> Terrain {
    let mut kind = vec![Kind::Plains; (size * size) as usize];
    for y in 0..size {
        for x in 0..size {
            if x == 0 || y == 0 || x == size - 1 || y == size - 1 {
                kind[(y * size + x) as usize] = Kind::DeepWater;
            }
        }
    }
    Terrain::from_kinds(size, size, kind, vec![false; (size * size) as usize])
}

fn genome(kin: [f32; 2]) -> Genome {
    Genome {
        traits: Traits {
            kin,
            grain_skill: 0.5,
            lifespan: 10_000_000,
            childhood_days: 0.0,
            surname: String::new(),
        },
        mind: vec![],
    }
}

struct Lab {
    w: World,
    ctrl: Script,
    obs: Observatory,
}

impl Lab {
    fn new(size: u32) -> Lab {
        let mut ctrl = Script::default();
        let w = World::empty(config(), island(size));
        let _ = &mut ctrl;
        let obs = Observatory::new(&w);
        Lab { w, ctrl, obs }
    }
    fn place(&mut self, x: u32, y: u32, kin: [f32; 2]) -> BodyId {
        self.w
            .place(x, y, genome(kin), &mut self.ctrl)
            .expect("free tile")
    }
    fn set(&mut self, id: BodyId, action: Action, dir: Dir, item: Item, signal: u8) {
        self.ctrl.plan.insert(
            id.0,
            Choice {
                action,
                dir,
                item,
                signal,
            },
        );
    }
    fn rest(&mut self, id: BodyId) {
        self.ctrl.plan.insert(id.0, Choice::default());
    }
    fn step(&mut self) -> TickEvents {
        // Keep everyone fed, healthy and stocked.
        for s in self.w.bodies.living().collect::<Vec<_>>() {
            let i = s as usize;
            self.w.bodies.grain[i] = 80.0;
            self.w.bodies.fruit[i] = 80.0;
            self.w.bodies.health[i] = 100.0;
            self.w.bodies.inv[i] = [5.0, 5.0, self.w.bodies.inv[i][2].max(0.0)];
        }
        let ev = self.w.step(&mut self.ctrl);
        self.obs.observe(&self.w, &ev);
        ev
    }
    fn people_of(&self, id: BodyId) -> Option<u64> {
        self.obs.people_of(id.0).map(|p| p.0)
    }
}

/// A row of bodies passing grain along to each other (alternating east and west).
fn sharing_row(lab: &mut Lab, xs: std::ops::Range<u32>, y: u32, kin: [f32; 2]) -> Vec<BodyId> {
    xs.map(|x| lab.place(x, y, kin)).collect()
}

/// A block of bodies, `cols` wide and `rows` deep, at (x0, y0).
fn sharing_block(
    lab: &mut Lab,
    x0: u32,
    y0: u32,
    cols: u32,
    rows: u32,
    kin: [f32; 2],
) -> Vec<BodyId> {
    let mut v = Vec::new();
    for y in y0..y0 + rows {
        for x in x0..x0 + cols {
            v.push(lab.place(x, y, kin));
        }
    }
    v
}

/// Each member of a group gives to a neighbouring member, rotating direction each tick.
fn share_block_tick(lab: &mut Lab, group: &[BodyId], t: u64) {
    let pos: BTreeMap<(u32, u32), BodyId> = group
        .iter()
        .filter_map(|&id| {
            lab.w
                .slot_of(id)
                .map(|s| (lab.w.terrain.xy(lab.w.bodies.pos[s as usize] as usize), id))
        })
        .collect();
    for (k, (&(x, y), &id)) in pos.iter().enumerate() {
        let dirs = [Dir::E, Dir::S, Dir::W, Dir::N];
        let mut chosen = None;
        for j in 0..4 {
            let d = dirs[(k + t as usize + j) % 4];
            let (dx, dy) = d.delta();
            let n = ((x as i32 + dx) as u32, (y as i32 + dy) as u32);
            if pos.contains_key(&n) {
                chosen = Some(d);
                break;
            }
        }
        match chosen {
            Some(d) => lab.set(id, Action::Give, d, Item::Grain, 0),
            None => lab.rest(id),
        }
    }
}

fn share_tick(lab: &mut Lab, row: &[BodyId], t: u64) {
    for (k, &id) in row.iter().enumerate() {
        let dir = if (k as u64 + t).is_multiple_of(2) {
            Dir::E
        } else {
            Dir::W
        };
        let dir = if k == 0 {
            Dir::E
        } else if k == row.len() - 1 {
            Dir::W
        } else {
            dir
        };
        lab.set(id, Action::Give, dir, Item::Grain, 0);
    }
}

#[test]
fn gini_bounds() {
    assert_eq!(gini(vec![3.0; 10]), 0.0);
    let g = gini(vec![0.0, 0.0, 0.0, 10.0]);
    assert!(g > 0.5 && g <= 1.0);
    assert_eq!(gini(vec![]), 0.0);
}

#[test]
fn deaths_add_up() {
    let mut lab = Lab::new(24);
    let a = lab.place(5, 5, [1.0, 0.0]);
    let v = lab.place(6, 5, [1.0, 0.0]);
    lab.set(a, Action::Attack, Dir::E, Item::Grain, 0);
    let _ = v;
    // Make the victim fragile for one blow.
    for _ in 0..10 {
        if let Some(s) = lab.w.slot_of(v) {
            lab.w.bodies.health[s as usize] = 5.0;
        }
        lab.w.config.actions.attack_damage = 50.0;
        let ev = lab.w.step(&mut lab.ctrl);
        lab.obs.observe(&lab.w, &ev);
    }
    let s = lab.obs.latest_sample().unwrap();
    let pop = s.values[0];
    let deaths: f32 = s.values[2] + s.values[3] + s.values[4];
    assert_eq!(pop, 1.0);
    assert_eq!(deaths, 1.0);
    assert_eq!(s.values[3], 1.0, "a violent death");
}

#[test]
fn a_trade_is_recognised_and_a_gift_is_not() {
    let mut lab = Lab::new(24);
    let a = lab.place(5, 5, [1.0, 0.0]);
    let b = lab.place(6, 5, [1.0, 0.0]);
    // A gives 3 grain; next tick B returns 2 fruit.
    lab.w.config.actions.give_amount = 3.0;
    lab.set(a, Action::Give, Dir::E, Item::Grain, 0);
    lab.step();
    lab.rest(a);
    lab.w.config.actions.give_amount = 2.0;
    lab.set(b, Action::Give, Dir::W, Item::Fruit, 0);
    lab.step();
    lab.rest(b);
    // A one-way gift that is never returned.
    lab.w.config.actions.give_amount = 1.0;
    lab.set(a, Action::Give, Dir::E, Item::Ore, 0);
    let sa = lab.w.slot_of(a).unwrap() as usize;
    lab.w.bodies.inv[sa][2] = 1.0;
    lab.step();
    lab.rest(a);
    while !lab.w.tick.is_multiple_of(10) {
        lab.step();
    }
    let s = lab.obs.latest_sample().unwrap();
    assert_eq!(s.values[10], 1.0, "one exchange");
    assert!(
        (lab.obs.price_fruit - 1.5).abs() < 1e-4,
        "1.5 grain per fruit: {}",
        lab.obs.price_fruit
    );
    // The ore gift expires after the window and counts as sharing.
    for _ in 0..30 {
        lab.step();
    }
    let shared: f32 = lab.obs.history.daily.iter().map(|s| s.values[11]).sum();
    assert!(shared >= 1.0, "gift counted as sharing");
}

#[test]
fn ore_starts_to_circulate() {
    let mut lab = Lab::new(24);
    let a = lab.place(5, 5, [1.0, 0.0]);
    let b = lab.place(6, 5, [1.0, 0.0]);
    let c = lab.place(7, 5, [1.0, 0.0]);
    let before = lab.obs.money_index;
    for t in 0..600u64 {
        let ia = lab.w.slot_of(a).unwrap() as usize;
        let ib = lab.w.slot_of(b).unwrap() as usize;
        lab.w.bodies.inv[ia][2] = 3.0;
        lab.w.bodies.inv[ib][2] = 3.0;
        // A pays B ore for grain; B passes the ore on to C.
        match t % 3 {
            0 => {
                lab.set(a, Action::Give, Dir::E, Item::Ore, 0);
                lab.rest(b);
            }
            1 => {
                lab.rest(a);
                lab.set(b, Action::Give, Dir::W, Item::Grain, 0);
            }
            _ => {
                lab.set(b, Action::Give, Dir::E, Item::Ore, 0);
                lab.rest(a);
            }
        }
        lab.rest(c);
        lab.step();
    }
    assert!(
        lab.obs.money_index > before + 0.1,
        "money index {}",
        lab.obs.money_index
    );
}

#[test]
fn sharers_become_a_people_and_genes_alone_are_not_enough() {
    let mut lab = Lab::new(64);
    let kin = [1.0, 0.0];
    // Two groups of close relatives far apart; each shares only within itself.
    let west = sharing_row(&mut lab, 5..13, 10, kin);
    let east = sharing_row(&mut lab, 45..53, 50, kin);
    for t in 0..400 {
        share_tick(&mut lab, &west, t);
        share_tick(&mut lab, &east, t);
        lab.step();
    }
    let pw = lab.people_of(west[3]).expect("west sharers are a people");
    let pe = lab.people_of(east[3]).expect("east sharers are a people");
    assert_ne!(pw, pe, "relatives who never meet are not one people");
    assert!(west.iter().all(|b| lab.people_of(*b) == Some(pw)));
    let entries: Vec<_> = lab
        .obs
        .chronicle
        .iter()
        .filter(|e| e.kind == EntryKind::PeopleFounded)
        .collect();
    assert_eq!(entries.len(), 2, "{:#?}", lab.obs.chronicle);
    // Names look like peoples' names.
    let views = lab.obs.peoples();
    assert!(
        views
            .iter()
            .all(|p| p.name.starts_with("the ") && p.name.contains("-folk of ")),
        "{views:?}"
    );
}

#[test]
fn a_split_keeps_the_larger_part() {
    let mut lab = Lab::new(64);
    let kin = [0.0, 1.0];
    // Two rows of eight: columns 0-4 will stay, columns 5-7 will leave.
    let block = sharing_block(&mut lab, 10, 20, 8, 2, kin);
    // Long enough for any early fragments to have merged (past the grace period).
    for t in 0..800 {
        share_block_tick(&mut lab, &block, t);
        lab.step();
    }
    let original = lab.people_of(block[0]).expect("one people");
    assert_eq!(
        lab.obs
            .peoples()
            .iter()
            .filter(|p| p.dissolved.is_none())
            .count(),
        1,
        "a single people before the split"
    );
    assert!(
        block.iter().all(|b| lab.people_of(*b) == Some(original)),
        "the block is one people"
    );
    let name = lab
        .obs
        .peoples()
        .iter()
        .find(|p| p.id == original)
        .unwrap()
        .name
        .clone();
    let (stay, go): (Vec<BodyId>, Vec<BodyId>) = block
        .iter()
        .enumerate()
        .partition(|(k, _)| k % 8 < 5)
        .into_iter_pair();
    for (k, &id) in go.iter().enumerate() {
        assert!(lab.w.teleport(id, 30 + (k as u32 % 3), 50 + k as u32 / 3));
    }
    for t in 0..1500 {
        share_block_tick(&mut lab, &stay, t);
        share_block_tick(&mut lab, &go, t);
        lab.step();
    }
    assert_eq!(
        lab.people_of(stay[0]),
        Some(original),
        "the larger part keeps the identity"
    );
    let newp = lab.people_of(go[0]).expect("the smaller part is a people");
    assert_ne!(newp, original);
    let view = lab.obs.peoples();
    let nv = view.iter().find(|p| p.id == newp).unwrap();
    assert_eq!(
        nv.origin,
        Origin::SplitFrom(original),
        "original {original} new {newp}\n{:#?}",
        view.iter()
            .map(|p| (
                p.id,
                p.name.clone(),
                p.origin,
                p.population,
                p.founded,
                p.dissolved
            ))
            .collect::<Vec<_>>()
    );
    assert_eq!(
        view.iter().find(|p| p.id == original).unwrap().name,
        name,
        "the name endures"
    );
    assert!(
        lab.obs
            .chronicle
            .iter()
            .any(|e| e.kind == EntryKind::PeopleSplit)
    );
}

trait PairSplit {
    fn into_iter_pair(self) -> (Vec<BodyId>, Vec<BodyId>);
}

impl PairSplit for (Vec<(usize, &BodyId)>, Vec<(usize, &BodyId)>) {
    fn into_iter_pair(self) -> (Vec<BodyId>, Vec<BodyId>) {
        (
            self.0.into_iter().map(|x| *x.1).collect(),
            self.1.into_iter().map(|x| *x.1).collect(),
        )
    }
}

#[test]
fn territory_is_home_ground() {
    let mut lab = Lab::new(64);
    let row = sharing_row(&mut lab, 40..48, 40, [1.0, 0.0]);
    for t in 0..800 {
        share_tick(&mut lab, &row, t);
        lab.step();
    }
    let pid = lab.people_of(row[0]).unwrap();
    let o = lab.obs.overlay().expect("overlay");
    let k = o.peoples.iter().position(|&p| p == pid).unwrap() as u16 + 1;
    let cell = |x: u32, y: u32| {
        (y / o.cell as u32) as usize * o.cols as usize + (x / o.cell as u32) as usize
    };
    assert_eq!(o.owner[cell(44, 40)], k, "their home is their territory");
    assert!(o.strength[cell(44, 40)] > 128);
    assert_eq!(o.owner[cell(10, 10)], 0, "far away is nobody's");
}

fn two_peoples(lab: &mut Lab) -> (Vec<BodyId>, Vec<BodyId>) {
    let a = sharing_row(lab, 10..18, 30, [1.0, 0.0]);
    let b = sharing_row(lab, 10..18, 31, [-1.0, 0.0]);
    (a, b)
}

#[test]
fn war_begins_and_ends_and_a_skirmish_is_not_war() {
    let mut lab = Lab::new(48);
    let (a, b) = two_peoples(&mut lab);
    // Settle: each row shares within itself.
    for t in 0..300 {
        share_tick(&mut lab, &a, t);
        share_tick(&mut lab, &b, t);
        lab.step();
    }
    let (pa, pb) = (lab.people_of(a[0]).unwrap(), lab.people_of(b[0]).unwrap());
    assert_ne!(pa, pb, "two rows, two peoples");
    // One skirmish.
    lab.set(a[0], Action::Attack, Dir::S, Item::Grain, 0);
    lab.step();
    for t in 0..200 {
        share_tick(&mut lab, &a, t);
        share_tick(&mut lab, &b, t);
        lab.step();
    }
    let rel = |lab: &Lab| {
        lab.obs
            .peoples()
            .into_iter()
            .find(|p| p.id == pa)
            .and_then(|p| p.relations.into_iter().find(|r| r.other == pb))
            .map(|r| r.state)
            .unwrap_or(RelationState::Neutral)
    };
    assert_ne!(rel(&lab), RelationState::War, "one blow is not a war");
    // Sustained raids from the A row into the B row.
    for t in 0..400u64 {
        share_tick(&mut lab, &a, t);
        share_tick(&mut lab, &b, t);
        if t.is_multiple_of(2) {
            for &id in &a {
                lab.set(id, Action::Attack, Dir::S, Item::Grain, 0);
            }
        }
        lab.step();
    }
    assert_eq!(rel(&lab), RelationState::War);
    assert!(
        lab.obs
            .chronicle
            .iter()
            .any(|e| e.kind == EntryKind::WarBegan
                && e.importance == Importance::Major
                && e.peoples.contains(&pa)
                && e.peoples.contains(&pb))
    );
    // Peace returns (these raids were fierce, so the memory of them takes a while to fade).
    for t in 0..6000 {
        share_tick(&mut lab, &a, t);
        share_tick(&mut lab, &b, t);
        lab.step();
    }
    assert_ne!(rel(&lab), RelationState::War);
    assert!(
        lab.obs
            .chronicle
            .iter()
            .any(|e| e.kind == EntryKind::WarEnded)
    );
    // Raids are folded: at most one raid entry per pair per season.
    let mut per_season: BTreeMap<u64, u32> = BTreeMap::new();
    for e in lab
        .obs
        .chronicle
        .iter()
        .filter(|e| e.kind == EntryKind::Raids)
    {
        *per_season.entry(e.tick / 600).or_default() += 1;
    }
    assert!(per_season.values().all(|&n| n <= 1), "{per_season:?}");
}

#[test]
fn first_trade_between_peoples_is_chronicled() {
    let mut lab = Lab::new(48);
    let (a, b) = two_peoples(&mut lab);
    for t in 0..300 {
        share_tick(&mut lab, &a, t);
        share_tick(&mut lab, &b, t);
        lab.step();
    }
    let (pa, pb) = (lab.people_of(a[2]).unwrap(), lab.people_of(b[2]).unwrap());
    lab.set(a[2], Action::Give, Dir::S, Item::Grain, 0);
    lab.set(b[2], Action::Rest, Dir::N, Item::Grain, 0);
    lab.step();
    lab.rest(a[2]);
    lab.set(b[2], Action::Give, Dir::N, Item::Fruit, 0);
    lab.step();
    let e = lab
        .obs
        .chronicle
        .iter()
        .find(|e| e.kind == EntryKind::FirstTrade)
        .expect("first trade entry");
    assert!(e.peoples.contains(&pa) && e.peoples.contains(&pb));
    assert!(e.place.is_some());
    assert!(e.text.starts_with("In "), "{}", e.text);
}

#[test]
fn an_esteemed_elder_and_a_people_without_a_chief() {
    let mut lab = Lab::new(48);
    // X in the middle; four givers around; two more beyond.
    let x = lab.place(20, 20, [1.0, 0.0]);
    let around = [
        (21, 20, Dir::W),
        (19, 20, Dir::E),
        (20, 21, Dir::N),
        (20, 19, Dir::S),
    ];
    let givers: Vec<(BodyId, Dir)> = around
        .iter()
        .map(|&(px, py, d)| (lab.place(px, py, [1.0, 0.0]), d))
        .collect();
    let outer = [lab.place(22, 20, [1.0, 0.0]), lab.place(18, 20, [1.0, 0.0])];
    // A plain people nearby with no one standing out.
    let plain = sharing_row(&mut lab, 5..12, 40, [0.0, 1.0]);
    for t in 0..1200u64 {
        // Everyone brings X gifts; X calls every 10 ticks and its neighbours stir.
        for &(g, d) in &givers {
            if t % 10 == 1 {
                lab.set(g, Action::Gather, d, Item::Grain, 0);
            } else {
                lab.set(g, Action::Give, d, Item::Grain, 0);
            }
        }
        for &o in &outer {
            if t % 10 == 1 {
                lab.set(o, Action::Gather, Dir::N, Item::Grain, 0);
            } else {
                lab.rest(o);
            }
        }
        lab.set(
            x,
            Action::Rest,
            Dir::N,
            Item::Grain,
            if t.is_multiple_of(10) { 3 } else { 0 },
        );
        share_tick(&mut lab, &plain, t);
        lab.step();
    }
    let px = lab.people_of(x).expect("a people");
    let (_, _, chief) = lab.obs.people_of(x.0).unwrap();
    assert!(chief, "X is the candidate chief");
    assert!(
        lab.obs
            .chronicle
            .iter()
            .any(|e| e.kind == EntryKind::ChiefEmerged && e.bodies.contains(&x.0))
    );
    let pp = lab.people_of(plain[0]).expect("plain people");
    assert_ne!(px, pp);
    assert!(
        lab.obs
            .peoples()
            .iter()
            .find(|p| p.id == pp)
            .unwrap()
            .chief
            .is_none(),
        "no one stands out, so no chief"
    );
}

#[test]
fn an_alarm_call_means_being_attacked() {
    let mut lab = Lab::new(32);
    let a = lab.place(10, 10, [1.0, 0.0]);
    let b = lab.place(11, 10, [-1.0, 0.0]);
    lab.w.config.actions.attack_damage = 1.0;
    let mut hit_at = None;
    for t in 0..6000u64 {
        if t % 20 == 0 {
            lab.set(b, Action::Attack, Dir::W, Item::Grain, 0);
            hit_at = Some(t);
        } else {
            lab.rest(b);
        }
        // A calls 5 right after being struck; otherwise sometimes calls 1.
        let token = match hit_at {
            Some(h) if t == h + 1 => 5,
            _ if t % 7 == 0 => 1,
            _ => 0,
        };
        lab.set(a, Action::Rest, Dir::N, Item::Grain, token);
        lab.step();
    }
    let lex = lab.obs.lexicon(&lab.w.config.observatory);
    let five = lex.iter().find(|l| l.token == 5).unwrap();
    assert_eq!(
        five.associations.first().map(|a| a.0.as_str()),
        Some("being attacked"),
        "{five:?}"
    );
    assert!(five.associations[0].1 > 1.5);
    let one = lex.iter().find(|l| l.token == 1).unwrap();
    assert!(one.associations.iter().all(|a| a.0 != "being attacked"));
    let six = lex.iter().find(|l| l.token == 6).unwrap();
    assert!(
        six.associations.is_empty(),
        "unused tokens mean nothing yet"
    );
}

#[test]
fn lineage_sizes_fall_to_zero() {
    let mut lab = Lab::new(24);
    let a = lab.place(5, 5, [1.0, 0.0]);
    for _ in 0..600 {
        lab.step();
    }
    let last = &lab.obs.lineage_history(0, u64::MAX);
    assert!(
        last.last()
            .unwrap()
            .1
            .iter()
            .any(|&(r, n, _)| r == a.0 && n == 1)
    );
    let s = lab.w.slot_of(a).unwrap();
    lab.w.bodies.genome[s as usize].traits.lifespan = 1;
    for _ in 0..600 {
        lab.step();
    }
    let last = lab.obs.lineage_history(0, u64::MAX);
    assert!(
        last.last().unwrap().1.iter().all(|&(r, _, _)| r != a.0),
        "an extinct lineage is absent (zero)"
    );
}

#[test]
fn history_series_and_restart() {
    let mut lab = Lab::new(48);
    let row = sharing_row(&mut lab, 10..18, 20, [1.0, 0.0]);
    for t in 0..400 {
        share_tick(&mut lab, &row, t);
        lab.step();
    }
    let series = lab
        .obs
        .history
        .series(0, 0, u64::MAX, Resolution::Day, 2400);
    assert_eq!(series.len(), 40, "one sample per day");
    // Serialise and restore: peoples survive with their names.
    let bytes = postcard_round_trip(&lab.obs);
    let names_before: Vec<String> = lab.obs.peoples().iter().map(|p| p.name.clone()).collect();
    let names_after: Vec<String> = bytes.peoples().iter().map(|p| p.name.clone()).collect();
    assert_eq!(names_before, names_after);
    assert_eq!(bytes.people_of(row[0].0), lab.obs.people_of(row[0].0));
}

fn postcard_round_trip(o: &Observatory) -> Observatory {
    let bytes = postcard::to_allocvec(o).expect("observatory serialises");
    postcard::from_bytes(&bytes).expect("observatory deserialises")
}

#[test]
#[ignore]
#[allow(
    clippy::disallowed_methods,
    reason = "timing test; clocks never feed observatory state"
)]
fn observatory_cost() {
    use std::time::Instant;
    let mut c = Config::default();
    c.world.width = 64;
    c.world.height = 64;
    c.engine.founders = 200;
    c.engine.population_floor = 40;
    c.engine.controller = "random".into();
    let mut ctrl = tank_sim::RandomController;
    let mut w = World::new(c, &mut ctrl).unwrap();
    let mut obs = Observatory::new(&w);
    let (mut t_sim, mut t_obs) = (0.0, 0.0);
    for _ in 0..4000 {
        let a = Instant::now();
        let ev = w.step(&mut ctrl);
        let b = Instant::now();
        obs.observe(&w, &ev);
        t_sim += (b - a).as_secs_f64();
        t_obs += b.elapsed().as_secs_f64();
    }
    eprintln!(
        "pop {} sim {:.3}s observe {:.3}s ties {} peoples {}",
        w.population(),
        t_sim,
        t_obs,
        obs.ties.map.len(),
        obs.peoples.len()
    );
}

#[test]
fn wealth_deciles_add_up() {
    let d = deciles(&(1..=100).map(|x| x as f32).collect::<Vec<_>>());
    assert!((d.iter().sum::<f32>() - 1.0).abs() < 1e-4);
    assert!(d[0] < d[9], "the richest tenth holds more");
}
