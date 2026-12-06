//! Per-season run summary.

use tank_sim::body::DeathCause;
use tank_sim::calendar::Date;
use tank_sim::{EventKind, TickEvents, World};

#[derive(Default, Clone)]
struct Season {
    births: u64,
    migrants: u64,
    hunger: u64,
    violence: u64,
    old_age: u64,
    gives: u64,
    attacks: u64,
}

pub struct Summary {
    current: Option<Date>,
    acc: Season,
    header_done: bool,
}

impl Summary {
    pub fn new(_w: &World) -> Summary {
        Summary {
            current: None,
            acc: Season::default(),
            header_done: false,
        }
    }

    pub fn record(&mut self, w: &World, ev: &TickEvents) {
        let date = Date::from_tick(ev.tick, &w.config.calendar);
        if let Some(cur) = self.current
            && (cur.year, cur.season) != (date.year, date.season)
        {
            self.print(w, cur);
            self.acc = Season::default();
        }
        self.current = Some(date);
        for e in &ev.events {
            match &e.kind {
                EventKind::Born { .. } => self.acc.births += 1,
                EventKind::MigrantArrived { .. } => self.acc.migrants += 1,
                EventKind::Died { cause, .. } => match cause {
                    DeathCause::Hunger => self.acc.hunger += 1,
                    DeathCause::Violence => self.acc.violence += 1,
                    DeathCause::OldAge => self.acc.old_age += 1,
                },
                EventKind::Gave { .. } => self.acc.gives += 1,
                EventKind::Attacked { .. } => self.acc.attacks += 1,
                _ => {}
            }
        }
    }

    pub fn finish(&mut self, w: &World) {
        if let Some(cur) = self.current.take() {
            self.print(w, cur);
        }
    }

    fn print(&mut self, w: &World, d: Date) {
        if !self.header_done {
            eprintln!(
                "{:<16} {:>6} {:>7} {:>8} {:>7} {:>8} {:>7} {:>6} {:>7} {:>8} {:>8} {:>7}",
                "season",
                "pop",
                "births",
                "migrants",
                "hunger",
                "violence",
                "old age",
                "gives",
                "attacks",
                "grain",
                "fruit",
                "ore"
            );
            self.header_done = true;
        }
        let mut totals = [0f64; 3];
        for i in 0..w.stock.len() {
            if let Some(r) = w.terrain.resource(i) {
                totals[r.index()] += w.stock[i] as f64;
            }
        }
        let a = &self.acc;
        eprintln!(
            "{:<16} {:>6} {:>7} {:>8} {:>7} {:>8} {:>7} {:>6} {:>7} {:>8.0} {:>8.0} {:>7.0}",
            format!("Year {} {}", d.year, d.season.name()),
            w.population(),
            a.births,
            a.migrants,
            a.hunger,
            a.violence,
            a.old_age,
            a.gives,
            a.attacks,
            totals[0],
            totals[1],
            totals[2]
        );
    }
}
