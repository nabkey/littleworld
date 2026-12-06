//! Wire types shared by the tank server, the CLI and the WASM viewer.
//!
//! Messages are `postcard`-encoded and sent as binary WebSocket messages.
//! Within one protocol version, enum variants are append-only.

#![forbid(unsafe_code)]

pub mod names;
pub mod observe;
pub mod places;

use serde::{Deserialize, Serialize};

/// Bump on any breaking change to these types.
pub const PROTOCOL_VERSION: u32 = 12;

/// Side of the square cells used for spatial bucketing and aggregate views.
pub const CELL: u16 = 16;

// ---------------------------------------------------------------- client → server

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ClientMsg {
    Hello {
        version: u32,
    },
    Subscribe(Viewport),
    Inspect {
        id: u64,
    },
    /// Follow one body (or stop following with `None`).
    Follow {
        id: Option<u64>,
    },
    Control {
        token: Option<String>,
        cmd: ControlCmd,
    },
    History(observe::HistoryQuery),
    /// Ask for the ids of a lineage's living members in view (or stop with `None`).
    WatchLineage {
        root: Option<u64>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Viewport {
    pub x0: u16,
    pub y0: u16,
    /// Exclusive.
    pub x1: u16,
    pub y1: u16,
    pub lod: Lod,
}

impl Viewport {
    pub fn contains(&self, x: u16, y: u16, margin: u16) -> bool {
        x + margin >= self.x0
            && y + margin >= self.y0
            && x < self.x1 + margin
            && y < self.y1 + margin
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Lod {
    /// Counts and mean kin per 16×16 cell; no individuals.
    Aggregate,
    /// Individuals: position, kin, action.
    Bodies,
    /// Individuals with health, signal and direction.
    Detail,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ControlCmd {
    SetSpeed(Speed),
    Step,
    CheckpointNow,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Speed {
    Paused,
    /// The configured live rate times this multiple (1 = live).
    Live(u16),
    /// As fast as possible.
    Max,
}

impl Speed {
    pub fn label(&self) -> String {
        match self {
            Speed::Paused => "paused".into(),
            Speed::Live(1) => "live".into(),
            Speed::Live(n) => format!("{n}×"),
            Speed::Max => "max".into(),
        }
    }
}

// ---------------------------------------------------------------- server → client

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ServerMsg {
    Welcome(Box<Welcome>),
    Error {
        kind: ErrorKind,
        message: String,
    },
    Frame(Box<Frame>),
    Inspect(Box<BodyDetail>),
    InspectMissing {
        id: u64,
    },
    SpeedChanged {
        speed: Speed,
    },
    Shutdown {
        message: String,
    },
    Overlay(Box<observe::Overlay>),
    Peoples(Vec<observe::PeopleView>),
    Metrics(observe::Sample),
    Chronicle(Vec<observe::Entry>),
    Lexicon(Vec<observe::LexiconEntry>),
    History(Box<observe::HistoryReply>),
    /// The hall of fame, best first.
    Hall(Vec<observe::HallView>),
    /// Earned Age of Plenty progress.
    Plenty(observe::PlentyStatus),
    /// Quantised landscape fields for viewer overlays.
    Fields(Box<FieldSnapshot>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ErrorKind {
    VersionMismatch { server: u32, client: u32 },
    Unauthorised,
    BadRequest,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Welcome {
    pub version: u32,
    pub run_name: String,
    pub world: StaticWorld,
    pub calendar: CalendarInfo,
    pub tick: u64,
    pub speed: Speed,
    /// Live rate in ticks per second.
    pub live_tps: f32,
    /// Whether control messages need a token.
    pub controls_need_token: bool,
    /// The Age of Plenty's level: 1 full, between 0 and 1 fading, 0 over.
    pub plenty: f32,
    /// Controller name ("neural2", "random").
    pub controller: String,
    /// Signal alphabet size (e.g. 4 or 8).
    pub alphabet: u8,
    /// Hidden units per mind.
    pub brain_hidden: u16,
    /// Minimum childhood floor in days.
    pub childhood_min_days: f32,
    /// Whether lone reproduction tapers out with the Age of Plenty.
    pub asexual_taper: bool,
    /// "earned" or "fixed".
    pub plenty_mode: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StaticWorld {
    pub width: u16,
    pub height: u16,
    /// Terrain kind per tile: 0 deep water, 1 shallows, 2 plains, 3 forest, 4 mountain.
    pub terrain: Vec<u8>,
    /// River flag per tile, bit-packed (LSB first).
    pub river: Vec<u8>,
    /// Cave flag per tile, bit-packed (LSB first).
    pub caves: Vec<u8>,
    /// Stock cap per tile class: grain, fruit, ore.
    pub caps: [f32; 3],
    /// Normalised elevation per tile, 0–255 (0.35 × 255 ≈ sea level).
    pub elevation: Vec<u8>,
}

impl StaticWorld {
    pub fn is_river(&self, i: usize) -> bool {
        self.river[i / 8] & (1 << (i % 8)) != 0
    }

    pub fn is_cave(&self, i: usize) -> bool {
        self.caves
            .get(i / 8)
            .map(|b| b & (1 << (i % 8)) != 0)
            .unwrap_or(false)
    }
}

/// Quantised [0, 255] physical landscape fields per tile.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FieldSnapshot {
    pub width: u16,
    pub height: u16,
    /// Live rustling / sound field.
    pub sound: Vec<u8>,
    /// Food / bounty aroma field.
    pub aroma: Vec<u8>,
    /// Worn paths / footprints.
    pub paths: Vec<u8>,
    /// Death / danger scent.
    pub death: Vec<u8>,
    /// Combined shelter & warmth (caves, forest, huddling).
    pub shelter: Vec<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CalendarInfo {
    pub ticks_per_day: u32,
    pub days_per_season: u32,
}

/// A calendar date (see `tank_sim::calendar`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DateInfo {
    pub year: u64,
    /// 0 spring, 1 summer, 2 autumn, 3 winter.
    pub season: u8,
    /// 0 early, 1 mid, 2 late.
    pub part: u8,
    pub day: u32,
}

impl CalendarInfo {
    pub fn ticks_per_season(&self) -> u64 {
        self.ticks_per_day as u64 * self.days_per_season as u64
    }

    pub fn ticks_per_year(&self) -> u64 {
        self.ticks_per_season() * 4
    }

    /// The date of a tick (same rules as the simulation's calendar).
    pub fn date(&self, tick: u64) -> DateInfo {
        let day_index = tick / self.ticks_per_day.max(1) as u64;
        let dps = self.days_per_season.max(1) as u64;
        let season_index = day_index / dps;
        let day = (day_index % dps) as u32 + 1;
        let third = (dps as u32).div_ceil(3).max(1);
        DateInfo {
            year: season_index / 4 + 1,
            season: (season_index % 4) as u8,
            part: ((day - 1) / third).min(2) as u8,
            day,
        }
    }

    /// Fraction through the current season, in [0, 1).
    pub fn season_progress(&self, tick: u64) -> f32 {
        let tps = self.ticks_per_season().max(1);
        (tick % tps) as f32 / tps as f32
    }
}

impl DateInfo {
    pub const SEASONS: [&'static str; 4] = ["Spring", "Summer", "Autumn", "Winter"];
    pub const PARTS: [&'static str; 3] = ["early", "mid", "late"];

    pub fn season_name(&self) -> &'static str {
        Self::SEASONS[self.season as usize % 4]
    }

    pub fn part_name(&self) -> &'static str {
        Self::PARTS[self.part as usize % 3]
    }

    /// "Year 412 · late Spring · day 48"
    pub fn prose(&self) -> String {
        format!(
            "Year {} · {} {} · day {}",
            self.year,
            self.part_name(),
            self.season_name(),
            self.day
        )
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Frame {
    pub tick: u64,
    pub date: DateInfo,
    pub population: u32,
    pub speed: Speed,
    /// Measured simulation ticks per second.
    pub tps: f32,
    pub lod: Lod,
    pub bodies: Vec<BodyView>,
    pub cells: Vec<CellAgg>,
    /// Tiles in view whose stock changed noticeably since the last frame.
    pub tiles: Vec<TileStock>,
    /// Events in view since the last frame (including skipped ticks).
    pub events: Vec<WireEvent>,
    /// Events dropped because the per-frame cap was reached.
    pub more_events: u32,
    /// The followed body, wherever it is.
    pub followed: Option<BodyView>,
    /// The Age of Plenty's level: 1 full, between 0 and 1 fading, 0 over.
    pub plenty: f32,
    /// Live minds of the bodies this client is inspecting or following.
    pub minds: Vec<MindView>,
    /// Living members of the watched lineage in view.
    pub lineage: Vec<u64>,
}

/// A look inside one mind.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MindView {
    pub id: u64,
    /// Hidden activations scaled to i8 (−127..127).
    pub hidden: Vec<i8>,
    /// Action, direction, item and signal distributions in percent.
    pub heads: [Vec<u8>; 4],
    /// The last choice: action, direction, item, signal.
    pub choice: [u8; 4],
    /// Neuromodulation scaled to i8.
    pub modulation: i8,
    /// RMS size of the fast weights.
    pub fast_norm: f32,
    /// The nearest call they hear: token, offset to the caller (dx, dy) in tiles.
    pub heard: Option<(u8, i8, i8)>,
    /// Days until they can gather for themselves (0: no longer a dependent child).
    pub dependent_days_left: u16,
    /// Size of what they locked in at the end of childhood (0: nothing).
    pub locked_norm: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BodyView {
    pub id: u64,
    pub x: u16,
    pub y: u16,
    /// Kin marker scaled to i8.
    pub kin: [i8; 2],
    /// Bits 0–2 action, 3–4 direction, 5–8 signal, 9 dependent child, 10 courting.
    pub packed: u16,
    /// Health as a fraction of max, 0–255. Zero below Detail.
    pub health: u8,
}

impl BodyView {
    pub fn pack(action: u8, dir: u8, signal: u8) -> u16 {
        Self::pack_full(action, dir, signal, false, false)
    }
    pub fn pack_full(action: u8, dir: u8, signal: u8, dependent: bool, courting: bool) -> u16 {
        (action as u16 & 7)
            | ((dir as u16 & 3) << 3)
            | ((signal as u16 & 15) << 5)
            | ((dependent as u16) << 9)
            | ((courting as u16) << 10)
    }
    pub fn action(&self) -> u8 {
        (self.packed & 7) as u8
    }
    pub fn dir(&self) -> u8 {
        ((self.packed >> 3) & 3) as u8
    }
    pub fn signal(&self) -> u8 {
        ((self.packed >> 5) & 15) as u8
    }
    pub fn is_dependent(&self) -> bool {
        (self.packed >> 9) & 1 != 0
    }
    pub fn is_courting(&self) -> bool {
        (self.packed >> 10) & 1 != 0
    }
    pub fn kin_angle(&self) -> f32 {
        (self.kin[1] as f32).atan2(self.kin[0] as f32)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CellAgg {
    pub cx: u16,
    pub cy: u16,
    pub count: u16,
    pub kin: [i8; 2],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TileStock {
    pub idx: u32,
    /// Stock as a fraction of cap, 0–255.
    pub stock: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Cause {
    Hunger,
    Violence,
    OldAge,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum WireItem {
    Grain,
    Fruit,
    Ore,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum WireEventKind {
    Born {
        id: u64,
        parents: [u64; 2],
    },
    Died {
        id: u64,
        cause: Cause,
        killer: u64,
        age: u64,
    },
    Gave {
        from: u64,
        to: u64,
        to_x: u16,
        to_y: u16,
        item: WireItem,
        amount: f32,
    },
    Attacked {
        attacker: u64,
        target: u64,
        to_x: u16,
        to_y: u16,
    },
    Ate {
        id: u64,
        item: WireItem,
    },
    Gathered {
        id: u64,
        item: WireItem,
        amount: f32,
    },
    Migrant {
        id: u64,
    },
    PlentyBegan,
    PlentyEnded,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct WireEvent {
    pub tick: u64,
    pub x: u16,
    pub y: u16,
    pub kind: WireEventKind,
}

impl WireEvent {
    /// Is this a notable event for tickers (births, deaths, arrivals)?
    pub fn notable(&self) -> bool {
        matches!(
            self.kind,
            WireEventKind::Died {
                cause: Cause::Violence,
                ..
            } | WireEventKind::Migrant { .. }
                | WireEventKind::PlentyBegan
                | WireEventKind::PlentyEnded
        )
    }

    /// Does this event concern the given body?
    pub fn involves(&self, id: u64) -> bool {
        match self.kind {
            WireEventKind::Born { id: a, parents } => a == id || parents.contains(&id),
            WireEventKind::Died { id: a, killer, .. } => a == id || killer == id,
            WireEventKind::Gave { from, to, .. } => from == id || to == id,
            WireEventKind::Attacked {
                attacker, target, ..
            } => attacker == id || target == id,
            WireEventKind::Ate { id: a, .. }
            | WireEventKind::Gathered { id: a, .. }
            | WireEventKind::Migrant { id: a } => a == id,
            WireEventKind::PlentyBegan | WireEventKind::PlentyEnded => false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BodyDetail {
    pub id: u64,
    pub alive: bool,
    pub x: u16,
    pub y: u16,
    pub grain: f32,
    pub fruit: f32,
    pub health: f32,
    pub meter_max: f32,
    pub health_max: f32,
    pub age: u64,
    pub lifespan: u32,
    pub born: u64,
    pub generation: u32,
    pub inv: [f32; 3],
    pub grain_skill: f32,
    pub kin: [f32; 2],
    /// The person's face: what neighbours see, unique to them.
    pub face: [f32; 3],
    /// Inherited length of childhood in days.
    pub childhood_days: f32,
    pub parents: [u64; 2],
    pub children: u32,
    /// Children raised past childhood (weaned).
    pub raised: u32,
    /// Inherited/drifted surname (empty falls back to `names::family(lineage_root)`).
    pub surname: String,
    /// Whether this body is currently in its courting window.
    pub courting: bool,
    pub last_action: u8,
    pub last_dir: u8,
    pub last_signal: u8,
    pub death: Option<DeathInfo>,
    /// Most recent last.
    pub recent: Vec<WireEvent>,
    /// The founding ancestor this body's family name comes from.
    pub lineage_root: u64,
    /// Parents and children, with whether each is alive.
    pub family: Vec<Relative>,
    /// Lineage roots for every body this record mentions (family and event counterparts),
    /// so viewers can name them. Bodies the server no longer remembers are absent.
    pub roots: Vec<(u64, u64)>,
    /// Inherited/drifted surnames for bodies mentioned here.
    pub surnames: Vec<(u64, String)>,
    /// Fast-weight size sampled once per in-world day over the body's life (most recent last,
    /// at most 120 samples): how much it has learned.
    pub experience: Vec<f32>,
    /// The people the body belongs to (id, name), if any.
    pub people: Option<(u64, String)>,
    pub is_chief: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Relation {
    Parent,
    Child,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Relative {
    pub id: u64,
    pub relation: Relation,
    pub alive: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct DeathInfo {
    pub tick: u64,
    pub cause: Cause,
    pub killer: u64,
}

// ---------------------------------------------------------------- codec

pub fn encode<T: Serialize>(msg: &T) -> Vec<u8> {
    postcard::to_allocvec(msg).expect("encodable")
}

pub fn decode<'a, T: Deserialize<'a>>(bytes: &'a [u8]) -> Result<T, postcard::Error> {
    postcard::from_bytes(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rt<T: Serialize + for<'a> Deserialize<'a> + PartialEq + std::fmt::Debug>(v: T) {
        let b = encode(&v);
        let back: T = decode(&b).unwrap();
        assert_eq!(back, v);
    }

    fn body(i: u64) -> BodyView {
        BodyView {
            id: 1000 + i,
            x: (i * 7 % 256) as u16,
            y: (i * 13 % 256) as u16,
            kin: [100, -40],
            packed: BodyView::pack(2, 1, 5),
            health: 0,
        }
    }

    fn frame(n: usize) -> Frame {
        Frame {
            tick: 123_456,
            date: DateInfo {
                year: 52,
                season: 1,
                part: 2,
                day: 48,
            },
            population: n as u32,
            speed: Speed::Live(1),
            tps: 10.0,
            lod: Lod::Bodies,
            bodies: (0..n as u64).map(body).collect(),
            cells: vec![],
            tiles: vec![],
            events: vec![],
            more_events: 0,
            followed: None,
            plenty: 0.0,
            minds: vec![],
            lineage: vec![],
        }
    }

    #[test]
    fn every_message_round_trips() {
        rt(ClientMsg::Hello { version: 1 });
        rt(ClientMsg::Subscribe(Viewport {
            x0: 1,
            y0: 2,
            x1: 30,
            y1: 40,
            lod: Lod::Detail,
        }));
        rt(ClientMsg::Inspect { id: 9 });
        rt(ClientMsg::Follow { id: Some(3) });
        rt(ClientMsg::Follow { id: None });
        rt(ClientMsg::Control {
            token: Some("t".into()),
            cmd: ControlCmd::SetSpeed(Speed::Max),
        });
        rt(ClientMsg::Control {
            token: None,
            cmd: ControlCmd::Step,
        });
        rt(ServerMsg::Error {
            kind: ErrorKind::VersionMismatch {
                server: 2,
                client: 1,
            },
            message: "x".into(),
        });
        rt(ServerMsg::SpeedChanged {
            speed: Speed::Live(4),
        });
        rt(ServerMsg::Shutdown {
            message: "bye".into(),
        });
        rt(ServerMsg::InspectMissing { id: 4 });
        let mut f = frame(3);
        f.events.push(WireEvent {
            tick: 3,
            x: 1,
            y: 2,
            kind: WireEventKind::Gave {
                from: 1,
                to: 2,
                to_x: 2,
                to_y: 2,
                item: WireItem::Fruit,
                amount: 1.0,
            },
        });
        f.cells.push(CellAgg {
            cx: 1,
            cy: 2,
            count: 9,
            kin: [1, 2],
        });
        f.tiles.push(TileStock {
            idx: 77,
            stock: 200,
        });
        rt(ServerMsg::Frame(Box::new(f)));
        rt(ServerMsg::Welcome(Box::new(Welcome {
            version: PROTOCOL_VERSION,
            run_name: "first".into(),
            world: StaticWorld {
                width: 2,
                height: 2,
                terrain: vec![0, 2, 3, 4],
                river: vec![0b0100],
                caves: vec![0b1000],
                caps: [10.0, 10.0, 5.0],
                elevation: vec![10, 120, 140, 230],
            },
            calendar: CalendarInfo {
                ticks_per_day: 10,
                days_per_season: 60,
            },
            tick: 0,
            speed: Speed::Paused,
            live_tps: 10.0,
            controls_need_token: false,
            plenty: 1.0,
            controller: "neural2".into(),
            alphabet: 8,
            brain_hidden: 32,
            childhood_min_days: 60.0,
            asexual_taper: true,
            plenty_mode: "earned".into(),
        })));
        rt(ServerMsg::Inspect(Box::new(BodyDetail {
            id: 1,
            alive: false,
            x: 1,
            y: 1,
            grain: 1.0,
            fruit: 2.0,
            health: 0.0,
            meter_max: 100.0,
            health_max: 100.0,
            age: 10,
            lifespan: 100,
            born: 0,
            generation: 2,
            inv: [0.0; 3],
            grain_skill: 0.5,
            kin: [1.0, 0.0],
            face: [0.0; 3],
            childhood_days: 0.0,
            parents: [0, 0],
            children: 0,
            raised: 0,
            surname: "Marrow".into(),
            courting: false,
            last_action: 5,
            last_dir: 1,
            last_signal: 0,
            death: Some(DeathInfo {
                tick: 10,
                cause: Cause::Violence,
                killer: 7,
            }),
            recent: vec![],
            lineage_root: 1,
            family: vec![Relative {
                id: 9,
                relation: Relation::Child,
                alive: true,
            }],
            roots: vec![(9, 1)],
            surnames: vec![(9, "Marrow".into())],
            experience: vec![0.0, 0.01],
            people: Some((3, "the Marrow-folk of Heth Wood".into())),
            is_chief: false,
        })));
        rt(ClientMsg::History(observe::HistoryQuery::Series {
            metric: "population".into(),
            from: 0,
            to: 100,
            resolution: observe::Resolution::Season,
        }));
    }

    #[test]
    fn two_thousand_bodies_fit_in_thirty_kilobytes() {
        let b = encode(&ServerMsg::Frame(Box::new(frame(2000))));
        assert!(b.len() < 30_000, "{} bytes", b.len());
    }

    #[test]
    fn packing() {
        let b = body(1);
        assert_eq!((b.action(), b.dir(), b.signal()), (2, 1, 5));
    }

    #[test]
    fn calendar_matches_the_simulation_rules() {
        let c = CalendarInfo {
            ticks_per_day: 10,
            days_per_season: 60,
        };
        assert_eq!(c.date(0).prose(), "Year 1 · early Spring · day 1");
        assert_eq!(c.date(2399).prose(), "Year 1 · late Winter · day 60");
        assert_eq!(c.date(2400).prose(), "Year 2 · early Spring · day 1");
        assert_eq!(c.date(800).part, 1);
    }

    #[test]
    fn prose_date() {
        let d = DateInfo {
            year: 412,
            season: 0,
            part: 2,
            day: 48,
        };
        assert_eq!(d.prose(), "Year 412 · late Spring · day 48");
    }
}
