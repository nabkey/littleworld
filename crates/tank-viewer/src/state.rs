//! Client-side state fed by the stream: frames for interpolation, stock,
//! scheduled glyphs, the activity map for ambient mode, and the selected body.

use std::collections::VecDeque;

use tank_proto::{
    BodyDetail, BodyView, CellAgg, Frame, Lod, Speed, Welcome, WireEvent, WireEventKind,
};

pub struct FrameRec {
    pub arrive_ms: f64,
    pub tick: u64,
    pub lod: Lod,
    /// Sorted by id.
    pub bodies: Vec<BodyView>,
    pub cells: Vec<CellAgg>,
}

impl FrameRec {
    pub fn find(&self, id: u64) -> Option<&BodyView> {
        self.bodies
            .binary_search_by_key(&id, |b| b.id)
            .ok()
            .map(|i| &self.bodies[i])
    }
}

/// A body as it should be drawn right now.
#[derive(Clone, Copy, Debug)]
pub struct Drawn {
    pub id: u64,
    pub x: f32,
    pub y: f32,
    pub kin: [i8; 2],
    pub action: u8,
    pub dir: u8,
    pub signal: u8,
    pub health: u8,
    pub dependent: bool,
    pub courting: bool,
    /// 0..1 for fades in and out.
    pub alpha: f32,
}

/// A glyph waiting for its moment, then alive for its lifetime.
#[derive(Clone, Copy, Debug)]
pub struct Glyph {
    pub kind: GlyphKind,
    pub start_ms: f64,
    pub life_ms: f64,
    pub x: f32,
    pub y: f32,
    pub x2: f32,
    pub y2: f32,
    pub color: [f32; 3],
    pub token: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GlyphKind {
    Gather,
    Give,
    Strike,
    Signal,
    Bloom,
    Death,
}

/// A persistent mark where someone was killed; fades over in-world days.
#[derive(Clone, Copy, Debug)]
pub struct Scar {
    pub x: f32,
    pub y: f32,
    pub tick: u64,
    pub seed: u32,
}

pub struct State {
    pub welcome: Option<Welcome>,
    pub frames: VecDeque<FrameRec>,
    pub gap_ms: f64,
    pub stock: Vec<u8>,
    pub stock_dirty: bool,
    pub glyphs: Vec<Glyph>,
    pub scars: Vec<Scar>,
    pub tick: u64,
    pub date: Option<tank_proto::DateInfo>,
    pub population: u32,
    pub speed: Speed,
    pub tps: f32,
    pub followed: Option<BodyView>,
    pub selected: Option<u64>,
    pub detail: Option<BodyDetail>,
    /// Activity per 16×16 cell, decaying (ambient mode).
    pub activity: Vec<f32>,
    pub activity_w: usize,
    /// Glyph spawn budget per screen region per second.
    budget: Vec<(f64, u32)>,
    pub last_events: Vec<WireEvent>,
    pub plenty: f32,
    /// Latest live minds received (followed / inspected bodies).
    pub minds: Vec<tank_proto::MindView>,
    /// Living members of the watched lineage in view.
    pub lineage: Vec<u64>,
}

/// How long violence marks last, in in-world days.
pub const SCAR_DAYS: u64 = 20;

impl Default for State {
    fn default() -> Self {
        State {
            welcome: None,
            frames: VecDeque::new(),
            gap_ms: 100.0,
            stock: Vec::new(),
            stock_dirty: false,
            glyphs: Vec::new(),
            scars: Vec::new(),
            tick: 0,
            date: None,
            population: 0,
            speed: Speed::Paused,
            tps: 0.0,
            followed: None,
            selected: None,
            detail: None,
            activity: Vec::new(),
            activity_w: 0,
            budget: Vec::new(),
            last_events: Vec::new(),
            plenty: 0.0,
            minds: Vec::new(),
            lineage: Vec::new(),
        }
    }
}

impl State {
    pub fn on_welcome(&mut self, w: Welcome) {
        let n = w.world.width as usize * w.world.height as usize;
        if self.stock.len() != n {
            self.stock = vec![255; n];
            self.stock_dirty = true;
        }
        self.activity_w = (w.world.width as usize).div_ceil(16);
        self.activity = vec![0.0; self.activity_w * (w.world.height as usize).div_ceil(16)];
        self.frames.clear();
        self.tick = w.tick;
        self.speed = w.speed;
        self.plenty = w.plenty;
        self.welcome = Some(w);
    }

    /// Playout delay: about two frame intervals.
    pub fn delay_ms(&self) -> f64 {
        (self.gap_ms * 2.0).clamp(60.0, 700.0)
    }

    pub fn on_frame(&mut self, f: Frame, now_ms: f64, glyph_detail: bool) {
        if let Some(last) = self.frames.back() {
            let gap = (now_ms - last.arrive_ms).clamp(10.0, 2000.0);
            self.gap_ms = self.gap_ms * 0.85 + gap * 0.15;
        }
        for t in &f.tiles {
            if let Some(s) = self.stock.get_mut(t.idx as usize) {
                *s = t.stock;
                self.stock_dirty = true;
            }
        }
        self.tick = f.tick;
        self.date = Some(f.date);
        self.population = f.population;
        self.speed = f.speed;
        self.tps = f.tps;
        self.followed = f.followed;
        self.plenty = f.plenty;
        self.lineage = f.lineage.clone();
        if !f.minds.is_empty() {
            self.minds = f.minds.clone();
        }
        let show_at = now_ms + self.delay_ms();
        self.schedule_events(&f.events, show_at, glyph_detail, f.tick);
        if glyph_detail {
            self.schedule_action_glyphs(&f.bodies, show_at);
        }
        self.last_events = f.events;
        let mut bodies = f.bodies;
        bodies.sort_unstable_by_key(|b| b.id);
        self.frames.push_back(FrameRec {
            arrive_ms: now_ms,
            tick: f.tick,
            lod: f.lod,
            bodies,
            cells: f.cells,
        });
        while self.frames.len() > 8 {
            self.frames.pop_front();
        }
        // Forget scars past their time.
        let tpd = self
            .welcome
            .as_ref()
            .map(|w| w.calendar.ticks_per_day as u64)
            .unwrap_or(10);
        let tick = self.tick;
        self.scars
            .retain(|s| tick.saturating_sub(s.tick) < SCAR_DAYS * tpd);
    }

    fn allow(&mut self, x: f32, y: f32, now: f64) -> bool {
        // 16×16-tile regions, at most 6 glyphs per region per second.
        let key = ((y as i32 / 16) * 64 + (x as i32 / 16)).rem_euclid(4096) as usize;
        if self.budget.len() < 4096 {
            self.budget = vec![(0.0, 0); 4096];
        }
        let b = &mut self.budget[key];
        if now - b.0 > 1000.0 {
            *b = (now, 0);
        }
        if b.1 >= 6 {
            return false;
        }
        b.1 += 1;
        true
    }

    fn schedule_events(&mut self, events: &[WireEvent], show_at: f64, glyphs: bool, tick: u64) {
        for e in events {
            let (x, y) = (e.x as f32 + 0.5, e.y as f32 + 0.5);
            let heat = match e.kind {
                WireEventKind::Born { .. } => 1.0,
                WireEventKind::Gave { .. } => 1.5,
                WireEventKind::Attacked { .. } => 2.0,
                WireEventKind::Died { .. } => 1.0,
                _ => 0.0,
            };
            if heat > 0.0 && self.activity_w > 0 {
                let i = (e.y as usize / 16) * self.activity_w + e.x as usize / 16;
                if let Some(a) = self.activity.get_mut(i) {
                    *a += heat;
                }
            }
            if let WireEventKind::Died {
                cause: tank_proto::Cause::Violence,
                id,
                ..
            } = e.kind
            {
                self.scars.push(Scar {
                    x,
                    y,
                    tick: e.tick.min(tick),
                    seed: id as u32,
                });
            }
            if !glyphs {
                continue;
            }
            let start = show_at + ((e.tick % 7) as f64) * 25.0;
            let g = match e.kind {
                WireEventKind::Gave {
                    to_x, to_y, item, ..
                } => Some(Glyph {
                    kind: GlyphKind::Give,
                    start_ms: start,
                    life_ms: 1100.0,
                    x,
                    y,
                    x2: to_x as f32 + 0.5,
                    y2: to_y as f32 + 0.5,
                    color: crate::color::item_color(item),
                    token: 0,
                }),
                WireEventKind::Attacked { to_x, to_y, .. } => Some(Glyph {
                    kind: GlyphKind::Strike,
                    start_ms: start,
                    life_ms: 650.0,
                    x: (x + to_x as f32 + 0.5) * 0.5,
                    y: (y + to_y as f32 + 0.5) * 0.5,
                    x2: 0.0,
                    y2: 0.0,
                    color: crate::color::BLOOD,
                    token: 0,
                }),
                WireEventKind::Born { .. } => Some(Glyph {
                    kind: GlyphKind::Bloom,
                    start_ms: start,
                    life_ms: 1200.0,
                    x,
                    y,
                    x2: 0.0,
                    y2: 0.0,
                    color: crate::color::GRAIN,
                    token: 0,
                }),
                WireEventKind::Died { .. } => Some(Glyph {
                    kind: GlyphKind::Death,
                    start_ms: start,
                    life_ms: 1200.0,
                    x,
                    y,
                    x2: 0.0,
                    y2: 0.0,
                    color: crate::color::INK,
                    token: 0,
                }),
                _ => None,
            };
            if let Some(g) = g
                && self.allow(g.x, g.y, start)
            {
                self.glyphs.push(g);
            }
        }
    }

    fn schedule_action_glyphs(&mut self, bodies: &[BodyView], show_at: f64) {
        for b in bodies {
            let (x, y) = (b.x as f32 + 0.5, b.y as f32 + 0.5);
            let jitter = (b.id % 5) as f64 * 40.0;
            if b.signal() > 0 && self.allow(x, y, show_at) {
                self.glyphs.push(Glyph {
                    kind: GlyphKind::Signal,
                    start_ms: show_at + jitter,
                    life_ms: 1000.0,
                    x,
                    y,
                    x2: 0.0,
                    y2: 0.0,
                    color: crate::color::INK,
                    token: b.signal(),
                });
            }
            if b.action() == 2 && (b.id + self.tick).is_multiple_of(3) && self.allow(x, y, show_at)
            {
                self.glyphs.push(Glyph {
                    kind: GlyphKind::Gather,
                    start_ms: show_at + jitter,
                    life_ms: 800.0,
                    x,
                    y,
                    x2: 0.0,
                    y2: 0.0,
                    color: crate::color::GRAIN,
                    token: 0,
                });
            }
        }
    }

    pub fn decay_activity(&mut self, dt_s: f64) {
        let k = (-dt_s / 30.0).exp() as f32;
        for a in &mut self.activity {
            *a *= k;
        }
    }

    /// Bodies interpolated for display time `render_ms`.
    pub fn drawn(&self, render_ms: f64, out: &mut Vec<Drawn>) {
        out.clear();
        let n = self.frames.len();
        if n == 0 {
            return;
        }
        // Find a = last frame at or before render time, b = the next one.
        let mut ai = 0;
        for (i, f) in self.frames.iter().enumerate() {
            if f.arrive_ms <= render_ms {
                ai = i;
            }
        }
        let a = &self.frames[ai];
        let b = self.frames.get(ai + 1);
        let Some(b) = b.filter(|b| b.lod == a.lod) else {
            for v in &a.bodies {
                out.push(to_drawn(v, v.x as f32, v.y as f32, 1.0));
            }
            return;
        };
        let t = ((render_ms - a.arrive_ms) / (b.arrive_ms - a.arrive_ms).max(1.0)).clamp(0.0, 1.0)
            as f32;
        let t = t * t * (3.0 - 2.0 * t);
        for vb in &b.bodies {
            match a.find(vb.id) {
                Some(va) => {
                    let (dx, dy) = (vb.x as f32 - va.x as f32, vb.y as f32 - va.y as f32);
                    // Don't glide across long jumps (teleports, re-entries).
                    if dx.abs() + dy.abs() > 3.0 {
                        out.push(to_drawn(vb, vb.x as f32, vb.y as f32, t));
                    } else {
                        let mut d = to_drawn(vb, va.x as f32 + dx * t, va.y as f32 + dy * t, 1.0);
                        if t < 0.5 {
                            d.action = va.action();
                            d.signal = va.signal();
                        }
                        out.push(d);
                    }
                }
                None => out.push(to_drawn(vb, vb.x as f32, vb.y as f32, t)),
            }
        }
        for va in &a.bodies {
            if b.find(va.id).is_none() {
                out.push(to_drawn(va, va.x as f32, va.y as f32, 1.0 - t));
            }
        }
    }

    /// Aggregate cells of the frame being displayed.
    pub fn cells(&self, render_ms: f64) -> &[CellAgg] {
        self.frames
            .iter()
            .rev()
            .find(|f| f.arrive_ms <= render_ms)
            .or(self.frames.front())
            .map(|f| f.cells.as_slice())
            .unwrap_or(&[])
    }

    /// The display position of a body, if it is in the latest frames.
    pub fn position_of(&self, id: u64, render_ms: f64) -> Option<(f32, f32)> {
        let mut tmp = Vec::new();
        self.drawn(render_ms, &mut tmp);
        tmp.iter()
            .find(|d| d.id == id)
            .map(|d| (d.x, d.y))
            .or_else(|| {
                self.followed
                    .filter(|f| f.id == id)
                    .map(|f| (f.x as f32 + 0.5, f.y as f32 + 0.5))
            })
    }
}

fn to_drawn(v: &BodyView, x: f32, y: f32, alpha: f32) -> Drawn {
    Drawn {
        id: v.id,
        x: x + 0.5,
        y: y + 0.5,
        kin: v.kin,
        action: v.action(),
        dir: v.dir(),
        signal: v.signal(),
        health: v.health,
        dependent: v.is_dependent(),
        courting: v.is_courting(),
        alpha,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tank_proto::DateInfo;

    fn frame(tick: u64, x: u16) -> Frame {
        Frame {
            tick,
            date: DateInfo {
                year: 1,
                season: 0,
                part: 0,
                day: 1,
            },
            population: 1,
            speed: Speed::Live(1),
            tps: 10.0,
            lod: Lod::Bodies,
            bodies: vec![BodyView {
                id: 7,
                x,
                y: 5,
                kin: [100, 0],
                packed: 0,
                health: 0,
            }],
            cells: vec![],
            tiles: vec![],
            events: vec![],
            more_events: 0,
            followed: None,
            plenty: 0.0,
            minds: vec![],
            lineage: vec![],
        }
    }

    #[test]
    fn smooth_motion_between_frames() {
        let mut s = State::default();
        s.on_frame(frame(1, 10), 0.0, false);
        s.on_frame(frame(2, 11), 100.0, false);
        let mut out = Vec::new();
        s.drawn(50.0, &mut out);
        assert_eq!(out.len(), 1);
        assert!(out[0].x > 10.5 && out[0].x < 11.5, "x {}", out[0].x);
        s.drawn(100.0, &mut out);
        assert!((out[0].x - 11.5).abs() < 1e-4);
    }

    #[test]
    fn arrivals_fade_in() {
        let mut s = State::default();
        let mut f = frame(1, 10);
        f.bodies.clear();
        s.on_frame(f, 0.0, false);
        s.on_frame(frame(2, 11), 100.0, false);
        let mut out = Vec::new();
        s.drawn(25.0, &mut out);
        assert!(out[0].alpha < 0.5);
    }
}
