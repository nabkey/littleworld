//! Words for the almanac: names, ages, dates and life events as sentences.

use std::collections::BTreeMap;

use tank_proto::{
    BodyDetail, CalendarInfo, Cause, DateInfo, WireEvent, WireEventKind, WireItem, names,
};

pub fn season_symbol(season: u8) -> &'static str {
    match season % 4 {
        0 => "✿",
        1 => "☀",
        2 => "❦",
        _ => "❄",
    }
}

/// "Year 412 · late Spring"
pub fn date_short(d: &DateInfo) -> String {
    format!("Year {} · {} {}", d.year, d.part_name(), d.season_name())
}

/// "late Winter, Year 412"
pub fn date_phrase(d: &DateInfo) -> String {
    format!("{} {}, Year {}", d.part_name(), d.season_name(), d.year)
}

/// "3 years, 1 season" / "2 seasons" / "11 days"
pub fn age(ticks: u64, cal: &CalendarInfo) -> String {
    let tps = cal.ticks_per_season().max(1);
    let years = ticks / (tps * 4);
    let seasons = (ticks / tps) % 4;
    let days = ticks / cal.ticks_per_day.max(1) as u64;
    let plural = |n: u64, w: &str| {
        if n == 1 {
            format!("1 {w}")
        } else {
            format!("{n} {w}s")
        }
    };
    match (years, seasons) {
        (0, 0) => plural(days, "day"),
        (0, s) => plural(s, "season"),
        (y, 0) => plural(y, "year"),
        (y, s) => format!("{}, {}", plural(y, "year"), plural(s, "season")),
    }
}

/// Whole years, for "aged 3".
pub fn age_years(ticks: u64, cal: &CalendarInfo) -> u64 {
    ticks / cal.ticks_per_year().max(1)
}

/// "today" / "yesterday" / "5 days ago" / "2 seasons ago" / "3 years ago"
pub fn ago(now: u64, then: u64, cal: &CalendarInfo) -> String {
    let dt = now.saturating_sub(then);
    let tpd = cal.ticks_per_day.max(1) as u64;
    let days = dt / tpd;
    let seasons = dt / cal.ticks_per_season().max(1);
    let years = dt / cal.ticks_per_year().max(1);
    if days == 0 {
        "today".into()
    } else if days == 1 {
        "yesterday".into()
    } else if seasons == 0 {
        format!("{days} days ago")
    } else if years == 0 {
        if seasons == 1 {
            "a season ago".into()
        } else {
            format!("{seasons} seasons ago")
        }
    } else if years == 1 {
        "a year ago".into()
    } else {
        format!("{years} years ago")
    }
}

/// Resolves ids to names, using inherited/drifted surnames when known and lineage roots otherwise.
pub struct Namer<'a> {
    roots: BTreeMap<u64, u64>,
    surnames: BTreeMap<u64, String>,
    _p: std::marker::PhantomData<&'a ()>,
}

impl<'a> Namer<'a> {
    pub fn new(d: &BodyDetail) -> Namer<'a> {
        let mut roots: BTreeMap<u64, u64> = d.roots.iter().copied().collect();
        roots.insert(d.id, d.lineage_root);
        let mut surnames: BTreeMap<u64, String> = d.surnames.iter().cloned().collect();
        if !d.surname.is_empty() {
            surnames.insert(d.id, d.surname.clone());
        }
        Namer {
            roots,
            surnames,
            _p: std::marker::PhantomData,
        }
    }

    pub fn name(&self, id: u64) -> String {
        if let Some(sn) = self.surnames.get(&id).filter(|s| !s.is_empty()) {
            return format!("{} {sn}", names::given(id));
        }
        match self.roots.get(&id) {
            Some(&r) if r != 0 => names::full(id, r),
            _ => names::given(id),
        }
    }
}

fn item(i: WireItem) -> &'static str {
    match i {
        WireItem::Grain => "grain",
        WireItem::Fruit => "fruit",
        WireItem::Ore => "ore",
    }
}

fn amount(a: f32) -> String {
    if (a - a.round()).abs() < 0.05 {
        format!("{}", a.round() as i64)
    } else {
        format!("{a:.1}")
    }
}

/// One life event from the subject's point of view, e.g. "Gave 2 fruit to Ilsa Marrow".
pub fn event_sentence(me: u64, e: &WireEvent, n: &Namer) -> Option<String> {
    Some(match e.kind {
        WireEventKind::Born { id, parents } if id == me => {
            let ps: Vec<String> = parents
                .iter()
                .filter(|&&p| p != 0)
                .map(|&p| n.name(p))
                .collect();
            match ps.len() {
                0 => "Was born".into(),
                1 => format!("Was born to {}", ps[0]),
                _ => format!("Was born to {} and {}", ps[0], ps[1]),
            }
        }
        WireEventKind::Born { id, .. } => format!("Had a child, {}", n.name(id)),
        WireEventKind::Died {
            id, cause, killer, ..
        } if id == me => match cause {
            Cause::Hunger => "Died of hunger".into(),
            Cause::OldAge => "Died of old age".into(),
            Cause::Violence => format!("Was killed by {}", n.name(killer)),
        },
        WireEventKind::Died { id, .. } => format!("Killed {}", n.name(id)),
        WireEventKind::Gave {
            from,
            to,
            item: it,
            amount: a,
            ..
        } if from == me => {
            format!("Gave {} {} to {}", amount(a), item(it), n.name(to))
        }
        WireEventKind::Gave {
            from,
            item: it,
            amount: a,
            ..
        } => {
            format!("Received {} {} from {}", amount(a), item(it), n.name(from))
        }
        WireEventKind::Attacked {
            attacker, target, ..
        } if attacker == me => {
            format!("Struck {}", n.name(target))
        }
        WireEventKind::Attacked { attacker, .. } => format!("Struck by {}", n.name(attacker)),
        WireEventKind::Ate { item: it, .. } => format!("Ate {}", item(it)),
        WireEventKind::Gathered {
            item: it,
            amount: a,
            ..
        } => {
            format!("Gathered {} {}", amount(a), item(it))
        }
        WireEventKind::Migrant { .. } => "Came ashore from the sea".into(),
        WireEventKind::PlentyBegan | WireEventKind::PlentyEnded => return None,
    })
}

/// "Died of hunger in late Winter, Year 412, aged 3."
pub fn obituary(d: &BodyDetail, cal: &CalendarInfo, n: &Namer) -> Option<String> {
    let death = d.death?;
    let when = date_phrase(&cal.date(death.tick));
    let aged = age_years(d.age, cal);
    let aged = if aged == 0 {
        format!("aged {}", age(d.age, cal))
    } else {
        format!("aged {aged}")
    };
    Some(match death.cause {
        Cause::Hunger => format!("Died of hunger in {when}, {aged}."),
        Cause::OldAge => format!("Died of old age in {when}, {aged}."),
        Cause::Violence => format!("Was killed by {} in {when}, {aged}.", n.name(death.killer)),
    })
}

pub fn action_name(a: u8) -> &'static str {
    match a {
        0 => "resting",
        1 => "walking",
        2 => "gathering",
        3 => "eating",
        4 => "giving",
        5 => "fighting",
        6 => "courting",
        _ => "—",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tank_proto::DeathInfo;

    fn cal() -> CalendarInfo {
        CalendarInfo {
            ticks_per_day: 10,
            days_per_season: 60,
        }
    }

    fn detail() -> BodyDetail {
        BodyDetail {
            id: 5,
            alive: false,
            x: 0,
            y: 0,
            grain: 0.0,
            fruit: 0.0,
            health: 0.0,
            meter_max: 100.0,
            health_max: 100.0,
            age: 3 * 2400 + 700,
            lifespan: 9000,
            born: 100,
            generation: 2,
            inv: [0.0; 3],
            grain_skill: 0.5,
            kin: [1.0, 0.0],
            face: [0.0; 3],
            childhood_days: 0.0,
            parents: [1, 0],
            children: 0,
            raised: 0,
            surname: String::new(),
            courting: false,
            last_action: 0,
            last_dir: 0,
            last_signal: 0,
            death: Some(DeathInfo {
                tick: 412 * 2400 - 200,
                cause: Cause::Violence,
                killer: 9,
            }),
            recent: vec![],
            lineage_root: 1,
            family: vec![],
            roots: vec![(9, 3)],
            surnames: vec![],
            experience: vec![],
            people: None,
            is_chief: false,
        }
    }

    #[test]
    fn ages_and_times() {
        assert_eq!(age(3 * 2400 + 600, &cal()), "3 years, 1 season");
        assert_eq!(age(1200, &cal()), "2 seasons");
        assert_eq!(age(55, &cal()), "5 days");
        assert_eq!(ago(1000, 1000, &cal()), "today");
        assert_eq!(ago(1030, 1000, &cal()), "3 days ago");
        assert_eq!(ago(10_000, 1000, &cal()), "3 years ago");
    }

    #[test]
    fn gift_sentence_names_the_recipient() {
        let d = detail();
        let n = Namer::new(&d);
        let e = WireEvent {
            tick: 1,
            x: 0,
            y: 0,
            kind: WireEventKind::Gave {
                from: 5,
                to: 9,
                to_x: 1,
                to_y: 0,
                item: WireItem::Fruit,
                amount: 2.0,
            },
        };
        let s = event_sentence(5, &e, &n).unwrap();
        assert_eq!(s, format!("Gave 2 fruit to {}", names::full(9, 3)));
    }

    #[test]
    fn obituary_names_the_killer_and_the_date() {
        let d = detail();
        let s = obituary(&d, &cal(), &Namer::new(&d)).unwrap();
        assert!(
            s.starts_with(&format!("Was killed by {}", names::full(9, 3))),
            "{s}"
        );
        assert!(s.contains("late Winter, Year 412"), "{s}");
        assert!(s.ends_with("aged 3."), "{s}");
    }
}
