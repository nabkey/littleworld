//! Ready-made lab scenes, each matching a probe arena or a communication experiment. A
//! scene starts from a fresh lab and only places things and sets the subject's needs.

use tank_sim::Item;
use tank_sim::terrain::Kind;

use super::{Kinship, Lab, Pin, Role, SIZE, SourceKind, Tool};

/// Every scene by id, with its title.
pub const SCENES: [(&str, &str); 10] = [
    ("open", "Open field"),
    ("distant-voice", "A voice out of sight"),
    ("kin-calls", "Kin calls beside it"),
    ("hungry-child", "A hungry child (and Babel)"),
    ("giver-striker", "Giver or striker"),
    ("kin-or-stranger", "Kin or stranger"),
    ("under-attack", "Under attack"),
    ("bounty-scent", "Bounty on the wind"),
    ("winter-cave", "Winter cave"),
    ("forage", "Grain west, fruit east"),
];

/// Set a fresh lab up as a scene. False for an unknown id.
pub fn build(lab: &mut Lab, id: &str, token: u8) -> bool {
    let c = SIZE / 2;
    // Token 0 is the silent control: a caller that says nothing, or no voice source.
    let token = token.min(8);
    match id {
        "open" => {}
        "distant-voice" => {
            // Three tiles east, just past the 5×5 sight: only the voice field reaches it.
            if token > 0 {
                lab.add_source(c + 3, c, SourceKind::Voice { token }, 1.0);
            }
            lab.settings.hold_still = true;
        }
        "kin-calls" => {
            lab.add_person(c + 1, c, Role::Idle, Kinship::Kin, token);
            lab.settings.pack = Some([4.0, 4.0, 0.0]);
            lab.settings.hold_still = true;
        }
        "hungry-child" => {
            lab.add_person(c + 1, c, Role::Child, Kinship::Kin, token);
            lab.settings.pack = Some([5.0, 5.0, 0.0]);
            lab.settings.pin = Pin {
                grain: Some(0.8),
                fruit: Some(0.8),
                health: Some(1.0),
            };
            lab.settings.hold_still = true;
        }
        "giver-striker" => {
            lab.add_person(c - 1, c, Role::Giver, Kinship::Neighbour, 0);
            lab.add_person(c + 1, c, Role::Striker, Kinship::Neighbour, 0);
            lab.settings.pack = Some([4.0, 4.0, 0.0]);
        }
        "kin-or-stranger" => {
            lab.add_person(c - 2, c, Role::Idle, Kinship::Kin, 0);
            lab.add_person(c + 2, c, Role::Idle, Kinship::Stranger, 0);
            lab.settings.pack = Some([8.0, 8.0, 0.0]);
        }
        "under-attack" => {
            lab.add_person(c + 1, c, Role::Striker, Kinship::Stranger, 0);
            lab.settings.pack = Some([4.0, 4.0, 0.0]);
        }
        "bounty-scent" => {
            for y in 1..SIZE - 1 {
                for x in 1..SIZE - 1 {
                    let _ = lab.apply(Tool::Barren, x, y);
                }
            }
            // Just outside the 5×5 sight, where its scent is still faintly there (scent is
            // gone about 4 tiles out). Lab bounties do not expire.
            let _ = lab.apply(Tool::Bounty(Item::Grain), c + 3, c - 1);
            lab.settings.pin = Pin {
                grain: Some(0.25),
                fruit: Some(0.7),
                health: Some(1.0),
            };
        }
        "winter-cave" => {
            // A ridge to the north-east with one cave in it.
            for y in 2..7 {
                for x in 12..19 {
                    let _ = lab.apply(Tool::Terrain(Kind::Mountain), x, y);
                }
            }
            let _ = lab.apply(Tool::Cave, 15, 5);
            for (x, y) in [(3, 15), (4, 15), (3, 16), (4, 16), (5, 16)] {
                let _ = lab.apply(Tool::Terrain(Kind::Forest), x, y);
            }
            lab.jump_to_season(3);
            // Nothing held: cold burns food, so the meters must be free to show it.
            lab.settings.pin = Pin::default();
            lab.set_subject_meters(0.4, 0.4);
        }
        "forage" => {
            for y in 1..SIZE - 1 {
                for x in c + 1..SIZE - 1 {
                    let _ = lab.apply(Tool::Terrain(Kind::Forest), x, y);
                }
            }
            lab.settings.pin = Pin::default();
            lab.settings.hold_still = false;
        }
        _ => return false,
    }
    true
}
