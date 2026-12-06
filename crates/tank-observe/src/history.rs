//! Tiered metric history:
//! every day for the most recent span, every season for the whole run.

use std::collections::VecDeque;

use serde::{Deserialize, Serialize};
use tank_proto::observe::{Resolution, Sample};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct History {
    pub daily: VecDeque<Sample>,
    pub seasonal: Vec<Sample>,
    /// Accumulating the current season: sum of values and count.
    season_sum: Vec<f64>,
    season_n: u32,
    season_index: u64,
    pub recent_days: usize,
}

impl History {
    pub fn new(recent_days: usize) -> History {
        History {
            recent_days,
            ..Default::default()
        }
    }

    pub fn push(&mut self, s: Sample, ticks_per_season: u64) {
        let season = s.tick / ticks_per_season.max(1);
        if self.season_n > 0 && season != self.season_index {
            self.flush_season(ticks_per_season);
        }
        self.season_index = season;
        if self.season_sum.len() != s.values.len() {
            self.season_sum = vec![0.0; s.values.len()];
        }
        for (a, v) in self.season_sum.iter_mut().zip(&s.values) {
            *a += *v as f64;
        }
        self.season_n += 1;
        self.daily.push_back(s);
        while self.daily.len() > self.recent_days.max(1) {
            self.daily.pop_front();
        }
    }

    fn flush_season(&mut self, ticks_per_season: u64) {
        let n = self.season_n.max(1) as f64;
        self.seasonal.push(Sample {
            tick: self.season_index * ticks_per_season,
            values: self.season_sum.iter().map(|v| (v / n) as f32).collect(),
        });
        self.season_sum.iter_mut().for_each(|v| *v = 0.0);
        self.season_n = 0;
    }

    pub fn latest(&self) -> Option<&Sample> {
        self.daily.back()
    }

    /// One metric over [from, to] at a resolution. Daily resolution falls back to seasonal
    /// for days older than the recent span; yearly averages seasons.
    pub fn series(
        &self,
        metric: usize,
        from: u64,
        to: u64,
        res: Resolution,
        ticks_per_year: u64,
    ) -> Vec<(u64, f32)> {
        let v = |s: &Sample| s.values.get(metric).copied().unwrap_or(0.0);
        let oldest_daily = self.daily.front().map(|s| s.tick).unwrap_or(u64::MAX);
        match res {
            Resolution::Day => {
                let mut out: Vec<(u64, f32)> = self
                    .seasonal
                    .iter()
                    .filter(|s| s.tick >= from && s.tick <= to && s.tick < oldest_daily)
                    .map(|s| (s.tick, v(s)))
                    .collect();
                out.extend(
                    self.daily
                        .iter()
                        .filter(|s| s.tick >= from && s.tick <= to)
                        .map(|s| (s.tick, v(s))),
                );
                out
            }
            Resolution::Season => {
                let mut out: Vec<(u64, f32)> = self
                    .seasonal
                    .iter()
                    .filter(|s| s.tick >= from && s.tick <= to)
                    .map(|s| (s.tick, v(s)))
                    .collect();
                // The season in progress, from the daily samples.
                if self.season_n > 0 {
                    let n = self.season_n as f64;
                    let val = (self.season_sum.get(metric).copied().unwrap_or(0.0) / n) as f32;
                    let t = self.daily.back().map(|s| s.tick).unwrap_or(0);
                    if t >= from && t <= to {
                        out.push((t, val));
                    }
                }
                out
            }
            Resolution::Year => {
                let mut out: Vec<(u64, f32)> = Vec::new();
                let mut cur: Option<(u64, f64, u32)> = None;
                for s in self
                    .seasonal
                    .iter()
                    .filter(|s| s.tick >= from && s.tick <= to)
                {
                    let y = s.tick / ticks_per_year.max(1);
                    match &mut cur {
                        Some((cy, sum, n)) if *cy == y => {
                            *sum += v(s) as f64;
                            *n += 1;
                        }
                        _ => {
                            if let Some((cy, sum, n)) = cur.take() {
                                out.push((cy * ticks_per_year, (sum / n as f64) as f32));
                            }
                            cur = Some((y, v(s) as f64, 1));
                        }
                    }
                }
                if let Some((cy, sum, n)) = cur {
                    out.push((cy * ticks_per_year, (sum / n as f64) as f32));
                }
                out
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn year_three_is_still_there_in_year_five_hundred() {
        let tpd = 10u64;
        let tps = 600u64;
        let tpy = 2400u64;
        let mut h = History::new(480);
        // 500 years of daily samples; value = year number.
        for day in 0..(500 * 240) {
            let tick = day * tpd;
            h.push(
                Sample {
                    tick,
                    values: vec![(tick / tpy + 1) as f32],
                },
                tps,
            );
        }
        let year3 = h.series(0, 2 * tpy, 3 * tpy - 1, Resolution::Season, tpy);
        assert_eq!(year3.len(), 4, "four seasons of year 3");
        assert!(year3.iter().all(|&(_, v)| v == 3.0));
        // A century at seasonal resolution: 400 values.
        assert_eq!(
            h.series(0, 0, 100 * tpy - 1, Resolution::Season, tpy).len(),
            400
        );
        // Recent days are daily.
        assert_eq!(h.daily.len(), 480);
        assert!(h.seasonal.len() >= 1999);
    }
}
