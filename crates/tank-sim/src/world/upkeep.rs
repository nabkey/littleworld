//! Upkeep between choices: bounties, food caches, metabolism, regrowth and migrants.

use super::*;

impl World {
    pub(super) fn rebuild_bounty_index(&mut self) {
        self.bounty_at.clear();
        self.bounty_at.resize(self.stock.len(), 0);
        for (k, b) in self.bounties.iter().enumerate() {
            self.bounty_at[b.tile as usize] = (k + 1) as u16;
        }
    }

    /// The bounty a gather from `tile` facing `dir` works, as (its tile, its index + 1):
    /// the one faced, or with `bounty_any_side` the first on any side.
    pub(super) fn bounty_beside(&self, tile: u32, dir: Dir) -> Option<(u32, u16)> {
        let at = |t: u32| {
            self.bounty_at
                .get(t as usize)
                .copied()
                .filter(|&k| k > 0)
                .map(|k| (t, k))
        };
        if let Some(f) = self.neighbour(tile, dir).and_then(at) {
            return Some(f);
        }
        if !self.config.world.bounty_any_side {
            return None;
        }
        Dir::ALL
            .iter()
            .find_map(|&d| self.neighbour(tile, d).and_then(at))
    }

    /// Once a day: lose expired bounties and place new ones (deterministic per tick).
    pub(super) fn bounty_day(&mut self, ev: &mut Vec<Event>) {
        let tpd = self.config.calendar.ticks_per_day.max(1) as u64;
        if self.bounty_at.len() != self.stock.len() {
            self.rebuild_bounty_index();
        }
        if !self.tick.is_multiple_of(tpd) {
            return;
        }
        let tick = self.tick;
        let (gone, kept): (Vec<Bounty>, Vec<Bounty>) = std::mem::take(&mut self.bounties)
            .into_iter()
            .partition(|b| b.until <= tick);
        self.bounties = kept;
        for b in gone {
            ev.push(Event {
                tick,
                kind: EventKind::BountyGone {
                    pos: pos_of(&self.terrain, b.tile),
                    item: b.item,
                    left: b.food,
                },
            });
        }
        self.rebuild_bounty_index();
        let wc = &self.config.world;
        let (per_day, food, days) = (wc.bounty_per_day, wc.bounty_food, wc.bounty_days);
        let shyness = if wc.landscape_fields {
            wc.bounty_shyness.max(0.0)
        } else {
            0.0
        };
        if per_day <= 0.0 || food <= 0.0 {
            return;
        }
        let mut rng = Rng::stream(self.seed, tick, Purpose::Bounty, 0);
        let mut n = per_day.floor() as u32;
        if rng.f32() < per_day.fract() {
            n += 1;
        }
        let tiles = self.stock.len();
        let tries = if shyness > 0.0 { 24 } else { 16 };
        for _ in 0..n {
            // A few tries at a free plains or forest tile.
            for _ in 0..tries {
                let t = (rng.next_u64() % tiles as u64) as u32;
                let item = match self.terrain.kind[t as usize] {
                    Kind::Plains => Item::Grain,
                    Kind::Forest => Item::Fruit,
                    _ => continue,
                };
                if !self.free_tile(t) || self.bounties.len() >= u16::MAX as usize - 1 {
                    continue;
                }
                if shyness > 0.0 {
                    let p_path = self.fields.paths.get(t as usize).copied().unwrap_or(0.0);
                    let p_snd = self.fields.sound.get(t as usize).copied().unwrap_or(0.0);
                    let quiet = ((1.0 - p_path) * (1.0 - p_snd)).clamp(0.05, 1.0);
                    if rng.f32() > quiet.powf(shyness) {
                        continue;
                    }
                }
                self.bounties.push(Bounty {
                    tile: t,
                    item,
                    food,
                    full: food,
                    until: tick + days as u64 * tpd,
                    recent: Vec::new(),
                });
                self.bounty_at[t as usize] = self.bounties.len() as u16;
                ev.push(Event {
                    tick,
                    kind: EventKind::BountyAppeared {
                        pos: pos_of(&self.terrain, t),
                        item,
                        food,
                    },
                });
                break;
            }
        }
    }

    /// Put a bounty on a free tile (probe arenas and the mind lab only; the tank places
    /// its own once a day). False if the tile is taken or impassable.
    pub fn add_bounty(&mut self, tile: u32, item: Item, food: f32, days: u32) -> bool {
        if tile as usize >= self.stock.len() || !self.free_tile(tile) {
            return false;
        }
        let tpd = self.config.calendar.ticks_per_day.max(1) as u64;
        self.bounties.push(Bounty {
            tile,
            item,
            food,
            full: food,
            until: self.tick + days as u64 * tpd,
            recent: Vec::new(),
        });
        self.rebuild_bounty_index();
        true
    }

    /// Remove every bounty and food cache on a tile (the mind lab's eraser).
    pub fn clear_food_at(&mut self, tile: u32) {
        self.bounties.retain(|b| b.tile != tile);
        self.caches.retain(|c| c.0 != tile);
        self.rebuild_bounty_index();
    }

    /// Put food down on a tile, as a body dropping it would (probe arenas and the mind lab).
    pub fn drop_cache(&mut self, tile: u32, items: [f32; 3]) {
        self.cache_add(tile, items);
    }

    pub(super) fn cache_add(&mut self, tile: u32, items: [f32; 3]) {
        if items.iter().sum::<f32>() <= 0.0 {
            return;
        }
        match self.caches.binary_search_by_key(&tile, |c| c.0) {
            Ok(k) => {
                for (a, b) in self.caches[k].1.iter_mut().zip(items) {
                    *a += b;
                }
            }
            Err(k) => self.caches.insert(k, (tile, items)),
        }
    }

    pub(crate) fn metabolise(&mut self) {
        let bc = self.config.body.clone();
        let factor = self.metabolism_factor();
        let keep = 1.0 - bc.spoil_rate;
        // Dependent children may starve faster.
        let child_dmg = self.config.engine.child_starve_damage;
        let kids: Vec<bool> = if child_dmg >= 0.0 {
            (0..self.bodies.alive.len() as u32)
                .map(|s| self.bodies.alive[s as usize] && self.is_dependent(s))
                .collect()
        } else {
            Vec::new()
        };
        let landscape = self.config.world.landscape_fields;
        let cold_cost = if landscape {
            let season =
                ((self.tick / calendar::ticks_per_season(&self.config.calendar)) % 4) as usize;
            let season_cold = match season {
                2 => 0.15,
                3 => 1.0,
                _ => 0.0,
            };
            self.config.world.cold_cost.max(0.0) * season_cold
        } else {
            0.0
        };
        let tuck_warmth = if landscape && cold_cost > 0.0 {
            self.config.world.child_tuck_warmth.max(0.0)
        } else {
            0.0
        };
        let tucked: Vec<bool> = if tuck_warmth > 0.0 {
            (0..self.bodies.alive.len() as u32)
                .map(|s| {
                    if !self.bodies.alive[s as usize] || !self.is_dependent(s) {
                        return false;
                    }
                    Dir::ALL.into_iter().any(|d| {
                        self.target(s, d).is_some_and(|nb| {
                            self.bodies.alive[nb as usize] && !self.is_dependent(nb)
                        })
                    })
                })
                .collect()
        } else {
            Vec::new()
        };
        let miasma_cost = if landscape {
            self.config.world.death_miasma_cost.max(0.0)
        } else {
            0.0
        };
        let shelter = &self.fields.shelter;
        let death = &self.fields.death;
        let b = &mut self.bodies;
        for i in 0..b.alive.len() {
            if !b.alive[i] {
                continue;
            }
            let pos = b.pos[i] as usize;
            let cold = if cold_cost > 0.0 {
                let mut sh = shelter.get(pos).copied().unwrap_or(0.0);
                if tucked.get(i).copied().unwrap_or(false) {
                    sh = (sh + tuck_warmth).min(1.0);
                }
                cold_cost * (1.0 - sh)
            } else {
                0.0
            };
            let miasma = if miasma_cost > 0.0 {
                miasma_cost * death.get(pos).copied().unwrap_or(0.0)
            } else {
                0.0
            };
            let cost = (bc.metabolism_cost + b.effort[i] + cold + miasma) * factor;
            b.grain[i] = (b.grain[i] - cost).max(0.0);
            b.fruit[i] = (b.fruit[i] - cost).max(0.0);
            if b.grain[i] <= 0.0 || b.fruit[i] <= 0.0 {
                b.health[i] -= if kids.get(i).copied().unwrap_or(false) {
                    child_dmg
                } else {
                    bc.starve_damage
                };
            } else if b.grain[i] > bc.comfort && b.fruit[i] > bc.comfort {
                b.health[i] = (b.health[i] + bc.recover_rate).min(bc.health_max);
            }
            b.inv[i][0] *= keep;
            b.inv[i][1] *= keep;
        }
        let kept = 1.0 - bc.spoil_rate * bc.keep_factor;
        for c in &mut self.caches {
            let k = if self.terrain.kind[c.0 as usize] == Kind::Mountain {
                kept
            } else {
                keep
            };
            c.1[0] *= k;
            c.1[1] *= k;
        }
        self.caches.retain(|c| c.1.iter().sum::<f32>() >= 1e-2);
    }

    pub(crate) fn regrow(&mut self) {
        let wc = &self.config.world;
        let season = ((self.tick / calendar::ticks_per_season(&self.config.calendar)) % 4) as usize;
        let sf = wc.season_growth[season];
        let rates = [
            wc.grain_regrowth * sf,
            wc.fruit_regrowth * sf,
            wc.ore_regrowth,
        ];
        let t = &self.terrain;
        for i in 0..self.stock.len() {
            let cap = self.cap[i];
            if cap <= 0.0 || self.stock[i] >= cap {
                continue;
            }
            let res = match t.kind[i] {
                Kind::Plains => 0,
                Kind::Forest => 1,
                _ => 2,
            };
            let boost = if res < 2 { t.growth_boost[i] } else { 1.0 };
            self.stock[i] = (self.stock[i] + rates[res] * cap * boost).min(cap);
        }
    }

    pub(super) fn migrants(&mut self, ctrl: &mut dyn Controller, ev: &mut Vec<Event>) {
        let floor = self.config.engine.population_floor;
        if floor == 0 || self.bodies.count >= floor || self.coast.is_empty() {
            return;
        }
        let need = floor - self.bodies.count;
        let mut rng = Rng::stream(self.seed, self.tick, Purpose::Migrants, 0);
        let start = self.config.body.start_meters * self.config.body.meter_max;
        let mut placed = 0;
        let mut attempts = 0;
        while placed < need && attempts < need * 50 {
            attempts += 1;
            let tile = *rng.pick(&self.coast).expect("coast non-empty");
            if !self.free_tile(tile) {
                continue;
            }
            let raised_pool: Vec<usize> = self
                .hall
                .iter()
                .enumerate()
                .filter_map(|(idx, e)| (e.raised > 0).then_some(idx))
                .collect();
            let fertile: Vec<usize> = if !raised_pool.is_empty() {
                raised_pool
            } else {
                self.hall
                    .iter()
                    .enumerate()
                    .filter_map(|(idx, e)| (e.children > 0).then_some(idx))
                    .collect()
            };
            let tpy = self.ticks_per_year();
            // Tournament-of-2 biased toward higher-ranked (smaller index) hall entries.
            let pick_top = |pool: &[usize], rng: &mut Rng| -> usize {
                let a = rng.below(pool.len() as u32) as usize;
                let b = rng.below(pool.len() as u32) as usize;
                pool[a.min(b)]
            };
            let (genome, from_hall) = if !fertile.is_empty() {
                let ia = pick_top(&fertile, &mut rng);
                let ga = &self.hall[ia].genome;
                if fertile.len() >= 2 {
                    let mut ib = pick_top(&fertile, &mut rng);
                    if ib == ia {
                        ib = fertile.iter().copied().find(|&x| x != ia).unwrap_or(ia);
                    }
                    let gb = &self.hall[ib].genome;
                    (
                        Genome {
                            traits: Traits::inherit(
                                &ga.traits,
                                Some(&gb.traits),
                                &mut rng,
                                &self.config.body,
                                tpy,
                            ),
                            mind: ctrl.breed(&ga.mind, Some(&gb.mind), &mut rng),
                        },
                        true,
                    )
                } else {
                    (
                        Genome {
                            traits: Traits::inherit(
                                &ga.traits,
                                None,
                                &mut rng,
                                &self.config.body,
                                tpy,
                            ),
                            mind: ctrl.breed(&ga.mind, None, &mut rng),
                        },
                        true,
                    )
                }
            } else if self.hall.is_empty() || rng.chance(0.5) {
                // When the hall has no fertile entries, keep injecting fresh random genomes
                // so the population floor cannot lock into celibate loners.
                (self.fresh_genome(&mut rng, ctrl), false)
            } else {
                let ia = rng.below(self.hall.len() as u32) as usize;
                let ga = &self.hall[ia].genome;
                if self.hall.len() >= 2 {
                    let mut ib = rng.below((self.hall.len() - 1) as u32) as usize;
                    if ib == ia {
                        ib = self.hall.len() - 1;
                    }
                    let gb = &self.hall[ib].genome;
                    (
                        Genome {
                            traits: Traits::inherit(
                                &ga.traits,
                                Some(&gb.traits),
                                &mut rng,
                                &self.config.body,
                                tpy,
                            ),
                            mind: ctrl.breed(&ga.mind, Some(&gb.mind), &mut rng),
                        },
                        true,
                    )
                } else {
                    (
                        Genome {
                            traits: Traits::inherit(
                                &ga.traits,
                                None,
                                &mut rng,
                                &self.config.body,
                                tpy,
                            ),
                            mind: ctrl.breed(&ga.mind, None, &mut rng),
                        },
                        true,
                    )
                }
            };
            let id = self.alloc_id();
            self.spawn(
                NewBody {
                    id,
                    pos: tile,
                    grain: start,
                    fruit: start,
                    health: self.config.body.health_max,
                    born: self.tick,
                    generation: 0,
                    parents: [BodyId::NONE; 2],
                    lineage_root: id,
                    genome,
                },
                ctrl,
            );
            ev.push(Event {
                tick: self.tick,
                kind: EventKind::MigrantArrived {
                    id,
                    pos: pos_of(&self.terrain, tile),
                    from_hall,
                },
            });
            self.plenty.note_migrant();
            placed += 1;
        }
    }
}
