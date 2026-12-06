//! Replay a run from a checkpoint and list one body's descendants alive at the end.
//! The sim is deterministic, so the replay's births are the run's births.
//!
//! descendants --load <ckpt> --until <tick> --root <id>

use std::collections::{BTreeMap, BTreeSet};

use tank_sim::EventKind;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let get = |k: &str| {
        args.iter()
            .position(|a| a == k)
            .and_then(|i| args.get(i + 1))
            .cloned()
    };
    let load = get("--load").expect("--load");
    let until: u64 = get("--until").expect("--until").parse().unwrap();
    let root: u64 = get("--root").expect("--root").parse().unwrap();
    let payload = tank_server::run::read_checkpoint(std::path::Path::new(&load)).unwrap();
    let mut w = payload.world;
    let mut ctrl = tank_server::run::make_controller(&w.config).unwrap();
    ctrl.load_state(&payload.controller, &w.bodies.living_minds())
        .unwrap();
    // child -> parents, for everyone alive at the start and everyone born in the replay.
    let mut parents: BTreeMap<u64, [u64; 2]> = BTreeMap::new();
    let mut born_at: BTreeMap<u64, u64> = BTreeMap::new();
    for i in 0..w.bodies.alive.len() {
        if w.bodies.alive[i] {
            let p = w.bodies.parents[i];
            parents.insert(w.bodies.id[i].0, [p[0].0, p[1].0]);
            born_at.insert(w.bodies.id[i].0, w.bodies.born[i]);
        }
    }
    if let Some(s) = w.slot_of(tank_sim::BodyId(root)) {
        eprintln!(
            "root {root} alive at tick {}, born tick {}",
            w.tick, w.bodies.born[s as usize]
        );
    } else {
        eprintln!("root {root} is not alive at tick {}", w.tick);
    }
    let start = w.tick;
    let mut root_death = None;
    // The root's own life: its lineage, people, and the gifts and blows it took part in.
    let (mut gifts_in, mut gifts_out, mut blows_in, mut blows_out) = (0u32, 0u32, 0u32, 0u32);
    let mut root_info: Option<String> = None;
    while w.tick < until {
        let ev = w.step(ctrl.as_mut());
        for e in &ev.events {
            match &e.kind {
                EventKind::Born {
                    id,
                    parents: p,
                    pos,
                } => {
                    parents.insert(id.0, [p[0].0, p[1].0]);
                    born_at.insert(id.0, e.tick);
                    if id.0 == root {
                        let s = w.slot_of(*id).map(|s| s as usize);
                        root_info = Some(format!(
                            "born tick {} (year {:.2}) at {:?}, parents {:?}, generation {:?}, lineage root {:?}",
                            e.tick,
                            e.tick as f64 / 2400.0 + 1.0,
                            pos,
                            [p[0].0, p[1].0],
                            s.map(|s| w.bodies.generation[s]),
                            s.map(|s| w.bodies.lineage_root[s].0),
                        ));
                    }
                }
                EventKind::Gave { from, to, .. } => {
                    if from.0 == root {
                        gifts_out += 1;
                    }
                    if to.0 == root {
                        gifts_in += 1;
                    }
                }
                EventKind::Attacked {
                    attacker, target, ..
                } => {
                    if attacker.0 == root {
                        blows_out += 1;
                    }
                    if target.0 == root {
                        blows_in += 1;
                    }
                }
                EventKind::Died { id, cause, .. } if id.0 == root => {
                    root_death = Some((e.tick, *cause));
                }
                _ => {}
            }
        }
    }
    // Descendants: anyone with an ancestor chain back to root, by generation.
    let mut gen_of: BTreeMap<u64, u32> = BTreeMap::new();
    gen_of.insert(root, 0);
    let mut ids: Vec<u64> = parents.keys().copied().collect();
    ids.sort_by_key(|i| born_at.get(i).copied().unwrap_or(0));
    for id in ids {
        let g = parents[&id]
            .iter()
            .filter_map(|p| gen_of.get(p))
            .min()
            .copied();
        if let Some(g) = g {
            gen_of.insert(id, g + 1);
        }
    }
    let living: BTreeSet<u64> = (0..w.bodies.alive.len())
        .filter(|&i| w.bodies.alive[i])
        .map(|i| w.bodies.id[i].0)
        .collect();
    let ever = gen_of.len() - 1;
    let mut by_gen: BTreeMap<u32, (usize, usize)> = BTreeMap::new();
    for (id, g) in &gen_of {
        if *id == root {
            continue;
        }
        let e = by_gen.entry(*g).or_default();
        e.0 += 1;
        if living.contains(id) {
            e.1 += 1;
        }
    }
    println!("root: {}", root_info.unwrap_or_default());
    println!(
        "root gave {gifts_out} gifts, received {gifts_in}; struck {blows_out} blows, took {blows_in}"
    );
    let children: Vec<u64> = parents
        .iter()
        .filter(|(_, p)| p.contains(&root))
        .map(|(c, _)| *c)
        .collect();
    println!("children: {} ({:?})", children.len(), children);
    println!(
        "replayed ticks {start}..{} ({} years); root died {:?}",
        w.tick,
        (w.tick - start) / 2400,
        root_death
    );
    println!("descendants born or alive since the replay start: {ever}");
    for (g, (n, l)) in &by_gen {
        println!("  generation {g}: {n} ({l} alive now)");
    }
    let alive_desc: Vec<u64> = gen_of
        .keys()
        .copied()
        .filter(|i| *i != root && living.contains(i))
        .collect();
    println!(
        "living descendants at tick {}: {} of {} living",
        w.tick,
        alive_desc.len(),
        living.len()
    );
    // Check the replay matches the run: compare with the run's checkpoint at this tick.
    let ck = std::path::Path::new(&load).with_file_name(format!("{:012}.ckpt", w.tick));
    if let Ok(p) = tank_server::run::read_checkpoint(&ck) {
        let same = p.world.state_hash() == w.state_hash();
        println!(
            "replay matches the run's checkpoint at tick {}: {same}",
            w.tick
        );
    }
    println!(
        "ids: {}",
        alive_desc
            .iter()
            .take(30)
            .map(|i| i.to_string())
            .collect::<Vec<_>>()
            .join(" ")
    );
}
