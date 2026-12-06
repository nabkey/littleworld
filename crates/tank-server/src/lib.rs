//! The tank server: run management, simulation thread, and WebSocket streaming.

pub mod convert;
pub mod net;
pub mod run;
pub mod sim;
pub mod telemetry;

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::routing::get;
use tank_proto::{PROTOCOL_VERSION, Speed, Welcome};
use tokio::sync::{broadcast, oneshot, watch};
use tower_http::services::ServeDir;

use crate::run::RunDir;
use crate::sim::{EventRing, SimCmd, SimOptions};

pub struct ServeOptions {
    pub run: RunDir,
    pub bind: SocketAddr,
    pub token: Option<String>,
    pub dist: PathBuf,
    pub speed: Speed,
    pub live_tps: f32,
    pub max_fps: f32,
    /// Ticks between checkpoints; `None` = one in-world year.
    pub checkpoint_every: Option<u64>,
    pub keep_recent: usize,
    pub stall_timeout: Duration,
    pub stop_at: Option<u64>,
}

impl ServeOptions {
    pub fn new(run: RunDir) -> ServeOptions {
        ServeOptions {
            run,
            bind: "127.0.0.1:7070".parse().unwrap(),
            token: None,
            dist: PathBuf::from("dist"),
            speed: Speed::Live(1),
            live_tps: 10.0,
            max_fps: 20.0,
            checkpoint_every: None,
            keep_recent: 5,
            stall_timeout: Duration::from_secs(30),
            stop_at: None,
        }
    }
}

pub struct ServerHandle {
    pub addr: SocketAddr,
    pub notes: Vec<String>,
    pub resumed_at: Option<u64>,
    sim_tx: std::sync::mpsc::Sender<SimCmd>,
    shutdown_tx: broadcast::Sender<String>,
    http: tokio::task::JoinHandle<()>,
    http_stop: Option<oneshot::Sender<()>>,
    sim_thread: Option<std::thread::JoinHandle<()>>,
}

impl ServerHandle {
    /// Current tick and state hash (tests, diagnostics).
    pub async fn hash(&self) -> Option<(u64, u64)> {
        let (tx, rx) = oneshot::channel();
        self.sim_tx.send(SimCmd::Hash(tx)).ok()?;
        rx.await.ok()
    }

    pub fn command(&self, cmd: SimCmd) {
        let _ = self.sim_tx.send(cmd);
    }

    /// Finish the current tick, checkpoint, tell viewers, stop. Returns the final tick.
    pub async fn shutdown(mut self) -> Option<u64> {
        let _ = self.shutdown_tx.send("the tank is shutting down".into());
        let (tx, rx) = oneshot::channel();
        let _ = self.sim_tx.send(SimCmd::Shutdown(tx));
        let tick = rx.await.ok();
        tokio::time::sleep(Duration::from_millis(100)).await;
        if let Some(s) = self.http_stop.take() {
            let _ = s.send(());
        }
        let _ = tokio::time::timeout(Duration::from_secs(5), &mut self.http).await;
        if let Some(t) = self.sim_thread.take() {
            let _ = tokio::task::spawn_blocking(move || t.join()).await;
        }
        tick
    }

    /// Stop without a final checkpoint, as if the process were killed (tests).
    pub fn abort(mut self) {
        self.http.abort();
        drop(self.sim_tx);
        self.sim_thread.take();
    }
}

pub async fn serve(opts: ServeOptions) -> Result<ServerHandle, String> {
    let opened = opts.run.open().map_err(|e| e.to_string())?;
    opts.run.mark_running();
    let notes = opened.notes;
    let resumed_at = opened.resumed.then_some(opened.world.tick);
    let world = opened.world;
    let ctrl = opened.controller;
    let observatory = opened.observatory;
    let shared: sim::SharedObs = Default::default();

    let welcome = Welcome {
        version: PROTOCOL_VERSION,
        run_name: opts.run.name(),
        world: convert::static_world(&world),
        calendar: convert::calendar(&world),
        tick: world.tick,
        speed: opts.speed,
        live_tps: opts.live_tps,
        controls_need_token: !opts.bind.ip().is_loopback(),
        plenty: world.plenty.level,
        controller: world.config.engine.controller.clone(),
        alphabet: world.config.engine.alphabet,
        brain_hidden: world.config.brain.hidden as u16,
        childhood_min_days: world.config.body.childhood_min_days,
        asexual_taper: world.config.engine.asexual_taper,
        plenty_mode: world.config.engine.plenty_mode.clone(),
    };
    let ring = Arc::new(EventRing::new(250_000));
    let (snap_tx, snap_rx) = watch::channel(Arc::new(sim::Snapshot {
        tick: world.tick,
        date: convert::date(world.date()),
        population: world.population(),
        speed: opts.speed,
        tps: 0.0,
        width: world.terrain.width as u16,
        height: world.terrain.height as u16,
        bodies: vec![],
        cell_start: vec![
            0;
            (world.terrain.width as usize).div_ceil(16)
                * (world.terrain.height as usize).div_ceil(16)
                + 1
        ],
        cells_w: (world.terrain.width as u16).div_ceil(16),
        stock: Arc::new(vec![0; world.terrain.len()]),
        seq: 0,
        plenty: world.plenty.level,
        minds: Vec::new(),
        roots: Default::default(),
    }));
    let watched: sim::Watched = Default::default();
    let (sim_tx, sim_rx) = std::sync::mpsc::channel();
    let checkpoint_every = opts
        .checkpoint_every
        .unwrap_or_else(|| world.ticks_per_year());
    let sim_opts = SimOptions {
        run: opts.run.clone(),
        speed: opts.speed,
        live_tps: opts.live_tps,
        publish_hz: opts.max_fps * 2.0,
        checkpoint_every,
        keep_recent: opts.keep_recent,
        stop_at: opts.stop_at,
        watched: watched.clone(),
        shared: shared.clone(),
    };
    let ring2 = ring.clone();
    let sim_thread = std::thread::Builder::new()
        .name("tank-sim".into())
        .spawn(move || sim::run(world, ctrl, observatory, sim_opts, sim_rx, snap_tx, ring2))
        .map_err(|e| e.to_string())?;

    let (shutdown_tx, _) = broadcast::channel(4);
    let state = net::AppState {
        snap_rx,
        sim_tx: sim_tx.clone(),
        ring,
        welcome: Arc::new(welcome),
        token: opts.token.clone(),
        controls_need_token: !opts.bind.ip().is_loopback(),
        max_fps: opts.max_fps,
        stall_timeout: opts.stall_timeout,
        shutdown: shutdown_tx.clone(),
        max_events_per_frame: 2_000,
        watched,
        next_client: Arc::new(std::sync::atomic::AtomicU64::new(1)),
        shared,
    };
    // The viewer build ships .br/.gz siblings of its big files; serve those to
    // browsers that accept them and fall back to the plain file otherwise.
    let static_files = ServeDir::new(&opts.dist)
        .precompressed_br()
        .precompressed_gzip()
        .not_found_service(get(net::placeholder));
    let app = Router::new()
        .route("/ws", get(net::ws_handler))
        .fallback_service(static_files)
        .with_state(state);
    let listener = tokio::net::TcpListener::bind(opts.bind)
        .await
        .map_err(|e| format!("bind {}: {e}", opts.bind))?;
    let addr = listener.local_addr().map_err(|e| e.to_string())?;
    let (stop_tx, stop_rx) = oneshot::channel::<()>();
    let http = tokio::spawn(async move {
        let _ = axum::serve(listener, app)
            .with_graceful_shutdown(async {
                let _ = stop_rx.await;
            })
            .await;
    });
    Ok(ServerHandle {
        addr,
        notes,
        resumed_at,
        sim_tx,
        shutdown_tx,
        http,
        http_stop: Some(stop_tx),
        sim_thread: Some(sim_thread),
    })
}
