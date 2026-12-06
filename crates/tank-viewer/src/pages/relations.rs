//! The relations page: a card per people and the map of relations between them.

use super::*;

pub(super) fn people_card(ui: Ui, p: PeopleView, all: &[PeopleView]) -> impl IntoView {
    let hue = color::css(crate::atlas::wash(p.hue));
    let ink = color::css(color::lineage(p.hue));
    let origin = match p.origin {
        Origin::Founded => format!("Came together in {}", when(ui, p.founded)),
        Origin::SplitFrom(f) => format!(
            "Broke away from {} in {}",
            people_name(all, f),
            when(ui, p.founded)
        ),
    };
    let relations: Vec<String> = p
        .relations
        .iter()
        .map(|r| {
            format!(
                "{} {} since {}",
                relation_words(r.state),
                people_name(all, r.other),
                when(ui, r.since)
            )
        })
        .collect();
    let at_war = p.relations.iter().any(|r| r.state == RelationState::War);
    let lineages: Vec<(String, u32)> = p
        .lineages
        .iter()
        .map(|&(r, n)| (names::family(r), n))
        .collect();
    let total: u32 = lineages.iter().map(|l| l.1).sum::<u32>().max(1);
    let id = p.id;
    let centre = (p.centre.0 as u16, p.centre.1 as u16);
    view! {
        <section class="people-card" class:war=at_war>
            <div class="banner" style=format!("background:{hue};border-color:{ink}")></div>
            <h2 class="people-name" on:click=move |_| { engine::with(|e| e.go_to(Some(centre), vec![id])); }>{p.name.clone()}</h2>
            <p class="note">{origin}</p>
            <div class="people-stats">
                <span><span class="num">{p.population}</span>" souls"</span>
                <span inner_html=charts::spark(&p.population_history.iter().map(|&v| v as f32).collect::<Vec<_>>(), 80.0, 18.0)></span>
                <span><span class="num">{p.territory_cells * 16}</span>" tiles of land"</span>
            </div>
            <div class="people-stats">
                <span>"wealth per head "<span class="num">{format!("{:.1}", p.wealth_per_head)}</span></span>
                <span>"inequality "<span class="num">{format!("{:.2}", p.gini)}</span></span>
            </div>
            <div class="people-stats">
                <span>"sharing "<span class="num">{format!("{:.2}", p.sharing_rate)}</span>"/day"</span>
                <span>"trading "<span class="num">{format!("{:.2}", p.exchange_rate)}</span>"/day"</span>
            </div>
            {(!relations.is_empty()).then(|| view! {
                <ul class="relations">{relations.into_iter().map(|r| view! { <li>{r}</li> }).collect_view()}</ul>
            })}
            {p.chief.map(|c| view! {
                <p>"Holds "<a href="#" class="person-link" on:click=move |ev| { ev.prevent_default(); engine::with(|e| e.select(c)); }>{names::given(c)}</a>" in esteem: their candidate chief."</p>
            })}
            <div class="lineage-bar">
                {lineages.into_iter().enumerate().map(|(k, (name, n))| view! {
                    <span class="lb-seg" style=format!("width:{:.1}%;opacity:{:.2}", n as f32 / total as f32 * 100.0, 1.0 - k as f32 * 0.15) title=format!("{name}: {n}")></span>
                }).collect_view()}
            </div>
        </section>
    }
}

pub(super) fn relations_svg(
    peoples: &[PeopleView],
    routes: &[tank_proto::observe::Route],
    land: &[(u16, u16, u16)],
    step: f32,
    map_w: f32,
    map_h: f32,
) -> String {
    // Side margins leave room for names at the island's edge.
    let (mx, my) = (44.0f32, 10.0f32);
    let (w, h) = (360.0f32, 280.0 * map_h / map_w.max(1.0) + 2.0 * my);
    let sx = |x: f32| mx + x / map_w * (w - 2.0 * mx);
    let sy = |y: f32| my + y / map_h * (h - 2.0 * my);
    let living: Vec<&PeopleView> = peoples.iter().filter(|p| p.dissolved.is_none()).collect();
    let names = crate::atlas::short_names(
        &living
            .iter()
            .map(|p| (p.id, p.name.as_str()))
            .collect::<Vec<_>>(),
    );
    let mut s = String::new();
    // The island, faintly, so the peoples sit where they live.
    let k = (w - 2.0 * mx) / map_w;
    s.push_str(&format!(
        r#"<g fill="{}" fill-opacity="0.55">"#,
        color::css(color::PAPER_SHADE)
    ));
    for &(x, y, len) in land {
        s.push_str(&format!(
            r#"<rect x="{:.1}" y="{:.1}" width="{:.1}" height="{:.1}"/>"#,
            sx(x as f32),
            sy(y as f32),
            len as f32 * k + 0.3,
            step * k + 0.3
        ));
    }
    s.push_str("</g>");
    // Every exchange route, faintly; formal relations are drawn over them.
    let soft = color::css(color::INK_SOFT);
    for r in routes {
        let total: f32 = r.a_to_b.iter().chain(r.b_to_a.iter()).sum();
        let (Some(p), Some(q)) = (
            living.iter().find(|p| p.id == r.a),
            living.iter().find(|p| p.id == r.b),
        ) else {
            continue;
        };
        if total < 0.01 {
            continue;
        }
        s.push_str(&format!(
            r#"<line x1="{:.1}" y1="{:.1}" x2="{:.1}" y2="{:.1}" stroke="{soft}" stroke-opacity="0.5" stroke-width="{:.1}"><title>{} and {}: {:.2} a day</title></line>"#,
            sx(p.centre.0),
            sy(p.centre.1),
            sx(q.centre.0),
            sy(q.centre.1),
            (0.6 + total * 3.0).min(3.0),
            p.name,
            q.name,
            total
        ));
    }
    let ink = color::css(color::INK);
    let blood = color::css(color::BLOOD);
    for p in &living {
        for r in &p.relations {
            if r.other < p.id {
                continue;
            }
            let Some(q) = living.iter().find(|q| q.id == r.other) else {
                continue;
            };
            let (x1, y1, x2, y2) = (
                sx(p.centre.0),
                sy(p.centre.1),
                sx(q.centre.0),
                sy(q.centre.1),
            );
            match r.state {
                RelationState::Trading => {
                    let wd = 1.0 + (p.exchange_rate + q.exchange_rate) * 4.0;
                    s.push_str(&format!(r#"<line x1="{x1:.1}" y1="{y1:.1}" x2="{x2:.1}" y2="{y2:.1}" stroke="{ink}" stroke-width="{:.1}" stroke-opacity="0.7"/>"#, wd.min(5.0)));
                }
                RelationState::Allied => {
                    s.push_str(&format!(r##"<line x1="{x1:.1}" y1="{y1:.1}" x2="{x2:.1}" y2="{y2:.1}" stroke="{ink}" stroke-width="4"/><line x1="{x1:.1}" y1="{y1:.1}" x2="{x2:.1}" y2="{y2:.1}" stroke="{paper}" stroke-width="1.6"/>"##, paper = color::css(color::PAPER)));
                }
                RelationState::War => {
                    s.push_str(&format!(r#"<line x1="{x1:.1}" y1="{y1:.1}" x2="{x2:.1}" y2="{y2:.1}" stroke="{blood}" stroke-width="2.4" stroke-dasharray="2 2.5"/>"#));
                }
                RelationState::Neutral => {}
            }
        }
    }
    for (p, (_, short)) in living.iter().zip(&names) {
        let r = 3.0 + (p.population as f32).sqrt() * 0.9;
        s.push_str(&format!(
            r#"<circle cx="{:.1}" cy="{:.1}" r="{r:.1}" fill="{}" stroke="{ink}" stroke-width="0.8"><title>{}: {} souls</title></circle><text x="{:.1}" y="{:.1}" class="tick" text-anchor="middle">{}</text>"#,
            sx(p.centre.0),
            sy(p.centre.1),
            color::css(crate::atlas::wash(p.hue)),
            p.name,
            p.population,
            sx(p.centre.0),
            sy(p.centre.1) + r + 9.0,
            short
        ));
    }
    format!(r#"<svg viewBox="0 0 {w} {h}" width="100%" class="relations-map" role="img">{s}</svg>"#)
}

#[component]
pub fn RelationsPage(ui: Ui) -> impl IntoView {
    view! {
        {move || {
            let peoples = ui.peoples.get();
            if !peoples.iter().any(|p| p.dissolved.is_none()) {
                return ().into_any();
            }
            let (mw, mh) = ui.calendar.get().map(|_| (256.0, 256.0)).unwrap_or((256.0, 256.0));
            let mw = engine::with(|e| e.map_size()).flatten().map(|m| m.0).unwrap_or(mw);
            let mh = engine::with(|e| e.map_size()).flatten().map(|m| m.1).unwrap_or(mh);
            let land = engine::with(|e| e.land_runs(2)).unwrap_or_default();
            let formal = peoples.iter().any(|p| p.dissolved.is_none() && p.relations.iter().any(|r| r.state != RelationState::Neutral));
            view! {
                <section class="relations-page">
                    <h2>"Relations"</h2>
                    <p class="note">"Ink joins those who trade; double line, allies; hatched red, war; faint lines, occasional exchange."</p>
                    <div inner_html=relations_svg(&peoples, &ui.routes.get(), &land, 2.0, mw, mh)></div>
                    {(!formal).then(|| view! {
                        <p class="note small">"No formal trade, alliance or war yet; faint lines show occasional exchanges."</p>
                    })}
                </section>
            }.into_any()
        }}
    }
}
