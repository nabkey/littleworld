//! The simulation thread: owns the world, paces ticks, publishes snapshots,
//! answers inspections, writes checkpoints. Never waits on viewers.

use std::collections::{BTreeMap, VecDeque};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tank_proto::{
    BodyDetail, BodyView, CELL, DateInfo, DeathInfo, Relation, Relative, Speed, WireEvent,
    WireEventKind,
};
use tank_sim::{Controller, World};
use tokio::sync::{oneshot, watch};

use crate::convert;
use crate::run::{self, RunDir};

mod reply;

use reply::{enrich, history_reply, publish, remember_dead};

/// Everything a client task needs from one published tick.
pub struct Snapshot {
    pub tick: u64,
    pub date: DateInfo,
    pub population: u32,
    pub speed: Speed,
    pub tps: f32,
    pub width: u16,
    pub height: u16,
    /// All bodies, grouped by 16×16 cell (row-major cells).
    pub bodies: Vec<BodyView>,
    /// `cell_start[c]..cell_start[c + 1]` indexes `bodies` for cell `c`.
    pub cell_start: Vec<u32>,
    pub cells_w: u16,
    /// Stock per tile as a fraction of cap, 0–255.
    pub stock: Arc<Vec<u8>>,
    /// Event-ring sequence number after this tick's events.
    pub seq: u64,
    pub plenty: f32,
    /// Minds of every body some client is watching.
    pub minds: Vec<tank_proto::MindView>,
    /// Lineage root of every living body (for lineage highlighting).
    pub roots: std::collections::HashMap<u64, u64>,
}

/// Which bodies each client is inspecting or following, so their minds are published.
pub type Watched = Arc<Mutex<BTreeMap<u64, Vec<u64>>>>;

/// The observatory's latest outputs, shared with client tasks.
#[derive(Default)]
pub struct ObsShared {
    /// Bumped each in-world day when overlay, peoples, metrics and lexicon refresh.
    pub version: u64,
    pub overlay: Option<tank_proto::observe::Overlay>,
    pub peoples: Vec<tank_proto::observe::PeopleView>,
    pub metrics: Option<tank_proto::observe::Sample>,
    pub lexicon: Vec<tank_proto::observe::LexiconEntry>,
    pub hall: Vec<tank_proto::observe::HallView>,
    pub plenty: tank_proto::observe::PlentyStatus,
    /// Every chronicle entry so far (append-only).
    pub chronicle: Vec<tank_proto::observe::Entry>,
    /// Bumped whenever `fields` refreshes (up to ~3 Hz).
    pub fields_version: u64,
    pub fields: Option<tank_proto::FieldSnapshot>,
}

pub type SharedObs = Arc<Mutex<ObsShared>>;

fn refresh_shared(
    shared: &SharedObs,
    obs: &tank_observe::Observatory,
    world: &World,
    notes: &mut HallNotes,
) {
    notes.prune(world);
    if let Ok(mut s) = shared.lock() {
        s.version += 1;
        s.overlay = obs.overlay().cloned();
        s.peoples = obs.peoples();
        s.metrics = obs.latest_sample().cloned();
        s.lexicon = obs.lexicon(&world.config.observatory);
        s.hall = hall_view(world, notes);
        s.plenty = plenty_status(world);
        s.fields = Some(convert::field_snapshot(world));
        s.fields_version += 1;
    }
}

pub fn plenty_status(world: &World) -> tank_proto::observe::PlentyStatus {
    let e = &world.config.engine;
    let p = &world.plenty;
    let tpy = world.ticks_per_year().max(1);
    let last = p.years.last();
    let baseline = p.baseline;
    tank_proto::observe::PlentyStatus {
        mode: e.plenty_mode.clone(),
        level: p.level,
        fading: p.fading,
        streak: p.streak,
        streak_need: e.plenty_streak_years,
        baseline,
        hunger_target: baseline.map(|b| b * e.plenty_hunger_ratio),
        last_hunger_rate: last.map(|y| y.adult_hunger_rate),
        last_births: last.map(|y| y.births).unwrap_or(0),
        last_deaths: last.map(|y| y.deaths).unwrap_or(0),
        last_migrants: last.map(|y| y.migrants).unwrap_or(0),
        fade_began_year: p.fade_began.map(|t| (t / tpy) as u32 + 1),
        ended_year: p.ended.map(|t| (t / tpy) as u32 + 1),
    }
}

/// Facts about hall-of-fame members taken from their obituaries. Kept by the server, not in
/// the world's saved state (checkpoints are positional bincode), so entries recorded before a
/// restart show only what the hall itself keeps.
#[derive(Default)]
pub struct HallNotes(std::collections::HashMap<u64, HallNote>);

#[derive(Clone, Copy)]
pub struct HallNote {
    pub died: u64,
    pub age: u64,
    pub cause: tank_sim::body::DeathCause,
    pub generation: u32,
    pub lineage_root: u64,
}

impl HallNotes {
    /// After a step: note every body that died this tick and made the hall.
    pub fn record(&mut self, world: &World) {
        for o in &world.obituaries {
            if world.hall.iter().any(|e| e.id == o.id) {
                self.0.insert(
                    o.id.0,
                    HallNote {
                        died: o.tick,
                        age: o.tick.saturating_sub(o.born),
                        cause: o.cause,
                        generation: o.generation,
                        lineage_root: o.lineage_root.0,
                    },
                );
            }
        }
    }
    fn prune(&mut self, world: &World) {
        if self.0.len() > 4 * world.hall.len().max(16) {
            self.0
                .retain(|id, _| world.hall.iter().any(|e| e.id.0 == *id));
        }
    }
}

/// The world's hall of fame as the viewer shows it.
pub fn hall_view(world: &World, notes: &HallNotes) -> Vec<tank_proto::observe::HallView> {
    let tpd = world.config.calendar.ticks_per_day.max(1) as f32;
    let days_per_year = (world.config.calendar.days_per_season.max(1) * 4) as f64;
    world
        .hall
        .iter()
        .map(|e| {
            let n = notes.0.get(&e.id.0);
            // Without a note, recover approximate age from `score = raised*100 + children*5 + age_years`.
            let age_days = match n {
                Some(n) => n.age as f32 / tpd,
                None => {
                    let age_years =
                        (e.score - e.raised as f64 * 100.0 - e.children as f64 * 5.0).max(0.0);
                    (age_years * days_per_year) as f32
                }
            };
            let surname = &e.genome.traits.surname;
            let name = match n {
                Some(n) => tank_proto::names::full_with_surname(e.id.0, n.lineage_root, surname),
                None if !surname.is_empty() => {
                    format!("{} {surname}", tank_proto::names::given(e.id.0))
                }
                None => tank_proto::names::given(e.id.0),
            };
            tank_proto::observe::HallView {
                id: e.id.0,
                name,
                hue: e.genome.traits.kin_angle(),
                score: e.score,
                age_days,
                children: e.children,
                raised: e.raised,
                generation: n.map(|n| n.generation),
                died: n.map(|n| n.died),
                cause: n.map(|n| n.cause.name().to_string()),
            }
        })
        .collect()
}

impl Snapshot {
    pub fn cell_range(&self, cx: u16, cy: u16) -> &[BodyView] {
        let c = cy as usize * self.cells_w as usize + cx as usize;
        &self.bodies[self.cell_start[c] as usize..self.cell_start[c + 1] as usize]
    }
}

/// A bounded log of feed events with sequence numbers, so clients that skip frames
/// still receive every event.
pub struct EventRing {
    inner: Mutex<Ring>,
}

struct Ring {
    /// Sequence number of `events[0]`.
    start: u64,
    events: VecDeque<WireEvent>,
    cap: usize,
}

impl EventRing {
    pub fn new(cap: usize) -> EventRing {
        EventRing {
            inner: Mutex::new(Ring {
                start: 0,
                events: VecDeque::new(),
                cap,
            }),
        }
    }

    pub fn push(&self, evs: impl IntoIterator<Item = WireEvent>) -> u64 {
        let mut r = self.inner.lock().unwrap();
        for e in evs {
            r.events.push_back(e);
        }
        while r.events.len() > r.cap {
            r.events.pop_front();
            r.start += 1;
        }
        r.start + r.events.len() as u64
    }

    pub fn head(&self) -> u64 {
        let r = self.inner.lock().unwrap();
        r.start + r.events.len() as u64
    }

    /// Events with sequence in `[from, to)` that pass `keep`, up to `max`.
    /// Returns the events and how many matching events were dropped (cap or ring overflow).
    pub fn range(
        &self,
        from: u64,
        to: u64,
        max: usize,
        keep: impl Fn(&WireEvent) -> bool,
    ) -> (Vec<WireEvent>, u32) {
        let r = self.inner.lock().unwrap();
        let mut more = 0u32;
        let mut out = Vec::new();
        let lost = r.start.saturating_sub(from);
        more += lost.min(u32::MAX as u64) as u32;
        let a = from.max(r.start);
        let b = to.min(r.start + r.events.len() as u64);
        for s in a..b {
            let e = &r.events[(s - r.start) as usize];
            if keep(e) {
                if out.len() < max {
                    out.push(*e);
                } else {
                    more += 1;
                }
            }
        }
        (out, more)
    }
}

pub enum SimCmd {
    Speed(Speed),
    Step,
    CheckpointNow,
    Inspect(u64, oneshot::Sender<Option<BodyDetail>>),
    Hash(oneshot::Sender<(u64, u64)>),
    History(
        tank_proto::observe::HistoryQuery,
        oneshot::Sender<tank_proto::observe::HistoryReply>,
    ),
    Shutdown(oneshot::Sender<u64>),
}

pub struct SimOptions {
    pub run: RunDir,
    pub speed: Speed,
    pub live_tps: f32,
    /// Publish at most this often (should exceed the client frame cap).
    pub publish_hz: f32,
    pub checkpoint_every: u64,
    pub keep_recent: usize,
    /// Stop (and checkpoint) when this tick is reached. Used by tests and scripts.
    pub stop_at: Option<u64>,
    pub watched: Watched,
    pub shared: SharedObs,
}

const RECENT_PER_BODY: usize = 32;
/// Days of experience history kept per body.
const EXPERIENCE_DAYS: usize = 120;
const DEAD_CACHE: usize = 20_000;

struct Histories {
    living: BTreeMap<u64, VecDeque<WireEvent>>,
    dead: BTreeMap<u64, BodyDetail>,
    dead_order: VecDeque<u64>,
    /// Children of every body still alive or remembered.
    children: BTreeMap<u64, Vec<u64>>,
    /// Fast-weight size per living body, sampled daily.
    experience: BTreeMap<u64, VecDeque<f32>>,
}

impl Histories {
    fn record(&mut self, id: u64, e: WireEvent) {
        if id == 0 {
            return;
        }
        let q = self.living.entry(id).or_default();
        q.push_back(e);
        if q.len() > RECENT_PER_BODY {
            q.pop_front();
        }
    }

    fn recent(&self, id: u64) -> Vec<WireEvent> {
        self.living
            .get(&id)
            .map(|q| q.iter().copied().collect())
            .unwrap_or_default()
    }
}

#[allow(clippy::too_many_arguments)]
pub fn run(
    mut world: World,
    mut ctrl: Box<dyn Controller>,
    mut obs: tank_observe::Observatory,
    opts: SimOptions,
    rx: Receiver<SimCmd>,
    snap_tx: watch::Sender<Arc<Snapshot>>,
    ring: Arc<EventRing>,
) {
    let mut speed = opts.speed;
    let mut tps_window = (Instant::now(), world.tick);
    let mut tps = 0.0f32;
    let mut last_publish = Instant::now() - Duration::from_secs(1);
    let mut last_fields = Instant::now() - Duration::from_secs(1);
    let mut last_heartbeat = Instant::now();
    let mut deadline = Instant::now();
    let publish_every = Duration::from_secs_f32(1.0 / opts.publish_hz.max(1.0));
    let tpy = world.ticks_per_year();
    let ticks_per_season = (world.config.calendar.ticks_per_day.max(1) as u64)
        * (world.config.calendar.days_per_season.max(1) as u64);
    let telemetry = crate::telemetry::TelemetryHandle::start(
        opts.run.history(),
        world.config.engine.population_floor,
    );
    let mut season_acc = crate::telemetry::SeasonAccumulator::default();
    let mut hist = Histories {
        living: BTreeMap::new(),
        dead: BTreeMap::new(),
        dead_order: VecDeque::new(),
        children: BTreeMap::new(),
        experience: BTreeMap::new(),
    };
    let mut pending_writes: Vec<std::thread::JoinHandle<()>> = Vec::new();
    let mut last_watched: Vec<u64> = Vec::new();

    let checkpoint = |world: &World,
                      ctrl: &dyn Controller,
                      obs: &tank_observe::Observatory,
                      pending: &mut Vec<std::thread::JoinHandle<()>>,
                      wait: bool| {
        let bytes = run::encode_checkpoint(world.tick, world, &ctrl.save_state(), obs);
        let rd = opts.run.clone();
        let tick = world.tick;
        let keep = opts.keep_recent;
        let important = telemetry.important_ticks();
        let h = std::thread::spawn(move || {
            if let Err(e) = rd.write_checkpoint_smart(tick, &bytes, keep, tpy * 10, &important) {
                eprintln!("checkpoint failed: {e}");
            }
            if wait {
                // Clean shutdown: nothing after this tick exists, so nothing is lost.
                rd.write_heartbeat(tick);
                rd.mark_stopped();
            }
        });
        if wait {
            let _ = h.join();
        } else {
            pending.push(h);
        }
        pending.retain(|h| !h.is_finished());
    };

    // Share what the observatory already knows (a resumed run has history).
    if let Ok(mut s) = opts.shared.lock() {
        s.chronicle = obs.chronicle.clone();
    }
    let mut hall_notes = HallNotes::default();
    refresh_shared(&opts.shared, &obs, &world, &mut hall_notes);
    publish(
        &world,
        ctrl.as_ref(),
        &opts.watched,
        speed,
        tps,
        &ring,
        &snap_tx,
    );
    loop {
        // --- commands ---
        let mut step_once = false;
        let mut force_publish = false;
        loop {
            let cmd = if speed == Speed::Paused && !step_once && !force_publish {
                match rx.recv_timeout(Duration::from_millis(250)) {
                    Ok(c) => Some(c),
                    Err(RecvTimeoutError::Timeout) => None,
                    Err(RecvTimeoutError::Disconnected) => return,
                }
            } else {
                match rx.try_recv() {
                    Ok(c) => Some(c),
                    Err(std::sync::mpsc::TryRecvError::Empty) => None,
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => return,
                }
            };
            let Some(cmd) = cmd else { break };
            match cmd {
                SimCmd::Speed(s) => {
                    speed = s;
                    deadline = Instant::now();
                    force_publish = true;
                }
                SimCmd::Step => {
                    step_once = true;
                }
                SimCmd::CheckpointNow => {
                    checkpoint(&world, ctrl.as_ref(), &obs, &mut pending_writes, false)
                }
                SimCmd::Inspect(id, reply) => {
                    let detail = world
                        .slot_of(tank_sim::BodyId(id))
                        .map(|s| {
                            let mut d = convert::body_detail(&world, s, hist.recent(id));
                            d.experience = hist
                                .experience
                                .get(&id)
                                .map(|q| q.iter().copied().collect())
                                .unwrap_or_default();
                            d
                        })
                        .or_else(|| hist.dead.get(&id).cloned())
                        .map(|d| enrich(d, &world, &hist))
                        .map(|mut d| {
                            if let Some((pid, name, chief)) = obs.people_of(d.id) {
                                d.people = Some((pid, name));
                                d.is_chief = chief;
                            }
                            d
                        });
                    let _ = reply.send(detail);
                }
                SimCmd::Hash(reply) => {
                    let _ = reply.send((world.tick, world.state_hash()));
                }
                SimCmd::History(q, reply) => {
                    let _ = reply.send(history_reply(&obs, &world, q));
                }
                SimCmd::Shutdown(reply) => {
                    for h in pending_writes.drain(..) {
                        let _ = h.join();
                    }
                    checkpoint(&world, ctrl.as_ref(), &obs, &mut pending_writes, true);
                    let _ = reply.send(world.tick);
                    return;
                }
            }
        }
        if let Some(stop) = opts.stop_at
            && world.tick >= stop
            && speed != Speed::Paused
        {
            speed = Speed::Paused;
            force_publish = true;
        }
        // Someone started or stopped watching a mind: publish so it shows even when paused.
        let watched_now: Vec<u64> = opts
            .watched
            .lock()
            .map(|w| w.values().flatten().copied().collect())
            .unwrap_or_default();
        if watched_now != last_watched {
            last_watched = watched_now;
            force_publish = true;
        }
        if speed == Speed::Paused && !step_once {
            if force_publish {
                publish(
                    &world,
                    ctrl.as_ref(),
                    &opts.watched,
                    speed,
                    0.0,
                    &ring,
                    &snap_tx,
                );
            }
            continue;
        }

        // --- pacing ---
        if let Speed::Live(n) = speed
            && !step_once
        {
            let interval = Duration::from_secs_f32(1.0 / (opts.live_tps * n.max(1) as f32));
            let now = Instant::now();
            if deadline > now {
                std::thread::sleep(deadline - now);
            } else if now - deadline > interval * 4 {
                deadline = now;
            }
            deadline += interval;
        }

        // --- tick ---
        // Capture details of bodies about to die so their records outlive them.
        let ev = world.step(ctrl.as_mut());
        obs.observe(&world, &ev);
        season_acc.record_tick(&world, &ev.events);
        if ev
            .events
            .iter()
            .any(|e| matches!(e.kind, tank_sim::EventKind::PlentyEnded))
        {
            telemetry.mark_important(world.tick);
        }
        if world.tick > 0 && world.tick.is_multiple_of(ticks_per_season) {
            let rec = season_acc.finish_season(&world, obs.latest_sample());
            telemetry.try_send_season(rec);
        }
        if world.tick > 0 && world.tick.is_multiple_of(tpy * 25) {
            let adults: Vec<u32> = world
                .bodies
                .living()
                .filter(|&s| !world.is_dependent(s))
                .collect();
            if !adults.is_empty() {
                let take = adults.len().min(4);
                let genomes: Vec<tank_sim::Genome> = (0..take)
                    .map(|k| {
                        let s = adults[k * adults.len() / take];
                        world.bodies.genome[s as usize].clone()
                    })
                    .collect();
                telemetry.try_send_probe(crate::telemetry::ProbeJob {
                    tick: world.tick,
                    year: world.date().year,
                    genomes,
                    config: world.config.clone(),
                });
            }
        }
        hall_notes.record(&world);
        let fresh = obs.take_fresh();
        if !fresh.is_empty() {
            opts.run.append_chronicle(&fresh);
            if let Ok(mut s) = opts.shared.lock() {
                s.chronicle.extend(fresh);
            }
        }
        if world
            .tick
            .is_multiple_of(world.config.calendar.ticks_per_day.max(1) as u64)
        {
            refresh_shared(&opts.shared, &obs, &world, &mut hall_notes);
        }
        let mut feed = Vec::new();
        for e in &ev.events {
            if let Some(w) = convert::history_event(e) {
                match w.kind {
                    WireEventKind::Born { id, parents } => {
                        for p in parents.into_iter().filter(|&p| p != 0) {
                            hist.children.entry(p).or_default().push(id);
                        }
                        hist.record(id, w);
                        hist.record(parents[0], w);
                        hist.record(parents[1], w);
                    }
                    WireEventKind::Died { id, killer, .. } => {
                        hist.record(id, w);
                        hist.record(killer, w);
                    }
                    WireEventKind::Gave { from, to, .. } => {
                        hist.record(from, w);
                        hist.record(to, w);
                    }
                    WireEventKind::Attacked {
                        attacker, target, ..
                    } => {
                        hist.record(attacker, w);
                        hist.record(target, w);
                    }
                    WireEventKind::Ate { id, .. }
                    | WireEventKind::Gathered { id, .. }
                    | WireEventKind::Migrant { id } => hist.record(id, w),
                    _ => {}
                }
            }
            if let Some(w) = convert::feed_event(e) {
                feed.push(w);
            }
        }
        for o in &world.obituaries {
            remember_dead(&world, &mut hist, o);
        }
        // Sample everyone's experience once per in-world day.
        if world
            .tick
            .is_multiple_of(world.config.calendar.ticks_per_day.max(1) as u64)
        {
            for s in world.bodies.living() {
                if let Some(m) = ctrl.introspect(s) {
                    let q = hist
                        .experience
                        .entry(world.bodies.id[s as usize].0)
                        .or_default();
                    q.push_back(m.fast_norm);
                    if q.len() > EXPERIENCE_DAYS {
                        q.pop_front();
                    }
                }
            }
        }
        ring.push(feed);

        // --- bookkeeping ---
        let now = Instant::now();
        let dt = now - tps_window.0;
        if dt >= Duration::from_millis(500) {
            tps = (world.tick - tps_window.1) as f32 / dt.as_secs_f32();
            tps_window = (now, world.tick);
        }
        if opts.checkpoint_every > 0 && world.tick.is_multiple_of(opts.checkpoint_every) {
            checkpoint(&world, ctrl.as_ref(), &obs, &mut pending_writes, false);
        }
        if now - last_heartbeat >= Duration::from_secs(1) {
            opts.run.write_heartbeat(world.tick);
            last_heartbeat = now;
        }
        let slow = matches!(speed, Speed::Live(n) if (opts.live_tps * n as f32) <= opts.publish_hz);
        if step_once || force_publish || slow || now - last_publish >= publish_every {
            publish(
                &world,
                ctrl.as_ref(),
                &opts.watched,
                speed,
                tps,
                &ring,
                &snap_tx,
            );
            last_publish = now;
            if (step_once || now - last_fields >= Duration::from_millis(350))
                && let Ok(mut s) = opts.shared.lock()
            {
                s.fields = Some(convert::field_snapshot(&world));
                s.fields_version += 1;
                last_fields = now;
            }
        }
    }
}
