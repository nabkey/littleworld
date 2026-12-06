//! Drawing one frame, and picking what is under the pointer.

use super::*;

impl Engine {
    pub(super) fn frame(&mut self, ts: f64) {
        let dt = ((ts - self.last_ts) / 1000.0).clamp(0.0, 0.25);
        self.last_ts = ts;
        let t = now();
        let render_ms = t - self.state.delay_ms();
        self.state.decay_activity(dt);
        let (cw, ch) = size_canvas(&self.canvas);
        if let Some(r) = &mut self.renderer {
            r.resize(self.canvas.width(), self.canvas.height());
        }
        let Some(cam) = self.cam.as_mut() else { return };
        cam.resize(cw, ch);

        // Follow and ambient. With the almanac open beside the map, followed people sit in
        // the middle of the part of the map that is actually visible.
        if self.ui.following.get_untracked()
            && let Some(id) = self.state.selected
            && let Some((x, y)) = self.state.position_of(id, render_ms)
        {
            let panel = if cw > 700.0 && self.ui.almanac_open.get_untracked() {
                380.0
            } else {
                0.0
            };
            let zoom = cam.zoom.max(10.0);
            cam.glide_to(x as f64 + panel / 2.0 / zoom, y as f64, zoom, 4.0);
        }
        if self.ambient.on {
            ambient_step(&mut self.ambient, &self.state, cam, t);
        }
        cam.update(dt);
        let cam = cam.clone();

        // Subscription follows the camera.
        let (x0, y0, x1, y1) = cam.visible();
        let lod = match cam.band() {
            Band::Far => Lod::Aggregate,
            Band::Mid => Lod::Bodies,
            Band::Near => Lod::Detail,
        };
        let pad = 8;
        let vp = Viewport {
            x0: x0.saturating_sub(pad),
            y0: y0.saturating_sub(pad),
            x1: x1.saturating_add(pad),
            y1: y1.saturating_add(pad),
            lod,
        };
        let resub = match &self.last_sub {
            None => true,
            Some((old, at)) => {
                old.lod != vp.lod
                    || (t - at > 250.0
                        && (old.x0.abs_diff(vp.x0) > 3
                            || old.y0.abs_diff(vp.y0) > 3
                            || old.x1.abs_diff(vp.x1) > 3
                            || old.y1.abs_diff(vp.y1) > 3))
            }
        };
        if resub && self.ws.is_some() && self.state.welcome.is_some() {
            self.send(&ClientMsg::Subscribe(vp));
            self.last_sub = Some((vp, t));
        }

        // Territories: rebuild the wash (at most about once a second) and morph to it.
        let layers = self.ui.layers.get_untracked();
        let looking_back = self.ui.look_back.get_untracked().is_some();
        if self.overlay_dirty && t - self.last_terr > 900.0 {
            let shown = if looking_back {
                self.past.as_ref()
            } else {
                self.overlay.as_ref()
            };
            if let (Some(o), Some(r), Some(w)) =
                (shown, self.renderer.as_mut(), self.state.welcome.as_ref())
            {
                let peoples = self.ui.peoples.get_untracked();
                let hue_of = |id: u64| {
                    peoples
                        .iter()
                        .find(|p| p.id == id)
                        .map(|p| p.hue)
                        .unwrap_or(0.0)
                };
                let tex = crate::atlas::territory(
                    o,
                    w.world.width as u32,
                    w.world.height as u32,
                    &hue_of,
                    &self.ui.highlight.get_untracked(),
                );
                r.set_territory(&tex);
                self.morph_start = t;
            }
            self.overlay_dirty = false;
            self.last_terr = t;
        }
        if self.fields_dirty {
            if let (Some(f), Some(r)) = (self.fields.as_ref(), self.renderer.as_mut()) {
                let rgba = composite_fields(f, layers, looking_back);
                r.set_fields(f.width as u32, f.height as u32, &rgba);
            }
            self.fields_dirty = false;
        }
        // Sprites.
        self.state.drawn(render_ms, &mut self.drawn);
        let weights = cam.band_weights();
        self.sprites.clear();
        if !looking_back {
            let mut glow = self.relatives.clone();
            glow.extend_from_slice(&self.state.lineage);
            build_sprites(
                &mut self.sprites,
                &self.state,
                &self.drawn,
                weights,
                render_ms,
                t,
                &glow,
                layers.violence,
            );
        }
        let shown = if looking_back {
            self.past.as_ref()
        } else {
            self.overlay.as_ref()
        };
        if let Some(o) = shown {
            if layers.routes {
                route_sprites(&mut self.sprites, o, t, weights[0]);
            }
            if layers.stores {
                store_sprites(&mut self.sprites, o);
            }
            if layers.bounties && !looking_back {
                bounty_sprites(&mut self.sprites, o, t);
            }
            if layers.fronts && !looking_back {
                let peoples = self.ui.peoples.get_untracked();
                front_sprites(&mut self.sprites, &self.fronts, &peoples, self.state.tick);
            }
        }
        if let Some(l) = &mut self.labels {
            let peoples = self.ui.peoples.get_untracked();
            l.update(
                &cam,
                &peoples,
                layers.people_labels,
                layers.place_names,
                weights[2],
            );
        }
        // Ambient captions: one major entry at a time, with a visit to its place.
        if self.ambient.on && t > self.caption_until {
            if let Some(e) = self.captions.pop_front() {
                self.ui.caption.set(Some(e.text.clone()));
                self.caption_until = t + 12_000.0;
                if let (Some((x, y)), Some(c)) = (e.place, self.cam.as_mut()) {
                    c.glide_to(x as f64 + 0.5, y as f64 + 0.5, 6.0, 0.35);
                    self.ambient.until = t + 30_000.0;
                }
            } else if self.ui.caption.get_untracked().is_some() {
                self.ui.caption.set(None);
            }
        }
        self.state
            .glyphs
            .retain(|g| g.start_ms + g.life_ms > t - 50.0);

        if let Some(r) = &mut self.renderer {
            if self.state.stock_dirty && t - self.last_stock > 250.0 {
                r.update_stock(&self.state.stock);
                self.state.stock_dirty = false;
                self.last_stock = t;
            }
            let mut globals = globals(&cam, weights, &self.state, r_scale(&self.state));
            globals.overlay = [
                ((t - self.morph_start) / 3000.0).clamp(0.0, 1.0) as f32,
                // The wash steps back up close, so people and land read first.
                layers.territories as u8 as f32 * (1.0 - 0.55 * weights[2]),
                layers.territories as u8 as f32,
                looking_back as u8 as f32,
            ];
            r.draw(&globals, &self.sprites);
        }

        // UI at ~4 Hz.
        if t - self.last_ui > 250.0 {
            self.last_ui = t;
            if let Some(err) = render::ERRORS.lock().ok().and_then(|mut e| e.pop()) {
                let short: String = err.chars().take(600).collect();
                self.ui.notice.set(Some(short));
            }
            if self.ui.date.get_untracked() != self.state.date {
                self.ui.date.set(self.state.date);
            }
            self.ui.population.set(self.state.population);
            if self.ui.speed.get_untracked() != self.state.speed {
                self.ui.speed.set(self.state.speed);
            }
            self.ui.tps.set(self.state.tps);
            self.ui.tick.set(self.state.tick);
            if self.ui.plenty.get_untracked() != self.state.plenty {
                self.ui.plenty.set(self.state.plenty);
            }
        }
        // The Mind section moves faster than the rest of the almanac (~8 Hz).
        if t - self.last_mind > 125.0 {
            self.last_mind = t;
            let m = self
                .state
                .selected
                .and_then(|id| self.state.minds.iter().find(|m| m.id == id).cloned());
            if self.ui.mind.get_untracked() != m {
                self.ui.mind.set(m);
            }
        }
        if let Some(id) = self.state.selected
            && t - self.last_inspect > 1000.0
        {
            self.last_inspect = t;
            self.send(&ClientMsg::Inspect { id });
        }
        if t - self.last_url > 1000.0 {
            self.last_url = t;
            self.write_hash();
        }
    }

    pub(super) fn pick(&self, sx: f64, sy: f64) -> Option<u64> {
        let cam = self.cam.as_ref()?;
        if cam.band() == Band::Far {
            return None;
        }
        let r = (cam.zoom * 0.7).max(10.0);
        self.drawn
            .iter()
            .map(|d| {
                let (x, y) = cam.world_to_screen(d.x as f64, d.y as f64);
                (d.id, (x - sx).hypot(y - sy))
            })
            .filter(|(_, dist)| *dist <= r)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(id, _)| id)
    }
}

/// Season grade: a colour matrix per season, blended over the last 10 days.
pub(super) fn grade(cal: &CalendarInfo, tick: u64) -> ([f32; 4], [f32; 4], [f32; 4]) {
    #[derive(Clone, Copy)]
    struct G {
        tint: [f32; 3],
        sat: f32,
        lift: f32,
    }
    const SEASONS: [G; 4] = [
        G {
            tint: [0.985, 1.015, 0.975],
            sat: 1.06,
            lift: 0.01,
        },
        G {
            tint: [1.02, 1.0, 0.94],
            sat: 1.14,
            lift: -0.012,
        },
        G {
            tint: [1.06, 0.97, 0.84],
            sat: 0.95,
            lift: 0.0,
        },
        G {
            tint: [0.975, 0.99, 1.03],
            sat: 0.72,
            lift: 0.03,
        },
    ];
    let season = ((tick / cal.ticks_per_season().max(1)) % 4) as usize;
    let p = cal.season_progress(tick);
    let blend_from = 1.0 - 10.0 / cal.days_per_season.max(10) as f32;
    let k = ((p - blend_from) / (1.0 - blend_from)).clamp(0.0, 1.0);
    let k = k * k * (3.0 - 2.0 * k);
    let a = SEASONS[season];
    let b = SEASONS[(season + 1) % 4];
    let lerp = |x: f32, y: f32| x + (y - x) * k;
    let g = G {
        tint: [
            lerp(a.tint[0], b.tint[0]),
            lerp(a.tint[1], b.tint[1]),
            lerp(a.tint[2], b.tint[2]),
        ],
        sat: lerp(a.sat, b.sat),
        lift: lerp(a.lift, b.lift),
    };
    let luma = [0.299, 0.587, 0.114];
    let row = |i: usize| -> [f32; 4] {
        let mut r = [0.0; 4];
        for j in 0..3 {
            let id = if i == j { 1.0 } else { 0.0 };
            r[j] = ((1.0 - g.sat) * luma[j] + g.sat * id) * g.tint[i];
        }
        r[3] = g.lift;
        r
    };
    (row(0), row(1), row(2))
}

pub(super) fn globals(cam: &Camera, weights: [f32; 3], s: &State, scale: f32) -> Globals {
    let d = dpr() as f32;
    let (gr, gg, gb) = s
        .welcome
        .as_ref()
        .map(|w| grade(&w.calendar, s.tick))
        .unwrap_or((
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
        ));
    let marks = {
        let z = cam.zoom as f32;
        let t = ((z - 6.0) / 4.0).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    };
    Globals {
        screen: [
            (cam.w as f32) * d,
            (cam.h as f32) * d,
            d,
            (now() / 1000.0) as f32,
        ],
        camera: [cam.cx as f32, cam.cy as f32, cam.zoom as f32, scale],
        map: [cam.map_w as f32, cam.map_h as f32, marks, 0.0],
        bands: [weights[0], weights[1], weights[2], 0.0],
        grade_r: gr,
        grade_g: gg,
        grade_b: gb,
        overlay: [1.0, 1.0, 1.0, 0.0],
    }
}
