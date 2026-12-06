//! Pointer, wheel and key input; the URL hash; asking for the control token.

use super::*;

pub(super) fn install_input(canvas: &HtmlCanvasElement) {
    let c2 = canvas.clone();
    let down =
        Closure::<dyn FnMut(web_sys::PointerEvent)>::new(move |ev: web_sys::PointerEvent| {
            let _ = c2.set_pointer_capture(ev.pointer_id());
            let (x, y) = (ev.offset_x() as f64, ev.offset_y() as f64);
            with(|e| {
                e.any_input();
                let p = &mut e.pointers;
                p.down.retain(|d| d.0 != ev.pointer_id());
                p.down.push((ev.pointer_id(), x, y));
                if p.down.len() == 1 {
                    p.start = Some((x, y, now()));
                    p.moved = 0.0;
                } else {
                    p.start = None;
                    p.pinch = None;
                }
            });
        });
    let mv = Closure::<dyn FnMut(web_sys::PointerEvent)>::new(move |ev: web_sys::PointerEvent| {
        let (x, y) = (ev.offset_x() as f64, ev.offset_y() as f64);
        with(|e| {
            let Some(idx) = e.pointers.down.iter().position(|d| d.0 == ev.pointer_id()) else {
                return;
            };
            let (_, ox, oy) = e.pointers.down[idx];
            e.pointers.down[idx] = (ev.pointer_id(), x, y);
            if e.pointers.down.len() == 1 {
                e.pointers.moved += (x - ox).hypot(y - oy);
                if e.pointers.moved > 4.0 {
                    e.pan(x - ox, y - oy);
                }
            } else if e.pointers.down.len() == 2 {
                let (a, b) = (e.pointers.down[0], e.pointers.down[1]);
                let dist = (a.1 - b.1).hypot(a.2 - b.2);
                let mid = ((a.1 + b.1) / 2.0, (a.2 + b.2) / 2.0);
                if let Some(prev) = e.pointers.pinch
                    && let Some(cam) = &mut e.cam
                {
                    let f = dist / prev.max(1.0);
                    let anchor = cam.screen_to_world(mid.0, mid.1);
                    let z = cam.zoom * f;
                    cam.set_view(cam.cx, cam.cy, z);
                    let now = cam.screen_to_world(mid.0, mid.1);
                    let (cx, cy, zz) = (
                        cam.cx + anchor.0 - now.0,
                        cam.cy + anchor.1 - now.1,
                        cam.zoom,
                    );
                    cam.set_view(cx, cy, zz);
                }
                e.pointers.pinch = Some(dist);
            }
        });
    });
    let up = Closure::<dyn FnMut(web_sys::PointerEvent)>::new(move |ev: web_sys::PointerEvent| {
        let (x, y) = (ev.offset_x() as f64, ev.offset_y() as f64);
        with(|e| {
            let was_single = e.pointers.down.len() == 1;
            e.pointers.down.retain(|d| d.0 != ev.pointer_id());
            if e.pointers.down.len() < 2 {
                e.pointers.pinch = None;
            }
            if was_single
                && let Some((_, _, t0)) = e.pointers.start.take()
                && e.pointers.moved <= 4.0
                && now() - t0 < 600.0
                && let Some(id) = e.pick(x, y)
            {
                e.select(id);
            }
        });
    });
    let wheel = Closure::<dyn FnMut(web_sys::WheelEvent)>::new(move |ev: web_sys::WheelEvent| {
        ev.prevent_default();
        let (x, y) = (ev.offset_x() as f64, ev.offset_y() as f64);
        let dy = match ev.delta_mode() {
            1 => ev.delta_y() * 30.0,
            2 => ev.delta_y() * 300.0,
            _ => ev.delta_y(),
        };
        with(|e| {
            e.any_input();
            if let Some(c) = &mut e.cam {
                c.zoom_at(x, y, (-dy * 0.0018).exp());
            }
        });
    });
    let key =
        Closure::<dyn FnMut(web_sys::KeyboardEvent)>::new(move |ev: web_sys::KeyboardEvent| {
            if ev.ctrl_key() || ev.meta_key() || ev.alt_key() {
                return;
            }
            if let Some(t) = ev.target()
                && let Ok(el) = t.dyn_into::<web_sys::HtmlElement>()
            {
                let tag = el.tag_name();
                if tag == "INPUT" || tag == "TEXTAREA" || tag == "SELECT" {
                    return;
                }
            }
            let handled = with(|e| {
                let k = ev.key();
                if k != "a" && k != "A" {
                    e.any_input();
                }
                match k.as_str() {
                    " " => e.toggle_pause(),
                    "." => e.step(),
                    "]" => e.shift_speed(true),
                    "[" => e.shift_speed(false),
                    "ArrowLeft" | "h" => e.pan(90.0, 0.0),
                    "ArrowRight" | "l" => e.pan(-90.0, 0.0),
                    "ArrowUp" | "k" => e.pan(0.0, 90.0),
                    "ArrowDown" | "j" => e.pan(0.0, -90.0),
                    "+" | "=" => e.zoom_center(1.5),
                    "-" | "_" => e.zoom_center(1.0 / 1.5),
                    "a" | "A" => {
                        let on = !e.ambient.on;
                        e.set_ambient(on);
                    }
                    "m" | "M" => e.ui.almanac_open.update(|o| *o = !*o),
                    "f" | "F" => {
                        let on = !e.ui.following.get_untracked();
                        e.set_follow(on);
                    }
                    "Escape" => e.deselect(),
                    _ => return false,
                }
                true
            })
            .unwrap_or(false);
            if handled {
                ev.prevent_default();
            }
        });
    canvas.set_onpointerdown(Some(down.as_ref().unchecked_ref()));
    canvas.set_onpointermove(Some(mv.as_ref().unchecked_ref()));
    canvas.set_onpointerup(Some(up.as_ref().unchecked_ref()));
    canvas.set_onpointercancel(Some(up.as_ref().unchecked_ref()));
    let opts = web_sys::AddEventListenerOptions::new();
    opts.set_passive(false);
    let _ = canvas.add_event_listener_with_callback_and_add_event_listener_options(
        "wheel",
        wheel.as_ref().unchecked_ref(),
        &opts,
    );
    let _ = web_sys::window()
        .unwrap()
        .add_event_listener_with_callback("keydown", key.as_ref().unchecked_ref());
    down.forget();
    mv.forget();
    up.forget();
    wheel.forget();
    key.forget();
}

pub(super) fn parse_hash(ui: &Ui) -> UrlView {
    let hash = web_sys::window()
        .and_then(|w| w.location().hash().ok())
        .unwrap_or_default();
    let mut v = UrlView::default();
    for kv in hash.trim_start_matches('#').split('&') {
        let mut it = kv.splitn(2, '=');
        let (k, val) = (it.next().unwrap_or(""), it.next().unwrap_or(""));
        match k {
            "x" => v.x = val.parse().ok(),
            "y" => v.y = val.parse().ok(),
            "z" => v.z = val.parse().ok(),
            "follow" => v.follow = val.parse().ok(),
            "sel" => v.sel = val.parse().ok(),
            "ambient" => v.ambient = val == "1",
            "back" => v.back = val.parse().ok(),
            "page" => {
                if let Some(p) = Page::from_slug(val) {
                    ui.page.set(p);
                }
            }
            _ => {}
        }
    }
    v
}

pub(super) fn ask_token() -> Option<String> {
    let t = web_sys::window()?
        .prompt_with_message("This tank needs a control token to pause or change speed:")
        .ok()??;
    let t = t.trim().to_string();
    if t.is_empty() {
        return None;
    }
    if let Some(s) = storage() {
        let _ = s.set_item(&token_key(), &t);
    }
    Some(t)
}
