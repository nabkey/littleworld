//! Non-blocking run observability stack:
//! 1. `history/seasons.jsonl` — compact per-season metrics, child/adult action mix,
//!    parenting stats, and surname ecology.
//! 2. `history/shifts.jsonl` — live rolling-window regime-shift detector; also feeds
//!    "interesting" ticks back to the intelligent checkpointer.
//! 3. `history/probes.jsonl` — periodic background brain probes on sampled living genomes.
//!
//! All I/O and probe compute run on background threads fed via bounded `try_send` channels,
//! so the simulation loop never blocks.

use std::collections::{BTreeMap, VecDeque};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::mpsc::{self, SyncSender};
use std::sync::{Arc, Mutex};
use std::thread;

use serde::{Deserialize, Serialize};
use tank_probe::{self as probe, Arena};
use tank_sim::{Config, EventKind, Genome, World};

/// One in-world season's telemetry written to `history/seasons.jsonl`.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct SeasonRecord {
    pub tick: u64,
    pub year: u64,
    pub season: u8,
    pub pop: f32,
    pub births: f32,
    pub births_two_parent: f32,
    pub weaned: f32,
    pub dependents: f32,
    pub dependents_starved: f32,
    pub migrants: f32,
    pub mean_age_years: f32,
    pub mean_generation: f32,
    pub diversity: f32,
    pub childhood_days: f32,
    pub exchanges: f32,
    pub sharing: f32,
    pub gini: f32,
    pub money_index: f32,
    pub attacks_within: f32,
    pub attacks_between: f32,
    pub peoples: f32,
    pub unaffiliated_share: f32,
    /// Action shares (0..1) in `Action::ALL` order: rest, move, gather, eat, give, attack, reproduce.
    pub child_actions: [f32; 7],
    pub adult_actions: [f32; 7],
    pub gifts_to_dependents: u32,
    pub parent_to_child_gifts: u32,
    pub total_gifts: u32,
    pub courting_mean: f32,
    pub unique_surnames: u32,
    pub top_surnames: Vec<(String, u32)>,
    pub plenty_level: f32,
    pub plenty_streak: u32,
}

/// One detected regime shift written to `history/shifts.jsonl`.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ShiftEvent {
    pub tick: u64,
    pub year: u64,
    pub kind: String,
    pub summary: String,
    pub before: f32,
    pub after: f32,
}

/// Periodic background brain-probe summary written to `history/probes.jsonl`.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ProbeRecord {
    pub tick: u64,
    pub year: u64,
    pub sampled: u32,
    pub forage_survived: f32,
    pub forage_eaten: f32,
    pub kin_bias: f32,
    pub under_attack_survived: f32,
    pub recognition_diff: f32,
}

pub struct ProbeJob {
    pub tick: u64,
    pub year: u64,
    pub genomes: Vec<Genome>,
    pub config: Config,
}

/// Per-tick cheap behavioral tally accumulated on the sim thread for one season.
#[derive(Default)]
pub struct SeasonAccumulator {
    child_act: [u64; 7],
    adult_act: [u64; 7],
    gifts_to_dependents: u32,
    parent_to_child_gifts: u32,
    total_gifts: u32,
    courting_sum: u64,
    ticks: u32,
}

impl SeasonAccumulator {
    pub fn record_tick(&mut self, w: &World, events: &[tank_sim::Event]) {
        self.ticks += 1;
        let b = &w.bodies;
        // Sample action mix and courting count every 5 ticks to keep per-tick overhead negligible.
        if w.tick.is_multiple_of(5) {
            for s in b.living() {
                let i = s as usize;
                let a = (b.last_action[i] as usize).min(6);
                if w.is_dependent(s) {
                    self.child_act[a] += 1;
                } else {
                    self.adult_act[a] += 1;
                }
                if b.courting.get(i).copied().unwrap_or(0) > 0 {
                    self.courting_sum += 1;
                }
            }
        }
        for ev in events {
            if let EventKind::Gave { from, to, .. } = ev.kind {
                self.total_gifts += 1;
                if let Some(ts) = w.slot_of(to) {
                    if w.is_dependent(ts) {
                        self.gifts_to_dependents += 1;
                    }
                    if b.parents[ts as usize].contains(&from) {
                        self.parent_to_child_gifts += 1;
                    }
                }
            }
        }
    }

    pub fn finish_season(
        &mut self,
        w: &World,
        sample: Option<&tank_proto::observe::Sample>,
    ) -> SeasonRecord {
        let norm = |counts: [u64; 7]| -> [f32; 7] {
            let sum = counts.iter().sum::<u64>().max(1) as f32;
            std::array::from_fn(|k| counts[k] as f32 / sum)
        };
        let get = |name: &str| -> f32 {
            sample
                .and_then(|s| {
                    tank_proto::observe::metric_index(name).and_then(|i| s.values.get(i).copied())
                })
                .unwrap_or(0.0)
        };
        let mut surnames: BTreeMap<&str, u32> = BTreeMap::new();
        for s in w.bodies.living() {
            let sn = w.bodies.genome[s as usize].traits.surname.as_str();
            if !sn.is_empty() {
                *surnames.entry(sn).or_default() += 1;
            }
        }
        let unique_surnames = surnames.len() as u32;
        let mut top: Vec<(String, u32)> = surnames
            .into_iter()
            .map(|(k, v)| (k.to_string(), v))
            .collect();
        top.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        top.truncate(5);

        let samples_taken = (self.ticks / 5).max(1) as f32;
        let d = w.date();
        let rec = SeasonRecord {
            tick: w.tick,
            year: d.year,
            season: d.season as u8,
            pop: get("population"),
            births: get("births"),
            births_two_parent: get("births_two_parent"),
            weaned: get("weaned"),
            dependents: get("dependents"),
            dependents_starved: get("dependents_starved"),
            migrants: get("migrants"),
            mean_age_years: get("mean_age_years"),
            mean_generation: get("mean_generation"),
            diversity: get("diversity"),
            childhood_days: get("childhood_days"),
            exchanges: get("exchanges"),
            sharing: get("sharing"),
            gini: get("gini"),
            money_index: get("money_index"),
            attacks_within: get("attacks_within"),
            attacks_between: get("attacks_between"),
            peoples: get("peoples"),
            unaffiliated_share: get("unaffiliated_share"),
            child_actions: norm(self.child_act),
            adult_actions: norm(self.adult_act),
            gifts_to_dependents: self.gifts_to_dependents,
            parent_to_child_gifts: self.parent_to_child_gifts,
            total_gifts: self.total_gifts,
            courting_mean: self.courting_sum as f32 / samples_taken,
            unique_surnames,
            top_surnames: top,
            plenty_level: w.plenty.level,
            plenty_streak: w.plenty.streak,
        };
        *self = SeasonAccumulator::default();
        rec
    }
}

/// Non-blocking handle owned by the sim loop.
pub struct TelemetryHandle {
    season_tx: SyncSender<SeasonRecord>,
    probe_tx: SyncSender<ProbeJob>,
    important: Arc<Mutex<Vec<u64>>>,
}

impl TelemetryHandle {
    pub fn start(history_dir: PathBuf, floor: u32) -> Self {
        let important = Arc::new(Mutex::new(load_existing_shift_ticks(&history_dir)));
        let (season_tx, season_rx) = mpsc::sync_channel::<SeasonRecord>(16);
        let (probe_tx, probe_rx) = mpsc::sync_channel::<ProbeJob>(1);

        let hdir1 = history_dir.clone();
        let imp1 = Arc::clone(&important);
        let _ = thread::Builder::new()
            .name("tank-telemetry".into())
            .spawn(move || {
                let mut detector = ShiftDetector::new(floor);
                while let Ok(rec) = season_rx.recv() {
                    append_jsonl(&hdir1, "seasons.jsonl", &rec);
                    let shifts = detector.observe(&rec);
                    if !shifts.is_empty() {
                        if let Ok(mut guard) = imp1.lock() {
                            guard.push(rec.tick);
                        }
                        for sh in shifts {
                            append_jsonl(&hdir1, "shifts.jsonl", &sh);
                        }
                    }
                }
            });

        let hdir2 = history_dir;
        let _ = thread::Builder::new()
            .name("tank-probes".into())
            .spawn(move || {
                while let Ok(job) = probe_rx.recv() {
                    if let Some(rec) = run_probe_batch(&job) {
                        append_jsonl(&hdir2, "probes.jsonl", &rec);
                    }
                }
            });

        TelemetryHandle {
            season_tx,
            probe_tx,
            important,
        }
    }

    pub fn try_send_season(&self, rec: SeasonRecord) {
        let _ = self.season_tx.try_send(rec);
    }

    pub fn try_send_probe(&self, job: ProbeJob) {
        let _ = self.probe_tx.try_send(job);
    }

    pub fn mark_important(&self, tick: u64) {
        if let Ok(mut g) = self.important.lock() {
            g.push(tick);
        }
    }

    pub fn important_ticks(&self) -> Vec<u64> {
        self.important.lock().map(|g| g.clone()).unwrap_or_default()
    }
}

fn load_existing_shift_ticks(history_dir: &std::path::Path) -> Vec<u64> {
    let p = history_dir.join("shifts.jsonl");
    let Ok(text) = fs::read_to_string(p) else {
        return Vec::new();
    };
    text.lines()
        .filter_map(|l| serde_json::from_str::<ShiftEvent>(l).ok())
        .map(|e| e.tick)
        .collect()
}

fn append_jsonl<T: Serialize>(dir: &std::path::Path, file: &str, value: &T) {
    let _ = fs::create_dir_all(dir);
    let p = dir.join(file);
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(p)
        && let Ok(line) = serde_json::to_string(value)
    {
        let _ = writeln!(f, "{line}");
    }
}

fn run_probe_batch(job: &ProbeJob) -> Option<ProbeRecord> {
    if job.genomes.is_empty() {
        return None;
    }
    let n = job.genomes.len() as f32;
    let (mut f_surv, mut f_eaten, mut kin_b, mut atk_surv, mut rec_diff) =
        (0.0f32, 0.0f32, 0.0f32, 0.0f32, 0.0f32);
    let measure = |r: &probe::Report, name: &str| -> f32 {
        r.measures
            .iter()
            .find(|m| m.name == name)
            .map(|m| m.mean)
            .unwrap_or(0.0)
    };
    for (k, g) in job.genomes.iter().enumerate() {
        let seed = job.tick ^ (k as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        let rf = probe::run(g, Arena::Forage, 2, seed, &job.config);
        f_surv += rf.survived;
        f_eaten += measure(&rf, "food eaten per day");
        let rk = probe::run(
            g,
            Arena::KinOrStranger,
            2,
            seed.wrapping_add(1),
            &job.config,
        );
        kin_b += measure(&rk, "kin minus stranger");
        let ra = probe::run(g, Arena::UnderAttack, 2, seed.wrapping_add(2), &job.config);
        atk_surv += ra.survived;
        let rr = probe::run(g, Arena::Recognition, 2, seed.wrapping_add(3), &job.config);
        rec_diff += measure(&rr, "nearer giver than striker");
    }
    Some(ProbeRecord {
        tick: job.tick,
        year: job.year,
        sampled: job.genomes.len() as u32,
        forage_survived: f_surv / n,
        forage_eaten: f_eaten / n,
        kin_bias: kin_b / n,
        under_attack_survived: atk_surv / n,
        recognition_diff: rec_diff / n,
    })
}

/// Rolling-window regime-shift detector over `SeasonRecord`s.
pub struct ShiftDetector {
    floor: u32,
    window: VecDeque<SeasonRecord>,
    zero_migrant_streak: u32,
    self_sustaining_announced: bool,
    money_announced: bool,
    two_parent_announced: bool,
    last_shift_year: BTreeMap<&'static str, u64>,
}

impl ShiftDetector {
    pub fn new(floor: u32) -> Self {
        ShiftDetector {
            floor,
            window: VecDeque::with_capacity(40),
            zero_migrant_streak: 0,
            self_sustaining_announced: false,
            money_announced: false,
            two_parent_announced: false,
            last_shift_year: BTreeMap::new(),
        }
    }

    fn cooled(&mut self, kind: &'static str, year: u64, cooldown_years: u64) -> bool {
        if self
            .last_shift_year
            .get(kind)
            .is_some_and(|&prev| year < prev + cooldown_years)
        {
            return false;
        }
        self.last_shift_year.insert(kind, year);
        true
    }

    pub fn observe(&mut self, rec: &SeasonRecord) -> Vec<ShiftEvent> {
        let mut out = Vec::new();

        // 1. Self-sustaining takeoff: 40 consecutive seasons (10 years) with 0 migrants after plenty.
        if rec.plenty_level <= 0.0
            && rec.migrants < 0.01
            && rec.pop > (self.floor as f32 * 1.3).max(20.0)
        {
            self.zero_migrant_streak += 1;
            if self.zero_migrant_streak >= 40 && !self.self_sustaining_announced {
                self.self_sustaining_announced = true;
                out.push(ShiftEvent {
                    tick: rec.tick,
                    year: rec.year,
                    kind: "self_sustaining".into(),
                    summary: format!(
                        "Self-sustaining takeoff: 10 consecutive post-plenty years with 0 migrants (pop {:.0})",
                        rec.pop
                    ),
                    before: self.floor as f32,
                    after: rec.pop,
                });
            }
        } else {
            self.zero_migrant_streak = 0;
        }

        // 2. Ore money milestone.
        if !self.money_announced && rec.money_index >= 0.15 {
            self.money_announced = true;
            out.push(ShiftEvent {
                tick: rec.tick,
                year: rec.year,
                kind: "money_emerged".into(),
                summary: format!("Ore money index crossed {:.2}", rec.money_index),
                before: 0.0,
                after: rec.money_index,
            });
        }

        // 3. Two-parent takeover milestone.
        if !self.two_parent_announced
            && rec.births >= 0.5
            && rec.births_two_parent / rec.births.max(1e-6) >= 0.90
        {
            self.two_parent_announced = true;
            out.push(ShiftEvent {
                tick: rec.tick,
                year: rec.year,
                kind: "two_parent_takeover".into(),
                summary: format!(
                    "Two-parent births reached {:.0}% of all births",
                    100.0 * rec.births_two_parent / rec.births
                ),
                before: 0.0,
                after: rec.births_two_parent / rec.births,
            });
        }

        self.window.push_back(rec.clone());
        if self.window.len() > 36 {
            self.window.pop_front();
        }
        // Need 24 prior seasons + 8 recent seasons to compare regimes.
        if self.window.len() < 32 {
            return out;
        }
        let n = self.window.len();
        let mean = |slice: &[SeasonRecord], f: fn(&SeasonRecord) -> f32| -> f32 {
            slice.iter().map(f).sum::<f32>() / slice.len().max(1) as f32
        };
        let wr = |r: &SeasonRecord| {
            if r.births > 0.1 {
                (r.weaned / r.births).min(1.0)
            } else {
                0.0
            }
        };
        let (ce_old, ce_new, ag_old, ag_new, w_old, w_new, p_old, p_new) = {
            let all = self.window.make_contiguous();
            let recent = &all[n - 8..];
            let prior = &all[n - 32..n - 8];
            (
                mean(prior, |r| r.child_actions[3]),
                mean(recent, |r| r.child_actions[3]),
                mean(prior, |r| r.adult_actions[4]),
                mean(recent, |r| r.adult_actions[4]),
                mean(prior, wr),
                mean(recent, wr),
                mean(prior, |r| r.pop),
                mean(recent, |r| r.pop),
            )
        };

        // 4. Child nesting (0-cost Eat %) jump.
        if ce_new - ce_old >= 0.15 && self.cooled("child_nesting", rec.year, 40) {
            out.push(ShiftEvent {
                tick: rec.tick,
                year: rec.year,
                kind: "child_nesting".into(),
                summary: format!(
                    "Child Eat % jumped {:.0}% → {:.0}% (nesting shift)",
                    ce_old * 100.0,
                    ce_new * 100.0
                ),
                before: ce_old,
                after: ce_new,
            });
        }

        // 5. Adult parental giving jump.
        if ag_new - ag_old >= 0.03
            && ag_new >= ag_old * 1.5
            && self.cooled("adult_giving", rec.year, 40)
        {
            out.push(ShiftEvent {
                tick: rec.tick,
                year: rec.year,
                kind: "adult_giving".into(),
                summary: format!(
                    "Adult Give % rose {:.1}% → {:.1}%",
                    ag_old * 100.0,
                    ag_new * 100.0
                ),
                before: ag_old,
                after: ag_new,
            });
        }

        // 6. Weaning survival rate jump.
        if w_new - w_old >= 0.06
            && w_new >= w_old * 1.8
            && self.cooled("weaning_jump", rec.year, 40)
        {
            out.push(ShiftEvent {
                tick: rec.tick,
                year: rec.year,
                kind: "weaning_jump".into(),
                summary: format!(
                    "Child weaning rate jumped {:.1}% → {:.1}%",
                    w_old * 100.0,
                    w_new * 100.0
                ),
                before: w_old,
                after: w_new,
            });
        }

        // 7. Population regime boom (>2× sustained jump).
        if p_new >= (p_old * 2.0).max(self.floor as f32 * 2.0)
            && self.cooled("pop_regime", rec.year, 50)
        {
            out.push(ShiftEvent {
                tick: rec.tick,
                year: rec.year,
                kind: "pop_regime".into(),
                summary: format!("Population regime jump: {:.0} → {:.0} souls", p_old, p_new),
                before: p_old,
                after: p_new,
            });
        }

        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shift_detector_flags_nesting_and_self_sustaining() {
        let mut d = ShiftDetector::new(50);
        let mut events = Vec::new();
        for s in 0..45u64 {
            let mut r = SeasonRecord {
                tick: s * 600,
                year: 250 + s / 4,
                season: (s % 4) as u8,
                pop: 120.0,
                migrants: 0.0,
                plenty_level: 0.0,
                ..Default::default()
            };
            r.child_actions[3] = if s < 28 { 0.30 } else { 0.78 };
            events.extend(d.observe(&r));
        }
        assert!(events.iter().any(|e| e.kind == "child_nesting"));
        assert!(events.iter().any(|e| e.kind == "self_sustaining"));
    }
}
