//! Lives beginning and ending: deaths, courting, reproduction, births, weaning and the hall of fame.

use super::*;

impl World {
    /// Take a body out of the world with no death, scent or dropped food (the mind lab's
    /// eraser). False if it is not living.
    pub fn remove_body(&mut self, id: BodyId, ctrl: &mut dyn Controller) -> bool {
        let Some(slot) = self.slot_of(id) else {
            return false;
        };
        self.occ[self.bodies.pos[slot as usize] as usize] = Self::EMPTY;
        ctrl.on_despawn(slot);
        self.bodies.remove(slot);
        true
    }

    pub(super) fn kill(
        &mut self,
        slot: Slot,
        cause: DeathCause,
        killer: BodyId,
        ctrl: &mut dyn Controller,
        ev: &mut Vec<Event>,
    ) {
        let i = slot as usize;
        let adult_hunger = cause == DeathCause::Hunger && !self.is_dependent(slot);
        self.plenty.note_death(adult_hunger);
        let pos = self.bodies.pos[i];
        let id = self.bodies.id[i];
        let inv = self.bodies.inv[i];
        self.cache_add(pos, inv);
        self.occ[pos as usize] = Self::EMPTY;
        if self.config.world.landscape_fields {
            let scent = match cause {
                DeathCause::Violence | DeathCause::Hunger => 1.0,
                DeathCause::OldAge => 0.4,
            };
            self.fields.add_death(pos as usize, scent);
        }
        let age = self.tick - self.bodies.born[i];
        let b = &self.bodies;
        self.obituaries.push(Obituary {
            id,
            tick: self.tick,
            pos: pos_of(&self.terrain, pos),
            cause,
            killer,
            grain: b.grain[i],
            fruit: b.fruit[i],
            born: b.born[i],
            generation: b.generation[i],
            parents: b.parents[i],
            lineage_root: b.lineage_root[i],
            children: b.children[i],
            raised: b.raised.get(i).copied().unwrap_or(0),
            inv,
            traits: b.genome[i].traits.clone(),
            last_action: b.last_action[i],
            last_dir: b.last_dir[i],
            last_signal: b.last_signal[i],
        });
        let raised = self.bodies.raised.get(i).copied().unwrap_or(0);
        let age_years = age as f64 / self.ticks_per_year().max(1) as f64;
        // Rank primarily by successful parenting (raised/weaned children), then births,
        // with age in years only as a tie-breaker so celibate loners can't evict parents.
        let score = raised as f64 * 100.0 + self.bodies.children[i] as f64 * 5.0 + age_years;
        self.hall_insert(HallEntry {
            score,
            id,
            children: self.bodies.children[i],
            raised,
            genome: self.bodies.genome[i].clone(),
        });
        ev.push(Event {
            tick: self.tick,
            kind: EventKind::Died {
                id,
                pos: pos_of(&self.terrain, pos),
                cause,
                killer,
                age,
            },
        });
        ctrl.on_despawn(slot);
        self.bodies.remove(slot);
    }

    pub(super) fn credit_weaned(&mut self) {
        let len = self.bodies.alive.len();
        if self.bodies.weaned.len() < len {
            self.bodies.weaned.resize(len, false);
        }
        if self.bodies.raised.len() < len {
            self.bodies.raised.resize(len, 0);
        }
        let mut to_credit: Vec<BodyId> = Vec::new();
        let mut weaned_count: u32 = 0;
        for i in 0..len {
            if !self.bodies.alive[i] || self.bodies.weaned[i] {
                continue;
            }
            if !self.is_dependent(i as Slot) {
                self.bodies.weaned[i] = true;
                if self.childhood_of(&self.bodies.genome[i].traits) > 0.0 {
                    weaned_count += 1;
                    for pid in self.bodies.parents[i] {
                        if !pid.is_none() {
                            to_credit.push(pid);
                        }
                    }
                }
            }
        }
        self.weaned_today = weaned_count;
        let mut hall_dirty = false;
        for pid in to_credit {
            if let Some(ps) = self.slot_of(pid) {
                self.bodies.raised[ps as usize] += 1;
            } else if let Some(h) = self.hall.iter_mut().find(|h| h.id == pid) {
                h.raised += 1;
                h.score += 100.0;
                hall_dirty = true;
            }
        }
        if hall_dirty {
            self.hall.sort_by(|a, b| {
                b.score
                    .partial_cmp(&a.score)
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then_with(|| a.id.cmp(&b.id))
            });
        }
    }

    pub(super) fn hall_insert(&mut self, e: HallEntry) {
        let cap = self.config.engine.hall_of_fame as usize;
        if cap == 0 {
            return;
        }
        if self.hall.len() >= cap && self.hall.last().is_some_and(|l| l.score >= e.score) {
            return;
        }
        let k = self
            .hall
            .partition_point(|h| h.score > e.score || (h.score == e.score && h.id < e.id));
        self.hall.insert(k, e);
        self.hall.truncate(cap);
    }

    pub(super) fn is_mature(&self, i: usize) -> bool {
        let mature_at =
            (self.config.actions.maturity_days * self.config.calendar.ticks_per_day as f32) as u64;
        self.tick.saturating_sub(self.bodies.born[i]) >= mature_at
    }

    pub(super) fn is_ready_to_breed(&self, i: usize) -> bool {
        let thr = self.config.actions.reproduce_threshold;
        self.bodies.alive[i]
            && self.bodies.grain[i] > thr
            && self.bodies.fruit[i] > thr
            && self.is_mature(i)
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn do_reproduce(
        &mut self,
        s: Slot,
        dir: Dir,
        choice_of: &[Choice],
        sense_id: &[u64],
        done: &mut [bool],
        ctrl: &mut dyn Controller,
        ev: &mut Vec<Event>,
    ) -> Outcome {
        let i = s as usize;
        if !self.is_mature(i) {
            return Outcome::Failed(FailReason::TooYoung);
        }
        let thr = self.config.actions.reproduce_threshold;
        if self.bodies.grain[i] <= thr || self.bodies.fruit[i] <= thr {
            return Outcome::Failed(FailReason::TooHungry);
        }
        if self.bodies.courting.len() < self.bodies.alive.len() {
            self.bodies.courting.resize(self.bodies.alive.len(), 0);
        }
        // Check faced direction first, then any adjacent cardinal tile, for a willing partner:
        // either already courting or simultaneously choosing Reproduce this tick.
        let mut search_dirs = [dir; 4];
        let mut n = 1;
        for d in Dir::ALL {
            if d != dir {
                search_dirs[n] = d;
                n += 1;
            }
        }
        let mut partner: Option<(Slot, bool)> = None;
        for d in search_dirs {
            if let Some(t) = self.target(s, d) {
                let j = t as usize;
                if j == i || !self.is_ready_to_breed(j) {
                    continue;
                }
                let already_courting = self.bodies.courting[j] > 0;
                let same_tick = sense_id
                    .get(j)
                    .is_some_and(|&sid| sid == self.bodies.id[j].0)
                    && !done[j]
                    && choice_of
                        .get(j)
                        .is_some_and(|c| c.action == Action::Reproduce);
                if already_courting || same_tick {
                    partner = Some((t, same_tick));
                    break;
                }
            }
        }
        if let Some((t, same_tick)) = partner {
            let j = t as usize;
            if same_tick {
                done[j] = true;
                let pc = choice_of[j];
                self.bodies.last_action[j] = pc.action;
                self.bodies.last_dir[j] = pc.dir;
                self.bodies.last_item[j] = pc.item;
                let psig = self.spoken(t, pc.signal);
                self.bodies.last_signal[j] = psig;
                self.bodies.effort[j] = self.config.actions.cost_reproduce
                    + if psig > 0 { self.call_cost_of(t) } else { 0.0 };
                self.bodies.feedback[j].last_ok = true;
                if psig > 0 {
                    if self.config.world.landscape_fields {
                        let ppos = self.bodies.pos[j] as usize;
                        self.fields.add_sound(ppos, 0.80);
                        self.fields.add_voice(ppos, crate::observe::word(psig));
                    }
                    ev.push(Event {
                        tick: self.tick,
                        kind: EventKind::Signalled {
                            id: self.bodies.id[j],
                            pos: pos_of(&self.terrain, self.bodies.pos[j]),
                            token: psig,
                        },
                    });
                }
            }
            return self.spawn_child(s, Some(t), ctrl, ev);
        }
        // No adjacent partner yet: allow 1-parent fallback during the Age of Plenty taper.
        let achance = self.asexual_chance();
        let do_asexual = achance >= 1.0
            || (achance > 0.0
                && Rng::stream(self.seed, self.tick, Purpose::Births, self.bodies.id[i].0)
                    .chance(achance));
        if do_asexual {
            return self.spawn_child(s, None, ctrl, ev);
        }
        // Otherwise enter/refresh the courting state so neighbours see `CH_COURTING` and
        // contact completion can pair us as soon as another courting body is adjacent.
        if self.config.actions.courting_ticks > 0 {
            self.bodies.courting[i] = self.config.actions.courting_ticks.saturating_add(1);
            Outcome::Ok
        } else {
            Outcome::Failed(FailReason::NobodyThere)
        }
    }

    pub(super) fn resolve_courting(&mut self, ctrl: &mut dyn Controller, ev: &mut Vec<Event>) {
        let len = self.bodies.alive.len();
        if self.bodies.courting.len() < len {
            self.bodies.courting.resize(len, 0);
        }
        let courting_sound = if self.config.world.landscape_fields {
            self.config.actions.courting_sound.max(0.0)
        } else {
            0.0
        };
        let mut active = Vec::new();
        for i in 0..len {
            if self.bodies.courting[i] == 0 {
                continue;
            }
            if !self.is_ready_to_breed(i) {
                self.bodies.courting[i] = 0;
            } else {
                if courting_sound > 0.0 && (self.tick + i as u64).is_multiple_of(4) {
                    let pos = self.bodies.pos[i] as usize;
                    self.fields.add_sound(pos, courting_sound);
                }
                active.push(i as Slot);
            }
        }
        if active.len() >= 2 {
            let mut rng = Rng::stream(self.seed, self.tick, Purpose::Births, u64::MAX);
            rng.shuffle(&mut active);
            for s in active {
                let i = s as usize;
                if self.bodies.courting[i] == 0 || !self.is_ready_to_breed(i) {
                    continue;
                }
                let mut dirs = Dir::ALL;
                rng.shuffle(&mut dirs);
                let partner = dirs.into_iter().find_map(|d| {
                    self.target(s, d).filter(|&t| {
                        let j = t as usize;
                        j != i
                            && self.bodies.courting.get(j).copied().unwrap_or(0) > 0
                            && self.is_ready_to_breed(j)
                    })
                });
                if let Some(t) = partner {
                    let _ = self.spawn_child(s, Some(t), ctrl, ev);
                }
            }
        }
        for c in &mut self.bodies.courting {
            *c = c.saturating_sub(1);
        }
    }

    pub(super) fn spawn_child(
        &mut self,
        s: Slot,
        partner: Option<Slot>,
        ctrl: &mut dyn Controller,
        ev: &mut Vec<Event>,
    ) -> Outcome {
        let i = s as usize;
        let tick = self.tick;
        let child_id = BodyId(self.next_id);
        let mut rng = Rng::stream(self.seed, tick, Purpose::Births, child_id.0);
        let mut dirs = Dir::ALL;
        rng.shuffle(&mut dirs);
        let here = self.bodies.pos[i];
        let tile = dirs
            .iter()
            .find_map(|&d| self.neighbour(here, d).filter(|&t| self.free_tile(t)))
            .or_else(|| {
                let pt = self.bodies.pos[partner? as usize];
                dirs.iter()
                    .find_map(|&d| self.neighbour(pt, d).filter(|&t| self.free_tile(t)))
            });
        let Some(tile) = tile else {
            return Outcome::Failed(FailReason::NoRoom);
        };
        let e = self.config.actions.endowment;
        let spread = self.config.engine.endowment_spread;
        let tilt = if spread > 0.0 {
            (rng.f32() * 2.0 - 1.0) * spread.min(e)
        } else {
            0.0
        };
        let mut parents = [self.bodies.id[i], BodyId::NONE];
        let mut generation = self.bodies.generation[i];
        let mut mrng = Rng::stream(self.seed, tick, Purpose::Mutation, child_id.0);
        let genome = if let Some(t) = partner {
            let j = t as usize;
            parents[1] = self.bodies.id[j];
            generation = generation.max(self.bodies.generation[j]);
            for k in [i, j] {
                self.bodies.grain[k] -= e / 2.0;
                self.bodies.fruit[k] -= e / 2.0;
                self.bodies.children[k] += 1;
                if let Some(c) = self.bodies.courting.get_mut(k) {
                    *c = 0;
                }
            }
            let (ga, gb) = (&self.bodies.genome[i], &self.bodies.genome[j]);
            let tpy = self.ticks_per_year();
            Genome {
                traits: Traits::inherit(
                    &ga.traits,
                    Some(&gb.traits),
                    &mut mrng,
                    &self.config.body,
                    tpy,
                ),
                mind: ctrl.breed(&ga.mind, Some(&gb.mind), &mut mrng),
            }
        } else {
            self.bodies.grain[i] -= e;
            self.bodies.fruit[i] -= e;
            self.bodies.children[i] += 1;
            if let Some(c) = self.bodies.courting.get_mut(i) {
                *c = 0;
            }
            let ga = &self.bodies.genome[i];
            let tpy = self.ticks_per_year();
            Genome {
                traits: Traits::inherit(&ga.traits, None, &mut mrng, &self.config.body, tpy),
                mind: ctrl.breed(&ga.mind, None, &mut mrng),
            }
        };
        let id = self.alloc_id();
        debug_assert_eq!(id, child_id);
        let root = self.bodies.lineage_root[i];
        self.spawn(
            NewBody {
                id,
                pos: tile,
                grain: e + tilt,
                fruit: e - tilt,
                health: self.config.body.health_max,
                born: tick,
                generation: generation + 1,
                parents,
                lineage_root: root,
                genome,
            },
            ctrl,
        );
        self.plenty.note_birth();
        let cp = pos_of(&self.terrain, tile);
        ev.push(Event {
            tick,
            kind: EventKind::Born {
                id,
                parents,
                pos: cp,
            },
        });
        ev.push(Event {
            tick,
            kind: EventKind::Reproduced {
                parents,
                child: id,
                pos: pos_of(&self.terrain, here),
            },
        });
        Outcome::Ok
    }
}
