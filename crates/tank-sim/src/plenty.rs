//! The Age of Plenty as a level that minds earn their way out of.
//!
//! `level` runs from 1 (full plenty) to 0 (over). It sets the metabolism multiplier
//! (`plenty_factor` at 1, normal at 0), the chance a lone `Reproduce` breeds alone (when
//! `asexual_taper` is on), and what minds sense as `SELF_PLENTY`.
//!
//! - `plenty_mode = "fixed"`: the old schedule. Full for `plenty_years`, easing out over its
//!   last `plenty_taper_years`.
//! - `plenty_mode = "earned"` (default): full for at least `plenty_years`; after that the level
//!   falls over `plenty_taper_years`, but only while the world has shown, for
//!   `plenty_streak_years` years in a row, that people can feed themselves and replace
//!   themselves:
//!   - adult hunger deaths per adult-year are at most `plenty_hunger_ratio` of the early
//!     baseline (the mean of years 2–4), and
//!   - births are at least `plenty_birth_ratio` of deaths, with migrants at most
//!     `plenty_migrant_share` of births.
//!
//!   A failed year pauses the fade; it never reverses. From year `plenty_max_years` the fade
//!   runs regardless, so every run leaves plenty eventually.

use serde::{Deserialize, Serialize};

use crate::config::EngineConfig;

/// One year's tally, kept for the record (and the viewer).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PlentyYear {
    pub year: u32,
    /// Plenty level at the end of the year.
    pub level: f32,
    pub adult_hunger_rate: f32,
    pub births: u32,
    pub deaths: u32,
    pub migrants: u32,
    /// Whether this year met both conditions.
    pub earned: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Plenty {
    pub level: f32,
    pub fading: bool,
    /// Tick the level first started to fall, and the tick it reached zero.
    pub fade_began: Option<u64>,
    pub ended: Option<u64>,
    /// Consecutive earned years.
    pub streak: u32,
    /// Mean adult hunger rate over years 2–4.
    pub baseline: Option<f32>,
    // This year's running tally.
    adult_ticks: u64,
    adult_hunger_deaths: u32,
    births: u32,
    deaths: u32,
    migrants: u32,
    pub years: Vec<PlentyYear>,
}

impl Default for Plenty {
    fn default() -> Self {
        Plenty {
            level: 1.0,
            fading: false,
            fade_began: None,
            ended: None,
            streak: 0,
            baseline: None,
            adult_ticks: 0,
            adult_hunger_deaths: 0,
            births: 0,
            deaths: 0,
            migrants: 0,
            years: Vec::new(),
        }
    }
}

/// What changed this tick, for events.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    None,
    BeganToFade,
    Ended,
}

impl Plenty {
    pub fn earned(e: &EngineConfig) -> bool {
        e.plenty_mode != "fixed"
    }

    /// A world with no Age of Plenty starts at level 0.
    pub fn new(e: &EngineConfig) -> Self {
        let mut p = Plenty::default();
        if e.plenty_years <= 0.0 {
            p.level = 0.0;
            p.ended = Some(0);
        }
        p
    }

    pub fn note_birth(&mut self) {
        self.births += 1;
    }
    pub fn note_migrant(&mut self) {
        self.migrants += 1;
    }
    pub fn note_death(&mut self, adult_hunger: bool) {
        self.deaths += 1;
        self.adult_hunger_deaths += adult_hunger as u32;
    }
    /// Adults alive, counted once a day and weighted by the day's ticks.
    pub fn note_adults(&mut self, adults: u64, ticks: u64) {
        self.adult_ticks += adults * ticks;
    }

    /// The fixed schedule's level at `tick`.
    fn fixed_level(e: &EngineConfig, tick: u64, tpy: u64) -> f32 {
        let end = (e.plenty_years.max(0.0) * tpy as f32) as u64;
        if tick >= end {
            return 0.0;
        }
        let taper = ((e.plenty_taper_years.max(0.0) * tpy as f32) as u64).min(end);
        let start = end - taper;
        if tick < start || taper == 0 {
            return 1.0;
        }
        1.0 - (tick - start) as f32 / taper as f32
    }

    /// Advance to `tick` (called at the start of each step). Closes the year on year
    /// boundaries and moves the level.
    pub fn tick(&mut self, e: &EngineConfig, tick: u64, tpy: u64) -> Change {
        if self.ended.is_some() {
            return Change::None;
        }
        if !Self::earned(e) {
            let was = self.level;
            self.level = Self::fixed_level(e, tick, tpy);
            return if self.level <= 0.0 {
                self.ended = Some(tick);
                Change::Ended
            } else if self.level < 1.0 && was >= 1.0 {
                self.fade_began = Some(tick);
                Change::BeganToFade
            } else {
                Change::None
            };
        }
        let mut change = Change::None;
        if tick > 0 && tick.is_multiple_of(tpy.max(1)) {
            let year = (tick / tpy.max(1)) as u32;
            let adult_years = self.adult_ticks as f32 / tpy.max(1) as f32;
            let rate = if adult_years > 0.0 {
                self.adult_hunger_deaths as f32 / adult_years
            } else {
                0.0
            };
            // Baseline: the mean of years 2–4 (year 1 holds the founders' crash).
            if (2..=4).contains(&year) {
                let prev: Vec<f32> = self
                    .years
                    .iter()
                    .filter(|y| (2..=4).contains(&y.year))
                    .map(|y| y.adult_hunger_rate)
                    .collect();
                if year == 4 {
                    let all: Vec<f32> = prev.into_iter().chain(std::iter::once(rate)).collect();
                    self.baseline = Some(all.iter().sum::<f32>() / all.len() as f32);
                }
            }
            let fed = match self.baseline {
                Some(b) if b > 0.0 => rate <= e.plenty_hunger_ratio * b,
                Some(_) => true,
                None => false,
            };
            let replaced = self.deaths > 0
                && self.births as f32 >= e.plenty_birth_ratio * self.deaths as f32
                && self.migrants as f32 <= e.plenty_migrant_share * self.births as f32;
            let earned = fed && replaced;
            self.streak = if earned { self.streak + 1 } else { 0 };
            let old_enough = year as f32 >= e.plenty_years;
            let forced = year as f32 >= e.plenty_max_years;
            let fading = forced || (old_enough && self.streak >= e.plenty_streak_years);
            if fading && self.fade_began.is_none() {
                self.fade_began = Some(tick);
                change = Change::BeganToFade;
            }
            self.fading = fading;
            self.years.push(PlentyYear {
                year,
                level: self.level,
                adult_hunger_rate: rate,
                births: self.births,
                deaths: self.deaths,
                migrants: self.migrants,
                earned,
            });
            self.adult_ticks = 0;
            self.adult_hunger_deaths = 0;
            self.births = 0;
            self.deaths = 0;
            self.migrants = 0;
        }
        if self.fading {
            let ticks = (e.plenty_taper_years.max(0.0) * tpy as f32).max(1.0);
            self.level = (self.level - 1.0 / ticks).max(0.0);
            if self.level <= 0.0 {
                self.ended = Some(tick);
                self.fading = false;
                change = Change::Ended;
            }
        }
        change
    }

    /// Metabolism multiplier at this level.
    pub fn metabolism(&self, e: &EngineConfig) -> f32 {
        e.plenty_factor + (1.0 - e.plenty_factor) * (1.0 - self.level)
    }
}
