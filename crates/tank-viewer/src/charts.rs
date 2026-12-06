//! A small SVG chart kit in the atlas style: ink lines on paper, years on the time axis, few ticks, a faint
//! baseline, and a readout on hover (SVG titles) for every point.

use crate::color::{self, Rgb};

pub struct Line {
    pub label: String,
    pub colour: Rgb,
    /// (year as a fraction, value)
    pub points: Vec<(f32, f32)>,
}

const W: f32 = 320.0;
const PAD_L: f32 = 34.0;
const PAD_R: f32 = 8.0;
const PAD_T: f32 = 8.0;
const PAD_B: f32 = 20.0;

pub fn fmt_value(v: f32) -> String {
    let a = v.abs();
    if a < 1e-9 {
        "0".into()
    } else if a >= 10_000.0 {
        format!("{:.0}k", v / 1000.0)
    } else if a >= 100.0 {
        format!("{v:.0}")
    } else if a >= 10.0 {
        format!("{v:.1}")
    } else {
        format!("{v:.2}")
    }
}

/// Year label for a fractional year (1-based): "12" or "12½" style kept simple: "Y12".
pub fn fmt_year(y: f32) -> String {
    format!("{}", y.floor() as i64)
}

fn nice_ticks(lo: f32, hi: f32, n: usize) -> Vec<f32> {
    if hi <= lo {
        return vec![lo];
    }
    let raw = (hi - lo) / n as f32;
    let mag = 10f32.powf(raw.log10().floor());
    let step = [1.0, 2.0, 2.5, 5.0, 10.0]
        .iter()
        .map(|m| m * mag)
        .find(|s| *s >= raw)
        .unwrap_or(raw);
    let start = (lo / step).ceil() * step;
    let mut t = Vec::new();
    let mut v = start;
    while v <= hi + step * 1e-3 && t.len() < 12 {
        t.push(v);
        v += step;
    }
    t
}

struct Frame {
    x0: f32,
    x1: f32,
    y0: f32,
    y1: f32,
    h: f32,
}

impl Frame {
    fn sx(&self, x: f32) -> f32 {
        PAD_L + (x - self.x0) / (self.x1 - self.x0).max(1e-6) * (W - PAD_L - PAD_R)
    }
    fn sy(&self, y: f32) -> f32 {
        self.h - PAD_B - (y - self.y0) / (self.y1 - self.y0).max(1e-6) * (self.h - PAD_T - PAD_B)
    }
}

fn axes(f: &Frame, unit: &str) -> String {
    let ink = color::css(color::INK_SOFT);
    let mut s = String::new();
    s.push_str(&format!(
        r#"<line x1="{PAD_L}" y1="{b}" x2="{r}" y2="{b}" stroke="{ink}" stroke-opacity="0.35" stroke-width="0.8"/>"#,
        b = f.h - PAD_B,
        r = W - PAD_R
    ));
    // Whole years only: a fraction of a year has no label of its own.
    let mut xt: Vec<f32> = nice_ticks(f.x0, f.x1, 4)
        .into_iter()
        .map(|t| t.floor())
        .collect();
    xt.dedup();
    if xt.len() < 2 {
        xt = (f.x0.ceil() as i64..=f.x1.floor() as i64)
            .map(|y| y as f32)
            .collect();
    }
    for t in xt
        .into_iter()
        .filter(|t| *t >= f.x0 - 1e-3 && *t <= f.x1 + 1e-3)
    {
        s.push_str(&format!(
            r#"<text x="{:.1}" y="{:.1}" class="tick" text-anchor="middle">{}</text>"#,
            f.sx(t),
            f.h - 5.0,
            fmt_year(t)
        ));
    }
    for t in nice_ticks(f.y0, f.y1, 2) {
        s.push_str(&format!(
            r#"<text x="{:.1}" y="{:.1}" class="tick" text-anchor="end">{}</text>"#,
            PAD_L - 4.0,
            f.sy(t) + 3.5,
            fmt_value(t)
        ));
    }
    if !unit.is_empty() {
        s.push_str(&format!(
            r#"<text x="{PAD_L}" y="{}" class="tick unit">{unit}</text>"#,
            PAD_T + 2.0
        ));
    }
    s
}

fn hover(f: &Frame, x: f32, y: f32, label: &str) -> String {
    format!(
        r#"<rect x="{:.1}" y="{PAD_T}" width="6" height="{:.1}" fill="transparent"><title>Year {} · {}{}</title></rect>"#,
        f.sx(x) - 3.0,
        f.h - PAD_T - PAD_B,
        fmt_year(x),
        fmt_value(y),
        if label.is_empty() {
            String::new()
        } else {
            format!(" ({label})")
        }
    )
}

/// A line chart; `zero` forces the y axis to include 0.
pub fn line_chart(lines: &[Line], h: f32, unit: &str, zero: bool) -> String {
    let pts = lines.iter().flat_map(|l| l.points.iter());
    let (mut x0, mut x1, mut y0, mut y1) = (f32::MAX, f32::MIN, f32::MAX, f32::MIN);
    for &(x, y) in pts {
        x0 = x0.min(x);
        x1 = x1.max(x);
        y0 = y0.min(y);
        y1 = y1.max(y);
    }
    if x0 > x1 {
        return empty(h);
    }
    if zero {
        y0 = y0.min(0.0);
    }
    if (y1 - y0).abs() < 1e-6 {
        y1 = y0 + 1.0;
    }
    let f = Frame {
        x0,
        x1: x1.max(x0 + 0.01),
        y0,
        y1: y1 + (y1 - y0) * 0.05,
        h,
    };
    let mut s = axes(&f, unit);
    for l in lines {
        let d: String = l
            .points
            .iter()
            .enumerate()
            .map(|(k, &(x, y))| {
                format!(
                    "{}{:.1},{:.1}",
                    if k == 0 { "M" } else { " L" },
                    f.sx(x),
                    f.sy(y)
                )
            })
            .collect();
        s.push_str(&format!(
            r#"<path d="{d}" fill="none" stroke="{}" stroke-width="1.4" stroke-linejoin="round"/>"#,
            color::css(l.colour)
        ));
        let step = (l.points.len() / 120).max(1);
        for &(x, y) in l.points.iter().step_by(step) {
            s.push_str(&hover(&f, x, y, &l.label));
        }
    }
    wrap(&s, h)
}

/// Stacked areas (a stream): every layer shares the same x positions.
pub fn stream_chart(layers: &[Line], h: f32) -> String {
    let Some(first) = layers.first() else {
        return empty(h);
    };
    let xs: Vec<f32> = first.points.iter().map(|p| p.0).collect();
    if xs.len() < 2 {
        return empty(h);
    }
    let n = xs.len();
    let mut tops = vec![0f32; n];
    let mut bands = Vec::new();
    for l in layers {
        let lower = tops.clone();
        for (k, t) in tops.iter_mut().enumerate() {
            *t += l.points.get(k).map(|p| p.1).unwrap_or(0.0);
        }
        bands.push((lower, tops.clone(), l));
    }
    let ymax = tops.iter().cloned().fold(1e-6, f32::max);
    let f = Frame {
        x0: xs[0],
        x1: xs[n - 1].max(xs[0] + 0.01),
        y0: 0.0,
        y1: ymax * 1.05,
        h,
    };
    let mut s = axes(&f, "");
    for (lower, upper, l) in &bands {
        let mut d = String::new();
        for k in 0..n {
            d.push_str(&format!(
                "{}{:.1},{:.1}",
                if k == 0 { "M" } else { " L" },
                f.sx(xs[k]),
                f.sy(upper[k])
            ));
        }
        for k in (0..n).rev() {
            d.push_str(&format!(" L{:.1},{:.1}", f.sx(xs[k]), f.sy(lower[k])));
        }
        d.push_str(" Z");
        s.push_str(&format!(
            r#"<path d="{d}" fill="{}" fill-opacity="0.75" stroke="{}" stroke-width="0.6"><title>{}</title></path>"#,
            color::css(l.colour),
            color::css(color::mix(l.colour, color::INK, 0.4)),
            l.label
        ));
    }
    wrap(&s, h)
}

/// A Lorenz curve from decile shares (poorest first), against the line of equality.
pub fn lorenz(shares: &[f32], h: f32) -> String {
    let size = h - PAD_T - PAD_B;
    let (ox, oy) = (PAD_L, h - PAD_B);
    let mut acc = 0.0;
    let mut d = format!("M{ox:.1},{oy:.1}");
    for (k, s) in shares.iter().enumerate() {
        acc += s;
        let x = ox + (k + 1) as f32 / shares.len() as f32 * size;
        let y = oy - acc.min(1.0) * size;
        d.push_str(&format!(" L{x:.1},{y:.1}"));
    }
    let ink = color::css(color::INK);
    let soft = color::css(color::INK_SOFT);
    let s = format!(
        r#"<line x1="{ox}" y1="{oy}" x2="{:.1}" y2="{:.1}" stroke="{soft}" stroke-dasharray="3 3" stroke-width="0.8"/><path d="{d}" fill="none" stroke="{ink}" stroke-width="1.5"/><text x="{:.1}" y="{:.1}" class="tick">poorest → richest</text><text x="{:.1}" y="{:.1}" class="tick" text-anchor="end">all</text>"#,
        ox + size,
        oy - size,
        ox,
        h - 5.0,
        ox - 4.0,
        oy - size + 4.0
    );
    wrap(&s, h)
}

pub fn spark(values: &[f32], w: f32, h: f32) -> String {
    if values.len() < 2 {
        return String::new();
    }
    let max = values.iter().cloned().fold(1e-6, f32::max);
    let n = values.len() as f32 - 1.0;
    let pts: Vec<String> = values
        .iter()
        .enumerate()
        .map(|(i, v)| {
            format!(
                "{:.1},{:.1}",
                i as f32 / n * w,
                h - 2.0 - v / max * (h - 4.0)
            )
        })
        .collect();
    format!(
        r#"<svg viewBox="0 0 {w} {h}" width="{w}" height="{h}" class="spark"><polyline points="{}" fill="none" stroke="{}" stroke-width="1.2"/></svg>"#,
        pts.join(" "),
        color::css(color::INK)
    )
}

fn wrap(inner: &str, h: f32) -> String {
    format!(r#"<svg viewBox="0 0 {W} {h}" width="100%" class="chart" role="img">{inner}</svg>"#)
}

fn empty(h: f32) -> String {
    wrap(
        &format!(
            r#"<text x="{}" y="{}" class="tick" text-anchor="middle">nothing recorded yet</text>"#,
            W / 2.0,
            h / 2.0
        ),
        h,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_chart_has_axes_paths_and_readouts() {
        let l = Line {
            label: "population".into(),
            colour: color::INK,
            points: (0..40)
                .map(|i| (1.0 + i as f32 / 4.0, 100.0 + i as f32))
                .collect(),
        };
        let s = line_chart(&[l], 120.0, "souls", true);
        assert!(s.contains("<path"));
        assert!(s.contains("<title>Year 1 · 100"));
        assert!(s.contains("class=\"tick\""));
    }

    #[test]
    fn stream_stacks_layers() {
        let a = Line {
            label: "a".into(),
            colour: color::GRAIN,
            points: vec![(1.0, 1.0), (2.0, 2.0)],
        };
        let b = Line {
            label: "b".into(),
            colour: color::FRUIT,
            points: vec![(1.0, 3.0), (2.0, 1.0)],
        };
        let s = stream_chart(&[a, b], 100.0);
        assert_eq!(s.matches("<path").count(), 2);
    }

    #[test]
    fn empty_charts_say_so() {
        assert!(line_chart(&[], 100.0, "", false).contains("nothing recorded yet"));
    }

    #[test]
    fn a_short_range_has_no_repeated_years() {
        let l = Line {
            label: String::new(),
            colour: color::INK,
            points: (0..20).map(|i| (6.0 + i as f32 / 20.0, 1.0)).collect(),
        };
        let s = line_chart(&[l], 100.0, "", true);
        assert_eq!(s.matches(">6</text>").count(), 1, "{s}");
    }

    #[test]
    fn ticks_are_nice() {
        assert_eq!(
            nice_ticks(0.0, 100.0, 4),
            vec![0.0, 25.0, 50.0, 75.0, 100.0]
        );
    }
}
