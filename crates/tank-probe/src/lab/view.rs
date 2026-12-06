//! What a viewer draws each frame: a plain, serialisable picture of the lab.

use serde::Serialize;
use tank_sim::observe;
use tank_sim::{Dir, Item};

use super::{Actor, Lab, Role, Settings, Source, Totals};

#[derive(Serialize)]
pub struct SubjectView {
    pub id: u64,
    pub x: u32,
    pub y: u32,
    pub home: (u32, u32),
    /// Meters as fractions of full.
    pub grain: f32,
    pub fruit: f32,
    pub health: f32,
    pub inv: [f32; 3],
    /// The mind's head probabilities on its last think.
    pub act: [f32; 7],
    pub dir: [f32; 4],
    pub item: [f32; 3],
    pub say: [f32; 9],
    /// What it chose (sampled from the heads) and what the world says it did.
    pub chose: [&'static str; 3],
    pub chose_word: u8,
    pub did: &'static str,
    pub did_ok: bool,
    pub said: u8,
    /// Recurrent memory and the face memory (in-life learning).
    pub h: Vec<f32>,
    pub soc: [f32; 16],
    pub modulation: f32,
    pub fast_norm: f32,
    /// The nearest calling body within hearing range: token, dx, dy.
    pub heard: Option<(u8, i32, i32)>,
}

#[derive(Serialize)]
pub struct BodyView {
    pub id: u64,
    pub x: u32,
    pub y: u32,
    /// "subject", or the actor's role.
    pub role: &'static str,
    pub kin: &'static str,
    pub said: u8,
    pub action: &'static str,
    pub dir: &'static str,
    pub dependent: bool,
    pub health: f32,
    /// Hue of the kin marker in degrees (the viewer's lineage hue).
    pub hue: f32,
}

#[derive(Serialize)]
pub struct ThingView {
    pub x: u32,
    pub y: u32,
    pub kind: &'static str,
    /// Bounty: share of its food left. Cache: food on it.
    pub amount: f32,
}

#[derive(Serialize)]
pub struct View<'a> {
    pub tick: u64,
    pub day: u64,
    pub season: &'static str,
    pub size: u32,
    pub settings: &'a Settings,
    pub totals: &'a Totals,
    pub subject: Option<SubjectView>,
    pub bodies: Vec<BodyView>,
    pub things: Vec<ThingView>,
    pub sources: &'a [Source],
    pub actors: &'a [Actor],
    pub log: &'a [String],
}

fn dir_name(d: Dir) -> &'static str {
    match d {
        Dir::N => "N",
        Dir::E => "E",
        Dir::S => "S",
        Dir::W => "W",
    }
}

fn role_name(r: Role) -> &'static str {
    match r {
        Role::Idle => "idle",
        Role::Giver => "giver",
        Role::Striker => "striker",
        Role::Child => "child",
        Role::Free => "free",
        Role::Helper => "helper",
    }
}

const SEASONS: [&str; 4] = ["spring", "summer", "autumn", "winter"];

impl Lab {
    pub fn view(&self) -> View<'_> {
        let w = &self.world;
        let b = &w.bodies;
        let meter = w.config.body.meter_max;
        let hmax = w.config.body.health_max;
        let subject = self.subject_slot().map(|s| {
            let i = s as usize;
            let (x, y) = w.terrain.xy(b.pos[i] as usize);
            let m = self.ctrl.brain.mind(s);
            let act = m.map(|m| m.probs_act).unwrap_or_default();
            let dir = m.map(|m| m.probs_dir).unwrap_or_default();
            let item = m.map(|m| m.probs_item).unwrap_or_default();
            let say = m.map(|m| m.probs_sig).unwrap_or_default();
            let last = m.map(|m| m.last).unwrap_or_default();
            SubjectView {
                id: b.id[i].0,
                x,
                y,
                home: self.home,
                grain: b.grain[i] / meter,
                fruit: b.fruit[i] / meter,
                health: b.health[i] / hmax,
                inv: b.inv[i],
                act,
                dir,
                item,
                say,
                chose: [last.action.name(), dir_name(last.dir), last.item.name()],
                chose_word: last.signal,
                did: b.last_action[i].name(),
                did_ok: b.feedback[i].last_ok,
                said: b.last_signal[i],
                h: m.map(|m| m.h().to_vec()).unwrap_or_default(),
                soc: m.map(|m| m.m_soc).unwrap_or([0.0; 16]),
                modulation: m.map(|m| m.last_mod).unwrap_or(0.0),
                fast_norm: m.map(|m| m.fast_norm()).unwrap_or(0.0),
                heard: observe::hear(w, s).map(|h| (h.token, h.dx, h.dy)),
            }
        });
        let bodies = b
            .living()
            .map(|s| {
                let i = s as usize;
                let (x, y) = w.terrain.xy(b.pos[i] as usize);
                let id = b.id[i].0;
                let actor = self.actors.iter().find(|a| a.id == id);
                let k = b.genome[i].traits.kin;
                BodyView {
                    id,
                    x,
                    y,
                    role: if id == self.subject.0 {
                        "subject"
                    } else {
                        actor.map(|a| role_name(a.role)).unwrap_or("other")
                    },
                    kin: match actor.map(|a| a.kin) {
                        Some(super::Kinship::Kin) => "kin",
                        Some(super::Kinship::Stranger) => "stranger",
                        Some(super::Kinship::Neighbour) => "neighbour",
                        None => "self",
                    },
                    said: b.last_signal[i],
                    action: b.last_action[i].name(),
                    dir: dir_name(b.last_dir[i]),
                    dependent: w.is_dependent(s),
                    health: b.health[i] / hmax,
                    hue: k[1].atan2(k[0]).to_degrees().rem_euclid(360.0),
                }
            })
            .collect();
        let mut things: Vec<ThingView> = w
            .bounties
            .iter()
            .map(|bo| {
                let (x, y) = w.terrain.xy(bo.tile as usize);
                ThingView {
                    x,
                    y,
                    kind: match bo.item {
                        Item::Grain => "bounty-grain",
                        Item::Fruit => "bounty-fruit",
                        Item::Ore => "bounty-ore",
                    },
                    amount: if bo.full > 0.0 {
                        bo.food / bo.full
                    } else {
                        0.0
                    },
                }
            })
            .collect();
        things.extend(w.caches.iter().map(|(t, inv)| {
            let (x, y) = w.terrain.xy(*t as usize);
            ThingView {
                x,
                y,
                kind: "cache",
                amount: inv.iter().sum(),
            }
        }));
        let tpd = w.config.calendar.ticks_per_day.max(1) as u64;
        View {
            tick: w.tick,
            day: w.tick / tpd,
            season: SEASONS[self.season() as usize],
            size: super::SIZE,
            settings: &self.settings,
            totals: &self.totals,
            subject,
            bodies,
            things,
            sources: &self.sources,
            actors: &self.actors,
            log: &self.log,
        }
    }

    /// Terrain per tile: 0 deep water, 1 shallows, 2 plains, 3 forest, 4 mountain, 5 cave
    /// (plus 8 on a river tile; the lab has none unless one is drawn).
    pub fn terrain_codes(&self) -> Vec<u8> {
        crate::island::terrain_codes(&self.world.terrain)
    }

    /// Stock on each tile as a share of what the tile can hold at most.
    pub fn stock_share(&self) -> Vec<f32> {
        crate::island::stock_share(&self.world)
    }

    /// One field per tile: voice (loudness), voice0..2, aroma, sound, paths, death, shelter.
    pub fn field(&self, name: &str) -> Vec<f32> {
        crate::island::field_of(&self.world, name)
    }
}
