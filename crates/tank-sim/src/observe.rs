//! Observations.
//!
//! The *content* is the contract; this layout is an implementation detail that
//! controllers read through the named offsets below.

use crate::actions::Dir;
use crate::body::{Slot, face, kin_similarity};
use crate::calendar;
use crate::terrain::{Kind, Terrain};
use crate::world::World;

// Per-tile channels.
/// Deep water (impassable), including anything beyond the map's edge.
pub const CH_DEEP: usize = 0;
pub const CH_PLAINS: usize = 1;
pub const CH_FOREST: usize = 2;
pub const CH_MOUNTAIN: usize = 3;
/// Shallows or river: land near it grows faster.
pub const CH_WET: usize = 4;
/// Growing stock as a share of the tile's cap.
pub const CH_STOCK: usize = 5;
/// Per-item cache contents (grain, fruit, ore) as a share of a full inventory.
pub const CH_CACHE_GRAIN: usize = 6;
pub const CH_CACHE_FRUIT: usize = 7;
pub const CH_CACHE_ORE: usize = 8;
/// A bounty here: the share of its food that is left.
pub const CH_BOUNTY: usize = 9;
pub const CH_OCCUPIED: usize = 10;
pub const CH_KIN: usize = 11;
pub const CH_HEALTH: usize = 12;
/// Whether the occupant is a dependent child (visible body size / juvenile state).
pub const CH_DEPENDENT: usize = 13;
/// How directly the occupant is facing the observer: `dot(their_dir, unit_vec_to_me)` in [-1, 1].
pub const CH_FACING_ME: usize = 14;
/// The occupant's last action as a three-number code (rest = zero).
pub const CH_ACTION: usize = 15;
/// The occupant's face: three numbers unique to that person.
pub const CH_FACE: usize = 18;
/// Whether the occupant is actively courting / receptive to mating (1.0 when fresh,
/// decaying toward 0.0 over `actions.courting_ticks`).
pub const CH_COURTING: usize = 21;
/// Live rustling / sound field intensity on this tile in [0, 1].
pub const CH_SOUND: usize = 22;
/// Food / bounty aroma intensity on this tile in [0, 1].
pub const CH_AROMA: usize = 23;
/// Worn path intensity on this tile in [0, 1].
pub const CH_PATH: usize = 24;
/// Death / danger scent intensity on this tile in [0, 1].
pub const CH_DEATH: usize = 25;
/// Shelter & warmth on this tile (caves, forest canopy, huddling) in [0, 1].
pub const CH_SHELTER: usize = 26;
/// Spoken word on this tile as a 3-number cube-corner vector: crisp on the
/// speaker's tile, diffusing outward through `fields.voice` onto empty tiles when
/// `world.landscape_fields` is enabled.
pub const CH_WORD: usize = 27;
pub const TILE_CHANNELS: usize = 30;

/// Tile channel ranges `(start, end)` that may be non-zero on ANY tile (empty or occupied).
/// Controllers must read all of these unconditionally so empty tiles are never blind.
pub const TILE_ENV_RANGES: &[(usize, usize)] = &[(0, CH_OCCUPIED), (CH_SOUND, TILE_CHANNELS)];

/// Tile channel ranges `(start, end)` guaranteed to be `0.0` whenever `tile[CH_OCCUPIED] == 0.0`.
/// Controllers may skip these when `tile[CH_OCCUPIED] <= 0.5` (guarded by `debug_assert!`).
pub const TILE_OCC_RANGES: &[(usize, usize)] = &[(CH_OCCUPIED, CH_SOUND)];

// Compile-time check: TILE_ENV_RANGES and TILE_OCC_RANGES must partition 0..TILE_CHANNELS
// with zero gaps and zero overlaps.
const _: () = {
    let mut seen = [0u8; TILE_CHANNELS];
    let mut i = 0;
    while i < TILE_ENV_RANGES.len() {
        let (s, e) = TILE_ENV_RANGES[i];
        assert!(s < e && e <= TILE_CHANNELS);
        let mut c = s;
        while c < e {
            seen[c] += 1;
            c += 1;
        }
        i += 1;
    }
    let mut j = 0;
    while j < TILE_OCC_RANGES.len() {
        let (s, e) = TILE_OCC_RANGES[j];
        assert!(s < e && e <= TILE_CHANNELS);
        let mut c = s;
        while c < e {
            seen[c] += 1;
            c += 1;
        }
        j += 1;
    }
    let mut c = 0;
    while c < TILE_CHANNELS {
        assert!(seen[c] == 1);
        c += 1;
    }
};

/// The three-number code a token is heard as (0 = silence): a corner of a cube, so every
/// token is equally different from every other. Actions use the same codes
/// by their index (rest = zero).
pub fn word(token: u8) -> [f32; 3] {
    if token == 0 || token > 8 {
        return [0.0; 3];
    }
    let k = token - 1;
    let bit = |b: u8| if k & (1 << b) != 0 { 1.0 } else { -1.0 };
    [bit(0), bit(1), bit(2)]
}

// Self and feedback values.
pub const SELF_GRAIN: usize = 0;
pub const SELF_FRUIT: usize = 1;
pub const SELF_HEALTH: usize = 2;
pub const SELF_AGE: usize = 3;
pub const SELF_INV_GRAIN: usize = 4;
pub const SELF_INV_FRUIT: usize = 5;
pub const SELF_INV_ORE: usize = 6;
pub const SELF_GRAIN_SKILL: usize = 7;
pub const SELF_FRUIT_SKILL: usize = 8;
pub const SELF_LAST_OK: usize = 9;
pub const SELF_GIFT: usize = 10;
pub const SELF_GIFT_DX: usize = 11;
pub const SELF_GIFT_DY: usize = 12;
pub const SELF_ATTACKED: usize = 13;
pub const SELF_ATTACK_DX: usize = 14;
pub const SELF_ATTACK_DY: usize = 15;
pub const SELF_D_GRAIN: usize = 16;
pub const SELF_D_FRUIT: usize = 17;
pub const SELF_D_HEALTH: usize = 18;
pub const SELF_SEASON_SIN: usize = 19;
pub const SELF_SEASON_COS: usize = 20;
pub const SELF_PLENTY: usize = 21;
/// Still a dependent child: cannot gather, must be fed.
pub const SELF_DEPENDENT: usize = 22;
/// The nearest call within `engine.hear_radius`: its word (3), the direction
/// it came from (a unit vector), how near (1 = adjacent, toward 0 at the edge of
/// hearing), and the caller's kin similarity. All zero when nobody is calling.
pub const SELF_HEAR_WORD: usize = 23;
pub const SELF_HEAR_DX: usize = 26;
pub const SELF_HEAR_DY: usize = 27;
pub const SELF_HEAR_NEAR: usize = 28;
pub const SELF_HEAR_KIN: usize = 29;
/// Efference copy of this body's own sampled choice on the previous tick (all zero on birth tick):
/// action (3-number cube code), item (3-way one-hot: grain, fruit, ore), and direction (dx, dy).
pub const SELF_LAST_ACTION: usize = 30;
pub const SELF_LAST_ITEM: usize = 33;
pub const SELF_LAST_DIR_DX: usize = 36;
pub const SELF_LAST_DIR_DY: usize = 37;
/// Coarse terrain horizon (distance 3..=10, terrain only, no stock or agents):
/// 4 directions (N, E, S, W) × 4 terrain shares (plains, forest, mountain, water) = 16 floats,
/// laid out as `SELF_HORIZON + 4 * dir + terrain_idx`.
pub const SELF_HORIZON: usize = 38;
pub const HORIZON_LEN: usize = 16;
pub const SELF_BIAS: usize = 54;
pub const SELF_LEN: usize = 55;

/// Distance range (Chebyshev tiles) of the coarse terrain horizon silhouette.
pub const HORIZON_MIN_DIST: i32 = 3;
pub const HORIZON_MAX_DIST: i32 = 10;

/// Precompute the 4-direction coarse terrain horizon (`[dir * 4 + (plains, forest, mountain, water)]`)
/// for every tile on `terrain`. Static terrain only — computed once per world.
pub fn build_horizon(t: &Terrain) -> Vec<[f32; HORIZON_LEN]> {
    let w = t.width as i32;
    let h = t.height as i32;
    // Collect relative (dx, dy) offsets for each cardinal cone in [HORIZON_MIN_DIST, HORIZON_MAX_DIST].
    let mut cones: [Vec<(i32, i32)>; 4] = Default::default();
    for dy in -HORIZON_MAX_DIST..=HORIZON_MAX_DIST {
        for dx in -HORIZON_MAX_DIST..=HORIZON_MAX_DIST {
            let d = dx.abs().max(dy.abs());
            if !(HORIZON_MIN_DIST..=HORIZON_MAX_DIST).contains(&d) {
                continue;
            }
            if dy < 0 && -dy >= dx.abs() {
                cones[Dir::N as usize].push((dx, dy));
            }
            if dx > 0 && dx >= dy.abs() {
                cones[Dir::E as usize].push((dx, dy));
            }
            if dy > 0 && dy >= dx.abs() {
                cones[Dir::S as usize].push((dx, dy));
            }
            if dx < 0 && -dx >= dy.abs() {
                cones[Dir::W as usize].push((dx, dy));
            }
        }
    }
    let inv: [f32; 4] = cones.each_ref().map(|c| 1.0 / c.len().max(1) as f32);
    let mut out = vec![[0.0f32; HORIZON_LEN]; t.len()];
    for y in 0..h {
        for x in 0..w {
            let ti = t.idx(x as u32, y as u32);
            let slot = &mut out[ti];
            for dir in 0..4 {
                let mut counts = [0u32; 4];
                for &(dx, dy) in &cones[dir] {
                    let tx = x + dx;
                    let ty = y + dy;
                    let k = if tx < 0 || ty < 0 || tx >= w || ty >= h {
                        3 // out of bounds = deep water
                    } else {
                        match t.kind[t.idx(tx as u32, ty as u32)] {
                            Kind::Plains => 0,
                            Kind::Forest => 1,
                            Kind::Mountain => 2,
                            Kind::DeepWater | Kind::Shallows => 3,
                        }
                    };
                    counts[k] += 1;
                }
                let s = inv[dir];
                for k in 0..4 {
                    slot[dir * 4 + k] = counts[k] as f32 * s;
                }
            }
        }
    }
    out
}

/// The nearest call a body hears.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Heard {
    pub token: u8,
    pub caller: Slot,
    pub dx: i32,
    pub dy: i32,
    /// Chebyshev distance in tiles.
    pub dist: u32,
}

/// The nearest signalling body within hearing range (ties: scanning nearest ring first,
/// then row by row), or `None`.
pub fn hear(world: &World, slot: Slot) -> Option<Heard> {
    let r = world.config.engine.hear_radius as i32;
    if r <= 0 {
        return None;
    }
    let t = &world.terrain;
    let b = &world.bodies;
    let (x, y) = t.xy(b.pos[slot as usize] as usize);
    let (x, y) = (x as i32, y as i32);
    for d in 1..=r {
        for dy in -d..=d {
            let ring_row = dy == -d || dy == d;
            let step = if ring_row { 1 } else { 2 * d };
            let mut dx = -d;
            while dx <= d {
                let (tx, ty) = (x + dx, y + dy);
                if tx >= 0 && ty >= 0 && tx < t.width as i32 && ty < t.height as i32 {
                    let o = world.occ[t.idx(tx as u32, ty as u32)];
                    if o != World::EMPTY && o != slot && b.last_signal[o as usize] > 0 {
                        return Some(Heard {
                            token: b.last_signal[o as usize],
                            caller: o,
                            dx,
                            dy,
                            dist: d as u32,
                        });
                    }
                }
                dx += step;
            }
        }
    }
    None
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ObsLayout {
    pub radius: u32,
}

impl ObsLayout {
    pub fn side(&self) -> usize {
        (2 * self.radius + 1) as usize
    }
    pub fn tiles(&self) -> usize {
        self.side() * self.side()
    }
    pub fn new(radius: u32) -> ObsLayout {
        ObsLayout { radius }
    }
    /// Channels per tile.
    pub fn tc(&self) -> usize {
        TILE_CHANNELS
    }
    pub fn len(&self) -> usize {
        self.tiles() * self.tc() + SELF_LEN
    }
    pub fn is_empty(&self) -> bool {
        false
    }
    /// Offset of the tile at relative (dx, dy).
    pub fn tile_offset(&self, dx: i32, dy: i32) -> usize {
        let r = self.radius as i32;
        let row = (dy + r) as usize;
        let col = (dx + r) as usize;
        (row * self.side() + col) * self.tc()
    }
    pub fn self_offset(&self) -> usize {
        self.tiles() * self.tc()
    }
}

fn dir_vec(d: Option<Dir>) -> (f32, f32, f32) {
    match d {
        None => (0.0, 0.0, 0.0),
        Some(d) => {
            let (dx, dy) = d.delta();
            (1.0, dx as f32, dy as f32)
        }
    }
}

/// Write one body's observation into `out` (length `layout.len()`).
pub fn build(world: &World, slot: Slot, layout: &ObsLayout, out: &mut [f32]) {
    let t = &world.terrain;
    let b = &world.bodies;
    let cfg = &world.config;
    let i = slot as usize;
    let (x, y) = t.xy(b.pos[i] as usize);
    let r = layout.radius as i32;
    let me_kin = b.genome[i].traits.kin;
    let cap = cfg.body.inventory_capacity;
    let caches = &world.caches;
    let health_max = cfg.body.health_max;
    for dy in -r..=r {
        // Caches are sorted by tile, and a row of the patch is a run of consecutive
        // tiles: find where the row starts once, then walk along with it.
        let ty = y as i32 + dy;
        let mut next_cache = if caches.is_empty() || ty < 0 || ty >= t.height as i32 {
            caches.len()
        } else {
            let first = t.idx((x as i32 - r).max(0) as u32, ty as u32) as u32;
            caches.partition_point(|c| c.0 < first)
        };
        for dx in -r..=r {
            let o = layout.tile_offset(dx, dy);
            let ch = &mut out[o..o + layout.tc()];
            ch.fill(0.0);
            let tx = x as i32 + dx;
            if tx < 0 || ty < 0 || tx >= t.width as i32 || ty >= t.height as i32 {
                ch[CH_DEEP] = 1.0; // Outside the map reads as deep water.
                continue;
            }
            let ti = t.idx(tx as u32, ty as u32);
            let kind = t.kind[ti];
            ch[CH_DEEP] = (!kind.passable()) as u8 as f32;
            if let Some(bn) = world.bounty_at(ti) {
                ch[CH_BOUNTY] = bn.food / bn.full.max(1e-3);
            }
            ch[CH_PLAINS] = (kind == Kind::Plains) as u8 as f32;
            ch[CH_FOREST] = (kind == Kind::Forest) as u8 as f32;
            ch[CH_MOUNTAIN] = (kind == Kind::Mountain) as u8 as f32;
            ch[CH_WET] = (t.river[ti] || kind == Kind::Shallows) as u8 as f32;
            let c = world.cap[ti];
            if c > 0.0 {
                ch[CH_STOCK] = world.stock[ti] / c;
            }
            if let Some(c) = caches.get(next_cache)
                && c.0 as usize == ti
            {
                ch[CH_CACHE_GRAIN] = (c.1[0] / cap).min(1.0);
                ch[CH_CACHE_FRUIT] = (c.1[1] / cap).min(1.0);
                ch[CH_CACHE_ORE] = (c.1[2] / cap).min(1.0);
                next_cache += 1;
            }
            if cfg.world.landscape_fields {
                let f = &world.fields;
                ch[CH_SOUND] = f.sound.get(ti).copied().unwrap_or(0.0);
                ch[CH_AROMA] = f.aroma.get(ti).copied().unwrap_or(0.0);
                ch[CH_PATH] = f.paths.get(ti).copied().unwrap_or(0.0);
                ch[CH_DEATH] = f.death.get(ti).copied().unwrap_or(0.0);
                ch[CH_SHELTER] = f.shelter.get(ti).copied().unwrap_or(0.0);
                if !cfg.engine.deaf {
                    ch[CH_WORD] = f.voice[0].get(ti).copied().unwrap_or(0.0);
                    ch[CH_WORD + 1] = f.voice[1].get(ti).copied().unwrap_or(0.0);
                    ch[CH_WORD + 2] = f.voice[2].get(ti).copied().unwrap_or(0.0);
                }
            }
            let occ = world.occ[ti];
            if occ != World::EMPTY {
                let j = occ as usize;
                ch[CH_OCCUPIED] = 1.0;
                ch[CH_KIN] = kin_similarity(me_kin, b.genome[j].traits.kin);
                ch[CH_HEALTH] = b.health[j] / health_max;
                ch[CH_DEPENDENT] = world.is_dependent(occ) as u8 as f32;
                if dx != 0 || dy != 0 {
                    let (fx, fy) = b.last_dir[j].delta();
                    let dist = ((dx * dx + dy * dy) as f32).sqrt();
                    ch[CH_FACING_ME] = (fx * (-dx) + fy * (-dy)) as f32 / dist;
                }
                if !cfg.engine.deaf && b.last_signal[j] != 0 {
                    ch[CH_WORD..CH_WORD + 3].copy_from_slice(&word(b.last_signal[j]));
                }
                if cfg.engine.hide_health {
                    ch[CH_HEALTH] = 0.0;
                }
                ch[CH_ACTION..CH_ACTION + 3].copy_from_slice(&word(b.last_action[j] as u8));
                if j != i && cfg.engine.faces {
                    ch[CH_FACE..CH_FACE + 3].copy_from_slice(&face(world.seed, b.id[j]));
                }
                let ct = cfg.actions.courting_ticks.max(1) as f32;
                let court = b.courting.get(j).copied().unwrap_or(0);
                ch[CH_COURTING] = (court as f32 / ct).min(1.0);
            }
        }
    }
    let (head, _) = out.split_at_mut(layout.self_offset() + SELF_LEN);
    let s = &mut head[layout.self_offset()..];
    s.fill(0.0);
    let m = cfg.body.meter_max;
    let fb = &b.feedback[i];
    let tr = &b.genome[i].traits;
    s[SELF_GRAIN] = b.grain[i] / m;
    s[SELF_FRUIT] = b.fruit[i] / m;
    s[SELF_HEALTH] = b.health[i] / cfg.body.health_max;
    s[SELF_AGE] = ((world.tick - b.born[i]) as f32 / tr.lifespan.max(1) as f32).min(1.0);
    s[SELF_INV_GRAIN] = b.inv[i][0] / cap;
    s[SELF_INV_FRUIT] = b.inv[i][1] / cap;
    s[SELF_INV_ORE] = b.inv[i][2] / cap;
    s[SELF_GRAIN_SKILL] = tr.grain_skill;
    s[SELF_FRUIT_SKILL] = tr.fruit_skill();
    s[SELF_LAST_OK] = fb.last_ok as u8 as f32;
    let (g, gx, gy) = dir_vec(fb.gift_from);
    s[SELF_GIFT] = g;
    s[SELF_GIFT_DX] = gx;
    s[SELF_GIFT_DY] = gy;
    let (a, ax, ay) = dir_vec(fb.attacked_from);
    s[SELF_ATTACKED] = a;
    s[SELF_ATTACK_DX] = ax;
    s[SELF_ATTACK_DY] = ay;
    s[SELF_D_GRAIN] = ((b.grain[i] - fb.prev_grain) / 10.0).clamp(-1.0, 1.0);
    s[SELF_D_FRUIT] = ((b.fruit[i] - fb.prev_fruit) / 10.0).clamp(-1.0, 1.0);
    s[SELF_D_HEALTH] = ((b.health[i] - fb.prev_health) / 25.0).clamp(-1.0, 1.0);
    let phase = calendar::year_phase(world.tick, &cfg.calendar) * std::f32::consts::TAU;
    s[SELF_SEASON_SIN] = phase.sin();
    s[SELF_SEASON_COS] = phase.cos();
    s[SELF_PLENTY] = world.plenty.level;
    s[SELF_DEPENDENT] = world.is_dependent(slot) as u8 as f32;
    let s = &mut out[layout.self_offset()..layout.self_offset() + SELF_LEN];
    if !cfg.engine.deaf
        && let Some(h) = hear(world, slot)
    {
        s[SELF_HEAR_WORD..SELF_HEAR_WORD + 3].copy_from_slice(&word(h.token));
        let n = ((h.dx * h.dx + h.dy * h.dy) as f32).sqrt().max(1.0);
        s[SELF_HEAR_DX] = h.dx as f32 / n;
        s[SELF_HEAR_DY] = h.dy as f32 / n;
        let r = cfg.engine.hear_radius.max(1) as f32;
        s[SELF_HEAR_NEAR] = 1.0 - (h.dist as f32 - 1.0) / r;
        s[SELF_HEAR_KIN] = kin_similarity(me_kin, b.genome[h.caller as usize].traits.kin);
    }
    // Efference copy of own sampled choice (zero on birth tick).
    if world.tick > b.born[i] {
        s[SELF_LAST_ACTION..SELF_LAST_ACTION + 3].copy_from_slice(&word(b.last_action[i] as u8));
        if let Some(&it) = b.last_item.get(i) {
            s[SELF_LAST_ITEM + it as usize] = 1.0;
        }
        let (ldx, ldy) = b.last_dir[i].delta();
        s[SELF_LAST_DIR_DX] = ldx as f32;
        s[SELF_LAST_DIR_DY] = ldy as f32;
    }
    // Coarse terrain horizon (precomputed on World, O(1) copy).
    let pi = b.pos[i] as usize;
    if let Some(hor) = world.horizon.get(pi) {
        s[SELF_HORIZON..SELF_HORIZON + HORIZON_LEN].copy_from_slice(hor);
    }
    s[SELF_BIAS] = 1.0;
}
