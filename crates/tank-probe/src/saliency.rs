//! Observation saliency / input-liveness diagnostics for `neural2` minds.
//!
//! Perturbs every per-tile observation channel on three probes:
//! 1. `empty_center` `(dx = 0, dy = 0, CH_OCCUPIED = 0.0)`
//! 2. `empty_offcenter` `(dx = 1, dy = 0, CH_OCCUPIED = 0.0)` — directly catches empty-tile
//!    blindness and off-center pooling bugs
//! 3. `occupied_offcenter` `(dx = 1, dy = 0, CH_OCCUPIED = 1.0)` — checks occupant channels
//!
//! and reports L1 probability shifts across all four heads (`probs_act`, `probs_dir`,
//! `probs_item`, `probs_sig`), flagging any expected-live channel whose shift is below `eps`.

use std::fmt::Write as _;

use serde::Serialize;
use tank_brain::v2::{Layout2, Mind2};
use tank_sim::config::Config;
use tank_sim::observe::{
    CH_AROMA, CH_DEATH, CH_OCCUPIED, CH_PATH, CH_PLAINS, CH_SHELTER, CH_SOUND, SELF_BIAS,
    SELF_FRUIT, SELF_GRAIN, SELF_HEALTH, TILE_CHANNELS, TILE_ENV_RANGES,
};
use tank_sim::rng::Rng;

const CHANNEL_NAMES: [&str; TILE_CHANNELS] = [
    "deep",
    "plains",
    "forest",
    "mountain",
    "wet",
    "stock",
    "cache_grain",
    "cache_fruit",
    "cache_ore",
    "bounty",
    "occupied",
    "kin",
    "health",
    "dependent",
    "facing_me",
    "action_0",
    "action_1",
    "action_2",
    "face_0",
    "face_1",
    "face_2",
    "courting",
    "sound",
    "aroma",
    "path",
    "death",
    "shelter",
    "word_0",
    "word_1",
    "word_2",
];

fn is_env_channel(c: usize) -> bool {
    TILE_ENV_RANGES.iter().any(|&(s, e)| c >= s && c < e)
}

#[derive(Clone, Copy, Debug, Serialize)]
pub struct ProbeDelta {
    /// Sum of L1 probability shifts across all 4 heads (act, dir, item, sig).
    pub total: f32,
    /// L1 probability shift on the directional head (`probs_dir`).
    pub dir: f32,
}

#[derive(Clone, Debug, Serialize)]
pub struct ChannelSaliency {
    pub channel: usize,
    pub name: String,
    pub env: bool,
    pub empty_center: Option<ProbeDelta>,
    pub empty_offcenter: Option<ProbeDelta>,
    pub occupied_offcenter: ProbeDelta,
}

#[derive(Clone, Debug, Serialize)]
pub struct DeadChannel {
    pub channel: usize,
    pub name: String,
    pub probe: String,
    pub delta: f32,
}

#[derive(Clone, Debug, Serialize)]
pub struct SaliencyReport {
    pub tile_channels: usize,
    pub channels: Vec<ChannelSaliency>,
}

impl SaliencyReport {
    /// Channels expected to be live whose probability shift is `<= eps`.
    pub fn dead_channels(&self, eps: f32) -> Vec<DeadChannel> {
        let mut out = Vec::new();
        for ch in &self.channels {
            if ch.env {
                if let Some(d) = ch.empty_offcenter
                    && d.total <= eps
                {
                    out.push(DeadChannel {
                        channel: ch.channel,
                        name: ch.name.clone(),
                        probe: "empty_offcenter".into(),
                        delta: d.total,
                    });
                }
                if let Some(d) = ch.empty_center
                    && d.total <= eps
                {
                    out.push(DeadChannel {
                        channel: ch.channel,
                        name: ch.name.clone(),
                        probe: "empty_center".into(),
                        delta: d.total,
                    });
                }
            } else if ch.occupied_offcenter.total <= eps {
                out.push(DeadChannel {
                    channel: ch.channel,
                    name: ch.name.clone(),
                    probe: "occupied_offcenter".into(),
                    delta: ch.occupied_offcenter.total,
                });
            }
        }
        out
    }

    /// Empty off-center directional saliency `|Δprobs_dir|` for the 5 landscape fields
    /// `[sound, aroma, path, death, shelter]`.
    pub fn landscape_offcenter_dir(&self) -> [f32; 5] {
        let cols = [CH_SOUND, CH_AROMA, CH_PATH, CH_DEATH, CH_SHELTER];
        let mut out = [0.0f32; 5];
        for (slot, &c) in cols.iter().enumerate() {
            if let Some(ch) = self.channels.get(c)
                && let Some(d) = ch.empty_offcenter
            {
                out[slot] = d.dir;
            }
        }
        out
    }

    /// Human-readable summary table.
    pub fn table(&self) -> String {
        let mut s = String::new();
        let _ = writeln!(
            s,
            "Observation saliency (neural2, {} tile channels):",
            self.tile_channels
        );
        let _ = writeln!(
            s,
            "  {:>2} {:<12} {:<4} {:>10} {:>10} {:>10} {:>10}",
            "ch", "name", "kind", "emp_ctr", "emp_off", "emp_dir", "occ_off"
        );
        for ch in &self.channels {
            let kind = if ch.env { "env" } else { "occ" };
            let fmt_opt = |o: Option<f32>| match o {
                Some(v) => format!("{v:>10.5}"),
                None => format!("{:>10}", "-"),
            };
            let _ = writeln!(
                s,
                "  {:>2} {:<12} {:<4} {} {} {} {:>10.5}",
                ch.channel,
                ch.name,
                kind,
                fmt_opt(ch.empty_center.map(|d| d.total)),
                fmt_opt(ch.empty_offcenter.map(|d| d.total)),
                fmt_opt(ch.empty_offcenter.map(|d| d.dir)),
                ch.occupied_offcenter.total,
            );
        }
        s
    }
}

fn l1_diff(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| (x - y).abs()).sum()
}

fn eval_mind(mind: &Mind2, obs: &[f32], l: &Layout2, cfg: &Config) -> Mind2 {
    let mut m = mind.clone();
    let mut rng = Rng::from_seed(4242);
    for _ in 0..4 {
        m.step(obs, l, &cfg.brain, &mut rng);
    }
    m
}

fn delta_between(a: &Mind2, b: &Mind2) -> ProbeDelta {
    let dir = l1_diff(&a.probs_dir, &b.probs_dir);
    let total = dir
        + l1_diff(&a.probs_act, &b.probs_act)
        + l1_diff(&a.probs_item, &b.probs_item)
        + l1_diff(&a.probs_sig, &b.probs_sig);
    ProbeDelta { total, dir }
}

fn neutral_obs(l: &Layout2) -> Vec<f32> {
    let ol = l.obs_layout();
    let mut obs = vec![0.0f32; ol.len()];
    let r = l.radius as i32;
    for dy in -r..=r {
        for dx in -r..=r {
            let off = ol.tile_offset(dx, dy);
            obs[off + CH_PLAINS] = 1.0;
        }
    }
    let s0 = ol.self_offset();
    obs[s0 + SELF_GRAIN] = 0.6;
    obs[s0 + SELF_FRUIT] = 0.6;
    obs[s0 + SELF_HEALTH] = 1.0;
    obs[s0 + SELF_BIAS] = 1.0;
    obs
}

/// Measure per-channel observation saliency for a `neural2` genome.
pub fn check_neural2(mind_genes: &[f32], cfg: &Config) -> Result<SaliencyReport, String> {
    let mut c = cfg.clone();
    c.engine.controller = "neural2".into();
    let l = Layout2::for_config(&c);
    if mind_genes.len() != l.len() {
        return Err(format!(
            "genome length {} does not match neural2 layout {} for this config",
            mind_genes.len(),
            l.len()
        ));
    }
    let ol = l.obs_layout();
    let mind = Mind2::new(mind_genes, &l, &c.brain);

    let empty_base = neutral_obs(&l);
    let empty_eval = eval_mind(&mind, &empty_base, &l, &c);

    let ctr_off = ol.tile_offset(0, 0);
    let off_off = ol.tile_offset(1, 0);

    let mut occ_base = empty_base.clone();
    occ_base[off_off + CH_OCCUPIED] = 1.0;
    let occ_eval = eval_mind(&mind, &occ_base, &l, &c);

    let mut channels = Vec::with_capacity(ol.tc());
    for ch in 0..ol.tc() {
        let env = is_env_channel(ch);
        let name = CHANNEL_NAMES
            .get(ch)
            .copied()
            .unwrap_or("unknown")
            .to_string();

        let empty_center = if env {
            let mut obs = empty_base.clone();
            obs[ctr_off + ch] = if ch == CH_PLAINS { 0.0 } else { 1.0 };
            Some(delta_between(&eval_mind(&mind, &obs, &l, &c), &empty_eval))
        } else {
            None
        };

        let empty_offcenter = if env {
            let mut obs = empty_base.clone();
            obs[off_off + ch] = if ch == CH_PLAINS { 0.0 } else { 1.0 };
            Some(delta_between(&eval_mind(&mind, &obs, &l, &c), &empty_eval))
        } else {
            None
        };

        let occupied_offcenter = if ch == CH_OCCUPIED {
            // Toggle CH_OCCUPIED from 0.0 -> 1.0 on the off-center tile.
            delta_between(&occ_eval, &empty_eval)
        } else {
            let mut obs = occ_base.clone();
            obs[off_off + ch] = if ch == CH_PLAINS { 0.0 } else { 1.0 };
            delta_between(&eval_mind(&mind, &obs, &l, &c), &occ_eval)
        };

        channels.push(ChannelSaliency {
            channel: ch,
            name,
            env,
            empty_center,
            empty_offcenter,
            occupied_offcenter,
        });
    }

    Ok(SaliencyReport {
        tile_channels: ol.tc(),
        channels,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tank_brain::v2::{TILE_K, random_genes};

    #[test]
    fn random_neural2_all_channels_live() {
        let cfg = Config::default();
        let l = Layout2::for_config(&cfg);
        let mut rng = Rng::from_seed(101);
        let genes = random_genes(&l, &cfg.brain, &mut rng);
        let report = check_neural2(&genes, &cfg).unwrap();
        let dead = report.dead_channels(1e-5);
        assert!(
            dead.is_empty(),
            "random neural2 mind had dead channels: {dead:?}"
        );
    }

    #[test]
    fn zeroed_channel_detected_as_dead() {
        let cfg = Config::default();
        let l = Layout2::for_config(&cfg);
        let mut rng = Rng::from_seed(102);
        let mut genes = random_genes(&l, &cfg.brain, &mut rng);
        let tin = l.tile_in();
        for k in 0..TILE_K {
            genes[l.w_tile.start + k * tin + CH_AROMA] = 0.0;
        }
        let report = check_neural2(&genes, &cfg).unwrap();
        let dead = report.dead_channels(1e-5);
        assert!(
            dead.iter()
                .any(|d| d.channel == CH_AROMA && d.probe == "empty_offcenter"),
            "expected CH_AROMA to be flagged dead on empty_offcenter, got {dead:?}"
        );
    }
}
