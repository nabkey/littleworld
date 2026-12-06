//! WebSocket streaming and static files.

use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::extract::State;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::response::{Html, IntoResponse};
use futures_util::{SinkExt, StreamExt};
use tank_proto::{
    CELL, CellAgg, ClientMsg, ControlCmd, ErrorKind, Frame, Lod, PROTOCOL_VERSION, ServerMsg,
    Speed, TileStock, Viewport, Welcome,
};
use tokio::sync::{Mutex, Notify, broadcast, mpsc, oneshot, watch};

use crate::sim::{EventRing, SimCmd, Snapshot};

#[derive(Clone)]
pub struct AppState {
    pub snap_rx: watch::Receiver<Arc<Snapshot>>,
    pub sim_tx: std::sync::mpsc::Sender<SimCmd>,
    pub ring: Arc<EventRing>,
    pub welcome: Arc<Welcome>,
    pub token: Option<String>,
    pub controls_need_token: bool,
    pub max_fps: f32,
    pub stall_timeout: Duration,
    pub shutdown: broadcast::Sender<String>,
    pub max_events_per_frame: usize,
    pub watched: crate::sim::Watched,
    pub next_client: Arc<std::sync::atomic::AtomicU64>,
    pub shared: crate::sim::SharedObs,
}

pub async fn placeholder() -> Html<&'static str> {
    Html(
        "<!doctype html><meta charset=utf-8><title>Little World</title>\
         <body style='font-family:serif;background:#f2ead8;color:#2e2a24;padding:3em'>\
         <h1>Little World</h1><p>The tank is running. The atlas viewer is not built yet \
         (see <code>add-atlas-viewer</code>). Use <code>tank-cli tail</code> to watch.</p>",
    )
}

pub async fn ws_handler(ws: WebSocketUpgrade, State(st): State<AppState>) -> impl IntoResponse {
    ws.on_upgrade(move |socket| client(socket, st))
}

/// Outbound: a priority queue for replies plus a newest-wins slot for frames.
struct Outbox {
    prio: mpsc::Sender<Vec<u8>>,
    latest: Arc<Mutex<Option<Vec<u8>>>>,
    notify: Arc<Notify>,
}

impl Outbox {
    async fn send(&self, m: &ServerMsg) {
        let _ = self.prio.send(tank_proto::encode(m)).await;
    }
    async fn frame(&self, m: &ServerMsg) {
        *self.latest.lock().await = Some(tank_proto::encode(m));
        self.notify.notify_one();
    }
}

async fn client(socket: WebSocket, st: AppState) {
    let me = st
        .next_client
        .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    client_inner(socket, &st, me).await;
    if let Ok(mut w) = st.watched.lock() {
        w.remove(&me);
    }
}

async fn client_inner(socket: WebSocket, st: &AppState, me: u64) {
    let (mut sink, mut stream) = socket.split();
    let (prio_tx, mut prio_rx) = mpsc::channel::<Vec<u8>>(64);
    let latest: Arc<Mutex<Option<Vec<u8>>>> = Arc::new(Mutex::new(None));
    let notify = Arc::new(Notify::new());
    let out = Outbox {
        prio: prio_tx,
        latest: latest.clone(),
        notify: notify.clone(),
    };
    let stall = st.stall_timeout;
    let writer = tokio::spawn(async move {
        loop {
            let bytes = tokio::select! {
                biased;
                m = prio_rx.recv() => match m { Some(b) => b, None => break },
                _ = notify.notified() => match latest.lock().await.take() { Some(b) => b, None => continue },
            };
            match tokio::time::timeout(stall, sink.send(Message::Binary(bytes.into()))).await {
                Ok(Ok(())) => {}
                _ => break,
            }
        }
        let _ = sink.close().await;
    });

    // Handshake.
    let hello = tokio::time::timeout(Duration::from_secs(10), stream.next()).await;
    let version = match hello {
        Ok(Some(Ok(Message::Binary(b)))) => match tank_proto::decode::<ClientMsg>(&b) {
            Ok(ClientMsg::Hello { version }) => version,
            _ => {
                out.send(&err(ErrorKind::BadRequest, "expected Hello"))
                    .await;
                drop(out);
                let _ = writer.await;
                return;
            }
        },
        _ => {
            writer.abort();
            return;
        }
    };
    if version != PROTOCOL_VERSION {
        out.send(&err(
            ErrorKind::VersionMismatch {
                server: PROTOCOL_VERSION,
                client: version,
            },
            &format!(
                "protocol mismatch: server speaks version {PROTOCOL_VERSION}, client version {version}"
            ),
        ))
        .await;
        drop(out);
        let _ = writer.await;
        return;
    }
    let mut welcome = (*st.welcome).clone();
    let mut snap_rx = st.snap_rx.clone();
    {
        let s = snap_rx.borrow_and_update();
        welcome.tick = s.tick;
        welcome.speed = s.speed;
    }
    out.send(&ServerMsg::Welcome(Box::new(welcome))).await;

    let w = st.welcome.world.width;
    let h = st.welcome.world.height;
    let mut view = Viewport {
        x0: 0,
        y0: 0,
        x1: w,
        y1: h,
        lod: Lod::Bodies,
    };
    let mut follow: Option<u64> = None;
    let mut inspecting: Option<u64> = None;
    let mut lineage: Option<u64> = None;
    let set_watched = |follow: Option<u64>, inspecting: Option<u64>| {
        if let Ok(mut w) = st.watched.lock() {
            let ids: Vec<u64> = follow.into_iter().chain(inspecting).collect();
            if ids.is_empty() {
                w.remove(&me);
            } else {
                w.insert(me, ids);
            }
        }
    };
    let mut last_seq = st.ring.head();
    let mut last_speed = snap_rx.borrow().speed;
    let mut sent_stock: Vec<u16> = vec![u16::MAX; w as usize * h as usize];
    let min_interval = Duration::from_secs_f32(1.0 / st.max_fps.max(0.1));
    let mut last_frame = Instant::now() - min_interval;
    let mut shutdown = st.shutdown.subscribe();
    let mut pending_frame = true;
    let mut obs_version = 0u64;
    let mut fields_version = 0u64;
    let mut obs_check = tokio::time::interval(Duration::from_secs(1));
    let mut chronicle_sent = st.shared.lock().map(|s| s.chronicle.len()).unwrap_or(0);

    loop {
        let wait = min_interval.saturating_sub(last_frame.elapsed());
        tokio::select! {
            msg = stream.next() => {
                let Some(Ok(msg)) = msg else { break };
                let Message::Binary(b) = msg else {
                    if matches!(msg, Message::Close(_)) { break }
                    continue;
                };
                match tank_proto::decode::<ClientMsg>(&b) {
                    Ok(ClientMsg::Subscribe(v)) => {
                        view = Viewport { x1: v.x1.min(w), y1: v.y1.min(h), ..v };
                        pending_frame = true;
                    }
                    Ok(ClientMsg::Follow { id }) => {
                        follow = id;
                        set_watched(follow, inspecting);
                        pending_frame = true;
                    }
                    Ok(ClientMsg::Inspect { id }) => {
                        if inspecting != Some(id) {
                            inspecting = Some(id);
                            set_watched(follow, inspecting);
                        }
                        let (tx, rx) = oneshot::channel();
                        if st.sim_tx.send(SimCmd::Inspect(id, tx)).is_err() { break }
                        match rx.await {
                            Ok(Some(d)) => out.send(&ServerMsg::Inspect(Box::new(d))).await,
                            _ => out.send(&ServerMsg::InspectMissing { id }).await,
                        }
                    }
                    Ok(ClientMsg::Control { token, cmd }) => {
                        if st.controls_need_token && (st.token.is_none() || token != st.token) {
                            let why = if st.token.is_none() {
                                "controls are disabled on a non-loopback server without --token"
                            } else {
                                "a valid control token is required"
                            };
                            out.send(&err(ErrorKind::Unauthorised, why)).await;
                            continue;
                        }
                        let c = match cmd {
                            ControlCmd::SetSpeed(s) => SimCmd::Speed(s),
                            ControlCmd::Step => SimCmd::Step,
                            ControlCmd::CheckpointNow => SimCmd::CheckpointNow,
                        };
                        let _ = st.sim_tx.send(c);
                    }
                    Ok(ClientMsg::WatchLineage { root }) => {
                        lineage = root;
                        pending_frame = true;
                    }
                    Ok(ClientMsg::History(q)) => {
                        let (tx, rx) = oneshot::channel();
                        if st.sim_tx.send(SimCmd::History(q, tx)).is_err() { break }
                        if let Ok(r) = rx.await {
                            out.send(&ServerMsg::History(Box::new(r))).await;
                        }
                    }
                    Ok(ClientMsg::Hello { .. }) | Err(_) => {
                        out.send(&err(ErrorKind::BadRequest, "unexpected message")).await;
                    }
                }
            }
            _ = obs_check.tick() => {
                // Observatory news (e.g. after a resume) even when the tank is paused.
                if let Ok(s) = st.shared.lock()
                    && (s.version != obs_version || s.chronicle.len() != chronicle_sent)
                {
                    pending_frame = true;
                }
            }
            r = snap_rx.changed() => {
                if r.is_err() {
                    out.send(&ServerMsg::Shutdown { message: "the tank has stopped".into() }).await;
                    break;
                }
                pending_frame = true;
            }
            _ = tokio::time::sleep(wait), if pending_frame => {
                pending_frame = false;
                last_frame = Instant::now();
                let snap = snap_rx.borrow_and_update().clone();
                if snap.speed != last_speed {
                    last_speed = snap.speed;
                    out.send(&ServerMsg::SpeedChanged { speed: snap.speed }).await;
                }
                // Daily observatory outputs, landscape fields, and any new chronicle entries.
                let (updates, fields_upd, entries) = match st.shared.lock() {
                    Ok(s) => {
                        let updates = (s.version != obs_version).then(|| {
                            obs_version = s.version;
                            (
                                s.overlay.clone(),
                                s.peoples.clone(),
                                s.metrics.clone(),
                                s.lexicon.clone(),
                                s.hall.clone(),
                                s.plenty.clone(),
                            )
                        });
                        let fields_upd = (s.fields_version != fields_version)
                            .then(|| {
                                fields_version = s.fields_version;
                                s.fields.clone()
                            })
                            .flatten();
                        let entries = s.chronicle.get(chronicle_sent..).map(|e| e.to_vec()).unwrap_or_default();
                        chronicle_sent = s.chronicle.len();
                        (updates, fields_upd, entries)
                    }
                    Err(_) => (None, None, Vec::new()),
                };
                if let Some((overlay, peoples, metrics, lexicon, hall, plenty)) = updates {
                    if let Some(o) = overlay {
                        out.send(&ServerMsg::Overlay(Box::new(o))).await;
                    }
                    out.send(&ServerMsg::Peoples(peoples)).await;
                    if let Some(m) = metrics {
                        out.send(&ServerMsg::Metrics(m)).await;
                    }
                    out.send(&ServerMsg::Lexicon(lexicon)).await;
                    out.send(&ServerMsg::Hall(hall)).await;
                    out.send(&ServerMsg::Plenty(plenty)).await;
                }
                if let Some(f) = fields_upd {
                    out.send(&ServerMsg::Fields(Box::new(f))).await;
                }
                if !entries.is_empty() {
                    out.send(&ServerMsg::Chronicle(entries)).await;
                }
                let mut frame = build_frame(&snap, &view, follow, inspecting, st, &mut last_seq, &mut sent_stock);
                if let Some(root) = lineage {
                    frame.lineage = frame
                        .bodies
                        .iter()
                        .filter(|b| snap.roots.get(&b.id) == Some(&root))
                        .map(|b| b.id)
                        .collect();
                }
                out.frame(&ServerMsg::Frame(Box::new(frame))).await;
            }
            m = shutdown.recv() => {
                let message = m.unwrap_or_else(|_| "server shutting down".into());
                out.send(&ServerMsg::Shutdown { message }).await;
                break;
            }
        }
        if writer.is_finished() {
            break;
        }
    }
    drop(out);
    let _ = tokio::time::timeout(Duration::from_secs(2), writer).await;
}

fn err(kind: ErrorKind, message: &str) -> ServerMsg {
    ServerMsg::Error {
        kind,
        message: message.to_owned(),
    }
}

/// How far outside the viewport bodies and events are still sent, in tiles.
const MARGIN: u16 = 4;
/// Minimum change in stock (out of 255) worth sending.
const STOCK_STEP: u16 = 8;

fn build_frame(
    snap: &Snapshot,
    view: &Viewport,
    follow: Option<u64>,
    inspecting: Option<u64>,
    st: &AppState,
    last_seq: &mut u64,
    sent_stock: &mut [u16],
) -> Frame {
    let cx0 = view.x0.saturating_sub(MARGIN) / CELL;
    let cy0 = view.y0.saturating_sub(MARGIN) / CELL;
    let cx1 = ((view.x1 + MARGIN).min(snap.width)).div_ceil(CELL);
    let cy1 = ((view.y1 + MARGIN).min(snap.height)).div_ceil(CELL);
    let mut bodies = Vec::new();
    let mut cells = Vec::new();
    for cy in cy0..cy1 {
        for cx in cx0..cx1 {
            let range = snap.cell_range(cx, cy);
            match view.lod {
                Lod::Aggregate => {
                    if !range.is_empty() {
                        let (sx, sy) = range.iter().fold((0f32, 0f32), |(a, b), v| {
                            (a + v.kin[0] as f32, b + v.kin[1] as f32)
                        });
                        let n = range.len() as f32;
                        cells.push(CellAgg {
                            cx,
                            cy,
                            count: range.len().min(u16::MAX as usize) as u16,
                            kin: [(sx / n) as i8, (sy / n) as i8],
                        });
                    }
                }
                Lod::Bodies | Lod::Detail => {
                    for b in range {
                        if view.contains(b.x, b.y, MARGIN) {
                            let mut b = *b;
                            if view.lod == Lod::Bodies {
                                b.health = 0;
                            }
                            bodies.push(b);
                        }
                    }
                }
            }
        }
    }
    let followed = follow.and_then(|id| snap.bodies.iter().find(|b| b.id == id).copied());
    let mut tiles = Vec::new();
    if view.lod != Lod::Aggregate {
        for y in view.y0..view.y1 {
            for x in view.x0..view.x1 {
                let i = y as usize * snap.width as usize + x as usize;
                let now = snap.stock[i] as u16;
                let prev = sent_stock[i];
                if prev == u16::MAX || now.abs_diff(prev) >= STOCK_STEP {
                    sent_stock[i] = now;
                    tiles.push(TileStock {
                        idx: i as u32,
                        stock: now as u8,
                    });
                }
            }
        }
    }
    let (events, more_events) = st
        .ring
        .range(*last_seq, snap.seq, st.max_events_per_frame, |e| {
            view.contains(e.x, e.y, MARGIN)
                || matches!(
                    e.kind,
                    tank_proto::WireEventKind::PlentyBegan | tank_proto::WireEventKind::PlentyEnded
                )
                || follow.is_some_and(|id| e.involves(id))
        });
    *last_seq = snap.seq;
    Frame {
        tick: snap.tick,
        date: snap.date,
        population: snap.population,
        speed: snap.speed,
        tps: if snap.speed == Speed::Paused {
            0.0
        } else {
            snap.tps
        },
        lod: view.lod,
        bodies,
        cells,
        tiles,
        events,
        more_events,
        followed,
        plenty: snap.plenty,
        lineage: Vec::new(),
        minds: snap
            .minds
            .iter()
            .filter(|m| Some(m.id) == follow || Some(m.id) == inspecting)
            .cloned()
            .collect(),
    }
}
