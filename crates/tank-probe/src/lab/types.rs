//! The lab's settings, the people and sources it places, and the editing tools.

use serde::Serialize;
use tank_sim::Item;
use tank_sim::terrain::Kind;

/// What a scripted body does each tick.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    /// Rests where it was put (saying its word, if it has one).
    Idle,
    /// Follows the subject and hands it fruit every 20 ticks.
    Giver,
    /// Follows the subject at half speed and strikes it every 30 ticks.
    Striker,
    /// A dependent child (kept newborn and hungry) that rests and calls its word.
    Child,
    /// A copy of the subject's genome with its own mind: not scripted at all.
    Free,
    /// Gathers every tick, facing the nearest bounty (to show what a second worker does).
    Helper,
}

/// How a placed body is related to the subject (its kin marker).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kinship {
    /// The subject's own marker.
    Kin,
    /// The opposite marker.
    Stranger,
    /// A marker at right angles: neither family nor foe (the recognition probe's pair).
    Neighbour,
}

/// What the subject hears (the Babel counterfactual).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Hearing {
    Intact,
    /// Every word code goes through a fixed rotation of the cube: loudness, timing and
    /// direction are kept, but no word sounds like itself.
    Babel,
    /// Every word channel and the heard-caller inputs are zero.
    Deaf,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum SourceKind {
    /// A voice with no body: the word's code is added to the voice field each tick.
    Voice { token: u8 },
    /// Food scent, as a bounty gives off.
    Aroma,
    /// Rustling, as moving bodies make.
    Sound,
}

/// Something the lab adds to a field every tick at one tile.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Source {
    pub x: u32,
    pub y: u32,
    #[serde(flatten)]
    pub kind: SourceKind,
    /// 1.0 is as loud (or as strong) as the real thing.
    pub amp: f32,
}

/// A placed body and what the subject has done with it.
#[derive(Clone, Debug, Serialize)]
pub struct Actor {
    pub id: u64,
    pub role: Role,
    pub kin: Kinship,
    /// Word it says every tick (0 = silent).
    pub token: u8,
    pub gifts_to: u32,
    pub blows_to: u32,
    pub gifts_from: u32,
    pub blows_from: u32,
}

/// Where the lab holds the subject's meters each tick (fractions of full; `None` runs free).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub struct Pin {
    pub grain: Option<f32>,
    pub fruit: Option<f32>,
    pub health: Option<f32>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Settings {
    pub hearing: Hearing,
    /// Put the subject back on its home tile after every tick, so its choices can be
    /// read under one fixed scene.
    pub hold_still: bool,
    pub pin: Pin,
    /// Hold the subject's pack at exactly this each tick.
    pub pack: Option<[f32; 3]>,
    /// Force the subject's body to do this every tick whatever its mind chooses (rule
    /// demos only; the mind still thinks). `None`: the mind acts for itself.
    pub puppet: Option<Puppet>,
    /// The Age-of-Plenty level the lab holds (0 = normal metabolism, 1 = full plenty).
    pub plenty: f32,
}

/// What a puppet body does every tick.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Puppet {
    Rest,
    /// Gather where it stands, or work a bounty beside it.
    Gather,
    /// Eat whichever food in its pack it is shorter of.
    Eat,
}

impl Puppet {
    pub fn parse(name: &str) -> Option<Puppet> {
        match name {
            "rest" => Some(Puppet::Rest),
            "gather" => Some(Puppet::Gather),
            "eat" => Some(Puppet::Eat),
            _ => None,
        }
    }
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            hearing: Hearing::Intact,
            hold_still: false,
            pin: Pin {
                grain: Some(0.7),
                fruit: Some(0.7),
                health: Some(1.0),
            },
            pack: None,
            puppet: None,
            plenty: 0.0,
        }
    }
}

/// What the subject did since the counts were last reset.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Totals {
    pub ticks: u64,
    pub actions: [u32; 7],
    pub said: [u32; 9],
    pub ate: f32,
    /// Gifts that reached another body (the same number as `gave_body`).
    pub gave: u32,
    pub struck: u32,
    pub moved: u32,
    /// Gives that put food into another body's pack.
    pub gave_body: u32,
    /// Gives toward an empty tile: the food was put on the ground.
    pub put_down: u32,
    /// Gives that did nothing (nothing of that item carried, or no room).
    pub give_failed: u32,
    /// Gifts and blows the subject received.
    pub gifts_in: u32,
    pub blows_in: u32,
}

/// An edit at one tile.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Tool {
    Terrain(Kind),
    Cave,
    /// No stock grows here.
    Barren,
    Bounty(Item),
    Cache,
    Source(SourceKind, f32),
    /// One puff of death scent.
    Death,
    Person {
        role: Role,
        kin: Kinship,
        token: u8,
    },
    MoveSubject,
    Erase,
    /// One spoken word at a tile, this tick only: the voice and its rustle, no body.
    Shout {
        token: u8,
    },
}

impl Tool {
    /// A tool by name, as a front end sends it.
    pub fn parse(name: &str, token: u8, kin: Kinship, amp: f32) -> Option<Tool> {
        let token = token.min(8);
        Some(match name {
            "plains" => Tool::Terrain(Kind::Plains),
            "forest" => Tool::Terrain(Kind::Forest),
            "mountain" => Tool::Terrain(Kind::Mountain),
            "water" => Tool::Terrain(Kind::DeepWater),
            "cave" => Tool::Cave,
            "barren" => Tool::Barren,
            "bounty-grain" => Tool::Bounty(Item::Grain),
            "bounty-fruit" => Tool::Bounty(Item::Fruit),
            "cache" => Tool::Cache,
            "voice" => Tool::Source(
                SourceKind::Voice {
                    token: token.max(1),
                },
                amp,
            ),
            "aroma" => Tool::Source(SourceKind::Aroma, amp),
            "sound" => Tool::Source(SourceKind::Sound, amp),
            "death" => Tool::Death,
            "idle" => Tool::Person {
                role: Role::Idle,
                kin,
                token,
            },
            "giver" => Tool::Person {
                role: Role::Giver,
                kin,
                token: 0,
            },
            "striker" => Tool::Person {
                role: Role::Striker,
                kin,
                token: 0,
            },
            "child" => Tool::Person {
                role: Role::Child,
                kin: Kinship::Kin,
                token,
            },
            "free" => Tool::Person {
                role: Role::Free,
                kin: Kinship::Kin,
                token: 0,
            },
            "helper" => Tool::Person {
                role: Role::Helper,
                kin,
                token: 0,
            },
            "shout" => Tool::Shout {
                token: token.max(1),
            },
            "move" => Tool::MoveSubject,
            "erase" => Tool::Erase,
            _ => return None,
        })
    }
}
