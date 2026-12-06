//! The browser engine: socket, input, camera, sprites and the animation loop.
//! It owns everything that changes at frame rate; the Leptos UI reads signals that
//! the engine updates a few times per second.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use leptos::prelude::*;
use tank_proto::{
    CalendarInfo, ClientMsg, ControlCmd, ErrorKind, Lod, PROTOCOL_VERSION, ServerMsg, Speed,
    Viewport, WireEventKind,
};
use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::*;
use web_sys::{HtmlCanvasElement, WebSocket};

use crate::camera::{Band, Camera};
use crate::color;
use crate::paint;
use crate::render::{self, Globals, Renderer, Sprite, kind};
use crate::state::{Drawn, GlyphKind, SCAR_DAYS, State};

mod frame;
mod input;
mod msg;
mod sprites;

use input::{ask_token, install_input, parse_hash};
use msg::connect;
use sprites::{
    ambient_step, bounty_sprites, build_sprites, composite_fields, front_sprites, route_sprites,
    store_sprites,
};

#[derive(Clone, Debug, PartialEq)]
pub enum Conn {
    Connecting,
    Painting,
    Live,
    Reconnecting,
    Mismatch(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Chronicle,
    Evolution,
    Society,
    Economy,
    Census,
    Person,
    Key,
}

impl Page {
    pub fn slug(self) -> &'static str {
        match self {
            Page::Chronicle => "chronicle",
            Page::Evolution => "evolution",
            Page::Society => "society",
            Page::Economy => "economy",
            Page::Census => "census",
            Page::Person => "person",
            Page::Key => "key",
        }
    }
    pub fn from_slug(s: &str) -> Option<Page> {
        match s {
            "chronicle" => Some(Page::Chronicle),
            "evolution" | "lineages" => Some(Page::Evolution),
            "society" | "peoples" | "relations" | "lexicon" => Some(Page::Society),
            "economy" => Some(Page::Economy),
            "census" => Some(Page::Census),
            "person" => Some(Page::Person),
            "key" => Some(Page::Key),
            _ => None,
        }
    }
    /// The five main Almanac tabs (single row).
    pub const TABS: [Page; 5] = [
        Page::Chronicle,
        Page::Evolution,
        Page::Society,
        Page::Economy,
        Page::Census,
    ];
}

/// Run metadata from `Welcome` used to keep viewer labels accurate for any config.
#[derive(Clone, Debug, PartialEq)]
pub struct RunMeta {
    pub controller: String,
    pub alphabet: u8,
    pub brain_hidden: u16,
    pub childhood_min_days: f32,
    pub asexual_taper: bool,
    pub plenty_mode: String,
}

/// Signals the UI reads. Updated by the engine at most a few times per second.
#[derive(Clone, Copy)]
pub struct Ui {
    pub conn: RwSignal<Conn>,
    pub run_name: RwSignal<String>,
    pub date: RwSignal<Option<tank_proto::DateInfo>>,
    pub population: RwSignal<u32>,
    pub speed: RwSignal<Speed>,
    pub tps: RwSignal<f32>,
    pub page: RwSignal<Page>,
    pub prev_page: RwSignal<Page>,
    pub almanac_open: RwSignal<bool>,
    pub ambient: RwSignal<bool>,
    pub detail: RwSignal<Option<tank_proto::BodyDetail>>,
    pub following: RwSignal<bool>,
    pub notice: RwSignal<Option<String>>,
    pub backend: RwSignal<String>,
    pub calendar: RwSignal<Option<CalendarInfo>>,
    pub tick: RwSignal<u64>,
    pub selected: RwSignal<Option<u64>>,
    pub plenty: RwSignal<f32>,
    pub plenty_status: RwSignal<Option<tank_proto::observe::PlentyStatus>>,
    pub run_meta: RwSignal<Option<RunMeta>>,
    pub mind: RwSignal<Option<tank_proto::MindView>>,
    pub peoples: RwSignal<Vec<tank_proto::observe::PeopleView>>,
    pub hall: RwSignal<Vec<tank_proto::observe::HallView>>,
    pub chronicle: RwSignal<Vec<tank_proto::observe::Entry>>,
    pub lexicon: RwSignal<Vec<tank_proto::observe::LexiconEntry>>,
    pub metrics: RwSignal<Option<tank_proto::observe::Sample>>,
    pub series: RwSignal<std::collections::BTreeMap<String, Vec<(u64, f32)>>>,
    pub lineages: RwSignal<Vec<tank_proto::observe::LineageSample>>,
    pub range: RwSignal<Range>,
    pub layers: RwSignal<Layers>,
    pub look_back: RwSignal<Option<u64>>,
    pub caption: RwSignal<Option<String>>,
    pub highlight: RwSignal<Vec<u64>>,
    pub routes: RwSignal<Vec<tank_proto::observe::Route>>,
    pub fresh_entries: RwSignal<Vec<u64>>,
}

/// The almanac's shared time range for every chart.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Range {
    Season,
    Year,
    Decade,
    All,
}

impl Range {
    pub const ALL: [Range; 4] = [Range::Season, Range::Year, Range::Decade, Range::All];
    pub fn label(self) -> &'static str {
        match self {
            Range::Season => "last season",
            Range::Year => "last year",
            Range::Decade => "last decade",
            Range::All => "all time",
        }
    }
    /// (from tick, resolution) for a range ending at `now`.
    pub fn span(self, now: u64, tpy: u64) -> (u64, tank_proto::observe::Resolution) {
        use tank_proto::observe::Resolution as R;
        match self {
            Range::Season => (now.saturating_sub(tpy / 4), R::Day),
            Range::Year => (now.saturating_sub(tpy), R::Day),
            Range::Decade => (now.saturating_sub(10 * tpy), R::Season),
            Range::All => (0, if now > 60 * tpy { R::Year } else { R::Season }),
        }
    }
}

/// Map layers that can be toggled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layers {
    pub territories: bool,
    pub people_labels: bool,
    pub place_names: bool,
    pub routes: bool,
    pub fronts: bool,
    pub stores: bool,
    pub bounties: bool,
    pub violence: bool,
    pub paths: bool,
    pub sound: bool,
    pub aroma: bool,
    pub death: bool,
    pub shelter: bool,
}

impl Default for Layers {
    fn default() -> Self {
        Layers {
            territories: true,
            people_labels: true,
            place_names: true,
            routes: true,
            fronts: true,
            stores: true,
            bounties: true,
            violence: true,
            paths: true,
            sound: false,
            aroma: false,
            death: false,
            shelter: false,
        }
    }
}

impl Ui {
    pub fn new() -> Ui {
        Ui {
            conn: RwSignal::new(Conn::Connecting),
            run_name: RwSignal::new(String::new()),
            date: RwSignal::new(None),
            population: RwSignal::new(0),
            speed: RwSignal::new(Speed::Paused),
            tps: RwSignal::new(0.0),
            page: RwSignal::new(Page::Chronicle),
            prev_page: RwSignal::new(Page::Chronicle),
            almanac_open: RwSignal::new(true),
            ambient: RwSignal::new(false),
            detail: RwSignal::new(None),
            following: RwSignal::new(false),
            notice: RwSignal::new(None),
            backend: RwSignal::new(String::new()),
            calendar: RwSignal::new(None),
            tick: RwSignal::new(0),
            selected: RwSignal::new(None),
            plenty: RwSignal::new(0.0),
            plenty_status: RwSignal::new(None),
            run_meta: RwSignal::new(None),
            mind: RwSignal::new(None),
            peoples: RwSignal::new(Vec::new()),
            hall: RwSignal::new(Vec::new()),
            chronicle: RwSignal::new(Vec::new()),
            lexicon: RwSignal::new(Vec::new()),
            metrics: RwSignal::new(None),
            series: RwSignal::new(Default::default()),
            lineages: RwSignal::new(Vec::new()),
            range: RwSignal::new(Range::Year),
            layers: RwSignal::new(Layers::default()),
            look_back: RwSignal::new(None),
            caption: RwSignal::new(None),
            highlight: RwSignal::new(Vec::new()),
            routes: RwSignal::new(Vec::new()),
            fresh_entries: RwSignal::new(Vec::new()),
        }
    }
}

impl Default for Ui {
    fn default() -> Self {
        Self::new()
    }
}

pub const SPEEDS: [Speed; 8] = [
    Speed::Paused,
    Speed::Live(1),
    Speed::Live(2),
    Speed::Live(4),
    Speed::Live(8),
    Speed::Live(16),
    Speed::Live(32),
    Speed::Max,
];

struct Ambient {
    on: bool,
    until: f64,
    visited: VecDeque<usize>,
}

#[derive(Default)]
struct Pointers {
    down: Vec<(i32, f64, f64)>,
    start: Option<(f64, f64, f64)>,
    moved: f64,
    pinch: Option<f64>,
}

/// View state restored from the URL.
#[derive(Default, Clone, Copy)]
struct UrlView {
    x: Option<f64>,
    y: Option<f64>,
    z: Option<f64>,
    follow: Option<u64>,
    sel: Option<u64>,
    ambient: bool,
    back: Option<u64>,
}

pub struct Engine {
    pub ui: Ui,
    pub state: State,
    cam: Option<Camera>,
    renderer: Option<Renderer>,
    canvas: HtmlCanvasElement,
    ws: Option<WebSocket>,
    reconnect_ms: f64,
    pending_paint: Option<(paint::Painted, Vec<render::Mark>)>,
    painted_for: Option<(u16, u16)>,
    drawn: Vec<Drawn>,
    sprites: Vec<Sprite>,
    last_ts: f64,
    last_sub: Option<(Viewport, f64)>,
    last_ui: f64,
    last_stock: f64,
    last_inspect: f64,
    last_url: f64,
    last_mind: f64,
    url_state: String,
    relatives: Vec<u64>,
    ambient: Ambient,
    pointers: Pointers,
    url_view: UrlView,
    needs_token: bool,
    overlay: Option<tank_proto::observe::Overlay>,
    past: Option<tank_proto::observe::Overlay>,
    overlay_dirty: bool,
    fields: Option<tank_proto::FieldSnapshot>,
    fields_dirty: bool,
    last_terr: f64,
    morph_start: f64,
    fronts: Vec<(u16, u16, u64, u64, u64)>,
    labels: Option<crate::labels::Labels>,
    captions: VecDeque<tank_proto::observe::Entry>,
    caption_until: f64,
    /// Upper tick of the next chronicle window to backfill (see `request_chronicle`).
    chronicle_next: Option<u64>,
}

pub type Shared = Rc<RefCell<Engine>>;

thread_local! {
    static ENGINE: RefCell<Option<Shared>> = const { RefCell::new(None) };
}

/// Run `f` with the engine, if it exists and isn't busy.
pub fn with<R>(f: impl FnOnce(&mut Engine) -> R) -> Option<R> {
    let e = ENGINE.with(|e| e.borrow().clone())?;
    let mut g = e.try_borrow_mut().ok()?;
    Some(f(&mut g))
}

fn now() -> f64 {
    web_sys::window()
        .and_then(|w| w.performance())
        .map(|p| p.now())
        .unwrap_or(0.0)
}

fn dpr() -> f64 {
    web_sys::window()
        .map(|w| w.device_pixel_ratio())
        .unwrap_or(1.0)
}

pub fn start(canvas: HtmlCanvasElement, ui: Ui) {
    let url_view = parse_hash(&ui);
    let engine = Rc::new(RefCell::new(Engine {
        ui,
        state: State::default(),
        cam: None,
        renderer: None,
        canvas: canvas.clone(),
        ws: None,
        reconnect_ms: 500.0,
        pending_paint: None,
        painted_for: None,
        drawn: Vec::new(),
        sprites: Vec::new(),
        last_ts: now(),
        last_sub: None,
        last_ui: 0.0,
        last_stock: 0.0,
        last_inspect: 0.0,
        last_url: 0.0,
        last_mind: 0.0,
        url_state: String::new(),
        relatives: Vec::new(),
        ambient: Ambient {
            on: false,
            until: 0.0,
            visited: VecDeque::new(),
        },
        pointers: Pointers::default(),
        url_view,
        needs_token: false,
        overlay: None,
        past: None,
        overlay_dirty: false,
        fields: None,
        fields_dirty: false,
        last_terr: 0.0,
        morph_start: 0.0,
        fronts: Vec::new(),
        labels: None,
        captions: VecDeque::new(),
        caption_until: 0.0,
        chronicle_next: None,
    }));
    ENGINE.with(|e| *e.borrow_mut() = Some(engine.clone()));
    size_canvas(&canvas);
    // Renderer (async).
    {
        let canvas = canvas.clone();
        wasm_bindgen_futures::spawn_local(async move {
            match Renderer::new(canvas).await {
                Ok(r) => {
                    let backend = r.backend.clone();
                    with(|e| {
                        e.ui.backend.set(backend);
                        e.renderer = Some(r);
                        e.install_map();
                    });
                }
                Err(msg) => {
                    ui.notice.set(Some(format!(
                        "The map can't be drawn in this browser: {msg}"
                    )));
                }
            }
        });
    }
    install_input(&canvas);
    connect();
    request_frame();
}

fn size_canvas(canvas: &HtmlCanvasElement) -> (f64, f64) {
    let w = canvas.client_width().max(1) as f64;
    let h = canvas.client_height().max(1) as f64;
    let d = dpr();
    let (pw, ph) = ((w * d) as u32, (h * d) as u32);
    // Assigning width/height resets the drawing buffer, so only do it on a real change.
    if canvas.width() != pw || canvas.height() != ph {
        canvas.set_width(pw);
        canvas.set_height(ph);
    }
    (w, h)
}

// ---------------------------------------------------------------- network

fn ws_url() -> String {
    let loc = web_sys::window().unwrap().location();
    let proto = if loc.protocol().unwrap_or_default() == "https:" {
        "wss"
    } else {
        "ws"
    };
    format!("{proto}://{}/ws", loc.host().unwrap_or_default())
}

impl Engine {
    fn send(&self, m: &ClientMsg) {
        if let Some(ws) = &self.ws
            && ws.ready_state() == WebSocket::OPEN
        {
            let _ = ws.send_with_u8_array(&tank_proto::encode(m));
        }
    }

    // ------------------------------------------------------------ commands

    pub fn select(&mut self, id: u64) {
        self.state.selected = Some(id);
        self.ui.selected.set(Some(id));
        let cur = self.ui.page.get_untracked();
        if cur != Page::Person && cur != Page::Key {
            self.ui.prev_page.set(cur);
        }
        self.ui.page.set(Page::Person);
        self.ui.almanac_open.set(true);
        if self.state.detail.as_ref().is_none_or(|d| d.id != id) {
            self.ui.detail.set(None);
            self.ui.mind.set(None);
            self.state.minds.clear();
            self.relatives.clear();
        }
        self.send(&ClientMsg::Inspect { id });
        self.last_inspect = now();
    }

    pub fn deselect(&mut self) {
        self.state.selected = None;
        self.state.detail = None;
        self.ui.selected.set(None);
        self.ui.detail.set(None);
        self.relatives.clear();
        if self.ui.following.get_untracked() {
            self.set_follow(false);
        }
    }

    pub fn set_follow(&mut self, on: bool) {
        let id = if on { self.state.selected } else { None };
        self.ui.following.set(id.is_some());
        self.send(&ClientMsg::Follow { id });
    }

    pub fn control(&mut self, cmd: ControlCmd) {
        let token = if self.needs_token {
            match stored_token().or_else(ask_token) {
                Some(t) => Some(t),
                None => return,
            }
        } else {
            None
        };
        self.send(&ClientMsg::Control { token, cmd });
    }

    /// Runs of land (x, y, length) sampled every `step` tiles, for small maps.
    pub fn land_runs(&self, step: u16) -> Vec<(u16, u16, u16)> {
        let Some(w) = self.state.welcome.as_ref() else {
            return Vec::new();
        };
        let (mw, mh) = (w.world.width, w.world.height);
        let mut out = Vec::new();
        for y in (0..mh).step_by(step as usize) {
            let mut start: Option<u16> = None;
            for x in (0..mw).step_by(step as usize).chain([mw]) {
                let land = x < mw && w.world.terrain[y as usize * mw as usize + x as usize] >= 2;
                match (land, start) {
                    (true, None) => start = Some(x),
                    (false, Some(s0)) => {
                        out.push((s0, y, x - s0));
                        start = None;
                    }
                    _ => {}
                }
            }
        }
        out
    }

    pub fn map_size(&self) -> Option<(f32, f32)> {
        self.state
            .welcome
            .as_ref()
            .map(|w| (w.world.width as f32, w.world.height as f32))
    }

    pub fn watch_lineage(&mut self, root: Option<u64>) {
        if root.is_none() {
            self.state.lineage.clear();
        }
        self.send(&ClientMsg::WatchLineage { root });
    }

    /// Chronicle backfill comes in windows, newest first, each asked for when the last
    /// arrives: a long run's whole chronicle is megabytes, and sent as one reply it holds
    /// up every frame behind it on a slow link.
    fn chronicle_window(&self) -> u64 {
        const YEARS: u64 = 50;
        let tpy = self
            .state
            .welcome
            .as_ref()
            .map_or(1, |w| w.calendar.ticks_per_year().max(1));
        YEARS * tpy
    }

    pub fn query(&self, q: tank_proto::observe::HistoryQuery) {
        self.send(&ClientMsg::History(q));
    }

    /// Show the map as it was at `tick`, or return to the present with `None`.
    pub fn look_back(&mut self, tick: Option<u64>) {
        self.ui.look_back.set(tick);
        match tick {
            Some(t) => self.query(tank_proto::observe::HistoryQuery::Keyframe { tick: t }),
            None => {
                self.past = None;
                self.overlay_dirty = true;
            }
        }
    }

    /// Ease the camera to a place and highlight peoples there.
    pub fn go_to(&mut self, place: Option<(u16, u16)>, peoples: Vec<u64>) {
        if let (Some((x, y)), Some(c)) = (place, self.cam.as_mut()) {
            let zoom = c.zoom.max(6.0);
            let panel = if c.w > 700.0 && self.ui.almanac_open.get_untracked() {
                380.0
            } else {
                0.0
            };
            c.glide_to(
                x as f64 + 0.5 + panel / 2.0 / zoom,
                y as f64 + 0.5,
                zoom,
                2.5,
            );
        }
        self.ui.highlight.set(peoples);
        self.overlay_dirty = true;
    }

    pub fn set_speed(&mut self, s: Speed) {
        self.control(ControlCmd::SetSpeed(s));
    }

    pub fn step(&mut self) {
        self.control(ControlCmd::Step);
    }

    pub fn shift_speed(&mut self, up: bool) {
        let cur = self.ui.speed.get_untracked();
        let i = SPEEDS.iter().position(|s| *s == cur).unwrap_or(1);
        let j = if up {
            (i + 1).min(SPEEDS.len() - 1)
        } else {
            i.saturating_sub(1)
        };
        self.set_speed(SPEEDS[j]);
    }

    pub fn toggle_pause(&mut self) {
        if self.ui.speed.get_untracked() == Speed::Paused {
            self.set_speed(Speed::Live(1));
        } else {
            self.set_speed(Speed::Paused);
        }
    }

    pub fn refresh_territory(&mut self) {
        self.overlay_dirty = true;
        self.fields_dirty = true;
        self.last_terr = 0.0;
    }

    pub fn set_ambient(&mut self, on: bool) {
        self.ambient.on = on;
        self.ambient.until = 0.0;
        self.ui.ambient.set(on);
        if !on {
            self.ui.caption.set(None);
            self.captions.clear();
            if let Some(c) = &mut self.cam {
                c.stop();
            }
        }
    }

    pub fn zoom_center(&mut self, factor: f64) {
        if let Some(c) = &mut self.cam {
            let (w, h) = (c.w, c.h);
            c.zoom_at(w / 2.0, h / 2.0, factor);
        }
    }

    pub fn pan(&mut self, dx: f64, dy: f64) {
        if let Some(c) = &mut self.cam {
            c.pan_by(dx, dy);
        }
        if self.ui.following.get_untracked() {
            self.set_follow(false);
        }
    }

    fn any_input(&mut self) {
        if self.ambient.on {
            self.set_ambient(false);
        }
    }

    // ------------------------------------------------------------ frame

    fn write_hash(&mut self) {
        let Some(cam) = &self.cam else { return };
        let mut s = format!(
            "#x={:.1}&y={:.1}&z={:.2}&page={}",
            cam.cx,
            cam.cy,
            cam.zoom,
            self.ui.page.get_untracked().slug()
        );
        if let Some(id) = self.state.selected {
            s.push_str(&format!("&sel={id}"));
            if self.ui.following.get_untracked() {
                s.push_str(&format!("&follow={id}"));
            }
        }
        if s != self.url_state {
            if let Some(h) = web_sys::window().and_then(|w| w.history().ok()) {
                let _ = h.replace_state_with_url(&JsValue::NULL, "", Some(&s));
            }
            self.url_state = s;
        }
    }
}

fn r_scale(s: &State) -> f32 {
    s.welcome
        .as_ref()
        .map(|w| paint::scale_for(w.world.width, w.world.height) as f32)
        .unwrap_or(4.0)
}

fn rgba(c: [f32; 3], a: f32) -> [f32; 4] {
    [c[0], c[1], c[2], a]
}

// ---------------------------------------------------------------- animation loop

fn request_frame() {
    let cb = Closure::once_into_js(move |ts: f64| {
        with(|e| e.frame(ts));
        request_frame();
    });
    let _ = web_sys::window()
        .unwrap()
        .request_animation_frame(cb.unchecked_ref());
}

// ---------------------------------------------------------------- input

// ---------------------------------------------------------------- URL and token

fn token_key() -> String {
    let host = web_sys::window()
        .and_then(|w| w.location().host().ok())
        .unwrap_or_default();
    format!("little-world-token:{host}")
}

fn storage() -> Option<web_sys::Storage> {
    web_sys::window()?.local_storage().ok()?
}

fn stored_token() -> Option<String> {
    storage()?.get_item(&token_key()).ok()?
}

fn forget_token() {
    if let Some(s) = storage() {
        let _ = s.remove_item(&token_key());
    }
}
