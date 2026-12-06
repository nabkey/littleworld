//! Building the frame's sprites and field textures from the state and the observatory overlay.

use super::*;

#[allow(clippy::too_many_arguments)]
pub(super) fn build_sprites(
    out: &mut Vec<Sprite>,
    s: &State,
    drawn: &[Drawn],
    w: [f32; 3],
    render_ms: f64,
    now_ms: f64,
    relatives: &[u64],
    show_violence: bool,
) {
    let [far, mid, near] = w;
    let tpd = s
        .welcome
        .as_ref()
        .map(|w| w.calendar.ticks_per_day as u64)
        .unwrap_or(10);
    // Violence marks (all zooms).
    for sc in s.scars.iter().filter(|_| show_violence) {
        let age = s.tick.saturating_sub(sc.tick) as f32 / (SCAR_DAYS * tpd) as f32;
        out.push(Sprite {
            pos: [sc.x, sc.y],
            size: 0.38,
            min_px: 3.0,
            kind: kind::SCAR,
            colour: rgba(color::BLOOD, 1.0),
            param: [(1.0 - age).clamp(0.0, 1.0), (sc.seed % 97) as f32, 0.0, 0.0],
            ..Default::default()
        });
    }
    // Far: density shading from aggregate cells, or from bodies if that's what we have.
    if far > 0.01 {
        let cells = s.cells(render_ms);
        if !cells.is_empty() {
            for c in cells {
                let hue = color::lineage(color::kin_angle(c.kin));
                let a = ((c.count as f32) / 14.0).min(1.0) * 0.6 * far;
                out.push(Sprite {
                    pos: [c.cx as f32 * 16.0 + 8.0, c.cy as f32 * 16.0 + 8.0],
                    size: 14.0,
                    kind: kind::SPLAT,
                    colour: rgba(color::mix(color::INK, hue, 0.35), a),
                    ..Default::default()
                });
            }
        } else {
            for d in drawn {
                out.push(Sprite {
                    pos: [d.x, d.y],
                    size: 2.5,
                    kind: kind::SPLAT,
                    colour: rgba(color::INK, 0.12 * far * d.alpha),
                    ..Default::default()
                });
            }
        }
    }
    // Relatives' halos and the selection ring sit under the figures.
    if !relatives.is_empty() && far < 0.99 {
        for d in drawn.iter().filter(|d| relatives.contains(&d.id)) {
            out.push(Sprite {
                pos: [d.x, d.y],
                size: 0.85,
                min_px: 10.0,
                kind: kind::HALO,
                colour: rgba(color::lineage(color::kin_angle(d.kin)), 1.0 - far),
                ..Default::default()
            });
        }
    }
    if mid > 0.01 {
        for d in drawn {
            if d.courting {
                let pulse = 0.55 + 0.35 * ((now_ms * 0.005) as f32).sin();
                out.push(Sprite {
                    pos: [d.x, d.y],
                    size: 0.72,
                    min_px: 5.0,
                    kind: kind::HALO,
                    colour: rgba(color::GRAIN, mid * 0.65 * pulse * d.alpha),
                    ..Default::default()
                });
            }
            out.push(Sprite {
                pos: [d.x, d.y],
                size: if d.dependent { 0.30 } else { 0.42 },
                min_px: if d.dependent { 1.5 } else { 2.0 },
                kind: kind::DOT,
                colour: rgba(color::lineage(color::kin_angle(d.kin)), mid * d.alpha),
                ..Default::default()
            });
        }
    }
    if near > 0.01 {
        for d in drawn {
            if d.courting {
                let pulse = 0.6 + 0.35 * ((now_ms * 0.005) as f32).sin();
                out.push(Sprite {
                    pos: [d.x, d.y],
                    size: 0.82,
                    min_px: 8.0,
                    kind: kind::HALO,
                    colour: rgba(color::GRAIN, near * 0.75 * pulse * d.alpha),
                    ..Default::default()
                });
            }
            out.push(Sprite {
                pos: [d.x, d.y],
                size: if d.dependent { 0.36 } else { 0.50 },
                kind: kind::FIGURE,
                colour: rgba(color::lineage(color::kin_angle(d.kin)), near * d.alpha),
                ..Default::default()
            });
        }
    }
    if let Some(sel) = s.selected
        && far < 0.99
        && let Some(d) = drawn.iter().find(|d| d.id == sel)
    {
        out.push(Sprite {
            pos: [d.x, d.y],
            size: 0.8,
            min_px: 9.0,
            kind: kind::RING,
            colour: rgba(color::INK, 1.0 - far),
            ..Default::default()
        });
    }
    // Glyphs (near zoom; gifts and strikes also at middle zoom, smaller).
    let glyph_alpha = near.max(mid * 0.6);
    if glyph_alpha > 0.01 {
        for g in &s.glyphs {
            if now_ms < g.start_ms || now_ms > g.start_ms + g.life_ms {
                continue;
            }
            let t = ((now_ms - g.start_ms) / g.life_ms) as f32;
            let (k, size, pos, a) = match g.kind {
                GlyphKind::Gather => (kind::GATHER, 0.32, [g.x + 0.32, g.y - 0.55], near),
                GlyphKind::Give => (kind::GIVE, 0.5, [g.x, g.y], glyph_alpha),
                GlyphKind::Strike => (kind::STRIKE, 0.6, [g.x, g.y], glyph_alpha),
                GlyphKind::Signal => (kind::SIGNAL, 1.4, [g.x, g.y], near),
                GlyphKind::Bloom => (kind::BLOOM, 0.6, [g.x, g.y], near),
                GlyphKind::Death => (kind::DEATH, 0.45, [g.x, g.y - 0.3], near),
            };
            if a < 0.01 {
                continue;
            }
            out.push(Sprite {
                pos,
                pos2: [g.x2, g.y2],
                size,
                min_px: if k == kind::STRIKE { 4.0 } else { 0.0 },
                kind: k,
                colour: rgba(g.color, a),
                param: [t, g.token as f32, 0.0, 0.0],
                ..Default::default()
            });
        }
    }
}

/// Trade routes as steady arcs, with beads in each item's colour flowing along them.
pub(super) fn route_sprites(
    out: &mut Vec<Sprite>,
    o: &tank_proto::observe::Overlay,
    now_ms: f64,
    far: f32,
) {
    let time = (now_ms / 1000.0) as f32;
    for r in &o.routes {
        let total: f32 = r.a_to_b.iter().chain(r.b_to_a.iter()).sum();
        if total < 0.02 || (far > 0.5 && total < 0.2) {
            continue;
        }
        let width = 0.8 + (1.0 + total * 4.0).ln() * 1.4;
        out.push(Sprite {
            pos: [r.from.0, r.from.1],
            pos2: [r.to.0, r.to.1],
            size: 0.2,
            kind: kind::ROUTE,
            colour: rgba(color::INK_SOFT, 0.85),
            param: [0.0, width, 0.0, 0.0],
            ..Default::default()
        });
        // The same arc the shader draws: a + d·t + n·(−4·0.28·|d|·t(1−t)).
        let (dx, dy) = (r.to.0 - r.from.0, r.to.1 - r.from.1);
        let len = (dx * dx + dy * dy).sqrt().max(1e-3);
        let (nx, ny) = (-dy / len, dx / len);
        let at = |t: f32| {
            let bend = -4.0 * 0.28 * len * t * (1.0 - t);
            [r.from.0 + dx * t + nx * bend, r.from.1 + dy * t + ny * bend]
        };
        let items = [color::GRAIN, color::FRUIT, color::ORE];
        for (dir, flows) in [(1.0f32, &r.a_to_b), (-1.0, &r.b_to_a)] {
            for (k, &v) in flows.iter().enumerate() {
                if v < 0.01 {
                    continue;
                }
                let speed = 0.04 + (v * 0.5).min(0.12);
                for j in 0..3 {
                    let ph = (time * speed + j as f32 / 3.0 + k as f32 * 0.11).fract();
                    let tt = if dir > 0.0 { ph } else { 1.0 - ph };
                    out.push(Sprite {
                        pos: at(tt),
                        size: 0.22,
                        min_px: 3.0,
                        kind: kind::DOT,
                        colour: rgba(items[k], 0.95),
                        ..Default::default()
                    });
                }
            }
        }
    }
}

/// Bounties: a pulsing bloom, gold for grain and berry for fruit, sized by
/// what is left on it.
pub(super) fn bounty_sprites(out: &mut Vec<Sprite>, o: &tank_proto::observe::Overlay, now_ms: f64) {
    for &(x, y, food, fruit) in &o.bounties {
        let pulse = 0.85 + 0.15 * ((now_ms / 1000.0 * 2.0 + x as f64 * 0.37).sin() as f32);
        out.push(Sprite {
            pos: [x as f32 + 0.5, y as f32 + 0.5],
            size: (0.9 + (food as f32 / 20.0).sqrt()) * pulse,
            min_px: 6.0,
            kind: kind::BLOOM,
            colour: rgba(
                if fruit == 1 {
                    color::FRUIT
                } else {
                    color::GRAIN
                },
                0.9,
            ),
            ..Default::default()
        });
    }
}

/// Food stores on keeping ground: gold rings, larger for more food.
pub(super) fn store_sprites(out: &mut Vec<Sprite>, o: &tank_proto::observe::Overlay) {
    for &(x, y, food) in &o.stores {
        out.push(Sprite {
            pos: [x as f32 + 0.5, y as f32 + 0.5],
            size: 0.8 + (food as f32 / 10.0).sqrt().min(3.0),
            min_px: 4.0,
            kind: kind::RING,
            colour: rgba(color::GRAIN, 0.85),
            ..Default::default()
        });
    }
}

/// War fronts: hatching where peoples at war have spilled blood.
pub(super) fn front_sprites(
    out: &mut Vec<Sprite>,
    fronts: &[(u16, u16, u64, u64, u64)],
    peoples: &[tank_proto::observe::PeopleView],
    tick: u64,
) {
    use tank_proto::observe::RelationState;
    for &(x, y, a, b, when) in fronts {
        let at_war = peoples.iter().find(|p| p.id == a).is_some_and(|p| {
            p.relations
                .iter()
                .any(|r| r.other == b && r.state == RelationState::War)
        });
        let age = tick.saturating_sub(when) as f32 / 600.0;
        let alpha = if at_war { 0.9 } else { (0.6 - age).max(0.0) };
        if alpha <= 0.01 {
            continue;
        }
        out.push(Sprite {
            pos: [x as f32 + 0.5, y as f32 + 0.5],
            size: 1.1,
            min_px: 5.0,
            kind: kind::HATCH,
            colour: rgba(color::BLOOD, alpha),
            ..Default::default()
        });
    }
}

pub(super) fn ambient_step(a: &mut Ambient, s: &State, cam: &mut Camera, t: f64) {
    if t < a.until {
        return;
    }
    let w = s.activity_w.max(1);
    let best = s
        .activity
        .iter()
        .enumerate()
        .filter(|(i, _)| !a.visited.contains(i))
        .max_by(|x, y| x.1.total_cmp(y.1));
    let Some((i, heat)) = best else { return };
    if *heat <= 0.0 {
        return;
    }
    let (cx, cy) = ((i % w) as f64 * 16.0 + 8.0, (i / w) as f64 * 16.0 + 8.0);
    cam.glide_to(cx, cy, 5.5, 0.35);
    a.visited.push_back(i);
    while a.visited.len() > 5 {
        a.visited.pop_front();
    }
    a.until = t + 40_000.0;
}

/// Composite enabled landscape field overlays into an RGBA8 texture.
pub(super) fn composite_fields(
    f: &tank_proto::FieldSnapshot,
    l: Layers,
    looking_back: bool,
) -> Vec<u8> {
    let n = f.width as usize * f.height as usize;
    let mut out = vec![0u8; n * 4];
    if looking_back || !(l.paths || l.sound || l.aroma || l.death || l.shelter) {
        return out;
    }
    let blend = |dst: &mut [f32; 4], col: [f32; 3], a: f32| {
        if a <= 0.004 {
            return;
        }
        let inv = 1.0 - a;
        let out_a = a + dst[3] * inv;
        if out_a > 1e-5 {
            for c in 0..3 {
                dst[c] = (col[c] * a + dst[c] * dst[3] * inv) / out_a;
            }
            dst[3] = out_a;
        }
    };
    for i in 0..n {
        let mut px = [0.0f32; 4];
        if l.shelter {
            let v = f.shelter.get(i).copied().unwrap_or(0) as f32 / 255.0;
            if v > 0.02 {
                blend(&mut px, [0.82, 0.48, 0.20], v * 0.58);
            }
        }
        if l.paths {
            let v = f.paths.get(i).copied().unwrap_or(0) as f32 / 255.0;
            if v > 0.02 {
                blend(&mut px, [0.64, 0.49, 0.32], v.powf(0.75) * 0.55);
            }
        }
        if l.aroma {
            let v = f.aroma.get(i).copied().unwrap_or(0) as f32 / 255.0;
            if v > 0.02 {
                blend(&mut px, [0.88, 0.66, 0.16], v.powf(0.65) * 0.68);
            }
        }
        if l.death {
            let v = f.death.get(i).copied().unwrap_or(0) as f32 / 255.0;
            if v > 0.02 {
                blend(&mut px, [0.58, 0.15, 0.28], v.powf(0.65) * 0.72);
            }
        }
        if l.sound {
            let v = f.sound.get(i).copied().unwrap_or(0) as f32 / 255.0;
            if v > 0.02 {
                blend(&mut px, [0.24, 0.62, 0.78], v.powf(0.65) * 0.72);
            }
        }
        if px[3] > 0.004 {
            let o = i * 4;
            out[o] = (px[0].clamp(0.0, 1.0) * 255.0) as u8;
            out[o + 1] = (px[1].clamp(0.0, 1.0) * 255.0) as u8;
            out[o + 2] = (px[2].clamp(0.0, 1.0) * 255.0) as u8;
            out[o + 3] = (px[3].clamp(0.0, 1.0) * 255.0) as u8;
        }
    }
    out
}
