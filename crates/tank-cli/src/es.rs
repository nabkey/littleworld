//! Evolution Strategies (OpenAI ES) skill trainer for `neural2` genomes.
//!
//! Optimizes a `neural2` genome (either full genome, spatial weights, or *only* the
//! 5 new landscape channels so existing parenting/social skills stay 100% intact)
//! using antithetic sampling, centered rank shaping, and Adam updates in parallel.

use std::path::PathBuf;
use std::time::Instant;

use rayon::prelude::*;
use tank_brain::genome_file;
use tank_sim::controller::{Controller, MindState, ThinkInput};
use tank_sim::observe::{CH_AROMA, CH_DEATH, CH_PATH, CH_SHELTER, CH_SOUND, TILE_CHANNELS};
use tank_sim::rng::{Purpose, Rng};
use tank_sim::terrain::{Kind, Terrain};
use tank_sim::world::Bounty;
use tank_sim::{Action, Choice, Config, Dir, EventKind, Genome, Item, World};

mod scenarios;

use scenarios::eval_scenario;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scenario {
    WinterCaves,
    AromaHunt,
    RustleRendezvous,
    PathForager,
    CourtAndFeed,
    MiniIsland,
    Wean60,
    AllSenses,
}

impl Scenario {
    pub fn parse(s: &str) -> Result<Self, String> {
        match s {
            "winter-caves" | "caves" => Ok(Scenario::WinterCaves),
            "aroma-hunt" | "aroma" => Ok(Scenario::AromaHunt),
            "rustle-rendezvous" | "rustle" => Ok(Scenario::RustleRendezvous),
            "path-forager" | "path" => Ok(Scenario::PathForager),
            "court-and-feed" | "social" => Ok(Scenario::CourtAndFeed),
            "mini-island" | "island" => Ok(Scenario::MiniIsland),
            "wean-60" | "wean" => Ok(Scenario::Wean60),
            "all-senses" | "all" => Ok(Scenario::AllSenses),
            _ => Err(format!(
                "unknown ES scenario {s:?} (try: winter-caves, aroma-hunt, rustle-rendezvous, path-forager, court-and-feed, mini-island, wean-60, all-senses)"
            )),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EsMode {
    /// Only optimize the 5 new landscape channels (40 weights in `w_tile`), preserving all other skills.
    Landscape,
    /// Optimize all `w_tile` + directional weights.
    Spatial,
    /// Optimize the entire genome (excluding self-adaptive sigmas).
    Full,
}

impl EsMode {
    pub fn parse(s: &str) -> Result<Self, String> {
        match s {
            "landscape" => Ok(EsMode::Landscape),
            "spatial" => Ok(EsMode::Spatial),
            "full" => Ok(EsMode::Full),
            _ => Err(format!(
                "unknown ES mode {s:?} (try: landscape, spatial, full)"
            )),
        }
    }
}

pub struct EsArgs {
    pub scenario: Scenario,
    pub mode: EsMode,
    pub init: Option<PathBuf>,
    pub config: Option<PathBuf>,
    pub out: PathBuf,
    pub gens: usize,
    pub pop: usize,
    pub episodes: usize,
    pub sigma: f32,
    pub lr: f32,
    pub seed: u64,
}

/// Which weight indices in a `neural2` genome are trainable for a given `EsMode`.
fn trainable_indices(len: usize, mode: EsMode) -> Vec<usize> {
    let tile_in = TILE_CHANNELS + 4; // 34
    let w_tile_len = 8 * tile_in; // 272
    match mode {
        EsMode::Landscape => {
            let cols = [CH_SOUND, CH_AROMA, CH_PATH, CH_DEATH, CH_SHELTER];
            let mut idx = Vec::with_capacity(8 * cols.len());
            for k in 0..8 {
                for &c in &cols {
                    let i = k * tile_in + c;
                    if i < len {
                        idx.push(i);
                    }
                }
            }
            idx
        }
        EsMode::Spatial => {
            // w_tile (272) + w_dir_q/k/direct (~first 1200 weights)
            let end = (w_tile_len + 800).min(len.saturating_sub(5));
            (0..end).collect()
        }
        EsMode::Full => (0..len.saturating_sub(5)).collect(),
    }
}

fn base_arena_config(cfg: &Config, size: u32) -> Config {
    let mut c = cfg.clone();
    c.engine.controller = "neural2".into();
    c.engine.founders = 0;
    c.engine.population_floor = 0;
    c.engine.plenty_years = 0.0;
    c.engine.plenty_taper_years = 0.0;
    c.engine.childhood = false;
    c.actions.reproduce_threshold = 1e9;
    c.world.bounty_per_day = 0.0;
    c.world.width = size;
    c.world.height = size;
    c
}

/// Wrapper controller: slot 0 is the candidate `neural2` mind; slot 1 (if present) is a scripted partner.
struct PartnerCtrl {
    neural: Box<dyn Controller>,
    partner_slot: Option<u32>,
    anchor: (i32, i32),
}

impl Controller for PartnerCtrl {
    fn name(&self) -> &'static str {
        "es-partner"
    }
    fn random_mind(&self, rng: &mut Rng) -> Vec<f32> {
        self.neural.random_mind(rng)
    }
    fn breed(&self, a: &[f32], b: Option<&[f32]>, rng: &mut Rng) -> Vec<f32> {
        self.neural.breed(a, b, rng)
    }
    fn on_spawn(&mut self, slot: u32, mind: &[f32]) {
        self.neural.on_spawn(slot, mind);
    }
    fn on_despawn(&mut self, slot: u32) {
        self.neural.on_despawn(slot);
    }
    fn think(&mut self, input: &ThinkInput, out: &mut [Choice]) {
        self.neural.think(input, out);
        if let Some(ps) = self.partner_slot {
            for (k, &s) in input.slots.iter().enumerate() {
                if s == ps {
                    // Partner paces gently around its anchor, emitting rustling sound every tick!
                    let dirs = [Dir::N, Dir::E, Dir::S, Dir::W];
                    let d = dirs[((input.tick / 3) as usize) % 4];
                    let _ = self.anchor;
                    out[k] = Choice {
                        action: if input.tick.is_multiple_of(2) {
                            Action::Move
                        } else {
                            Action::Gather
                        },
                        dir: d,
                        item: Item::Grain,
                        signal: 0,
                    };
                }
            }
        }
    }
    fn introspect(&self, slot: u32) -> Option<MindState> {
        self.neural.introspect(slot)
    }
}

/// Centered rank shaping in [-0.5, 0.5] (standard OpenAI ES utility transform).
fn centered_ranks(scores: &[f32]) -> Vec<f32> {
    let n = scores.len();
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by(|&a, &b| scores[a].total_cmp(&scores[b]));
    let mut ranks = vec![0.0f32; n];
    for (rank, &idx) in order.iter().enumerate() {
        ranks[idx] = rank as f32 / (n.saturating_sub(1).max(1) as f32) - 0.5;
    }
    ranks
}

pub fn run(args: EsArgs) -> Result<(), String> {
    let mut cfg = match &args.config {
        Some(p) => {
            let text = std::fs::read_to_string(p).map_err(|e| format!("{}: {e}", p.display()))?;
            Config::from_toml(&text).map_err(|e| e.to_string())?
        }
        None => Config::default(),
    };
    cfg.engine.controller = "neural2".into();
    cfg.world.landscape_fields = true;

    let mut base = if let Some(init_path) = &args.init {
        let raw = std::fs::read(init_path).map_err(|e| format!("{}: {e}", init_path.display()))?;
        genome_file::decode(&raw).map_err(|e| format!("{}: {e}", init_path.display()))?
    } else {
        let ctrl = tank_brain::controller_by_name("neural2", &cfg).unwrap();
        let mut rng = Rng::stream(args.seed, 0, Purpose::Founders, 0);
        let tpy = tank_sim::calendar::ticks_per_year(&cfg.calendar);
        Genome {
            traits: tank_sim::Traits::random(&mut rng, &cfg.body, tpy),
            mind: ctrl.random_mind(&mut rng),
        }
    };

    let indices = trainable_indices(base.mind.len(), args.mode);
    let dim = indices.len();
    let pairs = (args.pop / 2).max(2);
    let pop = pairs * 2;

    let start = Instant::now();
    let eval_seed = args.seed.wrapping_mul(31) + 777;
    let init_scores = [
        eval_scenario(&base, &cfg, Scenario::WinterCaves, args.episodes, eval_seed),
        eval_scenario(&base, &cfg, Scenario::AromaHunt, args.episodes, eval_seed),
        eval_scenario(
            &base,
            &cfg,
            Scenario::RustleRendezvous,
            args.episodes,
            eval_seed,
        ),
        eval_scenario(&base, &cfg, Scenario::PathForager, args.episodes, eval_seed),
        eval_scenario(
            &base,
            &cfg,
            Scenario::CourtAndFeed,
            args.episodes,
            eval_seed,
        ),
        eval_scenario(&base, &cfg, Scenario::MiniIsland, args.episodes, eval_seed),
    ];
    let init_target = eval_scenario(&base, &cfg, args.scenario, args.episodes, eval_seed);

    eprintln!(
        "es: scenario={:?} mode={:?} trainable={dim}/{} gens={} pop={} eps={} sigma={} lr={}",
        args.scenario,
        args.mode,
        base.mind.len(),
        args.gens,
        pop,
        args.episodes,
        args.sigma,
        args.lr
    );
    eprintln!(
        "baseline: target={init_target:.3}  (caves={:.3}, aroma={:.3}, rustle={:.3}, path={:.3}, social={:.3}, island={:.3})",
        init_scores[0],
        init_scores[1],
        init_scores[2],
        init_scores[3],
        init_scores[4],
        init_scores[5]
    );
    log_landscape_saliency("preflight", &base, &cfg);
    println!(
        "{:>4} {:>7} {:>7} {:>7}  {:>29}",
        "gen", "center", "mean", "best", "RMS(snd  arm  pth  dth  shl)"
    );

    // Adam state over trainable parameters.
    let mut m = vec![0.0f32; dim];
    let mut v = vec![0.0f32; dim];
    let beta1 = 0.9f32;
    let beta2 = 0.999f32;
    let eps_adam = 1e-8f32;

    let mut best_genome = base.clone();
    let mut best_center = init_target;

    for gen_idx in 1..=args.gens {
        let gen_seed = args.seed.wrapping_add(gen_idx as u64 * 100_003);
        // Generate antithetic Gaussian perturbations.
        let mut rng = Rng::stream(gen_seed, gen_idx as u64, Purpose::Mutation, 1);
        let mut noises: Vec<Vec<f32>> = Vec::with_capacity(pairs);
        for _ in 0..pairs {
            let mut eps = Vec::with_capacity(dim);
            for _ in 0..dim {
                eps.push(rng.normal());
            }
            noises.push(eps);
        }

        // Evaluate all 2*pairs candidates in parallel on shared episode seeds for this generation!
        let scores: Vec<f32> = (0..pop)
            .into_par_iter()
            .map(|k| {
                let p = k / 2;
                let sign = if k % 2 == 0 { 1.0f32 } else { -1.0f32 };
                let mut g = base.clone();
                let eps = &noises[p];
                for (j, &wi) in indices.iter().enumerate() {
                    g.mind[wi] += sign * args.sigma * eps[j];
                }
                eval_scenario(&g, &cfg, args.scenario, args.episodes, gen_seed)
            })
            .collect();

        let ranks = centered_ranks(&scores);
        // Compute ES gradient estimate (note: ranks already scale-normalized).
        let mut grad = vec![0.0f32; dim];
        let inv = 1.0 / (pop as f32 * args.sigma);
        for p in 0..pairs {
            let diff = ranks[2 * p] - ranks[2 * p + 1];
            let eps = &noises[p];
            for j in 0..dim {
                grad[j] += diff * eps[j] * inv;
            }
        }

        // Adam ascent step + L2 weight decay & soft cap to keep ES weights in the clean introgression band.
        let t = gen_idx as f32;
        let b1_corr = 1.0 - beta1.powf(t);
        let b2_corr = 1.0 - beta2.powf(t);
        for (j, &wi) in indices.iter().enumerate() {
            let gj = grad[j] - 0.015 * base.mind[wi];
            m[j] = beta1 * m[j] + (1.0 - beta1) * gj;
            v[j] = beta2 * v[j] + (1.0 - beta2) * gj * gj;
            let mh = m[j] / b1_corr;
            let vh = v[j] / b2_corr;
            base.mind[wi] =
                (base.mind[wi] + args.lr * mh / (vh.sqrt() + eps_adam)).clamp(-1.2, 1.2);
        }

        if gen_idx == 1 || gen_idx % 5 == 0 || gen_idx == args.gens {
            let center = eval_scenario(&base, &cfg, args.scenario, args.episodes, eval_seed);
            if center > best_center {
                best_center = center;
                best_genome = base.clone();
            }
            let mean = scores.iter().sum::<f32>() / pop as f32;
            let best = scores.iter().copied().fold(f32::NEG_INFINITY, f32::max);
            let rms = crate::crucible::landscape_rms(&[&base]);
            println!(
                "{:>4} {:>7.3} {:>7.3} {:>7.3}  {:>5.3} {:>4.2} {:>4.2} {:>4.2} {:>4.2}",
                gen_idx, center, mean, best, rms[0], rms[1], rms[2], rms[3], rms[4]
            );
        }
    }

    // Final evaluation on all 6 scenarios using the best checkpointed center.
    let final_scores = [
        eval_scenario(
            &best_genome,
            &cfg,
            Scenario::WinterCaves,
            args.episodes,
            eval_seed,
        ),
        eval_scenario(
            &best_genome,
            &cfg,
            Scenario::AromaHunt,
            args.episodes,
            eval_seed,
        ),
        eval_scenario(
            &best_genome,
            &cfg,
            Scenario::RustleRendezvous,
            args.episodes,
            eval_seed,
        ),
        eval_scenario(
            &best_genome,
            &cfg,
            Scenario::PathForager,
            args.episodes,
            eval_seed,
        ),
        eval_scenario(
            &best_genome,
            &cfg,
            Scenario::CourtAndFeed,
            args.episodes,
            eval_seed,
        ),
        eval_scenario(
            &best_genome,
            &cfg,
            Scenario::MiniIsland,
            args.episodes,
            eval_seed,
        ),
    ];
    let final_target = eval_scenario(&best_genome, &cfg, args.scenario, args.episodes, eval_seed);

    if let Some(parent) = args.out.parent()
        && !parent.as_os_str().is_empty()
    {
        let _ = std::fs::create_dir_all(parent);
    }
    let bytes = genome_file::encode(&best_genome);
    std::fs::write(&args.out, bytes).map_err(|e| format!("{}: {e}", args.out.display()))?;
    eprintln!(
        "finished in {:.1}s -> {} | target: {init_target:.3} -> {final_target:.3} ({:+.3})",
        start.elapsed().as_secs_f64(),
        args.out.display(),
        final_target - init_target
    );
    eprintln!(
        "  all scenarios: caves {:.3}->{:.3}, aroma {:.3}->{:.3}, rustle {:.3}->{:.3}, path {:.3}->{:.3}, social {:.3}->{:.3}, island {:.3}->{:.3}",
        init_scores[0],
        final_scores[0],
        init_scores[1],
        final_scores[1],
        init_scores[2],
        final_scores[2],
        init_scores[3],
        final_scores[3],
        init_scores[4],
        final_scores[4],
        init_scores[5],
        final_scores[5],
    );
    log_landscape_saliency("post-run", &best_genome, &cfg);
    let mut ablated_cfg = cfg.clone();
    ablated_cfg.world.landscape_fields = false;
    let ablated = [
        eval_scenario(
            &best_genome,
            &ablated_cfg,
            Scenario::WinterCaves,
            args.episodes,
            eval_seed,
        ),
        eval_scenario(
            &best_genome,
            &ablated_cfg,
            Scenario::AromaHunt,
            args.episodes,
            eval_seed,
        ),
        eval_scenario(
            &best_genome,
            &ablated_cfg,
            Scenario::RustleRendezvous,
            args.episodes,
            eval_seed,
        ),
        eval_scenario(
            &best_genome,
            &ablated_cfg,
            Scenario::PathForager,
            args.episodes,
            eval_seed,
        ),
    ];
    eprintln!(
        "  ablation (fields on->off): caves {:.3}->{:.3} ({:+.3}), aroma {:.3}->{:.3} ({:+.3}), rustle {:.3}->{:.3} ({:+.3}), path {:.3}->{:.3} ({:+.3})",
        final_scores[0],
        ablated[0],
        ablated[0] - final_scores[0],
        final_scores[1],
        ablated[1],
        ablated[1] - final_scores[1],
        final_scores[2],
        ablated[2],
        ablated[2] - final_scores[2],
        final_scores[3],
        ablated[3],
        ablated[3] - final_scores[3],
    );
    Ok(())
}

fn log_landscape_saliency(tag: &str, genome: &Genome, cfg: &Config) {
    let Ok(report) = tank_probe::saliency::check_neural2(&genome.mind, cfg) else {
        return;
    };
    let dir = report.landscape_offcenter_dir();
    let rms = crate::crucible::landscape_rms(&[genome]);
    eprintln!(
        "  {tag} empty-tile dir saliency: snd={:.4} arm={:.4} pth={:.4} dth={:.4} shl={:.4}",
        dir[0], dir[1], dir[2], dir[3], dir[4]
    );
    let names = ["sound", "aroma", "path", "death", "shelter"];
    let dead: Vec<&str> = names
        .iter()
        .enumerate()
        .filter(|&(i, _)| rms[i] > 1e-4 && dir[i] <= 1e-6)
        .map(|(_, &n)| n)
        .collect();
    if !dead.is_empty() {
        eprintln!(
            "WARNING ({tag}): non-zero weights but zero empty-tile saliency on: {}",
            dead.join(", ")
        );
    }
}
