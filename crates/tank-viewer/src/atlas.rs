//! Pure geometry and rasters for the atlas overlays: territory textures, route curves and label placement.

use tank_proto::observe::Overlay;

use crate::color::{self, Rgb};

/// The wash colour for a people: its lineage hue, lighter and softer, like watercolour.
pub fn wash(hue: f32) -> Rgb {
    color::oklch(0.72, 0.13, hue)
}

/// Tile-resolution rasters for the territory wash.
/// `color`: RGB = the owner's wash colour, A = coverage (0–255).
/// `aux`: R = border with another people, G = strength, B = highlighted, A = unused.
pub struct TerritoryTex {
    pub w: u32,
    pub h: u32,
    pub color: Vec<u8>,
    pub aux: Vec<u8>,
}

pub fn territory(
    o: &Overlay,
    map_w: u32,
    map_h: u32,
    hue_of: &dyn Fn(u64) -> f32,
    highlight: &[u64],
) -> TerritoryTex {
    let (cols, rows, cell) = (o.cols as i32, o.rows as i32, o.cell.max(1) as f32);
    let owner = |cx: i32, cy: i32| -> u16 {
        if cx < 0 || cy < 0 || cx >= cols || cy >= rows {
            0
        } else {
            o.owner[(cy * cols + cx) as usize]
        }
    };
    // Coverage per cell: share of the 3×3 neighbourhood with the same owner, scaled by strength.
    let mut cover = vec![0f32; (cols * rows) as usize];
    for cy in 0..rows {
        for cx in 0..cols {
            let k = owner(cx, cy);
            if k == 0 {
                continue;
            }
            let mut same = 0;
            for dy in -1..=1 {
                for dx in -1..=1 {
                    if owner(cx + dx, cy + dy) == k {
                        same += 1;
                    }
                }
            }
            let s = o.strength[(cy * cols + cx) as usize] as f32 / 255.0;
            cover[(cy * cols + cx) as usize] = same as f32 / 9.0 * (0.55 + 0.45 * s);
        }
    }
    let colours: Vec<Rgb> = o.peoples.iter().map(|&p| wash(hue_of(p))).collect();
    let (mw, mh) = (map_w as i32, map_h as i32);
    // Each tile takes the owner with the most bilinear weight among its four nearest
    // cells, and that owner's coverage: edges fade smoothly instead of stepping by cell.
    let mut tile_owner = vec![0u16; (map_w * map_h) as usize];
    let mut tile_cover = vec![0f32; (map_w * map_h) as usize];
    for ty in 0..mh {
        for tx in 0..mw {
            let (fx, fy) = (
                (tx as f32 + 0.5) / cell - 0.5,
                (ty as f32 + 0.5) / cell - 0.5,
            );
            let (x0, y0) = (fx.floor() as i32, fy.floor() as i32);
            let (ax, ay) = (fx - x0 as f32, fy - y0 as f32);
            let mut acc: [(u16, f32, f32); 4] = [(0, 0.0, 0.0); 4];
            for (dx, dy, wgt) in [
                (0, 0, (1.0 - ax) * (1.0 - ay)),
                (1, 0, ax * (1.0 - ay)),
                (0, 1, (1.0 - ax) * ay),
                (1, 1, ax * ay),
            ] {
                let k = owner(x0 + dx, y0 + dy);
                if k == 0 {
                    continue;
                }
                let c = cover[((y0 + dy) * cols + (x0 + dx)) as usize];
                if let Some(e) = acc.iter_mut().find(|e| e.0 == k || e.0 == 0) {
                    e.0 = k;
                    e.1 += wgt;
                    e.2 += wgt * c;
                }
            }
            let best = acc
                .iter()
                .filter(|e| e.0 != 0)
                .max_by(|a, b| a.1.total_cmp(&b.1).then(b.0.cmp(&a.0)));
            if let Some(&(k, _, v)) = best {
                let i = (ty * mw + tx) as usize;
                tile_owner[i] = k;
                tile_cover[i] = v;
            }
        }
    }
    let mut color_px = vec![0u8; (map_w * map_h * 4) as usize];
    let mut aux = vec![0u8; (map_w * map_h * 4) as usize];
    for ty in 0..mh {
        for tx in 0..mw {
            let t = (ty * mw + tx) as usize;
            let k = tile_owner[t];
            if k == 0 {
                continue;
            }
            let i = t * 4;
            let col = colours[(k - 1) as usize];
            color_px[i] = (col[0] * 255.0) as u8;
            color_px[i + 1] = (col[1] * 255.0) as u8;
            color_px[i + 2] = (col[2] * 255.0) as u8;
            color_px[i + 3] = (tile_cover[t].clamp(0.0, 1.0) * 255.0) as u8;
            // Border: a neighbouring tile that belongs to another people.
            let border = [(1, 0), (-1, 0), (0, 1), (0, -1)].iter().any(|&(dx, dy)| {
                let (nx, ny) = (tx + dx, ty + dy);
                nx >= 0 && ny >= 0 && nx < mw && ny < mh && {
                    let n = tile_owner[(ny * mw + nx) as usize];
                    n != 0 && n != k
                }
            });
            let (cx, cy) = (
                ((tx as f32 / cell) as i32).min(cols - 1),
                ((ty as f32 / cell) as i32).min(rows - 1),
            );
            aux[i] = if border { 255 } else { 0 };
            aux[i + 1] = o.strength[(cy * cols + cx) as usize];
            aux[i + 2] = if highlight.contains(&o.peoples[(k - 1) as usize]) {
                255
            } else {
                0
            };
        }
    }
    TerritoryTex {
        w: map_w,
        h: map_h,
        color: color_px,
        aux,
    }
}

/// A route between two territories: a quadratic Bézier bowed to one side, so parallel
/// routes don't overlap.
#[derive(Clone, Copy, Debug)]
pub struct Curve {
    pub a: (f32, f32),
    pub c: (f32, f32),
    pub b: (f32, f32),
}

impl Curve {
    pub fn new(a: (f32, f32), b: (f32, f32), seed: u64) -> Curve {
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let len = (dx * dx + dy * dy).sqrt().max(1e-3);
        let (nx, ny) = (-dy / len, dx / len);
        let sign = if seed.is_multiple_of(2) { 1.0 } else { -1.0 };
        let bow = 0.18 * len * sign * (0.7 + 0.6 * ((seed >> 1) % 7) as f32 / 6.0);
        let mid = ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
        Curve {
            a,
            c: (mid.0 + nx * bow, mid.1 + ny * bow),
            b,
        }
    }

    pub fn at(&self, t: f32) -> (f32, f32) {
        let u = 1.0 - t;
        (
            u * u * self.a.0 + 2.0 * u * t * self.c.0 + t * t * self.b.0,
            u * u * self.a.1 + 2.0 * u * t * self.c.1 + t * t * self.b.1,
        )
    }

    /// Points along the curve, for drawing it as segments.
    pub fn points(&self, n: usize) -> Vec<(f32, f32)> {
        (0..=n).map(|k| self.at(k as f32 / n as f32)).collect()
    }
}

/// Short names for the living peoples, for the map and diagrams: "the Marrow-folk of
/// Heth Wood IV" is "Marrow-folk". Where two living peoples would read the same, each
/// keeps its numeral ("Marrow-folk IV"), and if that still clashes, its full name.
pub fn short_names(peoples: &[(u64, &str)]) -> Vec<(u64, String)> {
    let short = |full: &str| {
        let n = full.trim_start_matches("the ");
        n.split(" of ").next().unwrap_or(n).to_string()
    };
    let numbered = |full: &str| {
        let last = full.rsplit(' ').next().unwrap_or("");
        let roman = !last.is_empty() && last.chars().all(|c| "IVXLCDM".contains(c));
        if roman {
            format!("{} {last}", short(full))
        } else {
            short(full)
        }
    };
    let clashes = |id: u64, f: &dyn Fn(&str) -> String, mine: &str| {
        peoples
            .iter()
            .any(|&(other, full)| other != id && f(full) == mine)
    };
    peoples
        .iter()
        .map(|&(id, full)| {
            let s = short(full);
            if !clashes(id, &short, &s) {
                return (id, s);
            }
            let n = numbered(full);
            if !clashes(id, &numbered, &n) {
                return (id, n);
            }
            (id, full.trim_start_matches("the ").to_string())
        })
        .collect()
}

/// A label candidate in screen space.
#[derive(Clone, Debug)]
pub struct LabelBox {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub priority: f32,
}

pub fn text_width(text: &str, size: f32, small_caps: bool) -> f32 {
    text.chars().count() as f32 * size * if small_caps { 0.66 } else { 0.5 }
}

/// Greedy placement: highest priority first; a label is shown if it overlaps nothing
/// already shown. Returns which labels are visible.
pub fn place(labels: &[LabelBox]) -> Vec<bool> {
    let mut order: Vec<usize> = (0..labels.len()).collect();
    order.sort_by(|&a, &b| {
        labels[b]
            .priority
            .total_cmp(&labels[a].priority)
            .then(a.cmp(&b))
    });
    let mut shown = vec![false; labels.len()];
    let mut taken: Vec<&LabelBox> = Vec::new();
    for i in order {
        let l = &labels[i];
        let overlaps = taken.iter().any(|t| {
            (l.x - t.x).abs() * 2.0 < (l.w + t.w) + 6.0
                && (l.y - t.y).abs() * 2.0 < (l.h + t.h) + 2.0
        });
        if !overlaps {
            shown[i] = true;
            taken.push(l);
        }
    }
    shown
}

#[cfg(test)]
mod tests {
    use super::*;

    fn overlay() -> Overlay {
        // 4×4 cells of 4 tiles: people 1 owns the left half, people 2 the right half.
        let owner: Vec<u16> = (0..16).map(|i| if i % 4 < 2 { 1 } else { 2 }).collect();
        Overlay {
            tick: 0,
            cell: 4,
            cols: 4,
            rows: 4,
            owner,
            strength: vec![255; 16],
            peoples: vec![10, 20],
            routes: vec![],
            violence: vec![],
            stores: vec![],
            bounties: vec![],
        }
    }

    #[test]
    fn territory_has_coverage_and_an_inked_border() {
        let t = territory(&overlay(), 16, 16, &|p| p as f32 * 0.1, &[20]);
        let at = |x: u32, y: u32| ((y * 16 + x) * 4) as usize;
        assert!(t.color[at(2, 8) + 3] > 100, "inside the west people");
        assert_eq!(t.aux[at(7, 8)], 255, "border between the two");
        assert_eq!(t.aux[at(2, 8)], 0, "no border deep inside");
        assert_eq!(t.aux[at(12, 8) + 2], 255, "east people highlighted");
        assert_eq!(t.aux[at(2, 8) + 2], 0);
    }

    #[test]
    fn clashing_short_names_keep_their_places() {
        let n = short_names(&[
            (1, "the Lark-folk of Hoddershaw Wood II"),
            (2, "the Lark-folk of the Fens of Orr"),
            (3, "the Reed-folk of the Ash Downs"),
        ]);
        assert_eq!(n[0].1, "Lark-folk II");
        assert_eq!(n[1].1, "Lark-folk");
        assert_eq!(n[2].1, "Reed-folk");
        let m = short_names(&[
            (1, "the Lark-folk of Hoddershaw Wood"),
            (2, "the Lark-folk of the Fens of Orr"),
        ]);
        assert_eq!(
            m[0].1, "Lark-folk of Hoddershaw Wood",
            "no numerals: full names"
        );
    }

    #[test]
    fn labels_dont_collide() {
        let a = LabelBox {
            x: 100.0,
            y: 100.0,
            w: 80.0,
            h: 16.0,
            priority: 2.0,
        };
        let b = LabelBox {
            x: 120.0,
            y: 104.0,
            w: 80.0,
            h: 16.0,
            priority: 1.0,
        };
        let c = LabelBox {
            x: 400.0,
            y: 100.0,
            w: 80.0,
            h: 16.0,
            priority: 0.5,
        };
        assert_eq!(place(&[a, b, c]), vec![true, false, true]);
    }

    #[test]
    fn curves_bow_and_reach_both_ends() {
        let k = Curve::new((0.0, 0.0), (100.0, 0.0), 2);
        assert_eq!(k.at(0.0), (0.0, 0.0));
        assert_eq!(k.at(1.0), (100.0, 0.0));
        assert!(k.at(0.5).1.abs() > 5.0, "bowed");
        let other = Curve::new((0.0, 0.0), (100.0, 0.0), 3);
        assert!(
            k.at(0.5).1.signum() != other.at(0.5).1.signum(),
            "neighbouring routes bow apart"
        );
    }
}
