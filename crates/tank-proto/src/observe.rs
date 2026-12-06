//! Observatory types on the wire.

use serde::{Deserialize, Serialize};

/// Metrics recorded every in-world day, in this order.
pub const METRICS: &[&str] = &[
    "population",
    "births",
    "deaths_hunger",
    "deaths_violence",
    "deaths_old_age",
    "migrants",
    "mean_age_years",
    "mean_generation",
    "gini",
    "wealth_per_head",
    "exchanges",
    "sharing",
    "price_fruit",
    "price_ore",
    "money_index",
    "attacks_within",
    "attacks_between",
    "diversity",
    "peoples",
    "unaffiliated_share",
    // Share of all wealth held by each tenth of the population, poorest first.
    "wealth_d1",
    "wealth_d2",
    "wealth_d3",
    "wealth_d4",
    "wealth_d5",
    "wealth_d6",
    "wealth_d7",
    "wealth_d8",
    "wealth_d9",
    "wealth_d10",
    // Food lying in caches on keeping ground (mountains), and in all other caches.
    "food_kept",
    "food_cached",
    // Bounties: food taken by working together, and food lost when one expired.
    "bounty_taken",
    "bounty_lost",
    // Dependent children alive, and dependents who died of hunger that day.
    "dependents",
    "dependents_starved",
    // Mean inherited childhood length of the living, in days.
    "childhood_days",
    // Two-parent births and weaned (survived-childhood) children that day.
    "births_two_parent",
    "weaned",
];

pub fn metric_index(name: &str) -> Option<usize> {
    METRICS.iter().position(|m| *m == name)
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Sample {
    pub tick: u64,
    pub values: Vec<f32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Importance {
    Minor,
    Notable,
    Major,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum EntryKind {
    PeopleFounded,
    PeopleSplit,
    PeoplesMerged,
    PeopleDissolved,
    FirstTrade,
    AllianceFormed,
    AllianceEnded,
    WarBegan,
    WarEnded,
    Raids,
    Famine,
    Boom,
    ChiefEmerged,
    ChiefDied,
    MoneyEmerged,
    LineageEnded,
    EldestDied,
    MigrantsArrived,
    PlentyBegan,
    PlentyEnded,
    FoodKept,
    FirstBounty,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub id: u64,
    pub tick: u64,
    pub importance: Importance,
    pub kind: EntryKind,
    pub text: String,
    pub peoples: Vec<u64>,
    pub bodies: Vec<u64>,
    pub place: Option<(u16, u16)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RelationState {
    Neutral,
    Trading,
    Allied,
    War,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RelationView {
    pub other: u64,
    pub state: RelationState,
    pub since: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Origin {
    Founded,
    SplitFrom(u64),
}

/// One entry of the hall of fame: ranked by raised children, births, and years lived.
/// Migrants at the population floor are bred from these.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HallView {
    pub id: u64,
    pub name: String,
    /// Kin-marker angle (radians), for the person's colour.
    pub hue: f32,
    pub score: f64,
    pub age_days: f32,
    pub children: u32,
    /// Children raised past childhood (weaned).
    pub raised: u32,
    /// From the server's notes; `None` for entries recorded before the server last started.
    pub generation: Option<u32>,
    pub died: Option<u64>,
    /// "hunger", "violence" or "old age".
    pub cause: Option<String>,
}

/// Earned Age of Plenty progress.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PlentyStatus {
    pub mode: String,
    pub level: f32,
    pub fading: bool,
    pub streak: u32,
    pub streak_need: u32,
    pub baseline: Option<f32>,
    pub hunger_target: Option<f32>,
    pub last_hunger_rate: Option<f32>,
    pub last_births: u32,
    pub last_deaths: u32,
    pub last_migrants: u32,
    pub fade_began_year: Option<u32>,
    pub ended_year: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PeopleView {
    pub id: u64,
    pub name: String,
    /// Kin-marker angle of the people's hue (radians).
    pub hue: f32,
    pub population: u32,
    pub territory_cells: u32,
    pub founded: u64,
    pub origin: Origin,
    pub relations: Vec<RelationView>,
    pub chief: Option<u64>,
    pub wealth_per_head: f32,
    pub gini: f32,
    /// Gifts and exchanges among members, per member per day.
    pub sharing_rate: f32,
    pub exchange_rate: f32,
    /// Top lineage roots among members with counts.
    pub lineages: Vec<(u64, u32)>,
    /// Centre of territory (tiles).
    pub centre: (f32, f32),
    pub dissolved: Option<u64>,
    pub absorbed_into: Option<u64>,
    /// Population once per season since founding (most recent last, at most 80).
    pub population_history: Vec<u32>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Route {
    pub a: u64,
    pub b: u64,
    /// Per item (grain, fruit, ore): volume per day from a to b and from b to a.
    pub a_to_b: [f32; 3],
    pub b_to_a: [f32; 3],
    pub from: (f32, f32),
    pub to: (f32, f32),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Overlay {
    pub tick: u64,
    /// Cell size in tiles and grid size.
    pub cell: u16,
    pub cols: u16,
    pub rows: u16,
    /// Per cell: index into `peoples` + 1 (0 = nobody's).
    pub owner: Vec<u16>,
    /// Per cell: strength 0–255.
    pub strength: Vec<u8>,
    /// People ids, in the order `owner` indexes them.
    pub peoples: Vec<u64>,
    pub routes: Vec<Route>,
    /// Between-peoples blows: (x, y, people a, people b, tick). Every blow of the last
    /// day, and those of the last season between peoples at war (the war fronts).
    pub violence: Vec<(u16, u16, u64, u64, u64)>,
    /// Food stores on keeping ground: (x, y, units of food), larger than a few units.
    pub stores: Vec<(u16, u16, u16)>,
    /// Bounties on the map: (x, y, food left, 0 = grain / 1 = fruit).
    pub bounties: Vec<(u16, u16, u16, u8)>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LexiconEntry {
    pub token: u8,
    pub uses_per_day: f32,
    /// (situation, lift, mutual information in bits), strongest first, significant only.
    pub associations: Vec<(String, f32, f32)>,
}

/// One season's lineage sizes: (tick, [(lineage root, living descendants, hue)]).
pub type LineageSample = (u64, Vec<(u64, u32, f32)>);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Resolution {
    Day,
    Season,
    Year,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum HistoryQuery {
    Series {
        metric: String,
        from: u64,
        to: u64,
        resolution: Resolution,
    },
    Chronicle {
        from: u64,
        to: u64,
        min: Importance,
        people: Option<u64>,
    },
    Keyframe {
        tick: u64,
    },
    Lineages {
        from: u64,
        to: u64,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum HistoryReply {
    Series {
        metric: String,
        resolution: Resolution,
        samples: Vec<(u64, f32)>,
    },
    Chronicle(Vec<Entry>),
    Keyframe(Option<Box<Overlay>>),
    /// (tick, [(lineage root, living descendants, hue)]) per season.
    Lineages(Vec<LineageSample>),
}
