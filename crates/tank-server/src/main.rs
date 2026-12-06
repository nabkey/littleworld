//! `tank`: run a Little World tank.

use std::net::SocketAddr;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use tank_proto::Speed;
use tank_server::run::RunDir;
use tank_server::{ServeOptions, serve};
use tank_sim::Config;

#[derive(Parser)]
#[command(name = "tank", about = "Little World: the tank server")]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Run a tank: create the run directory if new, otherwise resume it.
    Serve {
        /// Run directory (e.g. runs/my-run).
        #[arg(long)]
        run: PathBuf,
        /// Configuration for a NEW run. Existing runs always use their own config.toml.
        #[arg(long)]
        config: Option<PathBuf>,
        /// Seed for a new run (overrides the config's seed).
        #[arg(long)]
        seed: Option<u64>,
        #[arg(long, default_value = "127.0.0.1:7070")]
        bind: SocketAddr,
        /// Token required for controls when bound to a non-loopback address.
        #[arg(long, env = "TANK_TOKEN")]
        token: Option<String>,
        /// Viewer files to serve.
        #[arg(long, default_value = "crates/tank-viewer/dist")]
        dist: PathBuf,
        /// Starting speed: paused, live, 2, 4, 8, ... or max.
        #[arg(long, default_value = "live")]
        speed: String,
        /// Live rate in ticks per second.
        #[arg(long, default_value_t = 10.0)]
        live_tps: f32,
        /// Ticks between checkpoints (default: one in-world year).
        #[arg(long)]
        checkpoint_every: Option<u64>,
        /// Pause when the world reaches this tick (for screenshots and reproducible captures).
        #[arg(long)]
        stop_at: Option<u64>,
        /// For a new run: founders descend (with mutation) from these genome files.
        #[arg(long, value_delimiter = ',')]
        seed_genomes: Vec<PathBuf>,
    },
    /// Start a new run from a checkpoint of an existing one.
    Fork {
        /// The run to fork.
        #[arg(long)]
        from: PathBuf,
        /// The new run directory.
        #[arg(long)]
        run: PathBuf,
        /// Fork from the newest checkpoint at or before this tick (default: newest).
        #[arg(long)]
        at: Option<u64>,
        /// TOML file of configuration overrides for the new run.
        #[arg(long)]
        overrides: Option<PathBuf>,
    },
}

pub fn parse_speed(s: &str) -> Result<Speed, String> {
    match s {
        "paused" | "pause" => Ok(Speed::Paused),
        "live" => Ok(Speed::Live(1)),
        "max" => Ok(Speed::Max),
        n => n
            .trim_end_matches('x')
            .parse::<u16>()
            .map(|n| Speed::Live(n.max(1)))
            .map_err(|_| format!("unknown speed {s:?} (paused, live, 2, 4, ..., max)")),
    }
}

async fn run(cli: Cli) -> Result<(), String> {
    match cli.cmd {
        Cmd::Serve {
            run,
            config,
            seed,
            bind,
            token,
            dist,
            speed,
            live_tps,
            checkpoint_every,
            stop_at,
            seed_genomes,
        } => {
            let rd = RunDir::new(run);
            if rd.exists() {
                if let Some(p) = &config {
                    let given =
                        std::fs::read_to_string(p).map_err(|e| format!("{}: {e}", p.display()))?;
                    let given = Config::from_toml(&given).map_err(|e| e.to_string())?;
                    let own = rd.read_config().map_err(|e| e.to_string())?;
                    if given != own {
                        return Err(format!(
                            "{} already exists and uses its own config.toml, which differs from {}.\n\
                             To try a different configuration from this run's state, create a new run with\n\
                             `tank fork --from {} --run <new> --overrides <file>`.",
                            rd.path.display(),
                            p.display(),
                            rd.path.display()
                        ));
                    }
                }
                if seed.is_some() || !seed_genomes.is_empty() {
                    return Err("--seed and --seed-genomes only apply to new runs".into());
                }
            } else {
                let mut cfg = match &config {
                    Some(p) => {
                        let s = std::fs::read_to_string(p)
                            .map_err(|e| format!("{}: {e}", p.display()))?;
                        Config::from_toml(&s).map_err(|e| format!("{}: {e}", p.display()))?
                    }
                    None => Config::default(),
                };
                if let Some(s) = seed {
                    cfg.seed = s;
                }
                rd.create(&cfg).map_err(|e| e.to_string())?;
                if !seed_genomes.is_empty() {
                    let mut gs = Vec::new();
                    for p in &seed_genomes {
                        let b = std::fs::read(p).map_err(|e| format!("{}: {e}", p.display()))?;
                        gs.push(
                            tank_brain::genome_file::decode(&b)
                                .map_err(|e| format!("{}: {e}", p.display()))?,
                        );
                    }
                    rd.write_founders(&gs).map_err(|e| e.to_string())?;
                    eprintln!("founders will descend from {} genome(s)", gs.len());
                }
                eprintln!("created run {}", rd.path.display());
            }
            let mut opts = ServeOptions::new(rd);
            opts.bind = bind;
            opts.token = token;
            opts.dist = dist;
            opts.speed = parse_speed(&speed)?;
            opts.live_tps = live_tps;
            opts.checkpoint_every = checkpoint_every;
            opts.stop_at = stop_at;
            if !bind.ip().is_loopback() && opts.token.is_none() {
                eprintln!("warning: bound to {bind} without --token; controls are disabled");
            }
            let handle = serve(opts).await?;
            for n in &handle.notes {
                eprintln!("{n}");
            }
            match handle.resumed_at {
                Some(t) => eprintln!("resumed at tick {t}"),
                None => eprintln!("started a new world"),
            }
            eprintln!(
                "watching on http://{} (ws://{}/ws)",
                handle.addr, handle.addr
            );
            wait_for_signal().await;
            eprintln!("shutting down…");
            if let Some(t) = handle.shutdown().await {
                eprintln!("checkpointed at tick {t}");
            }
        }
        Cmd::Fork {
            from,
            run,
            at,
            overrides,
        } => {
            let parent = RunDir::new(from);
            let child = RunDir::new(run);
            let ov = match &overrides {
                Some(p) => {
                    Some(std::fs::read_to_string(p).map_err(|e| format!("{}: {e}", p.display()))?)
                }
                None => None,
            };
            let tick = child
                .fork(&parent, at, ov.as_deref())
                .map_err(|e| e.to_string())?;
            eprintln!(
                "forked {} at tick {tick} into {}",
                parent.path.display(),
                child.path.display()
            );
        }
    }
    Ok(())
}

async fn wait_for_signal() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        let mut term = signal(SignalKind::terminate()).expect("signal handler");
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {}
            _ = term.recv() => {}
        }
    }
    #[cfg(not(unix))]
    {
        let _ = tokio::signal::ctrl_c().await;
    }
}

#[tokio::main]
async fn main() -> ExitCode {
    match run(Cli::parse()).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}
