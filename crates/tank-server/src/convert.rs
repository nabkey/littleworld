//! Conversions from simulation types to wire types.

use tank_proto::{
    BodyDetail, BodyView, CalendarInfo, Cause, DateInfo, StaticWorld, WireEvent, WireEventKind,
    WireItem,
};
use tank_sim::World;
use tank_sim::actions::Item;
use tank_sim::body::DeathCause;
use tank_sim::calendar::{Date, Part};
use tank_sim::events::{Event, EventKind};

pub fn item(i: Item) -> WireItem {
    match i {
        Item::Grain => WireItem::Grain,
        Item::Fruit => WireItem::Fruit,
        Item::Ore => WireItem::Ore,
    }
}

pub fn cause(c: DeathCause) -> Cause {
    match c {
        DeathCause::Hunger => Cause::Hunger,
        DeathCause::Violence => Cause::Violence,
        DeathCause::OldAge => Cause::OldAge,
    }
}

pub fn date(d: Date) -> DateInfo {
    DateInfo {
        year: d.year,
        season: d.season.index() as u8,
        part: match d.part {
            Part::Early => 0,
            Part::Mid => 1,
            Part::Late => 2,
        },
        day: d.day,
    }
}

pub fn calendar(w: &World) -> CalendarInfo {
    CalendarInfo {
        ticks_per_day: w.config.calendar.ticks_per_day,
        days_per_season: w.config.calendar.days_per_season,
    }
}

pub fn static_world(w: &World) -> StaticWorld {
    let t = &w.terrain;
    let mut river = vec![0u8; t.len().div_ceil(8)];
    for (i, &r) in t.river.iter().enumerate() {
        if r {
            river[i / 8] |= 1 << (i % 8);
        }
    }
    let mut caves = vec![0u8; t.len().div_ceil(8)];
    for i in 0..t.len() {
        if t.is_cave(i) {
            caves[i / 8] |= 1 << (i % 8);
        }
    }
    StaticWorld {
        width: t.width as u16,
        height: t.height as u16,
        terrain: t.kind.iter().map(|k| *k as u8).collect(),
        river,
        caves,
        caps: [
            w.config.world.grain_cap,
            w.config.world.fruit_cap,
            w.config.world.ore_cap,
        ],
        elevation: t
            .elevation
            .iter()
            .map(|e| (e.clamp(0.0, 1.0) * 255.0) as u8)
            .collect(),
    }
}

pub fn field_snapshot(w: &World) -> tank_proto::FieldSnapshot {
    let f = &w.fields;
    let q = |v: &[f32]| -> Vec<u8> {
        v.iter()
            .map(|&x| (x.clamp(0.0, 1.0) * 255.0).round() as u8)
            .collect()
    };
    tank_proto::FieldSnapshot {
        width: w.terrain.width as u16,
        height: w.terrain.height as u16,
        sound: q(&f.sound),
        aroma: q(&f.aroma),
        paths: q(&f.paths),
        death: q(&f.death),
        shelter: q(&f.shelter),
    }
}

/// Events that go on the shared feed. High-volume ones (moves, meals, gathers,
/// signals, failures) are left out; meals and gathers go to per-body histories.
pub fn feed_event(e: &Event) -> Option<WireEvent> {
    let (pos, kind) = match &e.kind {
        EventKind::Born { id, parents, pos } => (
            *pos,
            WireEventKind::Born {
                id: id.0,
                parents: [parents[0].0, parents[1].0],
            },
        ),
        EventKind::Died {
            id,
            pos,
            cause: c,
            killer,
            age,
        } => (
            *pos,
            WireEventKind::Died {
                id: id.0,
                cause: cause(*c),
                killer: killer.0,
                age: *age,
            },
        ),
        EventKind::Gave {
            from,
            to,
            pos,
            to_pos,
            item: it,
            amount,
        } => (
            *pos,
            WireEventKind::Gave {
                from: from.0,
                to: to.0,
                to_x: to_pos.0,
                to_y: to_pos.1,
                item: item(*it),
                amount: *amount,
            },
        ),
        EventKind::Attacked {
            attacker,
            target,
            pos,
            target_pos,
            ..
        } => (
            *pos,
            WireEventKind::Attacked {
                attacker: attacker.0,
                target: target.0,
                to_x: target_pos.0,
                to_y: target_pos.1,
            },
        ),
        EventKind::MigrantArrived { id, pos, .. } => (*pos, WireEventKind::Migrant { id: id.0 }),
        EventKind::PlentyBegan => ((0, 0), WireEventKind::PlentyBegan),
        EventKind::PlentyEnded => ((0, 0), WireEventKind::PlentyEnded),
        _ => return None,
    };
    Some(WireEvent {
        tick: e.tick,
        x: pos.0,
        y: pos.1,
        kind,
    })
}

/// Per-body history events: the feed events plus meals and gathers.
pub fn history_event(e: &Event) -> Option<WireEvent> {
    if let Some(w) = feed_event(e) {
        return Some(w);
    }
    let (pos, kind) = match &e.kind {
        EventKind::Ate {
            id, pos, item: it, ..
        } => (
            *pos,
            WireEventKind::Ate {
                id: id.0,
                item: item(*it),
            },
        ),
        EventKind::Gathered {
            id,
            pos,
            item: it,
            amount,
            ..
        } => (
            *pos,
            WireEventKind::Gathered {
                id: id.0,
                item: item(*it),
                amount: *amount,
            },
        ),
        _ => return None,
    };
    Some(WireEvent {
        tick: e.tick,
        x: pos.0,
        y: pos.1,
        kind,
    })
}

pub fn kin_i8(k: [f32; 2]) -> [i8; 2] {
    [
        (k[0].clamp(-1.0, 1.0) * 127.0) as i8,
        (k[1].clamp(-1.0, 1.0) * 127.0) as i8,
    ]
}

pub fn body_view(w: &World, slot: u32) -> BodyView {
    let b = &w.bodies;
    let i = slot as usize;
    let (x, y) = w.terrain.xy(b.pos[i] as usize);
    BodyView {
        id: b.id[i].0,
        x: x as u16,
        y: y as u16,
        kin: kin_i8(b.genome[i].traits.kin),
        packed: BodyView::pack_full(
            b.last_action[i] as u8,
            b.last_dir[i] as u8,
            b.last_signal[i],
            w.is_dependent(slot),
            b.courting.get(i).copied().unwrap_or(0) > 0,
        ),
        health: ((b.health[i] / w.config.body.health_max).clamp(0.0, 1.0) * 255.0) as u8,
    }
}

pub fn body_detail(w: &World, slot: u32, recent: Vec<WireEvent>) -> BodyDetail {
    let b = &w.bodies;
    let i = slot as usize;
    let (x, y) = w.terrain.xy(b.pos[i] as usize);
    let g = &b.genome[i];
    BodyDetail {
        id: b.id[i].0,
        alive: true,
        x: x as u16,
        y: y as u16,
        grain: b.grain[i],
        fruit: b.fruit[i],
        health: b.health[i],
        meter_max: w.config.body.meter_max,
        health_max: w.config.body.health_max,
        age: w.tick - b.born[i],
        lifespan: g.traits.lifespan,
        born: b.born[i],
        generation: b.generation[i],
        inv: b.inv[i],
        grain_skill: g.traits.grain_skill,
        kin: g.traits.kin,
        face: tank_sim::body::face(w.seed, b.id[i]),
        childhood_days: w.childhood_of(&g.traits),
        parents: [b.parents[i][0].0, b.parents[i][1].0],
        children: b.children[i],
        raised: b.raised.get(i).copied().unwrap_or(0),
        surname: g.traits.surname.clone(),
        courting: b.courting.get(i).copied().unwrap_or(0) > 0,
        last_action: b.last_action[i] as u8,
        last_dir: b.last_dir[i] as u8,
        last_signal: b.last_signal[i],
        death: None,
        recent,
        lineage_root: b.lineage_root[i].0,
        family: Vec::new(),
        roots: Vec::new(),
        surnames: Vec::new(),
        experience: Vec::new(),
        people: None,
        is_chief: false,
    }
}

pub fn mind_view(
    id: u64,
    m: &tank_sim::MindState,
    heard: Option<(u8, i8, i8)>,
    dependent_days_left: u16,
) -> tank_proto::MindView {
    let pct = |v: &Vec<f32>| {
        v.iter()
            .map(|p| (p * 100.0).round().clamp(0.0, 100.0) as u8)
            .collect()
    };
    tank_proto::MindView {
        id,
        hidden: m
            .hidden
            .iter()
            .map(|h| (h.clamp(-1.0, 1.0) * 127.0) as i8)
            .collect(),
        heads: [
            pct(&m.heads[0]),
            pct(&m.heads[1]),
            pct(&m.heads[2]),
            pct(&m.heads[3]),
        ],
        choice: [
            m.choice.action as u8,
            m.choice.dir as u8,
            m.choice.item as u8,
            m.choice.signal,
        ],
        modulation: (m.modulation.clamp(-1.0, 1.0) * 127.0) as i8,
        fast_norm: m.fast_norm,
        heard,
        dependent_days_left,
        locked_norm: m.locked_norm,
    }
}
