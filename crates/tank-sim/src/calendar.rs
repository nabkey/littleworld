//! In-world calendar.

use serde::{Deserialize, Serialize};
use std::fmt;

use crate::config::CalendarConfig;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Season {
    Spring,
    Summer,
    Autumn,
    Winter,
}

impl Season {
    pub const ALL: [Season; 4] = [
        Season::Spring,
        Season::Summer,
        Season::Autumn,
        Season::Winter,
    ];

    pub fn index(self) -> usize {
        self as usize
    }

    pub fn name(self) -> &'static str {
        match self {
            Season::Spring => "Spring",
            Season::Summer => "Summer",
            Season::Autumn => "Autumn",
            Season::Winter => "Winter",
        }
    }
}

/// Which third of the season a day falls in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Part {
    Early,
    Mid,
    Late,
}

impl Part {
    pub fn name(self) -> &'static str {
        match self {
            Part::Early => "early",
            Part::Mid => "mid",
            Part::Late => "late",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Date {
    /// Starts at 1.
    pub year: u64,
    pub season: Season,
    pub part: Part,
    /// Day within the season, starting at 1.
    pub day: u32,
}

impl Date {
    pub fn from_tick(tick: u64, cal: &CalendarConfig) -> Date {
        let tpd = cal.ticks_per_day as u64;
        let dps = cal.days_per_season as u64;
        let day_index = tick / tpd;
        let season_index = day_index / dps;
        let year = season_index / 4 + 1;
        let season = Season::ALL[(season_index % 4) as usize];
        let day = (day_index % dps) as u32 + 1;
        let third = (dps as u32).div_ceil(3).max(1);
        let part = match (day - 1) / third {
            0 => Part::Early,
            1 => Part::Mid,
            _ => Part::Late,
        };
        Date {
            year,
            season,
            part,
            day,
        }
    }
}

impl fmt::Display for Date {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "Year {} · {} {} · day {}",
            self.year,
            self.part.name(),
            self.season.name(),
            self.day
        )
    }
}

/// Ticks in one season and one year.
pub fn ticks_per_season(cal: &CalendarConfig) -> u64 {
    cal.ticks_per_day as u64 * cal.days_per_season as u64
}

pub fn ticks_per_year(cal: &CalendarConfig) -> u64 {
    ticks_per_season(cal) * 4
}

/// Position within the year in [0, 1).
pub fn year_phase(tick: u64, cal: &CalendarConfig) -> f32 {
    let y = ticks_per_year(cal);
    (tick % y) as f32 / y as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cal() -> CalendarConfig {
        CalendarConfig::default()
    }

    #[test]
    fn tick_zero() {
        let d = Date::from_tick(0, &cal());
        assert_eq!(
            d,
            Date {
                year: 1,
                season: Season::Spring,
                part: Part::Early,
                day: 1
            }
        );
    }

    #[test]
    fn last_tick_of_year_one() {
        let d = Date::from_tick(2399, &cal());
        assert_eq!(d.year, 1);
        assert_eq!(d.season, Season::Winter);
        assert_eq!(d.part, Part::Late);
        assert_eq!(d.day, 60);
    }

    #[test]
    fn default_calendar_year_two() {
        let d = Date::from_tick(2400, &cal());
        assert_eq!(d.year, 2);
        assert_eq!(d.season, Season::Spring);
        assert_eq!(d.part, Part::Early);
        assert_eq!(d.day, 1);
        assert_eq!(d.to_string(), "Year 2 · early Spring · day 1");
    }

    #[test]
    fn season_boundaries() {
        let c = cal();
        assert_eq!(Date::from_tick(599, &c).season, Season::Spring);
        assert_eq!(Date::from_tick(600, &c).season, Season::Summer);
        assert_eq!(Date::from_tick(1200, &c).season, Season::Autumn);
        assert_eq!(Date::from_tick(1800, &c).season, Season::Winter);
        assert_eq!(Date::from_tick(600 + 200, &c).part, Part::Mid);
        assert_eq!(Date::from_tick(600 + 400, &c).part, Part::Late);
    }
}
