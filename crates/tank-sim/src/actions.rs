//! The action vocabulary.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[repr(u8)]
pub enum Action {
    Rest = 0,
    Move = 1,
    Gather = 2,
    Eat = 3,
    Give = 4,
    Attack = 5,
    Reproduce = 6,
}

impl Action {
    pub const ALL: [Action; 7] = [
        Action::Rest,
        Action::Move,
        Action::Gather,
        Action::Eat,
        Action::Give,
        Action::Attack,
        Action::Reproduce,
    ];
    pub const COUNT: usize = 7;

    pub fn from_index(i: usize) -> Action {
        Self::ALL[i % Self::COUNT]
    }

    pub fn name(self) -> &'static str {
        match self {
            Action::Rest => "rest",
            Action::Move => "move",
            Action::Gather => "gather",
            Action::Eat => "eat",
            Action::Give => "give",
            Action::Attack => "attack",
            Action::Reproduce => "reproduce",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[repr(u8)]
pub enum Dir {
    N = 0,
    E = 1,
    S = 2,
    W = 3,
}

impl Dir {
    pub const ALL: [Dir; 4] = [Dir::N, Dir::E, Dir::S, Dir::W];

    pub fn from_index(i: usize) -> Dir {
        Self::ALL[i % 4]
    }

    pub fn delta(self) -> (i32, i32) {
        match self {
            Dir::N => (0, -1),
            Dir::E => (1, 0),
            Dir::S => (0, 1),
            Dir::W => (-1, 0),
        }
    }

    pub fn opposite(self) -> Dir {
        match self {
            Dir::N => Dir::S,
            Dir::E => Dir::W,
            Dir::S => Dir::N,
            Dir::W => Dir::E,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[repr(u8)]
pub enum Item {
    Grain = 0,
    Fruit = 1,
    Ore = 2,
}

impl Item {
    pub const ALL: [Item; 3] = [Item::Grain, Item::Fruit, Item::Ore];
    pub fn from_index(i: usize) -> Item {
        Self::ALL[i % 3]
    }
    pub fn index(self) -> usize {
        self as usize
    }
    pub fn name(self) -> &'static str {
        match self {
            Item::Grain => "grain",
            Item::Fruit => "fruit",
            Item::Ore => "ore",
        }
    }
}

/// Number of signal tokens (0 = silence, 1..=8 tokens).
pub const SIGNAL_TOKENS: u8 = 8;

/// One body's choice for one tick.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Choice {
    pub action: Action,
    pub dir: Dir,
    pub item: Item,
    /// 0 = silence, 1..=8 = token.
    pub signal: u8,
}

impl Default for Choice {
    fn default() -> Self {
        Choice {
            action: Action::Rest,
            dir: Dir::N,
            item: Item::Grain,
            signal: 0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum FailReason {
    Blocked,
    NoSpace,
    NothingThere,
    NotCarrying,
    Inedible,
    Full,
    NobodyThere,
    TooHungry,
    NoRoom,
    TooYoung,
    /// A bounty yields only to two or more people working it in the same tick.
    NeedsHelp,
}

impl FailReason {
    pub fn name(self) -> &'static str {
        match self {
            FailReason::Blocked => "blocked",
            FailReason::NoSpace => "no space",
            FailReason::NothingThere => "nothing there",
            FailReason::NotCarrying => "not carrying",
            FailReason::Inedible => "inedible",
            FailReason::Full => "full",
            FailReason::NobodyThere => "nobody there",
            FailReason::TooHungry => "too hungry",
            FailReason::NoRoom => "no room",
            FailReason::TooYoung => "too young",
            FailReason::NeedsHelp => "needs help",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Outcome {
    Ok,
    Failed(FailReason),
    /// The body died before its turn came this tick.
    Dead,
}
