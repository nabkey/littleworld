//! The event stream.

use serde::{Deserialize, Serialize};

use crate::actions::{Action, FailReason, Item};
use crate::body::{BodyId, DeathCause};

/// A tile position.
pub type Pos = (u16, u16);

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum EventKind {
    Born {
        id: BodyId,
        parents: [BodyId; 2],
        pos: Pos,
    },
    Died {
        id: BodyId,
        pos: Pos,
        cause: DeathCause,
        killer: BodyId,
        age: u64,
    },
    Moved {
        id: BodyId,
        from: Pos,
        to: Pos,
    },
    Gathered {
        id: BodyId,
        pos: Pos,
        item: Item,
        amount: f32,
        from_cache: bool,
    },
    Ate {
        id: BodyId,
        pos: Pos,
        item: Item,
        amount: f32,
    },
    Gave {
        from: BodyId,
        to: BodyId,
        pos: Pos,
        to_pos: Pos,
        item: Item,
        amount: f32,
    },
    /// A bounty appeared.
    BountyAppeared {
        pos: Pos,
        item: Item,
        food: f32,
    },
    /// Someone took food from a bounty, working it with `workers - 1` others this tick.
    WorkedBounty {
        id: BodyId,
        pos: Pos,
        item: Item,
        amount: f32,
        workers: u8,
    },
    /// A bounty is gone: emptied (`left` 0) or expired with food still on it.
    BountyGone {
        pos: Pos,
        item: Item,
        left: f32,
    },
    /// A give toward an empty tile: the item was put down there as a cache.
    PutDown {
        id: BodyId,
        pos: Pos,
        item: Item,
        amount: f32,
    },
    Attacked {
        attacker: BodyId,
        target: BodyId,
        pos: Pos,
        target_pos: Pos,
        damage: f32,
    },
    Reproduced {
        parents: [BodyId; 2],
        child: BodyId,
        pos: Pos,
    },
    Signalled {
        id: BodyId,
        pos: Pos,
        token: u8,
    },
    MigrantArrived {
        id: BodyId,
        pos: Pos,
        from_hall: bool,
    },
    Failed {
        id: BodyId,
        pos: Pos,
        action: Action,
        reason: FailReason,
    },
    PlentyBegan,
    PlentyEnded,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Event {
    pub tick: u64,
    pub kind: EventKind,
}

/// Everything that happened in one tick, in order.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct TickEvents {
    pub tick: u64,
    pub events: Vec<Event>,
}
