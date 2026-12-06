//! Debug PNG rendering. Deliberately plain; the atlas is the viewer's job.

use std::io::BufWriter;
use std::path::Path;

use tank_sim::World;
use tank_sim::terrain::Kind;

type Rgb = [u8; 3];

fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    let t = t.clamp(0.0, 1.0);
    [
        (a[0] as f32 + (b[0] as f32 - a[0] as f32) * t) as u8,
        (a[1] as f32 + (b[1] as f32 - a[1] as f32) * t) as u8,
        (a[2] as f32 + (b[2] as f32 - a[2] as f32) * t) as u8,
    ]
}

/// Hue (radians) to a bright debug colour.
pub fn hue_rgb(angle: f32) -> Rgb {
    let h = (angle.rem_euclid(std::f32::consts::TAU)) / std::f32::consts::TAU * 6.0;
    let (s, v) = (0.85, 1.0);
    let c = v * s;
    let x = c * (1.0 - ((h % 2.0) - 1.0).abs());
    let (r, g, b) = match h as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = v - c;
    [
        ((r + m) * 255.0) as u8,
        ((g + m) * 255.0) as u8,
        ((b + m) * 255.0) as u8,
    ]
}

pub struct Image {
    pub w: u32,
    pub h: u32,
    pub px: Vec<u8>,
}

impl Image {
    fn new(w: u32, h: u32) -> Image {
        Image {
            w,
            h,
            px: vec![0; (w * h * 3) as usize],
        }
    }

    fn set(&mut self, x: u32, y: u32, c: Rgb) {
        if x < self.w && y < self.h {
            let i = ((y * self.w + x) * 3) as usize;
            self.px[i..i + 3].copy_from_slice(&c);
        }
    }

    fn rect(&mut self, x: u32, y: u32, w: u32, h: u32, c: Rgb) {
        for yy in y..y + h {
            for xx in x..x + w {
                self.set(xx, yy, c);
            }
        }
    }

    /// Lay images out in a grid with a 4-px gutter.
    pub fn grid(imgs: &[Image], cols: u32) -> Image {
        let cols = cols.max(1);
        let cw = imgs.iter().map(|i| i.w).max().unwrap_or(1);
        let ch = imgs.iter().map(|i| i.h).max().unwrap_or(1);
        let rows = (imgs.len() as u32).div_ceil(cols);
        let g = 4;
        let mut out = Image::new(cols * (cw + g) + g, rows * (ch + g) + g);
        out.px.fill(30);
        for (k, im) in imgs.iter().enumerate() {
            let ox = g + (k as u32 % cols) * (cw + g);
            let oy = g + (k as u32 / cols) * (ch + g);
            for y in 0..im.h {
                for x in 0..im.w {
                    let i = ((y * im.w + x) * 3) as usize;
                    out.set(ox + x, oy + y, [im.px[i], im.px[i + 1], im.px[i + 2]]);
                }
            }
        }
        out
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        let f = std::fs::File::create(path)?;
        let mut enc = png::Encoder::new(BufWriter::new(f), self.w, self.h);
        enc.set_color(png::ColorType::Rgb);
        enc.set_depth(png::BitDepth::Eight);
        let mut wr = enc.write_header().map_err(std::io::Error::other)?;
        wr.write_image_data(&self.px)
            .map_err(std::io::Error::other)?;
        Ok(())
    }

    /// Draw text with the built-in 3x5 font, with a dark shadow for legibility.
    pub fn text(&mut self, x: u32, y: u32, s: &str, scale: u32, c: Rgb) {
        self.text_raw(x + scale, y + scale, s, scale, [0, 0, 0]);
        self.text_raw(x, y, s, scale, c);
    }

    fn text_raw(&mut self, x: u32, y: u32, s: &str, scale: u32, c: Rgb) {
        let mut cx = x;
        for ch in s.chars() {
            let g = glyph(ch.to_ascii_uppercase());
            for (row, bits) in g.iter().enumerate() {
                for col in 0..3 {
                    if bits & (0b100 >> col) != 0 {
                        self.rect(cx + col * scale, y + row as u32 * scale, scale, scale, c);
                    }
                }
            }
            cx += 4 * scale;
        }
    }
}

/// 3x5 bitmap glyphs, one row per entry, MSB = leftmost column.
fn glyph(c: char) -> [u8; 5] {
    match c {
        '0' => [7, 5, 5, 5, 7],
        '1' => [2, 6, 2, 2, 7],
        '2' => [7, 1, 7, 4, 7],
        '3' => [7, 1, 3, 1, 7],
        '4' => [5, 5, 7, 1, 1],
        '5' => [7, 4, 7, 1, 7],
        '6' => [7, 4, 7, 5, 7],
        '7' => [7, 1, 1, 2, 2],
        '8' => [7, 5, 7, 5, 7],
        '9' => [7, 5, 7, 1, 7],
        'A' => [2, 5, 7, 5, 5],
        'B' => [6, 5, 6, 5, 6],
        'C' => [3, 4, 4, 4, 3],
        'D' => [6, 5, 5, 5, 6],
        'E' => [7, 4, 6, 4, 7],
        'F' => [7, 4, 6, 4, 4],
        'G' => [3, 4, 5, 5, 3],
        'H' => [5, 5, 7, 5, 5],
        'I' => [7, 2, 2, 2, 7],
        'J' => [1, 1, 1, 5, 2],
        'K' => [5, 5, 6, 5, 5],
        'L' => [4, 4, 4, 4, 7],
        'M' => [5, 7, 7, 5, 5],
        'N' => [6, 5, 5, 5, 5],
        'O' => [2, 5, 5, 5, 2],
        'P' => [6, 5, 6, 4, 4],
        'Q' => [2, 5, 5, 6, 3],
        'R' => [6, 5, 6, 5, 5],
        'S' => [3, 4, 2, 1, 6],
        'T' => [7, 2, 2, 2, 2],
        'U' => [5, 5, 5, 5, 7],
        'V' => [5, 5, 5, 5, 2],
        'W' => [5, 5, 7, 7, 5],
        'X' => [5, 5, 2, 5, 5],
        'Y' => [5, 5, 2, 2, 2],
        'Z' => [7, 1, 2, 4, 7],
        '·' | '.' => [0, 0, 0, 0, 2],
        ':' => [0, 2, 0, 2, 0],
        '-' => [0, 0, 7, 0, 0],
        '/' => [1, 1, 2, 4, 4],
        _ => [0, 0, 0, 0, 0],
    }
}

const DEEP: Rgb = [24, 46, 77];
const SHALLOW: Rgb = [62, 110, 145];
const RIVER: Rgb = [78, 150, 210];
const PLAINS_BARE: Rgb = [150, 130, 95];
const PLAINS_FULL: Rgb = [232, 205, 120];
const FOREST_BARE: Rgb = [70, 85, 60];
const FOREST_FULL: Rgb = [40, 120, 60];
const MOUNT_BARE: Rgb = [110, 105, 100];
const MOUNT_FULL: Rgb = [170, 175, 190];
const CACHE: Rgb = [20, 15, 10];

/// Render the world. Each tile is `scale`×`scale` pixels.
pub fn render(world: &World, scale: u32) -> Image {
    let t = &world.terrain;
    let mut img = Image::new(t.width * scale, t.height * scale);
    for y in 0..t.height {
        for x in 0..t.width {
            let i = t.idx(x, y);
            let frac = if world.cap[i] > 0.0 {
                world.stock[i] / world.cap[i]
            } else {
                0.0
            };
            let shade = 0.85 + 0.3 * (t.elevation[i] - 0.5);
            let mut c = match t.kind[i] {
                Kind::DeepWater => DEEP,
                Kind::Shallows => SHALLOW,
                _ if t.river[i] => RIVER,
                Kind::Plains => mix(PLAINS_BARE, PLAINS_FULL, frac),
                Kind::Forest => mix(FOREST_BARE, FOREST_FULL, frac),
                Kind::Mountain => mix(MOUNT_BARE, MOUNT_FULL, frac),
            };
            if t.kind[i].is_land() {
                c = [
                    (c[0] as f32 * shade).min(255.0) as u8,
                    (c[1] as f32 * shade).min(255.0) as u8,
                    (c[2] as f32 * shade).min(255.0) as u8,
                ];
            }
            img.rect(x * scale, y * scale, scale, scale, c);
        }
    }
    for (tile, _) in &world.caches {
        let (x, y) = t.xy(*tile as usize);
        let s = (scale / 2).max(1);
        img.rect(
            x * scale + (scale - s) / 2,
            y * scale + (scale - s) / 2,
            s,
            s,
            CACHE,
        );
    }
    let b = &world.bodies;
    for s in b.living() {
        let i = s as usize;
        let (x, y) = t.xy(b.pos[i] as usize);
        let c = hue_rgb(b.genome[i].traits.kin_angle());
        let d = scale.saturating_sub(1).max(1);
        img.rect(x * scale, y * scale, d, d, c);
    }
    let label = format!("{}  POP {}", world.date(), world.population());
    let ts = (scale.max(2) / 2 + 1).min(3);
    img.text(4 * ts, 4 * ts, &label, ts, [255, 255, 255]);
    img
}
