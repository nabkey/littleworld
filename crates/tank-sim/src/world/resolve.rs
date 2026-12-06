//! Resolving chosen actions: moving, gathering, eating, giving, putting down and attacking.

use super::*;

impl World {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn resolve_one(
        &mut self,
        s: Slot,
        c: Choice,
        choice_of: &[Choice],
        sense_id: &[u64],
        done: &mut [bool],
        bounty_workers: &[u8],
        ctrl: &mut dyn Controller,
        ev: &mut Vec<Event>,
    ) {
        let i = s as usize;
        let tick = self.tick;
        let id = self.bodies.id[i];
        let pos = self.bodies.pos[i];
        let p = pos_of(&self.terrain, pos);
        self.bodies.last_action[i] = c.action;
        self.bodies.last_dir[i] = c.dir;
        self.bodies.last_item[i] = c.item;
        let sig = self.spoken(s, c.signal);
        self.bodies.last_signal[i] = sig;
        if sig > 0 {
            ev.push(Event {
                tick,
                kind: EventKind::Signalled {
                    id,
                    pos: p,
                    token: sig,
                },
            });
        }
        let ac = &self.config.actions;
        self.bodies.effort[i] = match c.action {
            Action::Rest => 0.0,
            Action::Move => ac.cost_move,
            Action::Gather => ac.cost_gather,
            Action::Eat => ac.cost_eat,
            Action::Give => ac.cost_give,
            Action::Attack => ac.cost_attack,
            Action::Reproduce => ac.cost_reproduce,
        } + if sig > 0 { self.call_cost_of(s) } else { 0.0 };
        let outcome = match c.action {
            Action::Rest => Outcome::Ok,
            Action::Move => self.do_move(s, c.dir, ev),
            Action::Gather => self.do_gather(s, c.dir, bounty_workers, ev),
            Action::Eat => self.do_eat(s, c.item, ev),
            Action::Give => self.do_give(s, c.dir, c.item, ev),
            Action::Attack => self.do_attack(s, c.dir, ctrl, ev),
            Action::Reproduce => {
                let t = crate::prof::start();
                let o = self.do_reproduce(s, c.dir, choice_of, sense_id, done, ctrl, ev);
                crate::prof::stop(11, t);
                o
            }
        };
        if self.bodies.alive[i] && self.bodies.id[i] == id {
            self.bodies.feedback[i].last_ok = outcome == Outcome::Ok;
            if self.config.world.landscape_fields {
                let cur_pos = self.bodies.pos[i] as usize;
                if sig > 0 {
                    self.fields.add_sound(cur_pos, 0.80);
                    self.fields.add_voice(cur_pos, crate::observe::word(sig));
                }
                if outcome == Outcome::Ok {
                    match c.action {
                        Action::Move => {
                            let wear = self.fields.paths.get(cur_pos).copied().unwrap_or(0.0);
                            let disc = self.config.world.path_move_discount.clamp(0.0, 0.9);
                            let saved = self.config.actions.cost_move * disc * wear;
                            self.bodies.effort[i] = (self.bodies.effort[i] - saved).max(0.0);
                            self.fields.add_path(cur_pos, 0.08);
                            self.fields.add_sound(cur_pos, 0.45);
                        }
                        Action::Gather => self.fields.add_sound(cur_pos, 0.35),
                        Action::Attack => self.fields.add_sound(cur_pos, 0.90),
                        Action::Reproduce => self.fields.add_sound(cur_pos, 0.30),
                        Action::Rest | Action::Eat | Action::Give => {}
                    }
                }
            }
        }
        if let Outcome::Failed(reason) = outcome {
            ev.push(Event {
                tick,
                kind: EventKind::Failed {
                    id,
                    pos: p,
                    action: c.action,
                    reason,
                },
            });
        }
    }

    pub(super) fn do_move(&mut self, s: Slot, dir: Dir, ev: &mut Vec<Event>) -> Outcome {
        let i = s as usize;
        let every = self.config.engine.child_move_every.max(1) as u64;
        if every > 1 && !self.tick.is_multiple_of(every) && self.is_dependent(s) {
            return Outcome::Failed(FailReason::TooYoung);
        }
        let from = self.bodies.pos[i];
        let Some(to) = self.neighbour(from, dir) else {
            return Outcome::Failed(FailReason::Blocked);
        };
        if !self.free_tile(to) {
            return Outcome::Failed(FailReason::Blocked);
        }
        self.occ[from as usize] = Self::EMPTY;
        self.occ[to as usize] = s;
        self.bodies.pos[i] = to;
        ev.push(Event {
            tick: self.tick,
            kind: EventKind::Moved {
                id: self.bodies.id[i],
                from: pos_of(&self.terrain, from),
                to: pos_of(&self.terrain, to),
            },
        });
        Outcome::Ok
    }

    pub(super) fn do_gather(
        &mut self,
        s: Slot,
        dir: Dir,
        bounty_workers: &[u8],
        ev: &mut Vec<Event>,
    ) -> Outcome {
        let i = s as usize;
        if self.is_dependent(s) {
            return Outcome::Failed(FailReason::TooYoung);
        }
        let tile = self.bodies.pos[i];
        let free = self.config.body.inventory_capacity - self.bodies.inv_total(s);
        // Facing a bounty: work it, which needs at least one other worker this tick.
        if let Some((t, k)) = self.bounty_beside(tile, dir) {
            let k = k as usize - 1;
            let workers = bounty_workers.get(k).copied().unwrap_or(0).max(1);
            let wc = &self.config.world;
            let rate = match workers {
                1 => wc.bounty_solo_take,
                2 => wc.bounty_take,
                _ if wc.bounty_take3 > 0.0 => wc.bounty_take3,
                _ => wc.bounty_take,
            };
            if rate <= 0.0 {
                return Outcome::Failed(FailReason::NeedsHelp);
            }
            if free < 1e-3 {
                return Outcome::Failed(FailReason::NoSpace);
            }
            let window = wc.bounty_window;
            let tick = self.tick;
            let b = &mut self.bounties[k];
            let take = rate.min(b.food).min(free);
            if take < 1e-4 {
                return Outcome::Failed(FailReason::NothingThere);
            }
            b.food -= take;
            if window > 0 {
                let me = self.bodies.id[i].0;
                match b.recent.iter_mut().find(|r| r.0 == me) {
                    Some(r) => r.1 = tick,
                    None => b.recent.push((me, tick)),
                }
            }
            let item = b.item;
            self.bodies.inv[i][item.index()] += take;
            self.bodies.feedback[i].worked_bounty = true;
            ev.push(Event {
                tick: self.tick,
                kind: EventKind::WorkedBounty {
                    id: self.bodies.id[i],
                    pos: pos_of(&self.terrain, t),
                    item,
                    amount: take,
                    workers,
                },
            });
            return Outcome::Ok;
        }
        if free < 1e-3 {
            return Outcome::Failed(FailReason::NoSpace);
        }
        let id = self.bodies.id[i];
        let p = pos_of(&self.terrain, tile);
        // Caches first.
        if let Ok(k) = self.caches.binary_search_by_key(&tile, |c| c.0) {
            let mut room = free;
            let mut took = false;
            for item in Item::ALL {
                let have = self.caches[k].1[item.index()];
                let take = have.min(room);
                if take > 1e-4 {
                    self.caches[k].1[item.index()] -= take;
                    self.bodies.inv[i][item.index()] += take;
                    room -= take;
                    took = true;
                    ev.push(Event {
                        tick: self.tick,
                        kind: EventKind::Gathered {
                            id,
                            pos: p,
                            item,
                            amount: take,
                            from_cache: true,
                        },
                    });
                }
            }
            if self.caches[k].1.iter().sum::<f32>() < 1e-3 {
                self.caches.remove(k);
            }
            if took {
                return Outcome::Ok;
            }
        }
        let Some(res) = self.terrain.resource(tile as usize) else {
            return Outcome::Failed(FailReason::NothingThere);
        };
        let stock = self.stock[tile as usize];
        if stock < 1e-3 {
            return Outcome::Failed(FailReason::NothingThere);
        }
        let ac = &self.config.actions;
        let traits = &self.bodies.genome[i].traits;
        let want = match res {
            Resource::Grain => ac.gather_base * (0.25 + 1.5 * traits.grain_skill),
            Resource::Fruit => ac.gather_base * (0.25 + 1.5 * traits.fruit_skill()),
            Resource::Ore => ac.ore_gather,
        } * self.glut(res);
        let take = want.min(stock).min(free);
        self.stock[tile as usize] -= take;
        let item = Item::from_index(res.index());
        self.bodies.inv[i][item.index()] += take;
        ev.push(Event {
            tick: self.tick,
            kind: EventKind::Gathered {
                id,
                pos: p,
                item,
                amount: take,
                from_cache: false,
            },
        });
        Outcome::Ok
    }

    pub(super) fn do_eat(&mut self, s: Slot, item: Item, ev: &mut Vec<Event>) -> Outcome {
        let i = s as usize;
        if item == Item::Ore {
            return Outcome::Failed(FailReason::Inedible);
        }
        let have = self.bodies.inv[i][item.index()];
        if have < 1e-3 {
            return Outcome::Failed(FailReason::NotCarrying);
        }
        let bc = &self.config.body;
        let meter = if item == Item::Grain {
            self.bodies.grain[i]
        } else {
            self.bodies.fruit[i]
        };
        let room_units = (bc.meter_max - meter) / bc.nutrition_per_unit;
        let amount = have.min(self.config.actions.bite).min(room_units);
        if amount < 1e-3 {
            return Outcome::Failed(FailReason::Full);
        }
        self.bodies.inv[i][item.index()] -= amount;
        let gain = amount * bc.nutrition_per_unit;
        if item == Item::Grain {
            self.bodies.grain[i] = (meter + gain).min(bc.meter_max);
        } else {
            self.bodies.fruit[i] = (meter + gain).min(bc.meter_max);
        }
        ev.push(Event {
            tick: self.tick,
            kind: EventKind::Ate {
                id: self.bodies.id[i],
                pos: pos_of(&self.terrain, self.bodies.pos[i]),
                item,
                amount,
            },
        });
        Outcome::Ok
    }

    pub(super) fn target(&self, s: Slot, dir: Dir) -> Option<Slot> {
        let tile = self.neighbour(self.bodies.pos[s as usize], dir)?;
        let o = self.occ[tile as usize];
        (o != Self::EMPTY).then_some(o)
    }

    pub(super) fn do_give(
        &mut self,
        s: Slot,
        dir: Dir,
        item: Item,
        ev: &mut Vec<Event>,
    ) -> Outcome {
        let i = s as usize;
        let Some(t) = self.target(s, dir) else {
            return self.put_down(s, dir, item, ev);
        };
        let have = self.bodies.inv[i][item.index()];
        if have < 1e-3 {
            return Outcome::Failed(FailReason::NotCarrying);
        }
        let hand_fed =
            self.config.engine.child_hand_fed && item != Item::Ore && self.is_dependent(t);
        // Hand-fed food goes onto the meter, so the child's pack doesn't limit it.
        let room = if hand_fed {
            f32::INFINITY
        } else {
            self.config.body.inventory_capacity - self.bodies.inv_total(t)
        };
        let bite = match self.config.engine.child_give_amount {
            a if hand_fed && a > 0.0 => a,
            _ => self.config.actions.give_amount,
        };
        let amount = have.min(bite).min(room);
        if amount < 1e-3 {
            return Outcome::Failed(FailReason::NoSpace);
        }
        let j = t as usize;
        self.bodies.inv[i][item.index()] -= amount;
        if hand_fed {
            // Fed by hand: straight onto the meter, up to the child's cap;
            // what doesn't fit is lost.
            let bc = &self.config.body;
            let cap = match self.config.engine.child_meter_cap {
                c if c > 0.0 => c.min(bc.meter_max),
                _ => bc.meter_max,
            };
            let m = if item == Item::Grain {
                &mut self.bodies.grain[j]
            } else {
                &mut self.bodies.fruit[j]
            };
            *m = (*m + amount * bc.nutrition_per_unit).min(cap.max(*m));
        } else {
            self.bodies.inv[j][item.index()] += amount;
        }
        self.bodies.feedback[j].gift_from = Some(dir.opposite());
        ev.push(Event {
            tick: self.tick,
            kind: EventKind::Gave {
                from: self.bodies.id[i],
                to: self.bodies.id[j],
                pos: pos_of(&self.terrain, self.bodies.pos[i]),
                to_pos: pos_of(&self.terrain, self.bodies.pos[j]),
                item,
                amount,
            },
        });
        Outcome::Ok
    }

    /// A give with nobody there: put the item down on that tile, if it is passable.
    pub(super) fn put_down(
        &mut self,
        s: Slot,
        dir: Dir,
        item: Item,
        ev: &mut Vec<Event>,
    ) -> Outcome {
        let i = s as usize;
        let Some(tile) = self
            .neighbour(self.bodies.pos[i], dir)
            .filter(|&t| self.terrain.kind[t as usize].passable())
        else {
            return Outcome::Failed(FailReason::NobodyThere);
        };
        let have = self.bodies.inv[i][item.index()];
        if have < 1e-3 {
            return Outcome::Failed(FailReason::NotCarrying);
        }
        let amount = have.min(self.config.actions.give_amount);
        self.bodies.inv[i][item.index()] -= amount;
        let mut items = [0.0; 3];
        items[item.index()] = amount;
        self.cache_add(tile, items);
        ev.push(Event {
            tick: self.tick,
            kind: EventKind::PutDown {
                id: self.bodies.id[i],
                pos: pos_of(&self.terrain, tile),
                item,
                amount,
            },
        });
        Outcome::Ok
    }

    /// The glut multiplier for gathering this resource now (1 outside its glut).
    pub fn glut(&self, res: Resource) -> f32 {
        let wc = &self.config.world;
        let season = match res {
            Resource::Grain => 1,
            Resource::Fruit => 2,
            Resource::Ore => return 1.0,
        };
        let tps = calendar::ticks_per_season(&self.config.calendar).max(1);
        let tpd = self.config.calendar.ticks_per_day.max(1) as u64;
        let in_season = self.tick % (4 * tps);
        let start = season * tps;
        if wc.glut_days > 0 && in_season >= start && in_season < start + wc.glut_days as u64 * tpd {
            wc.glut_factor
        } else {
            1.0
        }
    }

    pub(super) fn do_attack(
        &mut self,
        s: Slot,
        dir: Dir,
        ctrl: &mut dyn Controller,
        ev: &mut Vec<Event>,
    ) -> Outcome {
        let i = s as usize;
        let Some(t) = self.target(s, dir) else {
            return Outcome::Failed(FailReason::NobodyThere);
        };
        let j = t as usize;
        let damage = self.config.actions.attack_damage;
        self.bodies.health[j] -= damage;
        self.bodies.feedback[j].attacked_from = Some(dir.opposite());
        if self.config.world.landscape_fields {
            self.fields.add_death(self.bodies.pos[j] as usize, 0.50);
        }
        let attacker = self.bodies.id[i];
        ev.push(Event {
            tick: self.tick,
            kind: EventKind::Attacked {
                attacker,
                target: self.bodies.id[j],
                pos: pos_of(&self.terrain, self.bodies.pos[i]),
                target_pos: pos_of(&self.terrain, self.bodies.pos[j]),
                damage,
            },
        });
        if self.bodies.health[j] <= 0.0 {
            self.kill(t, DeathCause::Violence, attacker, ctrl, ev);
        }
        Outcome::Ok
    }
}
