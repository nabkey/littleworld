//! Place names. Derived only from the terrain, so the server's
//! chronicle and the viewer's map labels always agree, and names cost nothing on the wire.

use std::collections::VecDeque;

use crate::StaticWorld;

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum FeatureKind {
    Sea,
    Lake,
    River,
    Forest,
    Plains,
    Mountains,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Feature {
    pub id: u32,
    pub kind: FeatureKind,
    pub name: String,
    pub tiles: u32,
    /// Centroid, in tiles.
    pub cx: f32,
    pub cy: f32,
    /// Bounding box (x0, y0, x1, y1), inclusive.
    pub bbox: (u16, u16, u16, u16),
}

#[derive(Clone, Debug)]
pub struct Places {
    pub features: Vec<Feature>,
    w: usize,
    h: usize,
    /// Feature id per tile for areal features (sea, lakes, land regions); NONE if unnamed.
    area: Vec<u32>,
    /// Nearest named river within a few tiles: (feature id, river tile x, y).
    near_river: Vec<Option<(u32, u16, u16)>>,
    /// Tiles of each named river, by feature id (empty for other features).
    river_tiles: Vec<Vec<u32>>,
}

const NONE: u32 = u32::MAX;
const DEEP: u8 = 0;
const SHALLOW: u8 = 1;
const PLAINS: u8 = 2;
const FOREST: u8 = 3;
const MOUNTAIN: u8 = 4;

/// How close to a river (in tiles) a place is described relative to it.
pub const RIVER_REACH: u32 = 3;

fn mix(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}

fn pick<'a>(t: &[&'a str], h: u64) -> &'a str {
    t[(h % t.len() as u64) as usize]
}

const ROOTS: &[&str] = &[
    "Wend", "Ash", "Thorn", "Grey", "Mar", "Fen", "Brack", "Cael", "Dun", "Eld", "Gall", "Heth",
    "Ister", "Kell", "Lorn", "Mire", "Nor", "Orr", "Pell", "Quen", "Rill", "Sedge", "Tarn", "Ure",
    "Vell", "Wyr", "Yew", "Stour", "Tamar", "Isca", "Lune", "Ouse", "Teme", "Frome", "Colne",
    "Alde", "Brue", "Dove", "Hodder", "Kennet", "Loddon", "Mole", "Nene", "Rother", "Swale",
];
const WOOD_SUFFIX: &[&str] = &["hollow", "holt", "wick", "dale", "", "ley", "combe", "shaw"];
const PLAINS_FORM: &[&str] = &[
    "the {} Fields",
    "the {} Downs",
    "the {} Reach",
    "the Fens of {}",
    "the {} Meadows",
    "the {} Levels",
];
const HILL_ADJ: &[&str] = &[
    "Ashen", "Grey", "Broken", "Iron", "High", "Cold", "Old", "Pale", "Bitter", "Red",
];
const HILL_NOUN: &[&str] = &["Teeth", "Fells", "Crags", "Spine", "Tors", "Edges"];
const SEA_ADJ: &[&str] = &["Grey", "Pale", "Quiet", "Wide", "Still", "Long"];

fn name_for(kind: FeatureKind, h: u64) -> String {
    let root = pick(ROOTS, h);
    match kind {
        FeatureKind::Sea => format!("the {} Sea", pick(SEA_ADJ, h >> 8)),
        FeatureKind::Lake => {
            if (h >> 12) & 1 == 0 {
                format!("Lake {root}")
            } else {
                format!("{root} Mere")
            }
        }
        FeatureKind::River => format!("the {root}"),
        FeatureKind::Forest => {
            let suf = pick(WOOD_SUFFIX, h >> 8);
            format!("{root}{suf} Wood")
        }
        FeatureKind::Plains => {
            let form = pick(PLAINS_FORM, h >> 8);
            // Not "the Fens of Fen": a root that echoes its form takes the next form.
            let form = if root == "Fen" && form.contains("Fens") {
                pick(PLAINS_FORM, (h >> 8) + 1)
            } else {
                form
            };
            form.replace("{}", root)
        }
        FeatureKind::Mountains => format!(
            "the {} {}",
            pick(HILL_ADJ, h >> 8),
            pick(HILL_NOUN, h >> 16)
        ),
    }
}

fn compass(dx: f32, dy: f32) -> &'static str {
    if dx.abs() >= dy.abs() {
        if dx >= 0.0 { "east" } else { "west" }
    } else if dy >= 0.0 {
        "south"
    } else {
        "north"
    }
}

impl Places {
    pub fn new(world: &StaticWorld) -> Places {
        let (w, h) = (world.width as usize, world.height as usize);
        let n = w * h;
        // A seed from the terrain itself: same world, same names.
        let mut seed = 0x6e61_6d65u64;
        for chunk in world.terrain.chunks(64) {
            let mut v = 0u64;
            for &b in chunk {
                v = v.wrapping_mul(131).wrapping_add(b as u64);
            }
            seed = mix(seed ^ v);
        }
        let kind_at = |i: usize| world.terrain[i];
        let class = |i: usize| -> u8 {
            match kind_at(i) {
                DEEP | SHALLOW => 0,
                PLAINS => 1,
                FOREST => 2,
                MOUNTAIN => 3,
                _ => 9,
            }
        };
        let mut comp = vec![NONE; n];
        let mut features: Vec<Feature> = Vec::new();
        let mut area = vec![NONE; n];
        let mut used_names: Vec<String> = Vec::new();
        let mut q = VecDeque::new();
        // Areal features by 4-connected class.
        let mut next = 0u32;
        let mut comps: Vec<(u8, Vec<usize>)> = Vec::new();
        for start in 0..n {
            if comp[start] != NONE {
                continue;
            }
            let c = class(start);
            let mut tiles = Vec::new();
            comp[start] = next;
            q.push_back(start);
            while let Some(i) = q.pop_front() {
                tiles.push(i);
                let (x, y) = (i % w, i / w);
                let nb = [
                    (x > 0).then(|| i - 1),
                    (x + 1 < w).then(|| i + 1),
                    (y > 0).then(|| i - w),
                    (y + 1 < h).then(|| i + w),
                ];
                for j in nb.into_iter().flatten() {
                    if comp[j] == NONE && class(j) == c {
                        comp[j] = next;
                        q.push_back(j);
                    }
                }
            }
            comps.push((c, tiles));
            next += 1;
        }
        let add = |kind: FeatureKind,
                   tiles: &[usize],
                   features: &mut Vec<Feature>,
                   used: &mut Vec<String>|
         -> u32 {
            let id = features.len() as u32;
            let min_tile = *tiles.iter().min().unwrap_or(&0) as u64;
            let hsh = mix(seed ^ mix(min_tile ^ ((kind as u64) << 40)));
            let mut name = name_for(kind, hsh);
            let (mut sx, mut sy) = (0f64, 0f64);
            let (mut x0, mut y0, mut x1, mut y1) = (u16::MAX, u16::MAX, 0u16, 0u16);
            for &i in tiles {
                let (x, y) = ((i % w) as u16, (i / w) as u16);
                sx += x as f64 + 0.5;
                sy += y as f64 + 0.5;
                x0 = x0.min(x);
                y0 = y0.min(y);
                x1 = x1.max(x);
                y1 = y1.max(y);
            }
            let cx = (sx / tiles.len() as f64) as f32;
            let cy = (sy / tiles.len() as f64) as f32;
            if used.contains(&name) {
                let dir = match compass(cx - w as f32 / 2.0, cy - h as f32 / 2.0) {
                    "east" => "Eastern",
                    "west" => "Western",
                    "north" => "Northern",
                    _ => "Southern",
                };
                name = match name.strip_prefix("the ") {
                    Some(rest) => format!("the {dir} {rest}"),
                    None => format!("{dir} {name}"),
                };
            }
            used.push(name.clone());
            features.push(Feature {
                id,
                kind,
                name,
                tiles: tiles.len() as u32,
                cx,
                cy,
                bbox: (x0, y0, x1, y1),
            });
            id
        };
        for (c, tiles) in &comps {
            let touches_edge = tiles.iter().any(|&i| {
                let (x, y) = (i % w, i / w);
                x == 0 || y == 0 || x == w - 1 || y == h - 1
            });
            let kind = match c {
                0 if touches_edge => Some(FeatureKind::Sea),
                0 if tiles.len() >= 6 => Some(FeatureKind::Lake),
                1 if tiles.len() >= 60 => Some(FeatureKind::Plains),
                2 if tiles.len() >= 60 => Some(FeatureKind::Forest),
                3 if tiles.len() >= 25 => Some(FeatureKind::Mountains),
                _ => None,
            };
            if let Some(k) = kind {
                let id = add(k, tiles, &mut features, &mut used_names);
                for &i in tiles {
                    area[i] = id;
                }
            }
        }
        // Rivers: 8-connected river tiles.
        let mut river_tile_lists: Vec<(u32, Vec<u32>)> = Vec::new();
        let mut rseen = vec![false; n];
        let mut river_id = vec![NONE; n];
        for start in 0..n {
            if rseen[start] || !world.is_river(start) {
                continue;
            }
            let mut tiles = Vec::new();
            rseen[start] = true;
            q.push_back(start);
            while let Some(i) = q.pop_front() {
                tiles.push(i);
                let (x, y) = ((i % w) as i64, (i / w) as i64);
                for dy in -1..=1 {
                    for dx in -1..=1 {
                        let (nx, ny) = (x + dx, y + dy);
                        if nx < 0 || ny < 0 || nx >= w as i64 || ny >= h as i64 {
                            continue;
                        }
                        let j = ny as usize * w + nx as usize;
                        if !rseen[j] && world.is_river(j) {
                            rseen[j] = true;
                            q.push_back(j);
                        }
                    }
                }
            }
            if tiles.len() >= 8 {
                let id = add(FeatureKind::River, &tiles, &mut features, &mut used_names);
                for &i in &tiles {
                    river_id[i] = id;
                }
                river_tile_lists.push((id, tiles.iter().map(|&i| i as u32).collect::<Vec<u32>>()));
            }
        }
        // Nearest named river within reach (multi-source BFS, 4-connected).
        let mut near_river: Vec<Option<(u32, u16, u16)>> = vec![None; n];
        let mut dist = vec![u32::MAX; n];
        for i in 0..n {
            if river_id[i] != NONE {
                near_river[i] = Some((river_id[i], (i % w) as u16, (i / w) as u16));
                dist[i] = 0;
                q.push_back(i);
            }
        }
        while let Some(i) = q.pop_front() {
            if dist[i] >= RIVER_REACH {
                continue;
            }
            let (x, y) = (i % w, i / w);
            let nb = [
                (x > 0).then(|| i - 1),
                (x + 1 < w).then(|| i + 1),
                (y > 0).then(|| i - w),
                (y + 1 < h).then(|| i + w),
            ];
            for j in nb.into_iter().flatten() {
                if dist[j] == u32::MAX {
                    dist[j] = dist[i] + 1;
                    near_river[j] = near_river[i];
                    q.push_back(j);
                }
            }
        }
        let mut river_tiles = vec![Vec::new(); features.len()];
        for (id, t) in river_tile_lists {
            river_tiles[id as usize] = t;
        }
        Places {
            features,
            w,
            h,
            area,
            near_river,
            river_tiles,
        }
    }

    /// A smooth course for each named river, as a polyline in tile coordinates (tile
    /// centres), ordered from one end to the other. For curved labels.
    pub fn river_courses(&self) -> Vec<(u32, Vec<(f32, f32)>)> {
        let mut out = Vec::new();
        for (id, tiles) in self.river_tiles.iter().enumerate() {
            if tiles.len() < 8 {
                continue;
            }
            let pts: Vec<(f32, f32)> = tiles
                .iter()
                .map(|&i| {
                    (
                        (i as usize % self.w) as f32 + 0.5,
                        (i as usize / self.w) as f32 + 0.5,
                    )
                })
                .collect();
            // Order along the principal axis.
            let n = pts.len() as f32;
            let (mx, my) = pts
                .iter()
                .fold((0.0, 0.0), |a, p| (a.0 + p.0 / n, a.1 + p.1 / n));
            let (mut sxx, mut sxy, mut syy) = (0.0f32, 0.0f32, 0.0f32);
            for p in &pts {
                let (dx, dy) = (p.0 - mx, p.1 - my);
                sxx += dx * dx;
                sxy += dx * dy;
                syy += dy * dy;
            }
            let angle = 0.5 * (2.0 * sxy).atan2(sxx - syy);
            let (ax, ay) = (angle.cos(), angle.sin());
            let mut sorted = pts;
            sorted.sort_by(|a, b| {
                ((a.0 - mx) * ax + (a.1 - my) * ay).total_cmp(&((b.0 - mx) * ax + (b.1 - my) * ay))
            });
            // Smooth with a moving average and thin out.
            let k = 4usize;
            let smooth: Vec<(f32, f32)> = (0..sorted.len())
                .step_by(3)
                .map(|i| {
                    let lo = i.saturating_sub(k);
                    let hi = (i + k + 1).min(sorted.len());
                    let m = (hi - lo) as f32;
                    sorted[lo..hi]
                        .iter()
                        .fold((0.0, 0.0), |a, p| (a.0 + p.0 / m, a.1 + p.1 / m))
                })
                .collect();
            out.push((id as u32, smooth));
        }
        out
    }

    pub fn feature(&self, id: u32) -> Option<&Feature> {
        self.features.get(id as usize)
    }

    /// The areal feature a tile lies in (sea, lake, or named land region).
    pub fn area_at(&self, x: u16, y: u16) -> Option<&Feature> {
        let i = y as usize * self.w + x as usize;
        self.area
            .get(i)
            .filter(|&&a| a != NONE)
            .and_then(|&a| self.feature(a))
    }

    /// Where a tile is, in words: "on the Wend", "north of the Wend", "in Greyhollow Wood".
    pub fn describe(&self, x: u16, y: u16) -> String {
        let i = y as usize * self.w + x as usize;
        if i >= self.w * self.h {
            return "beyond the map".into();
        }
        if let Some((rid, rx, ry)) = self.near_river[i]
            && let Some(r) = self.feature(rid)
        {
            if (rx, ry) == (x, y) {
                return format!("on {}", r.name);
            }
            let dir = compass(x as f32 - rx as f32, y as f32 - ry as f32);
            return format!("{dir} of {}", r.name);
        }
        if let Some(f) = self.area_at(x, y) {
            return match f.kind {
                FeatureKind::Sea => format!("at sea in {}", f.name),
                FeatureKind::Lake => format!("on {}", f.name),
                FeatureKind::Forest | FeatureKind::Mountains => format!("in {}", f.name),
                FeatureKind::Plains => format!("on {}", f.name),
                FeatureKind::River => format!("on {}", f.name),
            };
        }
        // Small unnamed patches: relative to the nearest named land region.
        let best = self
            .features
            .iter()
            .filter(|f| {
                matches!(
                    f.kind,
                    FeatureKind::Forest | FeatureKind::Plains | FeatureKind::Mountains
                )
            })
            .min_by(|a, b| {
                let da = (a.cx - x as f32).powi(2) + (a.cy - y as f32).powi(2);
                let db = (b.cx - x as f32).powi(2) + (b.cy - y as f32).powi(2);
                da.total_cmp(&db)
            });
        match best {
            Some(f) => format!(
                "{} of {}",
                compass(x as f32 - f.cx, y as f32 - f.cy),
                f.name
            ),
            None => "in the wilds".into(),
        }
    }

    /// The name of the region a point is in or nearest to (for people names).
    pub fn region_name(&self, x: u16, y: u16) -> String {
        if let Some(f) = self.area_at(x, y)
            && !matches!(f.kind, FeatureKind::Sea | FeatureKind::Lake)
        {
            return f.name.clone();
        }
        self.features
            .iter()
            .filter(|f| {
                matches!(
                    f.kind,
                    FeatureKind::Forest | FeatureKind::Plains | FeatureKind::Mountains
                )
            })
            .min_by(|a, b| {
                let da = (a.cx - x as f32).powi(2) + (a.cy - y as f32).powi(2);
                let db = (b.cx - x as f32).powi(2) + (b.cy - y as f32).powi(2);
                da.total_cmp(&db)
            })
            .map(|f| f.name.clone())
            .unwrap_or_else(|| "the wilds".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A small island: plains west, forest east, mountains north, a river running south.
    fn world() -> StaticWorld {
        let (w, h) = (40usize, 40usize);
        let mut terrain = vec![DEEP; w * h];
        let mut river = vec![0u8; (w * h).div_ceil(8)];
        for y in 4..36 {
            for x in 4..36 {
                terrain[y * w + x] = if y < 12 {
                    MOUNTAIN
                } else if x < 20 {
                    PLAINS
                } else {
                    FOREST
                };
            }
        }
        for y in 12..36 {
            let i = y * w + 20;
            river[i / 8] |= 1 << (i % 8);
        }
        StaticWorld {
            width: w as u16,
            height: h as u16,
            terrain,
            river,
            caves: vec![0; (w * h).div_ceil(8)],
            caps: [10.0, 10.0, 5.0],
            elevation: vec![128; w * h],
        }
    }

    #[test]
    fn same_world_same_names() {
        let a = Places::new(&world());
        let b = Places::new(&world());
        assert_eq!(a.features, b.features);
        assert!(a.features.len() >= 4);
    }

    #[test]
    fn names_fit_their_kind() {
        let p = Places::new(&world());
        for f in &p.features {
            match f.kind {
                FeatureKind::River => assert!(f.name.starts_with("the "), "{}", f.name),
                FeatureKind::Forest => assert!(f.name.ends_with("Wood"), "{}", f.name),
                FeatureKind::Sea => assert!(f.name.ends_with("Sea"), "{}", f.name),
                _ => {}
            }
        }
    }

    #[test]
    fn north_of_the_river() {
        let p = Places::new(&world());
        let river = p
            .features
            .iter()
            .find(|f| f.kind == FeatureKind::River)
            .unwrap();
        // Two tiles from the river's northern end, on the north side... use the west bank:
        // the river runs north–south at x = 20, so (18, 30) is two tiles west of it.
        assert_eq!(p.describe(18, 30), format!("west of {}", river.name));
        assert_eq!(p.describe(20, 30), format!("on {}", river.name));
        let wood = p
            .features
            .iter()
            .find(|f| f.kind == FeatureKind::Forest)
            .unwrap();
        assert_eq!(p.describe(30, 30), format!("in {}", wood.name));
    }

    #[test]
    fn print_names() {
        let p = Places::new(&world());
        for f in &p.features {
            eprintln!("{:?}: {}", f.kind, f.name);
        }
    }
}
