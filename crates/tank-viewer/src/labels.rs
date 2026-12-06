//! Map labels in an SVG layer above the canvas: people names in letter-spaced
//! small caps, place names in italic serif, river names curved along their course.

use tank_proto::observe::PeopleView;
use tank_proto::places::{FeatureKind, Places};
use wasm_bindgen::JsCast;
use web_sys::{Document, Element};

use crate::atlas::{self, LabelBox};
use crate::camera::Camera;

const SVG: &str = "http://www.w3.org/2000/svg";

struct PlaceLabel {
    el: Element,
    text: String,
    x: f32,
    y: f32,
    tiles: u32,
    kind: FeatureKind,
}

struct PeopleLabel {
    id: u64,
    el: Element,
    text: String,
}

pub struct Labels {
    doc: Document,
    world: Element,
    screen: Element,
    rivers: Vec<(Element, u32)>,
    places: Vec<PlaceLabel>,
    people: Vec<PeopleLabel>,
}

/// Where to letter an area: its centroid when that lies inside it, otherwise the tile
/// nearest the centroid with open room around it (a ring of sea has its centroid on land).
fn anchor(places: &Places, f: &tank_proto::places::Feature) -> (f32, f32) {
    let inside = |x: i32, y: i32| {
        x >= f.bbox.0 as i32
            && y >= f.bbox.1 as i32
            && x <= f.bbox.2 as i32
            && y <= f.bbox.3 as i32
            && places
                .area_at(x as u16, y as u16)
                .is_some_and(|a| a.id == f.id)
    };
    let (cx, cy) = (f.cx as i32, f.cy as i32);
    let roomy = |x: i32, y: i32, r: i32| {
        (-r..=r)
            .step_by(2)
            .all(|dy| (-r..=r).step_by(2).all(|dx| inside(x + dx, y + dy)))
    };
    if roomy(cx, cy, 2) {
        return (f.cx, f.cy);
    }
    let (x0, y0, x1, y1) = (
        f.bbox.0 as i32,
        f.bbox.1 as i32,
        f.bbox.2 as i32,
        f.bbox.3 as i32,
    );
    let mut best: Option<(i32, i32, i32)> = None;
    for r in [6, 4, 2, 0] {
        for y in (y0..=y1).step_by(2) {
            for x in (x0..=x1).step_by(2) {
                if !roomy(x, y, r) {
                    continue;
                }
                let d = (x - cx).pow(2) + (y - cy).pow(2);
                if best.is_none_or(|b| d < b.2) {
                    best = Some((x, y, d));
                }
            }
        }
        if best.is_some() {
            break;
        }
    }
    best.map(|b| (b.0 as f32 + 0.5, b.1 as f32 + 0.5))
        .unwrap_or((f.cx, f.cy))
}

fn el(doc: &Document, name: &str) -> Element {
    doc.create_element_ns(Some(SVG), name).expect("svg element")
}

impl Labels {
    pub fn new(container: &Element, places: &Places) -> Option<Labels> {
        let doc = web_sys::window()?.document()?;
        let svg = el(&doc, "svg");
        svg.set_attribute("class", "labels").ok()?;
        let defs = el(&doc, "defs");
        let world = el(&doc, "g");
        let screen = el(&doc, "g");
        svg.append_child(&defs).ok()?;
        svg.append_child(&world).ok()?;
        svg.append_child(&screen).ok()?;
        container.append_child(&svg).ok()?;
        // Rivers: a path per course, and text along it, in world coordinates.
        let mut rivers = Vec::new();
        for (id, pts) in places.river_courses() {
            let Some(f) = places.feature(id) else {
                continue;
            };
            let pid = format!("river-{id}");
            let path = el(&doc, "path");
            let d: String = pts
                .iter()
                .enumerate()
                .map(|(k, p)| format!("{}{:.2},{:.2}", if k == 0 { "M" } else { " L" }, p.0, p.1))
                .collect();
            path.set_attribute("id", &pid).ok()?;
            path.set_attribute("d", &d).ok()?;
            defs.append_child(&path).ok()?;
            let text = el(&doc, "text");
            text.set_attribute("class", "river-name").ok()?;
            let tp = el(&doc, "textPath");
            tp.set_attribute("href", &format!("#{pid}")).ok()?;
            tp.set_attribute("startOffset", "50%").ok()?;
            tp.set_attribute("text-anchor", "middle").ok()?;
            tp.set_text_content(Some(&f.name));
            text.append_child(&tp).ok()?;
            world.append_child(&text).ok()?;
            rivers.push((text, f.tiles));
        }
        let mut place_labels = Vec::new();
        for f in &places.features {
            if f.kind == FeatureKind::River {
                continue;
            }
            let t = el(&doc, "text");
            t.set_attribute(
                "class",
                if matches!(f.kind, FeatureKind::Sea | FeatureKind::Lake) {
                    "place-name water"
                } else {
                    "place-name"
                },
            )
            .ok()?;
            t.set_text_content(Some(&f.name));
            screen.append_child(&t).ok()?;
            let (x, y) = anchor(places, f);
            place_labels.push(PlaceLabel {
                el: t,
                text: f.name.clone(),
                x,
                y,
                tiles: f.tiles,
                kind: f.kind,
            });
        }
        Some(Labels {
            doc,
            world,
            screen,
            rivers,
            places: place_labels,
            people: Vec::new(),
        })
    }

    /// Keep one label element per people; names never change, so only add and remove.
    pub fn sync_people(&mut self, peoples: &[PeopleView]) {
        let live: Vec<&PeopleView> = peoples
            .iter()
            .filter(|p| p.dissolved.is_none() && p.population > 0)
            .collect();
        self.people.retain(|l| {
            let keep = live.iter().any(|p| p.id == l.id);
            if !keep {
                l.el.remove();
            }
            keep
        });
        // Short names, lengthened where two living peoples would read the same.
        let names = atlas::short_names(
            &live
                .iter()
                .map(|p| (p.id, p.name.as_str()))
                .collect::<Vec<_>>(),
        );
        for l in &mut self.people {
            if let Some((_, n)) = names.iter().find(|(id, _)| *id == l.id)
                && *n != l.text
            {
                l.text = n.clone();
                l.el.set_text_content(Some(n));
            }
        }
        for (p, (_, text)) in live.into_iter().zip(names) {
            if !self.people.iter().any(|l| l.id == p.id) {
                let t = el(&self.doc, "text");
                let _ = t.set_attribute("class", "people-name");
                t.set_text_content(Some(&text));
                let _ = self.screen.append_child(&t);
                self.people.push(PeopleLabel {
                    id: p.id,
                    el: t,
                    text,
                });
            }
        }
    }

    /// Position everything for this camera. `people_alpha` / `place_alpha` fade with zoom.
    pub fn update(
        &mut self,
        cam: &Camera,
        peoples: &[PeopleView],
        show_people: bool,
        show_places: bool,
        near: f32,
    ) {
        let z = cam.zoom as f32;
        let (w, h) = (cam.w as f32, cam.h as f32);
        let (tx, ty) = (w / 2.0 - cam.cx as f32 * z, h / 2.0 - cam.cy as f32 * z);
        let _ = self
            .world
            .set_attribute("transform", &format!("matrix({z},0,0,{z},{tx},{ty})"));
        // Rivers: readable size whatever the zoom, shown once there is room.
        for (t, tiles) in &self.rivers {
            let visible = show_places && (*tiles as f32 * z) > 260.0;
            let _ = t.set_attribute("font-size", &format!("{:.3}", 12.5 / z));
            let _ = t.set_attribute("opacity", if visible { "0.9" } else { "0" });
        }
        let mut boxes: Vec<LabelBox> = Vec::new();
        let mut items: Vec<(Element, f32, f32, f32, f32)> = Vec::new();
        if show_people {
            for l in &self.people {
                let Some(p) = peoples.iter().find(|p| p.id == l.id) else {
                    continue;
                };
                let size =
                    (11.0 + 4.0 * ((p.population as f32 / 8.0).max(1.0)).log2()).clamp(12.0, 26.0);
                let (sx, sy) = cam.world_to_screen(p.centre.0 as f64, p.centre.1 as f64);
                let alpha = (1.0 - near * 0.85).clamp(0.0, 1.0);
                let width = atlas::text_width(&l.text, size, true) * 1.3;
                boxes.push(LabelBox {
                    x: sx as f32,
                    y: sy as f32,
                    w: width,
                    h: size,
                    priority: 1000.0 + p.population as f32,
                });
                items.push((l.el.clone(), sx as f32, sy as f32, size, alpha));
            }
        }
        if show_places {
            for p in &self.places {
                let area = p.tiles as f32 * z * z;
                let wanted = match p.kind {
                    FeatureKind::Sea => area > 1.0,
                    _ => area > 9000.0 && area < 4_000_000.0,
                };
                let size = if p.kind == FeatureKind::Sea {
                    17.0
                } else {
                    13.5
                };
                let (sx, sy) = cam.world_to_screen(p.x as f64, p.y as f64);
                let (sx, sy) = (sx as f32, sy as f32);
                let on_screen = sx > -200.0 && sy > -50.0 && sx < w + 200.0 && sy < h + 50.0;
                let alpha = if wanted && on_screen { 0.85 } else { 0.0 };
                let width = atlas::text_width(&p.text, size, false);
                boxes.push(LabelBox {
                    x: sx,
                    y: sy,
                    w: width,
                    h: size,
                    priority: if alpha > 0.0 {
                        p.tiles as f32 / 100.0
                    } else {
                        -1.0
                    },
                });
                items.push((p.el.clone(), sx, sy, size, alpha));
            }
        }
        let shown = atlas::place(&boxes);
        for (k, (e, x, y, size, alpha)) in items.into_iter().enumerate() {
            let a = if shown[k] { alpha } else { 0.0 };
            let _ = e.set_attribute("transform", &format!("translate({x:.1},{y:.1})"));
            let _ = e.set_attribute("font-size", &format!("{size:.1}"));
            let _ = e.set_attribute("opacity", &format!("{a:.2}"));
        }
        // Hide labels for peoples or places when their layer is off.
        if !show_people {
            for l in &self.people {
                let _ = l.el.set_attribute("opacity", "0");
            }
        }
        if !show_places {
            for p in &self.places {
                let _ = p.el.set_attribute("opacity", "0");
            }
        }
    }

    pub fn set_visible(&self, visible: bool) {
        if let Some(svg) = self
            .world
            .parent_node()
            .and_then(|n| n.dyn_into::<Element>().ok())
        {
            let _ = svg.set_attribute("style", if visible { "" } else { "display:none" });
        }
    }
}
