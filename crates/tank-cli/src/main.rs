//! `tank-cli`: headless runs, snapshots, timelapses and benchmarks.

mod crucible;
mod es;
mod render;
mod summary;
mod watch;

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;

use clap::{Parser, Subcommand};
use tank_sim::{Config, Controller, World};

mod analyze;

use analyze::{analyze_run, print_book};

#[derive(Parser)]
#[command(name = "tank-cli", about = "Little World: headless tools")]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(clap::Args, Clone)]
struct WorldArgs {
    /// TOML config (defaults are used for anything not set).
    #[arg(long)]
    config: Option<PathBuf>,
    /// Overrides the config's seed.
    #[arg(long)]
    seed: Option<u64>,
}

#[derive(Subcommand)]
enum GenomeCmd {
    /// Export a genome from a run's newest checkpoint: a living body by id, a hall-of-fame
    /// entry by id, or the best of the hall of fame.
    Export {
        #[arg(long)]
        run: PathBuf,
        /// Body id (living, or in the hall of fame). Omit for the hall of fame's best.
        #[arg(long)]
        id: Option<u64>,
        /// Use the newest checkpoint at or before this tick (default: the newest).
        #[arg(long)]
        at: Option<u64>,
        #[arg(long, default_value = "genome.bin")]
        out: PathBuf,
        /// Instead of one genome, export this many living bodies spread evenly over the
        /// population (in slot order), into the directory given by --out.
        #[arg(long)]
        sample: Option<usize>,
        /// With --sample: only members of this people (its id, or part of its name).
        #[arg(long)]
        people: Option<String>,
    },
}

#[derive(Subcommand)]
enum Cmd {
    /// Run to a tick and write a PNG of the world.
    Snapshot {
        #[command(flatten)]
        world: WorldArgs,
        #[arg(long)]
        tick: u64,
        #[arg(long, default_value = "world.png")]
        out: PathBuf,
        /// Pixels per tile.
        #[arg(long, default_value_t = 3)]
        scale: u32,
    },
    /// Write numbered PNG frames every N ticks up to a tick.
    Timelapse {
        #[command(flatten)]
        world: WorldArgs,
        #[arg(long)]
        to: u64,
        #[arg(long)]
        every: u64,
        #[arg(long, default_value = "frames")]
        out: PathBuf,
        #[arg(long, default_value_t = 3)]
        scale: u32,
    },
    /// Run headless and print the per-season summary.
    Run {
        #[command(flatten)]
        world: WorldArgs,
        #[arg(long)]
        ticks: u64,
        /// Watch with the observatory and print the chronicle at the end.
        #[arg(long)]
        chronicle: bool,
        /// Least important entries to print with --chronicle: minor, notable or major.
        #[arg(long, default_value = "notable")]
        min: String,
    },
    /// Print a run's chronicle as a book, from its newest checkpoint.
    Chronicle {
        /// Run directory.
        run: PathBuf,
        /// Least important entries to print: minor, notable or major.
        #[arg(long, default_value = "notable")]
        min: String,
        /// Only entries about peoples whose name contains this.
        #[arg(long)]
        people: Option<String>,
    },
    /// Measure ticks per second with a steady population.
    Bench {
        #[command(flatten)]
        world: WorldArgs,
        #[arg(long, default_value_t = 2000)]
        bodies: u32,
        #[arg(long, default_value_t = 2000)]
        ticks: u64,
        /// Also run the observatory, and report its cost.
        #[arg(long)]
        observe: bool,
    },
    /// Render several seeds at one tick into a single contact sheet.
    Contact {
        #[command(flatten)]
        world: WorldArgs,
        /// Comma-separated seeds.
        #[arg(long, value_delimiter = ',', default_value = "1,2,3,4,5,6,7,8,9,10")]
        seeds: Vec<u64>,
        #[arg(long)]
        tick: u64,
        #[arg(long, default_value_t = 5)]
        cols: u32,
        #[arg(long, default_value_t = 1)]
        scale: u32,
        #[arg(long, default_value = "contact.png")]
        out: PathBuf,
    },
    /// Watch a running tank: a live ticker plus notable events.
    Tail {
        /// Server address, e.g. ws://127.0.0.1:7070
        #[arg(default_value = "ws://127.0.0.1:7070")]
        url: String,
    },
    /// Write every message from a running tank as JSON lines.
    /// List a body's living descendants on a running tank (follows the server's records
    /// of the living and the recently dead).
    Family {
        #[arg(long)]
        id: u64,
        #[arg(long, default_value = "ws://127.0.0.1:7070")]
        url: String,
    },
    Dump {
        #[arg(default_value = "ws://127.0.0.1:7070")]
        url: String,
        /// Stop after this many seconds.
        #[arg(long)]
        seconds: Option<u64>,
        /// Output file (default stdout).
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Run a genome in scripted probe arenas and report what it does.
    Probe {
        /// Genome file (from `genome export`).
        #[arg(long)]
        genome: PathBuf,
        /// forage, kin-or-stranger, under-attack or gift (default: all four).
        #[arg(long)]
        arena: Option<String>,
        #[arg(long, default_value_t = 100)]
        episodes: u32,
        #[arg(long, default_value_t = 1)]
        seed: u64,
        /// Print JSON instead of a table.
        #[arg(long)]
        json: bool,
        /// Hide faces (a control: does the behaviour depend on them?).
        #[arg(long)]
        no_faces: bool,
        /// World config TOML (e.g. to set `controller = "neural2"`).
        #[arg(long)]
        config: Option<PathBuf>,
        /// Run per-channel observation saliency (empty vs. occupied tile liveness) instead of arenas.
        #[arg(long)]
        saliency: bool,
    },
    /// Work with genomes.
    Genome {
        #[command(subcommand)]
        cmd: GenomeCmd,
    },
    /// Print the default configuration as TOML.
    DefaultConfig,
    /// Summarise a run's telemetry (`history/seasons.jsonl`, `shifts.jsonl`, `probes.jsonl`).
    Analyze {
        /// Run directory.
        #[arg(long)]
        run: PathBuf,
        /// Years per summary row.
        #[arg(long, default_value_t = 25)]
        every: u64,
    },
    /// Run a headless Crucible Island (fast ecological evolution or multi-tribe contact).
    Crucible {
        /// Crucible TOML config.
        #[arg(long)]
        config: PathBuf,
        /// World seed override.
        #[arg(long)]
        seed: Option<u64>,
        /// Number of in-world years to evolve.
        #[arg(long, default_value_t = 120)]
        years: u64,
        /// Years between printed telemetry rows.
        #[arg(long, default_value_t = 10)]
        every: u64,
        /// Seed genome files or directories (comma-separated or repeated).
        #[arg(long, value_delimiter = ',')]
        seed_genomes: Vec<PathBuf>,
        /// Labeled tribes for contact experiments: `Name:path/to/dir_or_file` (repeatable).
        #[arg(long = "tribe")]
        tribes: Vec<String>,
        /// Directory to export top evolved genomes + report.json.
        #[arg(long)]
        out: Option<PathBuf>,
        /// Number of top living genomes to export.
        #[arg(long, default_value_t = 16)]
        export: usize,
        /// Floor spatial mutation sigma on seeded genomes so new channels explore faster.
        #[arg(long)]
        spatial_sigma: Option<f32>,
        /// Pack all founders into a single western valley to test emergent recolonization.
        #[arg(long)]
        cluster_origin: bool,
    },
    /// Train a `neural2` genome with parallel Evolution Strategies (OpenAI ES).
    Es {
        /// Scenario: winter-caves, aroma-hunt, rustle-rendezvous, path-forager, court-and-feed, mini-island, wean-60, all-senses.
        #[arg(long, default_value = "all-senses")]
        scenario: String,
        /// Trainable parameter mask: landscape (only 5 new fields), spatial, or full.
        #[arg(long, default_value = "landscape")]
        mode: String,
        /// Starting genome `.bin` (omit to start from a fresh random `neural2` genome).
        #[arg(long)]
        init: Option<PathBuf>,
        /// Optional base world config TOML.
        #[arg(long)]
        config: Option<PathBuf>,
        /// Output `.bin` path for the trained genome.
        #[arg(long)]
        out: PathBuf,
        /// Number of ES generations.
        #[arg(long, default_value_t = 60)]
        gens: usize,
        /// Population size per generation (even; antithetic pairs).
        #[arg(long, default_value_t = 32)]
        pop: usize,
        /// Episodes per candidate per generation.
        #[arg(long, default_value_t = 6)]
        episodes: usize,
        /// Perturbation standard deviation.
        #[arg(long, default_value_t = 0.15)]
        sigma: f32,
        /// Adam learning rate.
        #[arg(long, default_value_t = 0.08)]
        lr: f32,
        /// RNG seed.
        #[arg(long, default_value_t = 1)]
        seed: u64,
    },
}

fn load(args: &WorldArgs) -> Result<Config, String> {
    let mut cfg = match &args.config {
        Some(p) => {
            let s = std::fs::read_to_string(p).map_err(|e| format!("{}: {e}", p.display()))?;
            Config::from_toml(&s).map_err(|e| format!("{}: {e}", p.display()))?
        }
        None => Config::default(),
    };
    if let Some(s) = args.seed {
        cfg.seed = s;
    }
    Ok(cfg)
}

fn make(cfg: Config) -> Result<(World, Box<dyn Controller>), String> {
    let mut ctrl = tank_brain::controller_by_name(&cfg.engine.controller, &cfg)
        .ok_or_else(|| format!("unknown controller {:?}", cfg.engine.controller))?;
    let world = World::new(cfg, ctrl.as_mut()).map_err(|e| e.to_string())?;
    Ok((world, ctrl))
}

fn save(world: &World, scale: u32, path: &Path) -> Result<(), String> {
    render::render(world, scale)
        .save(path)
        .map_err(|e| format!("{}: {e}", path.display()))
}

fn run(cli: Cli) -> Result<(), String> {
    match cli.cmd {
        Cmd::Snapshot {
            world,
            tick,
            out,
            scale,
        } => {
            let (mut w, mut ctrl) = make(load(&world)?)?;
            let mut sum = summary::Summary::new(&w);
            while w.tick < tick {
                let ev = w.step(ctrl.as_mut());
                sum.record(&w, &ev);
            }
            save(&w, scale, &out)?;
            sum.finish(&w);
            eprintln!("wrote {}", out.display());
        }
        Cmd::Timelapse {
            world,
            to,
            every,
            out,
            scale,
        } => {
            if every == 0 {
                return Err("--every must be > 0".into());
            }
            std::fs::create_dir_all(&out).map_err(|e| format!("{}: {e}", out.display()))?;
            let (mut w, mut ctrl) = make(load(&world)?)?;
            let mut sum = summary::Summary::new(&w);
            let mut frame = 0;
            while w.tick < to {
                let ev = w.step(ctrl.as_mut());
                sum.record(&w, &ev);
                if w.tick.is_multiple_of(every) {
                    save(&w, scale, &out.join(format!("frame-{frame:05}.png")))?;
                    frame += 1;
                }
            }
            sum.finish(&w);
            eprintln!("wrote {frame} frames to {}", out.display());
        }
        Cmd::Run {
            world,
            ticks,
            chronicle,
            min,
        } => {
            let min = parse_importance(&min)?;
            let (mut w, mut ctrl) = make(load(&world)?)?;
            let mut obs = chronicle.then(|| tank_observe::Observatory::new(&w));
            let mut sum = summary::Summary::new(&w);
            let start = Instant::now();
            for _ in 0..ticks {
                let ev = w.step(ctrl.as_mut());
                sum.record(&w, &ev);
                if let Some(o) = obs.as_mut() {
                    o.observe(&w, &ev);
                }
            }
            sum.finish(&w);
            if let Some(o) = &obs {
                print_book(&o.chronicle, min, None, &w.config.calendar);
            }
            let secs = start.elapsed().as_secs_f64();
            eprintln!(
                "{ticks} ticks in {secs:.2}s ({:.0} ticks/s), hash {:016x}",
                ticks as f64 / secs,
                w.state_hash()
            );
        }
        Cmd::Bench {
            world,
            bodies,
            ticks,
            observe,
        } => {
            let mut cfg = load(&world)?;
            cfg.engine.founders = bodies;
            cfg.engine.population_floor = bodies;
            let (mut w, mut ctrl) = make(cfg)?;
            let mut obs = observe.then(|| tank_observe::Observatory::new(&w));
            for _ in 0..200 {
                let ev = w.step(ctrl.as_mut());
                if let Some(o) = obs.as_mut() {
                    o.observe(&w, &ev);
                }
            }
            if std::env::var_os("TANK_PROFILE").is_some() {
                tank_sim::prof::ON.store(true, std::sync::atomic::Ordering::Relaxed);
            }
            let start = Instant::now();
            let mut pop = 0u64;
            let mut obs_secs = 0.0;
            for _ in 0..ticks {
                let ev = w.step(ctrl.as_mut());
                if let Some(o) = obs.as_mut() {
                    let t = Instant::now();
                    o.observe(&w, &ev);
                    obs_secs += t.elapsed().as_secs_f64();
                }
                pop += w.population() as u64;
            }
            let secs = start.elapsed().as_secs_f64();
            if observe {
                println!(
                    "observatory: {:.3} ms/tick, {:.1}% of the tick",
                    obs_secs * 1000.0 / ticks as f64,
                    obs_secs / secs * 100.0
                );
            }
            println!(
                "{} controller, {}x{} map, mean population {:.0}: {:.0} ticks/s ({:.3} ms/tick, {} threads)",
                w.config.engine.controller,
                w.terrain.width,
                w.terrain.height,
                pop as f64 / ticks as f64,
                ticks as f64 / secs,
                secs * 1000.0 / ticks as f64,
                rayon::current_num_threads()
            );
            println!("state hash {:016x}", w.state_hash());
            if tank_sim::prof::on() {
                let ld =
                    |k: usize| tank_sim::prof::NS[k].load(std::sync::atomic::Ordering::Relaxed);
                for (k, name) in tank_sim::prof::NAMES.iter().enumerate().take(12) {
                    println!(
                        "  {:32} {:8.3} ms/tick",
                        name,
                        ld(k) as f64 / 1e6 / ticks as f64
                    );
                }
                let calls = ld(19).max(1) as f64;
                for (k, name) in tank_sim::prof::NAMES.iter().enumerate().skip(12).take(7) {
                    println!("  {:32} {:8.0} per mind", name, ld(k) as f64 / calls);
                }
            }
        }
        Cmd::Contact {
            world,
            seeds,
            tick,
            cols,
            scale,
            out,
        } => {
            use rayon::prelude::*;
            let base = load(&world)?;
            let imgs: Result<Vec<render::Image>, String> = seeds
                .par_iter()
                .map(|&seed| {
                    let mut cfg = base.clone();
                    cfg.seed = seed;
                    let (mut w, mut ctrl) = make(cfg)?;
                    while w.tick < tick {
                        w.step(ctrl.as_mut());
                    }
                    let mut img = render::render(&w, scale);
                    img.text(4, img.h - 12, &format!("SEED {seed}"), 2, [255, 255, 255]);
                    Ok(img)
                })
                .collect();
            render::Image::grid(&imgs?, cols)
                .save(&out)
                .map_err(|e| format!("{}: {e}", out.display()))?;
            eprintln!("wrote {}", out.display());
        }
        Cmd::Tail { url } => runtime()?.block_on(watch::tail(&url))?,
        Cmd::Family { id, url } => runtime()?.block_on(watch::family(&url, id))?,
        Cmd::Dump { url, seconds, out } => {
            runtime()?.block_on(watch::dump(&url, seconds, out.as_deref()))?
        }
        Cmd::Probe {
            genome,
            arena,
            episodes,
            seed,
            json,
            no_faces,
            config,
            saliency,
        } => {
            let bytes = std::fs::read(&genome).map_err(|e| format!("{}: {e}", genome.display()))?;
            let g = tank_brain::genome_file::decode(&bytes)?;
            let mut cfg = match config {
                Some(p) => {
                    let s =
                        std::fs::read_to_string(&p).map_err(|e| format!("{}: {e}", p.display()))?;
                    Config::from_toml(&s).map_err(|e| format!("{}: {e}", p.display()))?
                }
                None => Config::default(),
            };
            cfg.engine.faces = !no_faces;
            if saliency {
                let report = tank_probe::saliency::check_neural2(&g.mind, &cfg)?;
                let dead = report.dead_channels(1e-5);
                if json {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?
                    );
                } else {
                    print!("{}", report.table());
                }
                if !dead.is_empty() {
                    eprintln!(
                        "WARNING: {} dead observation channel probe(s): {}",
                        dead.len(),
                        dead.iter()
                            .map(|d| format!("{}@{}", d.name, d.probe))
                            .collect::<Vec<_>>()
                            .join(", ")
                    );
                }
                return Ok(());
            }
            let arenas = match arena {
                Some(a) => vec![
                    tank_probe::Arena::parse(&a).ok_or_else(|| format!("unknown arena {a:?}"))?,
                ],
                None => tank_probe::Arena::ALL.to_vec(),
            };
            let reports: Vec<_> = arenas
                .iter()
                .map(|&a| tank_probe::run(&g, a, episodes, seed, &cfg))
                .collect();
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&reports).map_err(|e| e.to_string())?
                );
            } else {
                for r in &reports {
                    print!("{}", r.table());
                }
            }
        }
        Cmd::Genome {
            cmd:
                GenomeCmd::Export {
                    run,
                    id,
                    out,
                    at,
                    sample,
                    people,
                },
        } => {
            let rd = tank_server::run::RunDir::new(&run);
            let (tick, path) = rd
                .list_checkpoints()
                .map_err(|e| e.to_string())?
                .into_iter()
                .rev()
                .find(|(t, _)| at.is_none_or(|a| *t <= a))
                .ok_or("no checkpoint at or before that tick")?;
            let payload = tank_server::run::read_checkpoint(&path).map_err(|e| e.to_string())?;
            let w = payload.world;
            if let Some(n) = sample {
                std::fs::create_dir_all(&out).map_err(|e| format!("{}: {e}", out.display()))?;
                let obs = &payload.observatory;
                let wanted = |i: usize| match &people {
                    None => true,
                    Some(q) => obs
                        .people_of(w.bodies.id[i].0)
                        .is_some_and(|(pid, name, _)| {
                            q.parse::<u64>()
                                .map_or(name.contains(q.as_str()), |n| n == pid)
                        }),
                };
                let living: Vec<usize> = (0..w.bodies.alive.len())
                    .filter(|&i| w.bodies.alive[i] && wanted(i))
                    .collect();
                if living.is_empty() {
                    return Err("no living bodies match".into());
                }
                let n = n.min(living.len());
                for k in 0..n {
                    let i = living[k * living.len() / n.max(1)];
                    let p = out.join(format!("{}.bin", w.bodies.id[i].0));
                    std::fs::write(&p, tank_brain::genome_file::encode(&w.bodies.genome[i]))
                        .map_err(|e| format!("{}: {e}", p.display()))?;
                }
                eprintln!(
                    "exported {n} of {} living bodies from tick {tick} to {}",
                    living.len(),
                    out.display()
                );
                return Ok(());
            }
            let (g, what) = match id {
                Some(id) => {
                    let bid = tank_sim::BodyId(id);
                    if let Some(s) = w.slot_of(bid) {
                        (
                            w.bodies.genome[s as usize].clone(),
                            format!("living body {id}"),
                        )
                    } else if let Some(h) = w.hall.iter().find(|h| h.id == bid) {
                        (h.genome.clone(), format!("hall-of-fame body {id}"))
                    } else {
                        return Err(format!(
                            "body {id} is neither alive nor in the hall of fame at tick {tick}"
                        ));
                    }
                }
                None => {
                    let h = w.hall.first().ok_or("the hall of fame is empty")?;
                    (
                        h.genome.clone(),
                        format!("hall-of-fame leader {} (score {:.0})", h.id.0, h.score),
                    )
                }
            };
            std::fs::write(&out, tank_brain::genome_file::encode(&g))
                .map_err(|e| format!("{}: {e}", out.display()))?;
            eprintln!("exported {what} from tick {tick} to {}", out.display());
        }
        Cmd::Chronicle { run, min, people } => {
            let min = parse_importance(&min)?;
            let rd = tank_server::run::RunDir::new(&run);
            let (_, path) = rd
                .list_checkpoints()
                .map_err(|e| e.to_string())?
                .pop()
                .ok_or("that run has no checkpoints yet")?;
            let p = tank_server::run::read_checkpoint(&path).map_err(|e| e.to_string())?;
            let ids: Option<Vec<u64>> = people.map(|needle| {
                let needle = needle.to_lowercase();
                p.observatory
                    .peoples()
                    .into_iter()
                    .filter(|v| v.name.to_lowercase().contains(&needle))
                    .map(|v| v.id)
                    .collect()
            });
            print_book(
                &p.observatory.chronicle,
                min,
                ids.as_deref(),
                &p.world.config.calendar,
            );
        }
        Cmd::DefaultConfig => print!("{}", Config::default().to_toml()),
        Cmd::Analyze { run, every } => analyze_run(&run, every.max(1))?,
        Cmd::Crucible {
            config,
            seed,
            years,
            every,
            seed_genomes,
            tribes,
            out,
            export,
            spatial_sigma,
            cluster_origin,
        } => crucible::run(crucible::CrucibleArgs {
            config,
            seed,
            years,
            every,
            seed_genomes,
            tribes,
            out,
            export,
            spatial_sigma,
            cluster_origin,
        })?,
        Cmd::Es {
            scenario,
            mode,
            init,
            config,
            out,
            gens,
            pop,
            episodes,
            sigma,
            lr,
            seed,
        } => es::run(es::EsArgs {
            scenario: es::Scenario::parse(&scenario)?,
            mode: es::EsMode::parse(&mode)?,
            init,
            config,
            out,
            gens,
            pop,
            episodes,
            sigma,
            lr,
            seed,
        })?,
    }
    Ok(())
}

fn parse_importance(s: &str) -> Result<tank_proto::observe::Importance, String> {
    use tank_proto::observe::Importance;
    match s {
        "minor" => Ok(Importance::Minor),
        "notable" => Ok(Importance::Notable),
        "major" => Ok(Importance::Major),
        _ => Err(format!("unknown importance {s:?} (minor, notable, major)")),
    }
}

fn runtime() -> Result<tokio::runtime::Runtime, String> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| e.to_string())
}

fn main() -> ExitCode {
    match run(Cli::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}
