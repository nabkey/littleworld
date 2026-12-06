//! The painted base map.
//!
//! Baked once per connection on the CPU into two RGBA images:
//! - **land**: terrain tints with hillshade and pigment variation; alpha marks how much
//!   the season grade applies (land 1, water ~0.25).
//! - **ink**: coastlines, rivers, sea contours, forest stipple and mountain hatching,
//!   with straight alpha. Ink is never season-graded.

use crate::color::{self, Rgb};
use tank_proto::StaticWorld;

pub struct Painted {
    pub scale: u32,
    pub width: u32,
    pub height: u32,
    pub land: Vec<u8>,
    pub ink: Vec<u8>,
}

/// Riverness level that counts as water (after blurring a 1-tile line peaks near 0.4).
const RIVER_T: f32 = 0.3;

/// Landness further than this from 0.5 never carries coast ink. Landness is a 0/1 grid
/// blurred twice with a [1,2,1]/4 kernel, so neighbouring values differ by at most 0.5 and
/// its bilinear gradient is at most 0.5·√2 ≈ 0.71 per tile. A pixel with |l − 0.5| ≥ 0.3
/// is therefore at least 0.42 tiles from the coastline, beyond the widest coast stroke
/// (0.7 px at the smallest scale of 2 px per tile = 0.35 tiles), where the stroke is
/// exactly zero. Skipping it there changes no pixel and saves the gradient samples.
const COAST_BAND: f32 = 0.3;

const DEEP: u8 = 0;
const SHALLOW: u8 = 1;
const PLAINS: u8 = 2;
const FOREST: u8 = 3;
const MOUNTAIN: u8 = 4;

/// Pixels per tile for a map, keeping the texture within 2048 px.
pub fn scale_for(w: u16, h: u16) -> u32 {
    (2048 / w.max(h) as u32).clamp(2, 8)
}

struct Grid {
    w: i32,
    h: i32,
    v: Vec<f32>,
}

impl Grid {
    fn new(w: i32, h: i32, f: impl Fn(i32, i32) -> f32) -> Grid {
        let mut v = Vec::with_capacity((w * h) as usize);
        for y in 0..h {
            for x in 0..w {
                v.push(f(x, y));
            }
        }
        Grid { w, h, v }
    }

    fn at(&self, x: i32, y: i32) -> f32 {
        self.v[(y.clamp(0, self.h - 1) * self.w + x.clamp(0, self.w - 1)) as usize]
    }

    /// Bilinear sample with tile centres at integer + 0.5.
    fn sample(&self, u: f32, v: f32) -> f32 {
        let x = u - 0.5;
        let y = v - 0.5;
        let x0 = x.floor();
        let y0 = y.floor();
        let fx = x - x0;
        let fy = y - y0;
        let (x0, y0) = (x0 as i32, y0 as i32);
        let a = self.at(x0, y0) + (self.at(x0 + 1, y0) - self.at(x0, y0)) * fx;
        let b = self.at(x0, y0 + 1) + (self.at(x0 + 1, y0 + 1) - self.at(x0, y0 + 1)) * fx;
        a + (b - a) * fy
    }

    fn blur(&self) -> Grid {
        Grid::new(self.w, self.h, |x, y| {
            let mut s = 0.0;
            for dy in -1..=1 {
                for dx in -1..=1 {
                    let wgt = if dx == 0 && dy == 0 {
                        4.0
                    } else if dx == 0 || dy == 0 {
                        2.0
                    } else {
                        1.0
                    };
                    s += self.at(x + dx, y + dy) * wgt;
                }
            }
            s / 16.0
        })
    }
}

fn hash(x: i32, y: i32, s: u32) -> u32 {
    let mut h = (x as u32).wrapping_mul(0x8da6_b343)
        ^ (y as u32).wrapping_mul(0xd816_3841)
        ^ s.wrapping_mul(0xcb1a_b31f);
    h ^= h >> 13;
    h = h.wrapping_mul(0x5bd1_e995);
    h ^ (h >> 15)
}

fn hashf(x: i32, y: i32, s: u32) -> f32 {
    (hash(x, y, s) & 0xffff) as f32 / 65535.0
}

#[cfg(test)]
fn vnoise(x: f32, y: f32, s: u32) -> f32 {
    let (x0, y0) = (x.floor(), y.floor());
    let (fx, fy) = (x - x0, y - y0);
    let (ux, uy) = (fx * fx * (3.0 - 2.0 * fx), fy * fy * (3.0 - 2.0 * fy));
    let (xi, yi) = (x0 as i32, y0 as i32);
    let a = hashf(xi, yi, s);
    let b = hashf(xi + 1, yi, s);
    let c = hashf(xi, yi + 1, s);
    let d = hashf(xi + 1, yi + 1, s);
    let ab = a + (b - a) * ux;
    let cd = c + (d - c) * ux;
    ab + (cd - ab) * uy
}

#[cfg(test)]
fn fbm(x: f32, y: f32, s: u32) -> f32 {
    0.65 * vnoise(x, y, s) + 0.35 * vnoise(x * 2.1, y * 2.1, s + 7)
}

/// `vnoise` that remembers the lattice corners of the last cell it was asked about.
/// Neighbouring pixels nearly always fall in the same cell, so this skips most of the
/// hashing; the arithmetic is the same, so the results are bit-identical.
#[derive(Clone, Copy)]
struct Lattice {
    s: u32,
    cell: (i32, i32),
    corners: [f32; 4],
}

impl Lattice {
    fn new(s: u32) -> Lattice {
        let mut l = Lattice {
            s,
            cell: (0, 0),
            corners: [0.0; 4],
        };
        l.fill(0, 0);
        l
    }

    fn fill(&mut self, xi: i32, yi: i32) {
        let s = self.s;
        self.cell = (xi, yi);
        self.corners = [
            hashf(xi, yi, s),
            hashf(xi + 1, yi, s),
            hashf(xi, yi + 1, s),
            hashf(xi + 1, yi + 1, s),
        ];
    }

    fn vnoise(&mut self, x: f32, y: f32) -> f32 {
        let (x0, y0) = (x.floor(), y.floor());
        let (fx, fy) = (x - x0, y - y0);
        let (ux, uy) = (fx * fx * (3.0 - 2.0 * fx), fy * fy * (3.0 - 2.0 * fy));
        let (xi, yi) = (x0 as i32, y0 as i32);
        if self.cell != (xi, yi) {
            self.fill(xi, yi);
        }
        let [a, b, c, d] = self.corners;
        let ab = a + (b - a) * ux;
        let cd = c + (d - c) * ux;
        ab + (cd - ab) * uy
    }
}

/// `fbm` with a remembered lattice for each octave (see `Lattice`).
struct Fbm(Lattice, Lattice);

impl Fbm {
    fn new(s: u32) -> Fbm {
        Fbm(Lattice::new(s), Lattice::new(s + 7))
    }

    fn at(&mut self, x: f32, y: f32) -> f32 {
        0.65 * self.0.vnoise(x, y) + 0.35 * self.1.vnoise(x * 2.1, y * 2.1)
    }
}

fn smoothstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn seg_dist(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let (dx, dy) = (bx - ax, by - ay);
    let t = (((px - ax) * dx + (py - ay) * dy) / (dx * dx + dy * dy).max(1e-6)).clamp(0.0, 1.0);
    let (qx, qy) = (ax + dx * t - px, ay + dy * t - py);
    (qx * qx + qy * qy).sqrt()
}

/// Chamfer distance (in tiles) from every tile to the nearest tile where `src` holds.
fn distance(w: i32, h: i32, src: impl Fn(i32, i32) -> bool) -> Grid {
    let mut d = Grid::new(w, h, |x, y| if src(x, y) { 0.0 } else { 1e6 });
    let (a, b) = (1.0f32, std::f32::consts::SQRT_2);
    for y in 0..h {
        for x in 0..w {
            let i = (y * w + x) as usize;
            let mut v = d.v[i];
            for (dx, dy, c) in [(-1, 0, a), (0, -1, a), (-1, -1, b), (1, -1, b)] {
                let (nx, ny) = (x + dx, y + dy);
                if nx >= 0 && ny >= 0 && nx < w {
                    v = v.min(d.v[(ny * w + nx) as usize] + c);
                }
            }
            d.v[i] = v;
        }
    }
    for y in (0..h).rev() {
        for x in (0..w).rev() {
            let i = (y * w + x) as usize;
            let mut v = d.v[i];
            for (dx, dy, c) in [(1, 0, a), (0, 1, a), (1, 1, b), (-1, 1, b)] {
                let (nx, ny) = (x + dx, y + dy);
                if nx < w && ny < h && nx >= 0 {
                    v = v.min(d.v[(ny * w + nx) as usize] + c);
                }
            }
            d.v[i] = v;
        }
    }
    d
}

pub fn paint(world: &StaticWorld) -> Painted {
    let (w, h) = (world.width as i32, world.height as i32);
    let s = scale_for(world.width, world.height);
    let kind = |x: i32, y: i32| -> u8 {
        if x < 0 || y < 0 || x >= w || y >= h {
            DEEP
        } else {
            world.terrain[(y * w + x) as usize]
        }
    };
    let river = |x: i32, y: i32| -> bool {
        x >= 0 && y >= 0 && x < w && y < h && world.is_river((y * w + x) as usize)
    };
    let is_land = |k: u8| k >= PLAINS;

    let landness = Grid::new(w, h, |x, y| is_land(kind(x, y)) as u8 as f32)
        .blur()
        .blur();
    let riverness = Grid::new(w, h, |x, y| river(x, y) as u8 as f32).blur();
    let elev = Grid::new(w, h, |x, y| {
        world.elevation[(y * w + x) as usize] as f32 / 255.0
    })
    .blur();
    let to_land = distance(w, h, |x, y| is_land(kind(x, y)));
    let tint = |k: u8| -> Rgb {
        match k {
            PLAINS => color::PLAINS,
            FOREST => color::FOREST,
            MOUNTAIN => color::MOUNTAIN,
            SHALLOW => color::mix(color::WATER, color::PAPER, 0.35),
            _ => color::WATER,
        }
    };
    let tr = Grid::new(w, h, |x, y| tint(kind(x, y))[0]);
    let tg = Grid::new(w, h, |x, y| tint(kind(x, y))[1]);
    let tb = Grid::new(w, h, |x, y| tint(kind(x, y))[2]);

    let pw = (w as u32) * s;
    let ph = (h as u32) * s;
    let mut land = vec![0u8; (pw * ph * 4) as usize];
    let mut ink = vec![0u8; (pw * ph * 4) as usize];
    let forest_dot = color::hex(0x5D6B47);
    let px_tile = 1.0 / s as f32;

    let (mut warp_u, mut warp_v, mut pigment) = (Fbm::new(11), Fbm::new(12), Fbm::new(21));
    let (mut river_u, mut river_v, mut coast_w) = (Fbm::new(31), Fbm::new(32), Fbm::new(41));

    for py in 0..ph {
        for px in 0..pw {
            let u = (px as f32 + 0.5) * px_tile;
            let v = (py as f32 + 0.5) * px_tile;
            // Domain warp so boundaries wander like wet paint.
            let wu = u + (warp_u.at(u * 0.35, v * 0.35) - 0.5) * 1.1;
            let wv = v + (warp_v.at(u * 0.35 + 31.7, v * 0.35 - 12.3) - 0.5) * 1.1;
            let l = landness.sample(wu, wv);
            let on_land = l > 0.5;
            let pig = pigment.at(u * 0.09, v * 0.09);
            let mut c: Rgb;
            let mut grade;
            if on_land {
                c = [tr.sample(wu, wv), tg.sample(wu, wv), tb.sample(wu, wv)];
                // Hillshade from elevation, light from the north-west.
                let ex = elev.sample(u + 0.6, v) - elev.sample(u - 0.6, v);
                let ey = elev.sample(u, v + 0.6) - elev.sample(u, v - 0.6);
                let shade = (-(ex * -0.7 + ey * -0.7) * 4.0).clamp(-0.18, 0.12);
                let k = 1.0 + shade + (pig - 0.5) * 0.07;
                c = [c[0] * k, c[1] * k, c[2] * k];
                grade = 1.0;
            } else {
                let d = to_land.sample(u, v);
                let deep = smoothstep(1.0, 14.0, d);
                c = color::mix(
                    color::mix(color::WATER, color::PAPER, 0.25),
                    color::hex(0xC9D7D3),
                    deep,
                );
                let k = 1.0 + (pig - 0.5) * 0.04;
                c = [c[0] * k, c[1] * k, c[2] * k];
                grade = 0.25;
            }
            // Rivers: a water fill on land. (Only ever read on land, so not sampled at sea.)
            let r = if on_land {
                riverness.sample(
                    u + (river_u.at(u * 0.6, v * 0.6) - 0.5) * 0.7,
                    v + (river_v.at(u * 0.6 + 5.0, v * 0.6) - 0.5) * 0.7,
                )
            } else {
                0.0
            };
            if on_land && r > RIVER_T {
                c = color::mix(color::WATER, color::PAPER, 0.15);
                grade = 0.25;
            }
            // A whisper of paper everywhere.
            c = color::mix(c, color::PAPER, 0.12);

            // ---- ink ----
            let mut ia = 0.0f32;
            let mut ic = color::INK;
            // Coast: distance to the 0.5 level of landness. Far from the 0.5 level the line
            // is exactly zero, so skip the gradient there (see COAST_BAND).
            if (l - 0.5).abs() < COAST_BAND {
                let hstep = 0.25;
                let gx = (landness.sample(wu + hstep, wv) - landness.sample(wu - hstep, wv))
                    / (2.0 * hstep);
                let gy = (landness.sample(wu, wv + hstep) - landness.sample(wu, wv - hstep))
                    / (2.0 * hstep);
                let g = (gx * gx + gy * gy).sqrt().max(1e-3);
                let dist = (l - 0.5).abs() / g;
                let weight = (0.06 + 0.05 * coast_w.at(u * 0.2, v * 0.2)).max(0.7 * px_tile);
                ia = ia.max(1.0 - smoothstep(weight * 0.4, weight, dist));
            }
            if !on_land {
                // Sea contours, fading offshore.
                let d = to_land.sample(wu, wv);
                for (k, a) in [(1.6f32, 0.35f32), (3.4, 0.25), (6.5, 0.16), (11.0, 0.1)] {
                    let line = 1.0 - smoothstep(0.03, 0.07, (d - k).abs());
                    if line > 0.0 {
                        ia = ia.max(line * a);
                        ic = color::INK_SOFT;
                    }
                }
            }
            // River banks.
            if on_land && (r - RIVER_T).abs() < 0.05 {
                let a = 0.7 * (1.0 - (r - RIVER_T).abs() / 0.05);
                if a > ia {
                    ia = a;
                    ic = color::INK_SOFT;
                }
            }
            if on_land && r < RIVER_T - 0.05 {
                let tx = u.floor() as i32;
                let ty = v.floor() as i32;
                let k = kind(tx, ty);
                // Forest stipple on a jittered grid.
                if k == FOREST || kind(tx + 1, ty) == FOREST || kind(tx - 1, ty) == FOREST {
                    let cs = 0.55;
                    let (cx, cy) = ((u / cs).floor() as i32, (v / cs).floor() as i32);
                    for oy in -1..=1 {
                        for ox in -1..=1 {
                            let (gx, gy) = (cx + ox, cy + oy);
                            let jx = (gx as f32 + hashf(gx, gy, 51)) * cs;
                            let jy = (gy as f32 + hashf(gx, gy, 52)) * cs;
                            if kind(jx as i32, jy as i32) != FOREST || river(jx as i32, jy as i32) {
                                continue;
                            }
                            let rad = 0.07 + 0.05 * hashf(gx, gy, 53);
                            let d = ((u - jx).powi(2) + (v - jy).powi(2)).sqrt();
                            let a = (1.0 - smoothstep(rad * 0.7, rad, d)) * 0.7;
                            if a > ia {
                                ia = a;
                                ic = forest_dot;
                            }
                        }
                    }
                }
                // Mountain peaks with hatching.
                if k == MOUNTAIN
                    || kind(tx + 1, ty) == MOUNTAIN
                    || kind(tx, ty + 1) == MOUNTAIN
                    || kind(tx - 1, ty) == MOUNTAIN
                {
                    let cs = 2.1;
                    let (cx, cy) = ((u / cs).floor() as i32, (v / cs).floor() as i32);
                    for oy in -1..=1 {
                        for ox in -1..=1 {
                            let (gx, gy) = (cx + ox, cy + oy);
                            let jx = (gx as f32 + 0.2 + 0.6 * hashf(gx, gy, 61)) * cs;
                            let jy = (gy as f32 + 0.2 + 0.6 * hashf(gx, gy, 62)) * cs;
                            if kind(jx as i32, jy as i32) != MOUNTAIN {
                                continue;
                            }
                            let sz = 0.85 + 0.4 * hashf(gx, gy, 63);
                            let ax = jx - 0.45 * sz;
                            let bx = jx + 0.45 * sz;
                            let by = jy + 0.3 * sz;
                            let tx2 = jx + (hashf(gx, gy, 64) - 0.5) * 0.2;
                            let ty2 = jy - 0.38 * sz;
                            let lw = (0.04f32).max(0.6 * px_tile);
                            let mut d = seg_dist(u, v, ax, by, tx2, ty2)
                                .min(seg_dist(u, v, tx2, ty2, bx, by));
                            // Hatching on the shaded (east) flank.
                            for t in [0.3f32, 0.5, 0.7] {
                                let hx = tx2 + (bx - tx2) * t;
                                let hy = ty2 + (by - ty2) * t;
                                d = d.min(
                                    seg_dist(u, v, hx, hy, hx - 0.14 * sz, hy + 0.16 * sz) + 0.008,
                                );
                            }
                            let a = (1.0 - smoothstep(lw * 0.5, lw, d)) * 0.85;
                            if a > ia {
                                ia = a;
                                ic = color::INK;
                            }
                        }
                    }
                    // Natural caves: dark recessed cavern arch with a warm stone rim.
                    let (tx, ty) = (u.floor() as i32, v.floor() as i32);
                    if tx >= 0
                        && ty >= 0
                        && tx < w
                        && ty < h
                        && world.is_cave((ty * w + tx) as usize)
                    {
                        let lx = u - (tx as f32 + 0.5);
                        let ly = v - (ty as f32 + 0.54);
                        // Semicircular arch (top) + flat base (bottom):
                        let r = (lx * lx + (ly.min(0.0)) * (ly.min(0.0))).sqrt();
                        let in_mouth = r < 0.28 && ly < 0.16 && ly > -0.30;
                        let on_rim = !in_mouth && r < 0.38 && ly < 0.20 && ly > -0.38;
                        if in_mouth {
                            ic = [0.11, 0.09, 0.08];
                            ia = 0.94;
                        } else if on_rim && ia < 0.75 {
                            ic = [0.68, 0.52, 0.32];
                            ia = 0.75;
                        }
                    }
                }
            }
            let i = ((py * pw + px) * 4) as usize;
            land[i] = (c[0].clamp(0.0, 1.0) * 255.0) as u8;
            land[i + 1] = (c[1].clamp(0.0, 1.0) * 255.0) as u8;
            land[i + 2] = (c[2].clamp(0.0, 1.0) * 255.0) as u8;
            land[i + 3] = (grade * 255.0) as u8;
            ink[i] = (ic[0] * 255.0) as u8;
            ink[i + 1] = (ic[1] * 255.0) as u8;
            ink[i + 2] = (ic[2] * 255.0) as u8;
            ink[i + 3] = (ia.clamp(0.0, 1.0) * 255.0) as u8;
        }
    }
    Painted {
        scale: s,
        width: pw,
        height: ph,
        land,
        ink,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn island() -> StaticWorld {
        let (w, h) = (32u16, 32u16);
        let mut terrain = vec![DEEP; 32 * 32];
        for y in 6..26 {
            for x in 6..26 {
                terrain[y * 32 + x] = if x < 16 {
                    PLAINS
                } else if y < 12 {
                    MOUNTAIN
                } else {
                    FOREST
                };
            }
        }
        StaticWorld {
            width: w,
            height: h,
            terrain,
            river: vec![0; 32 * 32 / 8],
            caves: vec![0; 32 * 32 / 8],
            caps: [10.0, 10.0, 5.0],
            elevation: vec![128; 32 * 32],
        }
    }

    #[test]
    fn remembered_lattice_matches_plain_noise() {
        // Bit-identical, in pixel order and in a scattered order that changes cell often.
        let mut f = Fbm::new(11);
        for i in 0..20_000 {
            let (x, y) = ((i % 400) as f32 * 0.0437, (i / 400) as f32 * 0.0437 - 3.0);
            assert_eq!(f.at(x, y).to_bits(), fbm(x, y, 11).to_bits());
            let (x, y) = (hashf(i, 1, 5) * 90.0 - 20.0, hashf(i, 2, 5) * 90.0 - 20.0);
            assert_eq!(f.at(x, y).to_bits(), fbm(x, y, 11).to_bits());
        }
    }

    #[test]
    fn landness_slope_is_bounded_for_the_coast_shortcut() {
        // COAST_BAND relies on neighbouring landness values differing by at most 0.5.
        for seed in 0..8u32 {
            let (w, h) = (40, 30);
            let landness = Grid::new(w, h, |x, y| (hash(x, y, seed) & 1) as f32)
                .blur()
                .blur();
            for y in 0..h {
                for x in 0..w {
                    let v = landness.at(x, y);
                    assert!((landness.at(x + 1, y) - v).abs() <= 0.5);
                    assert!((landness.at(x, y + 1) - v).abs() <= 0.5);
                }
            }
        }
        // Widest stroke at the coarsest scale, over the steepest possible slope.
        let widest = 0.7 * 0.5f32;
        assert!(COAST_BAND / (0.5 * 2f32.sqrt()) > widest);
    }

    #[test]
    fn paints_land_water_and_ink() {
        let p = paint(&island());
        assert_eq!(p.land.len(), (p.width * p.height * 4) as usize);
        let s = p.scale;
        let at = |tx: u32, ty: u32| (((ty * s + s / 2) * p.width + tx * s + s / 2) * 4) as usize;
        // Sea is graded lightly, land fully.
        assert!(p.land[at(1, 1) + 3] < 100);
        assert!(p.land[at(10, 15) + 3] > 200);
        // There is coast ink somewhere along the island's edge, and none far out at sea.
        let coast_ink = (0..p.width).any(|x| {
            let i = ((p.height / 2 * p.width + x) * 4) as usize;
            p.ink[i + 3] > 200
        });
        assert!(coast_ink);
        assert_eq!(p.ink[at(0, 0) + 3], 0);
    }
}
