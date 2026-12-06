//! What the lab does before every tick: script the placed bodies, hold the subject's
//! needs where the person set them, and feed the bodiless sources.

use tank_sim::observe;
use tank_sim::{Action, BodyId, Choice, Dir, Item};

use super::{Lab, Puppet, Role, SourceKind, adjacent, step_toward};

impl Lab {
    /// Script the other bodies and hold the subject where the settings say.
    pub(super) fn before_step(&mut self) {
        let t = self.world.tick;
        let meter = self.world.config.body.meter_max;
        let hmax = self.world.config.body.health_max;
        self.ctrl.plan.clear();
        self.ctrl.puppet = None;
        self.ctrl.hearing = self.settings.hearing;
        // The level stays where it is put: the lab's world has no Age of Plenty of its own.
        self.world.plenty.level = self.settings.plenty.clamp(0.0, 1.0);
        let sp = self.subject_slot().map(|s| {
            self.world
                .terrain
                .xy(self.world.bodies.pos[s as usize] as usize)
        });
        for a in &self.actors {
            let Some(ps) = self.world.slot_of(BodyId(a.id)) else {
                continue;
            };
            let p = ps as usize;
            let pp = self.world.terrain.xy(self.world.bodies.pos[p] as usize);
            let b = &mut self.world.bodies;
            b.health[p] = hmax;
            if a.role == Role::Free {
                b.grain[p] = b.grain[p].max(0.5 * meter);
                b.fruit[p] = b.fruit[p].max(0.5 * meter);
                continue;
            }
            let rest = Choice {
                signal: a.token,
                ..Choice::default()
            };
            let (dir, near) = match sp {
                Some(sp) => (step_toward(pp, sp), adjacent(pp, sp)),
                None => (Dir::N, false),
            };
            let c = match a.role {
                Role::Helper => Choice {
                    action: Action::Gather,
                    dir: self
                        .world
                        .bounties
                        .iter()
                        .map(|bo| self.world.terrain.xy(bo.tile as usize))
                        .min_by_key(|&q| q.0.abs_diff(pp.0) + q.1.abs_diff(pp.1))
                        .map_or(Dir::N, |q| step_toward(pp, q)),
                    ..rest
                },
                Role::Giver if near && t.is_multiple_of(20) => {
                    b.inv[p][1] = 10.0;
                    Choice {
                        action: Action::Give,
                        dir,
                        item: Item::Fruit,
                        ..rest
                    }
                }
                Role::Giver if !near && sp.is_some() => Choice {
                    action: Action::Move,
                    dir,
                    ..rest
                },
                Role::Striker if near && t.is_multiple_of(30) => Choice {
                    action: Action::Attack,
                    dir,
                    ..rest
                },
                Role::Striker if !near && sp.is_some() && t.is_multiple_of(2) => Choice {
                    action: Action::Move,
                    dir,
                    ..rest
                },
                _ => Choice { dir, ..rest },
            };
            self.ctrl.plan.insert(a.id, c);
            match a.role {
                Role::Child => {
                    b.born[p] = t;
                    b.inv[p] = [0.0; 3];
                    b.grain[p] = 0.25 * meter;
                    b.fruit[p] = 0.25 * meter;
                }
                Role::Idle => {
                    b.grain[p] = 0.3 * meter;
                    b.fruit[p] = 0.3 * meter;
                }
                _ => {
                    b.grain[p] = 0.8 * meter;
                    b.fruit[p] = 0.8 * meter;
                }
            }
        }
        if let Some(s) = self.subject_slot() {
            let i = s as usize;
            let b = &mut self.world.bodies;
            let pin = self.settings.pin;
            if let Some(g) = pin.grain {
                b.grain[i] = g.clamp(0.0, 1.0) * meter;
            }
            if let Some(f) = pin.fruit {
                b.fruit[i] = f.clamp(0.0, 1.0) * meter;
            }
            if let Some(h) = pin.health {
                b.health[i] = h.clamp(0.01, 1.0) * hmax;
            }
            if let Some(pack) = self.settings.pack {
                b.inv[i] = pack;
            }
            let here = self.world.terrain.xy(b.pos[i] as usize);
            self.ctrl.puppet = self.settings.puppet.map(|p| match p {
                Puppet::Rest => Choice::default(),
                Puppet::Gather => Choice {
                    action: Action::Gather,
                    dir: self
                        .world
                        .bounties
                        .iter()
                        .map(|bo| self.world.terrain.xy(bo.tile as usize))
                        .min_by_key(|&q| q.0.abs_diff(here.0) + q.1.abs_diff(here.1))
                        .map_or(Dir::N, |q| step_toward(here, q)),
                    ..Choice::default()
                },
                Puppet::Eat => {
                    let (g, f) = (b.inv[i][0] > 0.0, b.inv[i][1] > 0.0);
                    let grain = (g && !f) || (g && b.grain[i] <= b.fruit[i]);
                    Choice {
                        action: Action::Eat,
                        item: if grain || !f {
                            Item::Grain
                        } else {
                            Item::Fruit
                        },
                        ..Choice::default()
                    }
                }
            });
        }
        for src in &self.sources {
            let tile = self.world.terrain.idx(src.x, src.y);
            let f = &mut self.world.fields;
            match src.kind {
                SourceKind::Voice { token } => {
                    f.add_voice(tile, observe::word(token).map(|v| v * src.amp))
                }
                SourceKind::Aroma => f.add_aroma(tile, 0.85 * src.amp),
                SourceKind::Sound => f.add_sound(tile, 0.8 * src.amp),
            }
        }
    }
}
