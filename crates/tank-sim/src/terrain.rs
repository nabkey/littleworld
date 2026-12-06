//! Seeded terrain generation.

use serde::{Deserialize, Serialize};
use std::collections::VecDeque;

use crate::config::WorldConfig;
use crate::rng::{Purpose, Rng, mix};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[repr(u8)]
pub enum Kind {
    DeepWater = 0,
    Shallows = 1,
    Plains = 2,
    Forest = 3,
    Mountain = 4,
}

impl Kind {
    pub fn passable(self) -> bool {
        self != Kind::DeepWater
    }
    pub fn is_land(self) -> bool {
        matches!(self, Kind::Plains | Kind::Forest | Kind::Mountain)
    }
    pub fn is_water(self) -> bool {
        matches!(self, Kind::DeepWater | Kind::Shallows)
    }
}

/// The resource a tile holds, determined by terrain.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[repr(u8)]
pub enum Resource {
    Grain = 0,
    Fruit = 1,
    Ore = 2,
}

impl Resource {
    pub const ALL: [Resource; 3] = [Resource::Grain, Resource::Fruit, Resource::Ore];
    pub fn index(self) -> usize {
        self as usize
    }
    pub fn name(self) -> &'static str {
        match self {
            Resource::Grain => "grain",
            Resource::Fruit => "fruit",
            Resource::Ore => "ore",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Terrain {
    pub width: u32,
    pub height: u32,
    pub kind: Vec<Kind>,
    pub river: Vec<bool>,
    /// Natural caves on mountain tiles (high shelter from cold).
    #[serde(default)]
    pub cave: Vec<bool>,
    /// Normalised elevation in [0, 1], for hillshade in viewers.
    pub elevation: Vec<f32>,
    /// Regrowth multiplier per tile (river boost).
    pub growth_boost: Vec<f32>,
    /// The seed attempt that produced this map.
    pub gen_seed: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct GenError {
    pub constraint: String,
    pub attempts: u32,
}

impl std::fmt::Display for GenError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "terrain generation failed after {} attempts: unmet constraint {}",
            self.attempts, self.constraint
        )
    }
}

impl std::error::Error for GenError {}

impl Terrain {
    #[inline]
    pub fn idx(&self, x: u32, y: u32) -> usize {
        (y * self.width + x) as usize
    }

    #[inline]
    pub fn xy(&self, i: usize) -> (u32, u32) {
        (i as u32 % self.width, i as u32 / self.width)
    }

    pub fn len(&self) -> usize {
        self.kind.len()
    }

    pub fn is_empty(&self) -> bool {
        self.kind.is_empty()
    }

    #[inline]
    pub fn is_cave(&self, i: usize) -> bool {
        self.cave.get(i).copied().unwrap_or(false)
    }

    /// The resource a tile can hold, if any. Rivers, shallows and deep water hold none.
    pub fn resource(&self, i: usize) -> Option<Resource> {
        if self.river[i] {
            return None;
        }
        match self.kind[i] {
            Kind::Plains => Some(Resource::Grain),
            Kind::Forest => Some(Resource::Fruit),
            Kind::Mountain => Some(Resource::Ore),
            _ => None,
        }
    }

    pub fn land_shares(&self) -> (f32, f32, f32) {
        let mut p = 0usize;
        let mut f = 0usize;
        let mut m = 0usize;
        for k in &self.kind {
            match k {
                Kind::Plains => p += 1,
                Kind::Forest => f += 1,
                Kind::Mountain => m += 1,
                _ => {}
            }
        }
        let land = (p + f + m).max(1) as f32;
        (p as f32 / land, f as f32 / land, m as f32 / land)
    }

    /// Build a terrain from explicit kinds (used by tests and probe arenas).
    pub fn from_kinds(width: u32, height: u32, kind: Vec<Kind>, river: Vec<bool>) -> Terrain {
        assert_eq!(kind.len(), (width * height) as usize);
        let n = kind.len();
        let mut t = Terrain {
            width,
            height,
            kind,
            river,
            cave: vec![false; n],
            elevation: vec![0.5; n],
            growth_boost: vec![1.0; n],
            gen_seed: 0,
        };
        t.elevation = t
            .kind
            .iter()
            .map(|k| match k {
                Kind::DeepWater => 0.1,
                Kind::Shallows => 0.3,
                Kind::Mountain => 0.9,
                _ => 0.5,
            })
            .collect();
        t
    }

    pub(crate) fn compute_growth_boost(&mut self, boost: f32, radius: u32) {
        let n = self.len();
        let mut dist = vec![u32::MAX; n];
        let mut q = VecDeque::new();
        for i in 0..n {
            if self.river[i] || self.kind[i] == Kind::Shallows {
                dist[i] = 0;
                q.push_back(i);
            }
        }
        while let Some(i) = q.pop_front() {
            let d = dist[i];
            if d >= radius {
                continue;
            }
            let (x, y) = self.xy(i);
            for (nx, ny) in neighbours4(x, y, self.width, self.height) {
                let j = self.idx(nx, ny);
                if dist[j] == u32::MAX {
                    dist[j] = d + 1;
                    q.push_back(j);
                }
            }
        }
        self.growth_boost = dist
            .iter()
            .map(|&d| if d <= radius { boost } else { 1.0 })
            .collect();
    }
}

pub fn neighbours4(x: u32, y: u32, w: u32, h: u32) -> impl Iterator<Item = (u32, u32)> {
    let cand = [
        (x as i64, y as i64 - 1),
        (x as i64 + 1, y as i64),
        (x as i64, y as i64 + 1),
        (x as i64 - 1, y as i64),
    ];
    cand.into_iter().filter_map(move |(cx, cy)| {
        (cx >= 0 && cy >= 0 && cx < w as i64 && cy < h as i64).then_some((cx as u32, cy as u32))
    })
}

/// 2-D gradient noise with a seeded permutation table.
struct Noise {
    perm: [u8; 512],
}

impl Noise {
    fn new(seed: u64) -> Noise {
        let mut rng = Rng::from_seed(seed);
        let mut p: Vec<u8> = (0..=255u8).collect();
        rng.shuffle(&mut p);
        let mut perm = [0u8; 512];
        for i in 0..512 {
            perm[i] = p[i & 255];
        }
        Noise { perm }
    }

    fn grad(h: u8, x: f32, y: f32) -> f32 {
        // 8 gradient directions.
        match h & 7 {
            0 => x + y,
            1 => x - y,
            2 => -x + y,
            3 => -x - y,
            4 => x,
            5 => -x,
            6 => y,
            _ => -y,
        }
    }

    fn sample(&self, x: f32, y: f32) -> f32 {
        let xi = x.floor();
        let yi = y.floor();
        let xf = x - xi;
        let yf = y - yi;
        let xi = (xi as i64 & 255) as usize;
        let yi = (yi as i64 & 255) as usize;
        let fade = |t: f32| t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
        let u = fade(xf);
        let v = fade(yf);
        let p = &self.perm;
        let aa = p[p[xi] as usize + yi];
        let ab = p[p[xi] as usize + yi + 1];
        let ba = p[p[xi + 1] as usize + yi];
        let bb = p[p[xi + 1] as usize + yi + 1];
        let x1 = lerp(Self::grad(aa, xf, yf), Self::grad(ba, xf - 1.0, yf), u);
        let x2 = lerp(
            Self::grad(ab, xf, yf - 1.0),
            Self::grad(bb, xf - 1.0, yf - 1.0),
            u,
        );
        lerp(x1, x2, v)
    }

    fn fbm(&self, x: f32, y: f32, octaves: u32) -> f32 {
        let mut amp = 1.0;
        let mut freq = 1.0;
        let mut sum = 0.0;
        let mut norm = 0.0;
        for o in 0..octaves {
            // Offset octaves so they don't align at the origin.
            let off = o as f32 * 17.3;
            sum += amp * self.sample(x * freq + off, y * freq - off);
            norm += amp;
            amp *= 0.5;
            freq *= 2.0;
        }
        sum / norm
    }
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn quantile(values: &mut [f32], q: f32) -> f32 {
    if values.is_empty() {
        return 0.0;
    }
    let k = ((values.len() - 1) as f32 * q.clamp(0.0, 1.0)).round() as usize;
    let (_, v, _) = values.select_nth_unstable_by(k, |a, b| a.total_cmp(b));
    *v
}

/// Generate terrain, retrying with derived seeds until the land-share minimums are met.
pub fn generate(cfg: &WorldConfig, seed: u64) -> Result<Terrain, GenError> {
    let attempts = cfg.max_gen_attempts.max(1);
    let mut last = String::new();
    for attempt in 0..attempts {
        let s = if attempt == 0 {
            seed
        } else {
            mix(&[seed, attempt as u64, 0x7E44])
        };
        let t = generate_once(cfg, s);
        match check(&t, cfg) {
            Ok(()) => return Ok(t),
            Err(c) => last = c,
        }
    }
    Err(GenError {
        constraint: last,
        attempts,
    })
}

fn check(t: &Terrain, cfg: &WorldConfig) -> Result<(), String> {
    let (p, f, m) = t.land_shares();
    if p < cfg.min_plains {
        return Err(format!("min_plains ({p:.3} < {})", cfg.min_plains));
    }
    if f < cfg.min_forest {
        return Err(format!("min_forest ({f:.3} < {})", cfg.min_forest));
    }
    if m < cfg.min_mountain {
        return Err(format!("min_mountain ({m:.3} < {})", cfg.min_mountain));
    }
    Ok(())
}

fn generate_once(cfg: &WorldConfig, seed: u64) -> Terrain {
    let w = cfg.width;
    let h = cfg.height;
    let n = (w * h) as usize;
    let elev_noise = Noise::new(Rng::stream(seed, 0, Purpose::Terrain, 1).next_u64());
    let moist_noise = Noise::new(Rng::stream(seed, 0, Purpose::Terrain, 2).next_u64());

    let border = cfg.border.max(1);
    let mut elev = vec![0f32; n];
    for y in 0..h {
        for x in 0..w {
            let i = (y * w + x) as usize;
            let nx = x as f32 / cfg.elevation_scale;
            let ny = y as f32 / cfg.elevation_scale;
            let e = elev_noise.fbm(nx, ny, 5);
            // Island falloff: distance from centre in [0, 1] (square-ish).
            let dx = (x as f32 + 0.5) / w as f32 * 2.0 - 1.0;
            let dy = (y as f32 + 0.5) / h as f32 * 2.0 - 1.0;
            let d = (dx * dx + dy * dy).sqrt().max(dx.abs().max(dy.abs()));
            let mut v = e - cfg.falloff * d.powf(2.2) * 0.5;
            if x < border || y < border || x >= w - border || y >= h - border {
                v = -10.0;
            }
            elev[i] = v;
        }
    }

    let mut sorted = elev.clone();
    let sea = quantile(&mut sorted, cfg.water_share);

    let mut kind = vec![Kind::DeepWater; n];
    for i in 0..n {
        if elev[i] > sea {
            kind[i] = Kind::Plains;
        }
    }
    // Mountains: the highest share of land.
    let mut land_elev: Vec<f32> = (0..n)
        .filter(|&i| kind[i].is_land())
        .map(|i| elev[i])
        .collect();
    let peak = quantile(&mut land_elev, 1.0 - cfg.mountain_share);
    for i in 0..n {
        if kind[i].is_land() && elev[i] >= peak {
            kind[i] = Kind::Mountain;
        }
    }
    // Plains vs forest: split non-mountain land at its median moisture.
    let moist: Vec<f32> = (0..n)
        .map(|i| {
            let (x, y) = ((i as u32 % w) as f32, (i as u32 / w) as f32);
            moist_noise.fbm(x / cfg.moisture_scale, y / cfg.moisture_scale, 3)
        })
        .collect();
    let mut lowland_moist: Vec<f32> = (0..n)
        .filter(|&i| kind[i] == Kind::Plains)
        .map(|i| moist[i])
        .collect();
    let median = quantile(&mut lowland_moist, 0.5);
    for i in 0..n {
        if kind[i] == Kind::Plains && moist[i] > median {
            kind[i] = Kind::Forest;
        }
    }
    // Shallows: water touching land (8-neighbourhood).
    let mut shallow = vec![false; n];
    for y in 1..h - 1 {
        for x in 1..w - 1 {
            let i = (y * w + x) as usize;
            if kind[i] != Kind::DeepWater
                || x < border
                || y < border
                || x >= w - border
                || y >= h - border
            {
                continue;
            }
            'n: for dy in -1i32..=1 {
                for dx in -1i32..=1 {
                    let j = ((y as i32 + dy) as u32 * w + (x as i32 + dx) as u32) as usize;
                    if kind[j].is_land() {
                        shallow[i] = true;
                        break 'n;
                    }
                }
            }
        }
    }
    for i in 0..n {
        if shallow[i] {
            kind[i] = Kind::Shallows;
        }
    }

    // Normalised elevation for viewers.
    let land_min = sea;
    let max = elev.iter().cloned().fold(f32::MIN, f32::max);
    let elevation: Vec<f32> = elev
        .iter()
        .map(|&e| {
            if e <= land_min {
                // Water: 0..0.35 by depth (clamped).
                (0.35 + (e - land_min) * 0.7).clamp(0.0, 0.35)
            } else {
                0.35 + 0.65 * ((e - land_min) / (max - land_min).max(1e-6))
            }
        })
        .collect();

    let mut t = Terrain {
        width: w,
        height: h,
        kind,
        river: vec![false; n],
        cave: vec![false; n],
        elevation,
        growth_boost: vec![1.0; n],
        gen_seed: seed,
    };
    carve_rivers(&mut t, &elev, cfg, seed);
    paint_riparian_corridors(&mut t, cfg, seed);
    place_caves(&mut t, cfg, seed);
    t.compute_growth_boost(cfg.river_boost, cfg.river_boost_radius);
    t
}

/// Along rivers flowing through a single-biome expanse, flip a fraction of riverbank
/// tiles to the opposite food biome (gallery woodland in prairie, alluvial meadows in forest)
/// so rivers act as natural dual-nutrient migration corridors.
fn paint_riparian_corridors(t: &mut Terrain, cfg: &WorldConfig, seed: u64) {
    let frac = cfg.river_riparian.clamp(0.0, 1.0);
    if frac <= 0.0 {
        return;
    }
    let w = t.width;
    let h = t.height;
    let n = t.len();
    let mut near_river = vec![false; n];
    for i in 0..n {
        if !t.river[i] {
            continue;
        }
        near_river[i] = true;
        let (x, y) = t.xy(i);
        for (nx, ny) in neighbours4(x, y, w, h) {
            near_river[t.idx(nx, ny)] = true;
        }
    }
    let orig = t.kind.clone();
    let mut rng = Rng::stream(seed, 0, Purpose::Terrain, 5);
    for i in 0..n {
        if !near_river[i] {
            continue;
        }
        let k = orig[i];
        let opposite = match k {
            Kind::Plains => Kind::Forest,
            Kind::Forest => Kind::Plains,
            _ => continue,
        };
        let (x, y) = t.xy(i);
        let has_opposite = neighbours4(x, y, w, h).any(|(nx, ny)| orig[t.idx(nx, ny)] == opposite);
        if !has_opposite && rng.f32() < frac {
            t.kind[i] = opposite;
        }
    }
}

/// Mark a scattering of mountain tiles as sheltered caves, preferring mountain edges
/// next to plains or forest so people can reach them easily.
fn place_caves(t: &mut Terrain, cfg: &WorldConfig, seed: u64) {
    let density = cfg.cave_density.clamp(0.0, 1.0);
    if density <= 0.0 {
        return;
    }
    let mut foothill: Vec<usize> = Vec::new();
    let mut interior: Vec<usize> = Vec::new();
    let mut total_mtns = 0usize;
    for i in 0..t.len() {
        if t.kind[i] != Kind::Mountain || t.river[i] {
            continue;
        }
        total_mtns += 1;
        let (x, y) = t.xy(i);
        let touches_open = neighbours4(x, y, t.width, t.height).any(|(nx, ny)| {
            let nk = t.kind[t.idx(nx, ny)];
            matches!(nk, Kind::Plains | Kind::Forest)
        });
        if touches_open {
            foothill.push(i);
        } else {
            interior.push(i);
        }
    }
    if total_mtns == 0 {
        return;
    }
    let target = ((total_mtns as f32 * density).round() as usize).max(1);
    let mut rng = Rng::stream(seed, 0, Purpose::Terrain, 4);
    rng.shuffle(&mut foothill);
    rng.shuffle(&mut interior);
    let mut chosen: Vec<(i32, i32)> = Vec::new();
    let min_gap = 3i32;
    for &i in foothill.iter().chain(interior.iter()) {
        if chosen.len() >= target {
            break;
        }
        let (x, y) = t.xy(i);
        let (x, y) = (x as i32, y as i32);
        if chosen
            .iter()
            .any(|&(cx, cy)| (cx - x).abs().max((cy - y).abs()) < min_gap)
        {
            continue;
        }
        t.cave[i] = true;
        chosen.push((x, y));
    }
}

fn carve_rivers(t: &mut Terrain, elev: &[f32], cfg: &WorldConfig, seed: u64) {
    let mut rng = Rng::stream(seed, 0, Purpose::Terrain, 3);
    let mut sources: Vec<usize> = (0..t.len())
        .filter(|&i| t.kind[i] == Kind::Mountain)
        .collect();
    rng.shuffle(&mut sources);
    let min_gap = (t.width.min(t.height) / 16).max(4) as i64;
    let mut chosen: Vec<(i64, i64)> = Vec::new();
    for &s in &sources {
        if chosen.len() >= cfg.rivers as usize {
            break;
        }
        let (x, y) = t.xy(s);
        let (x, y) = (x as i64, y as i64);
        if chosen
            .iter()
            .any(|&(cx, cy)| (cx - x).abs().max((cy - y).abs()) < min_gap)
        {
            continue;
        }
        chosen.push((x, y));
        // Walk downhill to water.
        let mut cur = s;
        let mut path = Vec::new();
        let mut visited = std::collections::BTreeSet::new();
        for _ in 0..(t.width + t.height) * 2 {
            if t.kind[cur].is_water() {
                break;
            }
            path.push(cur);
            visited.insert(cur);
            let (cx, cy) = t.xy(cur);
            let next = neighbours4(cx, cy, t.width, t.height)
                .map(|(nx, ny)| t.idx(nx, ny))
                .filter(|j| !visited.contains(j))
                .min_by(|&a, &b| elev[a].total_cmp(&elev[b]).then(a.cmp(&b)));
            match next {
                Some(j) => cur = j,
                None => break,
            }
        }
        // Only keep rivers that reach the sea.
        if t.kind[cur].is_water() {
            for &i in &path {
                if t.kind[i] != Kind::Mountain {
                    t.river[i] = true;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn small() -> WorldConfig {
        WorldConfig {
            width: 128,
            height: 128,
            ..WorldConfig::default()
        }
    }

    #[test]
    fn same_seed_same_map() {
        let a = generate(&small(), 5).unwrap();
        let b = generate(&small(), 5).unwrap();
        assert_eq!(a.kind, b.kind);
        assert_eq!(a.river, b.river);
    }

    #[test]
    fn different_seeds_differ() {
        let a = generate(&small(), 5).unwrap();
        let b = generate(&small(), 6).unwrap();
        assert_ne!(a.kind, b.kind);
    }

    #[test]
    fn edges_are_deep_water() {
        let t = generate(&small(), 9).unwrap();
        for x in 0..t.width {
            assert_eq!(t.kind[t.idx(x, 0)], Kind::DeepWater);
            assert_eq!(t.kind[t.idx(x, t.height - 1)], Kind::DeepWater);
        }
        for y in 0..t.height {
            assert_eq!(t.kind[t.idx(0, y)], Kind::DeepWater);
            assert_eq!(t.kind[t.idx(t.width - 1, y)], Kind::DeepWater);
        }
    }

    #[test]
    fn land_mix_meets_minimums_across_seeds() {
        let cfg = WorldConfig::default();
        for seed in 0..20 {
            let t = generate(&cfg, seed).unwrap_or_else(|e| panic!("seed {seed}: {e}"));
            let (p, f, m) = t.land_shares();
            assert!(p >= cfg.min_plains && f >= cfg.min_forest && m >= cfg.min_mountain);
        }
    }

    #[test]
    fn resources_are_geographically_separated() {
        let t = generate(&WorldConfig::default(), 3).unwrap();
        // Multi-source BFS from forest tiles over the whole grid.
        let n = t.len();
        let mut dist = vec![u32::MAX; n];
        let mut q = VecDeque::new();
        for i in 0..n {
            if t.kind[i] == Kind::Forest {
                dist[i] = 0;
                q.push_back(i);
            }
        }
        while let Some(i) = q.pop_front() {
            let (x, y) = t.xy(i);
            for (nx, ny) in neighbours4(x, y, t.width, t.height) {
                let j = t.idx(nx, ny);
                if dist[j] == u32::MAX {
                    dist[j] = dist[i] + 1;
                    q.push_back(j);
                }
            }
        }
        let plains: Vec<u32> = (0..n)
            .filter(|&i| t.kind[i] == Kind::Plains)
            .map(|i| dist[i])
            .collect();
        let mean = plains.iter().map(|&d| d as f64).sum::<f64>() / plains.len() as f64;
        assert!(mean > 1.0, "mean plains→forest distance {mean}");
    }

    #[test]
    fn impossible_config_fails_loudly() {
        let cfg = WorldConfig {
            width: 64,
            height: 64,
            min_mountain: 0.6,
            max_gen_attempts: 3,
            ..WorldConfig::default()
        };
        let err = generate(&cfg, 1).unwrap_err();
        assert_eq!(err.attempts, 3);
        assert!(
            err.constraint.contains("min_mountain"),
            "{}",
            err.constraint
        );
    }

    #[test]
    fn rivers_exist_and_reach_the_sea() {
        let t = generate(&WorldConfig::default(), 11).unwrap();
        assert!(t.river.iter().filter(|&&r| r).count() > 50);
    }

    #[test]
    fn deep_water_is_impassable() {
        assert!(!Kind::DeepWater.passable());
        assert!(Kind::Shallows.passable());
    }
}
