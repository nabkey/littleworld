//! Handling messages from the server.

use super::*;

impl Engine {
    pub(super) fn on_msg(&mut self, msg: ServerMsg) {
        match msg {
            ServerMsg::Welcome(w) => {
                self.reconnect_ms = 500.0;
                self.needs_token = w.controls_need_token;
                self.ui.run_name.set(w.run_name.clone());
                self.ui.calendar.set(Some(w.calendar));
                self.ui.speed.set(w.speed);
                self.ui.plenty.set(w.plenty);
                self.ui.run_meta.set(Some(RunMeta {
                    controller: w.controller.clone(),
                    alphabet: w.alphabet,
                    brain_hidden: w.brain_hidden,
                    childhood_min_days: w.childhood_min_days,
                    asexual_taper: w.asexual_taper,
                    plenty_mode: w.plenty_mode.clone(),
                }));
                let dims = (w.world.width, w.world.height);
                let repaint = self.painted_for != Some(dims);
                if repaint {
                    self.ui.conn.set(Conn::Painting);
                    let world = w.world.clone();
                    // Let the "painting" notice render before the (blocking) bake.
                    let cb = Closure::once_into_js(move || {
                        let painted = paint::paint(&world);
                        let marks = render::build_marks(&world);
                        with(|e| {
                            e.pending_paint = Some((painted, marks));
                            e.painted_for = Some((world.width, world.height));
                            e.install_map();
                            e.ui.conn.set(Conn::Live);
                        });
                    });
                    let _ = web_sys::window()
                        .unwrap()
                        .set_timeout_with_callback_and_timeout_and_arguments_0(
                            cb.unchecked_ref(),
                            30,
                        );
                } else {
                    self.ui.conn.set(Conn::Live);
                }
                self.state.on_welcome(*w);
                self.last_sub = None;
                let now = self.state.welcome.as_ref().map_or(0, |w| w.tick);
                self.request_chronicle(now.saturating_sub(self.chronicle_window()), u64::MAX);
                if self.ui.following.get_untracked() {
                    self.send(&ClientMsg::Follow {
                        id: self.state.selected,
                    });
                }
            }
            ServerMsg::Frame(f) => {
                let near = self.cam.as_ref().is_some_and(|c| c.band() != Band::Far);
                // Did the selected body just die?
                if let Some(sel) = self.state.selected
                    && f.events
                        .iter()
                        .any(|e| matches!(e.kind, WireEventKind::Died { id, .. } if id == sel))
                {
                    self.ui.following.set(false);
                    self.send(&ClientMsg::Follow { id: None });
                    self.send(&ClientMsg::Inspect { id: sel });
                }
                self.state.on_frame(*f, now(), near);
            }
            ServerMsg::Inspect(d) => {
                if Some(d.id) == self.state.selected {
                    self.relatives = d.family.iter().filter(|r| r.alive).map(|r| r.id).collect();
                    self.ui.detail.set(Some((*d).clone()));
                    self.state.detail = Some(*d);
                }
            }
            ServerMsg::InspectMissing { id } => {
                if Some(id) == self.state.selected {
                    self.ui
                        .notice
                        .set(Some("That person is no longer on record.".into()));
                }
            }
            ServerMsg::SpeedChanged { speed } => self.ui.speed.set(speed),
            ServerMsg::Error { kind, message } => match kind {
                ErrorKind::VersionMismatch { .. } => self.ui.conn.set(Conn::Mismatch(message)),
                ErrorKind::Unauthorised => {
                    forget_token();
                    self.ui
                        .notice
                        .set(Some(format!("Control refused: {message}.")));
                }
                ErrorKind::BadRequest => {}
            },
            ServerMsg::Shutdown { .. } => self.ui.conn.set(Conn::Reconnecting),
            ServerMsg::Overlay(o) => {
                // Overlays repeat a season of war blows: merge, then drop repeats.
                self.fronts.extend(o.violence.iter().copied());
                self.fronts
                    .sort_unstable_by_key(|f| (f.4, f.0, f.1, f.2, f.3));
                self.fronts.dedup();
                let tpy = self
                    .state
                    .welcome
                    .as_ref()
                    .map(|w| w.calendar.ticks_per_year())
                    .unwrap_or(2400);
                self.fronts.retain(|f| o.tick.saturating_sub(f.4) < tpy / 4);
                if self.fronts.len() > 3000 {
                    let n = self.fronts.len() - 3000;
                    self.fronts.drain(..n);
                }
                self.ui.routes.set(o.routes.clone());
                self.overlay = Some(*o);
                if self.past.is_none() {
                    self.overlay_dirty = true;
                }
            }
            ServerMsg::Peoples(p) => {
                if let Some(l) = &mut self.labels {
                    l.sync_people(&p);
                }
                self.ui.peoples.set(p);
            }
            ServerMsg::Metrics(m) => self.ui.metrics.set(Some(m)),
            ServerMsg::Lexicon(l) => self.ui.lexicon.set(l),
            ServerMsg::Hall(h) => self.ui.hall.set(h),
            ServerMsg::Plenty(p) => self.ui.plenty_status.set(Some(p)),
            ServerMsg::Fields(f) => {
                self.fields = Some(*f);
                self.fields_dirty = true;
            }
            ServerMsg::Chronicle(entries) => {
                let ids: Vec<u64> = entries.iter().map(|e| e.id).collect();
                if self.ambient.on {
                    for e in entries
                        .iter()
                        .filter(|e| e.importance == tank_proto::observe::Importance::Major)
                    {
                        self.captions.push_back(e.clone());
                    }
                }
                self.ui.chronicle.update(|c| {
                    for e in entries {
                        if !c.iter().any(|x| x.id == e.id) {
                            c.push(e);
                        }
                    }
                });
                self.ui.fresh_entries.set(ids);
            }
            ServerMsg::History(r) => match *r {
                tank_proto::observe::HistoryReply::Series {
                    metric, samples, ..
                } => {
                    if !samples.is_empty() {
                        self.ui.series.update(|m| {
                            m.insert(metric, samples);
                        });
                    }
                }
                tank_proto::observe::HistoryReply::Chronicle(entries) => {
                    // Tens of thousands of entries on a long run: merge by id with a set,
                    // not a scan per entry (that was quadratic and froze the page).
                    self.ui.chronicle.update(|c| {
                        let mut seen: std::collections::HashSet<u64> =
                            c.iter().map(|x| x.id).collect();
                        for e in entries {
                            if seen.insert(e.id) {
                                c.push(e);
                            }
                        }
                        c.sort_by_key(|e| e.id);
                    });
                    if let Some(hi) = self.chronicle_next.take() {
                        self.request_chronicle(hi.saturating_sub(self.chronicle_window()), hi);
                    }
                }
                tank_proto::observe::HistoryReply::Keyframe(k) => {
                    if self.ui.look_back.get_untracked().is_some() {
                        self.past = k.map(|b| *b);
                        self.overlay_dirty = true;
                    }
                }
                tank_proto::observe::HistoryReply::Lineages(l) => {
                    if !l.is_empty() {
                        self.ui.lineages.set(l);
                    }
                }
            },
        }
    }

    pub(super) fn install_map(&mut self) {
        let (Some(r), Some((painted, marks))) = (self.renderer.as_mut(), self.pending_paint.take())
        else {
            return;
        };
        let Some(w) = &self.state.welcome else { return };
        let (mw, mh) = (w.world.width as u32, w.world.height as u32);
        r.set_map(&painted, mw, mh, &marks);
        r.update_stock(&self.state.stock);
        let (cw, ch) = size_canvas(&self.canvas);
        let mut cam = Camera::new(mw as f64, mh as f64, cw, ch);
        let open = self.ui.almanac_open.get_untracked();
        let wide = cw > 700.0;
        let panel = if wide && open { 380.0 } else { 0.0 };
        let sheet = if !wide && open { ch * 0.52 } else { 0.0 };
        let top = if wide { 54.0 } else { 46.0 };
        cam.fit_beside(panel, top, sheet);
        let uv = self.url_view;
        if let (Some(x), Some(y)) = (uv.x, uv.y) {
            cam.set_view(x, y, uv.z.unwrap_or(cam.zoom));
        }
        self.cam = Some(cam);
        if self.labels.is_none()
            && let Some(parent) = self.canvas.parent_element()
        {
            let places = tank_proto::places::Places::new(&w.world);
            self.labels = crate::labels::Labels::new(&parent, &places);
            if let Some(l) = &mut self.labels {
                l.sync_people(&self.ui.peoples.get_untracked());
            }
        }
        if uv.ambient {
            self.set_ambient(true);
        }
        if let (Some(y), Some(w)) = (uv.back, self.state.welcome.as_ref()) {
            let tpy = w.calendar.ticks_per_year();
            let tick = y.saturating_sub(1) * tpy + tpy / 2;
            self.look_back(Some(tick));
        }
        if let Some(id) = uv.sel.or(uv.follow) {
            self.select(id);
            if uv.follow.is_some() {
                self.set_follow(true);
            }
        }
    }

    pub(super) fn request_chronicle(&mut self, from: u64, to: u64) {
        self.chronicle_next = (from > 0).then(|| from - 1);
        self.send(&ClientMsg::History(
            tank_proto::observe::HistoryQuery::Chronicle {
                from,
                to,
                min: tank_proto::observe::Importance::Minor,
                people: None,
            },
        ));
    }
}

pub(super) fn connect() {
    let ws = match WebSocket::new(&ws_url()) {
        Ok(ws) => ws,
        Err(_) => {
            schedule_reconnect();
            return;
        }
    };
    ws.set_binary_type(web_sys::BinaryType::Arraybuffer);
    let onopen = Closure::<dyn FnMut()>::new(move || {
        with(|e| {
            e.send(&ClientMsg::Hello {
                version: PROTOCOL_VERSION,
            })
        });
    });
    let onmsg =
        Closure::<dyn FnMut(web_sys::MessageEvent)>::new(move |ev: web_sys::MessageEvent| {
            if let Ok(buf) = ev.data().dyn_into::<js_sys::ArrayBuffer>() {
                let bytes = js_sys::Uint8Array::new(&buf).to_vec();
                if let Ok(msg) = tank_proto::decode::<ServerMsg>(&bytes) {
                    with(|e| e.on_msg(msg));
                }
            }
        });
    let onclose = Closure::<dyn FnMut()>::new(move || {
        let mismatch = with(|e| {
            e.ws = None;
            matches!(e.ui.conn.get_untracked(), Conn::Mismatch(_))
        })
        .unwrap_or(false);
        if !mismatch {
            with(|e| e.ui.conn.set(Conn::Reconnecting));
            schedule_reconnect();
        }
    });
    ws.set_onopen(Some(onopen.as_ref().unchecked_ref()));
    ws.set_onmessage(Some(onmsg.as_ref().unchecked_ref()));
    ws.set_onclose(Some(onclose.as_ref().unchecked_ref()));
    onopen.forget();
    onmsg.forget();
    onclose.forget();
    with(|e| e.ws = Some(ws));
}

pub(super) fn schedule_reconnect() {
    let delay = with(|e| {
        let d = e.reconnect_ms;
        e.reconnect_ms = (e.reconnect_ms * 1.7).min(8000.0);
        d
    })
    .unwrap_or(1000.0);
    let cb = Closure::once_into_js(connect);
    let _ = web_sys::window()
        .unwrap()
        .set_timeout_with_callback_and_timeout_and_arguments_0(cb.unchecked_ref(), delay as i32);
}
