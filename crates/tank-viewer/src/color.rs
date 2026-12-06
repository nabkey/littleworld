//! The atlas palette and lineage hues.

pub type Rgb = [f32; 3];

pub const fn hex(v: u32) -> Rgb {
    [
        ((v >> 16) & 0xff) as f32 / 255.0,
        ((v >> 8) & 0xff) as f32 / 255.0,
        (v & 0xff) as f32 / 255.0,
    ]
}

pub const PAPER: Rgb = hex(0xF2EAD8);
pub const PAPER_SHADE: Rgb = hex(0xE4D7BC);
pub const INK: Rgb = hex(0x2E2A24);
pub const INK_SOFT: Rgb = hex(0x6B6253);
pub const WATER: Rgb = hex(0xD8E3DF);
pub const PLAINS: Rgb = hex(0xE8DBAE);
pub const FOREST: Rgb = hex(0xB5C39C);
pub const MOUNTAIN: Rgb = hex(0xCEC2AC);
pub const GRAIN: Rgb = hex(0xC2922B);
pub const FRUIT: Rgb = hex(0x8A3B4E);
pub const ORE: Rgb = hex(0x4F6378);
pub const BLOOD: Rgb = hex(0xA2412F);

/// Lineage hue lightness and chroma (OKLCH).
pub const HUE_L: f32 = 0.60;
pub const HUE_C: f32 = 0.11;

fn linear_to_srgb(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    if x <= 0.003_130_8 {
        12.92 * x
    } else {
        1.055 * x.powf(1.0 / 2.4) - 0.055
    }
}

/// OKLCH → gamma-encoded sRGB, clamped into gamut.
pub fn oklch(l: f32, c: f32, h: f32) -> Rgb {
    let (a, b) = (c * h.cos(), c * h.sin());
    let l_ = l + 0.396_337_78 * a + 0.215_803_76 * b;
    let m_ = l - 0.105_561_346 * a - 0.063_854_17 * b;
    let s_ = l - 0.089_484_18 * a - 1.291_485_5 * b;
    let (l3, m3, s3) = (l_ * l_ * l_, m_ * m_ * m_, s_ * s_ * s_);
    let r = 4.076_741_7 * l3 - 3.307_711_6 * m3 + 0.230_969_94 * s3;
    let g = -1.268_438 * l3 + 2.609_757_4 * m3 - 0.341_319_38 * s3;
    let bl = -0.004_196_086_3 * l3 - 0.703_418_6 * m3 + 1.707_614_7 * s3;
    [linear_to_srgb(r), linear_to_srgb(g), linear_to_srgb(bl)]
}

/// The lineage colour for a kin-marker angle (radians).
pub fn lineage(angle: f32) -> Rgb {
    oklch(HUE_L, HUE_C, angle)
}

pub fn kin_angle(kin: [i8; 2]) -> f32 {
    (kin[1] as f32).atan2(kin[0] as f32)
}

pub fn css(c: Rgb) -> String {
    format!(
        "#{:02x}{:02x}{:02x}",
        (c[0] * 255.0).round() as u8,
        (c[1] * 255.0).round() as u8,
        (c[2] * 255.0).round() as u8
    )
}

pub fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

pub fn item_color(item: tank_proto::WireItem) -> Rgb {
    match item {
        tank_proto::WireItem::Grain => GRAIN,
        tank_proto::WireItem::Fruit => FRUIT,
        tank_proto::WireItem::Ore => ORE,
    }
}

/// Relative luminance (for contrast checks).
fn luminance(c: Rgb) -> f32 {
    let lin = |x: f32| {
        if x <= 0.04045 {
            x / 12.92
        } else {
            ((x + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * lin(c[0]) + 0.7152 * lin(c[1]) + 0.0722 * lin(c[2])
}

pub fn contrast(a: Rgb, b: Rgb) -> f32 {
    let (la, lb) = (luminance(a), luminance(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hues_are_in_gamut_and_distinct() {
        let a = lineage(0.0);
        let b = lineage(std::f32::consts::PI);
        for c in [a, b] {
            assert!(c.iter().all(|v| (0.0..=1.0).contains(v)));
        }
        assert!((a[0] - b[0]).abs() + (a[2] - b[2]).abs() > 0.2);
    }

    #[test]
    fn outlined_hues_read_on_paper() {
        // Figures are outlined in ink; the ink must contrast strongly with paper,
        // and every hue must still contrast with its own outline.
        assert!(contrast(INK, PAPER) > 10.0);
        for k in 0..36 {
            let h = lineage(k as f32 * std::f32::consts::TAU / 36.0);
            assert!(contrast(h, INK) >= 3.0, "hue {k}: {}", contrast(h, INK));
        }
    }
}
