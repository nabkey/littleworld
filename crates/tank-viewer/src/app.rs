//! The almanac and masthead (Leptos). Reads signals the engine updates; sends commands
//! through `engine::with`.

use leptos::prelude::*;
use tank_proto::{BodyDetail, Relation, Speed, names};

use crate::color;
use crate::engine::{self, Conn, Page, SPEEDS, Ui};
use crate::prose;

mod person;

use person::PersonPage;

#[component]
pub fn App() -> impl IntoView {
    let ui = Ui::new();
    let canvas = NodeRef::<leptos::html::Canvas>::new();
    let started = StoredValue::new(false);
    Effect::new(move |_| {
        if let Some(c) = canvas.get()
            && !started.get_value()
        {
            started.set_value(true);
            engine::start(c, ui);
        }
    });
    view! {
        <div class="app" class:ambient=move || ui.ambient.get()>
            <canvas class="map" node_ref=canvas></canvas>
            <Masthead ui=ui />
            <Notices ui=ui />
            <Almanac ui=ui />
            {move || ui.look_back.get().and_then(|k| ui.calendar.get().map(|c| view! {
                <div class="overprint">{format!("Year {}", c.date(k).year)}</div>
            }))}
            {move || ui.caption.get().map(|c| view! { <div class="caption">{c}</div> })}
            <div class="ambient-line">
                {move || ui.date.get().map(|d| format!("{} {}", prose::season_symbol(d.season), prose::date_short(&d)))}
            </div>
        </div>
    }
}

fn speed_label(s: Speed) -> &'static str {
    match s {
        Speed::Paused => "paused",
        Speed::Live(1) => "1×",
        Speed::Live(2) => "2×",
        Speed::Live(4) => "4×",
        Speed::Live(8) => "8×",
        Speed::Live(16) => "16×",
        Speed::Live(32) => "32×",
        Speed::Live(_) => "fast",
        Speed::Max => "max",
    }
}

fn thousands(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

#[component]
fn Masthead(ui: Ui) -> impl IntoView {
    let paused = move || ui.speed.get() == Speed::Paused;
    view! {
        <header class="masthead">
            <div class="run">{move || ui.run_name.get()}</div>
            <div class="date">
                {move || ui.date.get().map(|d| view! {
                    <span class="season" title=d.season_name()>{prose::season_symbol(d.season)}</span>
                    <span class="when">{prose::date_short(&d)}</span>
                    <span class="day">{format!("day {}", d.day)}</span>
                })}
                {move || {
                    let level = ui.plenty.get();
                    (level > 0.0).then(|| {
                        let (label, title) = if level >= 1.0 {
                            ("The Age of Plenty".to_string(), "Living costs less, and one parent is enough, until people show they can feed and replace themselves")
                        } else {
                            (format!("Plenty waning · {:.0}%", level * 100.0), "People are feeding and replacing themselves, so living is growing dearer and pairs are needed to breed")
                        };
                        view! { <span class="plenty" title=title>{label}</span> }
                    })
                }}
            </div>
            <div class="vitals">
                <span class="pop">
                    <span class="num">{move || thousands(ui.population.get() as u64)}</span>
                    " souls"
                </span>
                <span class="controls">
                    <button class="play" title="Play or pause (space)"
                        on:click=move |_| { engine::with(|e| e.toggle_pause()); }>
                        {move || if paused() { "▶" } else { "❚❚" }}
                    </button>
                    <button title="Step one tick (.)" disabled=move || !paused()
                        on:click=move |_| { engine::with(|e| e.step()); }>"step"</button>
                    <span class="speeds">
                        {SPEEDS[1..].iter().map(|&s| view! {
                            <button class:on=move || ui.speed.get() == s
                                on:click=move |_| { engine::with(|e| e.set_speed(s)); }>
                                {speed_label(s)}
                            </button>
                        }).collect_view()}
                    </span>
                </span>
                <span class="tps" title="Simulation ticks per second">
                    {move || if paused() { "paused".to_string() } else { format!("{:.0} t/s", ui.tps.get()) }}
                </span>
            </div>
            <div class="actions">
                <LayersPopover ui=ui />
                <button title="Ambient mode (a)" on:click=move |_| { engine::with(|e| e.set_ambient(true)); }>"Ambient"</button>
                <button title="Show or hide the almanac (m)"
                    on:click=move |_| ui.almanac_open.update(|o| *o = !*o)>"Almanac"</button>
                <button title="Map key and shortcuts"
                    on:click=move |_| {
                        let cur = ui.page.get_untracked();
                        if cur == Page::Key && ui.almanac_open.get_untracked() {
                            ui.page.set(ui.prev_page.get_untracked());
                        } else {
                            if cur != Page::Person && cur != Page::Key {
                                ui.prev_page.set(cur);
                            }
                            ui.page.set(Page::Key);
                            ui.almanac_open.set(true);
                        }
                    }>"?"</button>
            </div>
        </header>
    }
}

#[component]
fn LayersPopover(ui: Ui) -> impl IntoView {
    let open = RwSignal::new(false);
    view! {
        <div class="layers-wrap">
            <button title="Toggle map overlays" class:on=move || open.get()
                on:click=move |_| open.update(|o| *o = !*o)>"Layers"</button>
            {move || open.get().then(|| view! {
                <div class="layers-pop">
                    <h3>"Map layers"</h3>
                    <LayerToggles ui=ui />
                </div>
            })}
        </div>
    }
}

#[component]
fn Notices(ui: Ui) -> impl IntoView {
    view! {
        {move || match ui.conn.get() {
            Conn::Connecting => Some(view! { <div class="pill">"Finding the tank…"</div> }.into_any()),
            Conn::Painting => Some(view! { <div class="pill">"Painting the map…"</div> }.into_any()),
            Conn::Reconnecting => Some(view! { <div class="pill quiet">"Reconnecting…"</div> }.into_any()),
            Conn::Mismatch(msg) => Some(view! {
                <div class="mismatch">
                    <h2>"This viewer and the tank don't speak the same language"</h2>
                    <p>{msg}</p>
                    <p>"Rebuild the viewer (scripts/build-viewer.sh) or update the server, then reload."</p>
                </div>
            }.into_any()),
            Conn::Live => None,
        }}
        {move || ui.notice.get().map(|n| view! {
            <div class="pill notice">
                {n}
                <button class="x" on:click=move |_| ui.notice.set(None)>"×"</button>
            </div>
        })}
    }
}

#[component]
fn Almanac(ui: Ui) -> impl IntoView {
    let label = |p: Page| match p {
        Page::Chronicle => "Chronicle",
        Page::Evolution => "Evolution",
        Page::Society => "Society",
        Page::Economy => "Economy",
        Page::Census => "Census",
        Page::Person => "Person",
        Page::Key => "Key",
    };
    view! {
        <aside class="almanac" class:closed=move || !ui.almanac_open.get()>
            <nav class="tabs">
                {Page::TABS.iter().map(|&p| view! {
                    <button class:active=move || ui.page.get() == p on:click=move |_| ui.page.set(p)>{label(p)}</button>
                }).collect_view()}
                <button class="close" title="Close (m)" on:click=move |_| ui.almanac_open.set(false)>"×"</button>
            </nav>
            <div class="page">
                {move || match ui.page.get() {
                    Page::Key => view! {
                        <button class="page-back" on:click=move |_| ui.page.set(ui.prev_page.get_untracked())>"← Back"</button>
                        <KeyPage ui=ui />
                    }.into_any(),
                    Page::Person => view! {
                        <button class="page-back" on:click=move |_| ui.page.set(ui.prev_page.get_untracked())>"← Back"</button>
                        <PersonPage ui=ui />
                    }.into_any(),
                    Page::Chronicle => view! { <crate::pages::ChroniclePage ui=ui /> }.into_any(),
                    Page::Evolution => view! { <crate::pages::EvolutionPage ui=ui /> }.into_any(),
                    Page::Society => view! { <crate::pages::SocietyPage ui=ui /> }.into_any(),
                    Page::Economy => view! { <crate::pages::EconomyPage ui=ui /> }.into_any(),
                    Page::Census => view! { <crate::pages::CensusPage ui=ui /> }.into_any(),
                }}
            </div>
        </aside>
    }
}

#[component]
fn LayerToggles(ui: Ui) -> impl IntoView {
    type Get = fn(&crate::engine::Layers) -> bool;
    type Set = fn(&mut crate::engine::Layers, bool);
    let rows: [(&'static str, &'static str, Get, Set); 13] = [
        (
            "Territories",
            "Each people's land as a watercolour wash, inked where peoples meet.",
            |l| l.territories,
            |l, v| l.territories = v,
        ),
        (
            "People names",
            "Names of peoples, larger for larger peoples.",
            |l| l.people_labels,
            |l, v| l.people_labels = v,
        ),
        (
            "Place names",
            "Seas, rivers, woods, fields and mountains.",
            |l| l.place_names,
            |l, v| l.place_names = v,
        ),
        (
            "Trade routes",
            "Ink lines between trading peoples; beads show what flows which way: gold grain, berry fruit, slate ore.",
            |l| l.routes,
            |l, v| l.routes = v,
        ),
        (
            "War fronts",
            "Red hatching where peoples at war have spilled blood.",
            |l| l.fronts,
            |l, v| l.fronts = v,
        ),
        (
            "Bounties",
            "Blooms where rich food has appeared that only two or more can work together.",
            |l| l.bounties,
            |l, v| l.bounties = v,
        ),
        (
            "Stores",
            "Gold rings where food is kept in the hills, larger for more.",
            |l| l.stores,
            |l, v| l.stores = v,
        ),
        (
            "Violence",
            "Marks where someone was killed, fading over twenty days.",
            |l| l.violence,
            |l, v| l.violence = v,
        ),
        (
            "Worn paths",
            "Footpaths trampled into the ground by travellers; walking them costs less energy.",
            |l| l.paths,
            |l, v| l.paths = v,
        ),
        (
            "Rustling",
            "Live ripples of sound from movement, gathering, fighting and calls.",
            |l| l.sound,
            |l, v| l.sound = v,
        ),
        (
            "Food aroma",
            "Scent plumes drifting outward from bounties and cached food.",
            |l| l.aroma,
            |l, v| l.aroma = v,
        ),
        (
            "Death scent",
            "Lingering danger scent around recent violence and deaths.",
            |l| l.death,
            |l, v| l.death = v,
        ),
        (
            "Shelter",
            "Winter shelter and warmth from mountain caves, forest canopy and huddling.",
            |l| l.shelter,
            |l, v| l.shelter = v,
        ),
    ];
    view! {
        <div class="layers">
            {rows.into_iter().map(|(name, note, get, set)| view! {
                <label class="layer">
                    <input type="checkbox" prop:checked=move || get(&ui.layers.get())
                        on:change=move |ev| {
                            let on = event_target_checked(&ev);
                            ui.layers.update(|l| set(l, on));
                            engine::with(|e| e.refresh_territory());
                        } />
                    <span class="key-text"><span class="key-label">{name}</span><span class="key-note">{note}</span></span>
                </label>
            }).collect_view()}
        </div>
    }
}

// ---------------------------------------------------------------- SVG marks (same shapes as the shaders)

pub fn figure_svg(hue: color::Rgb, size: u32) -> String {
    format!(
        r#"<svg viewBox="-1.1 -1.1 2.2 2.2" width="{size}" height="{size}" aria-hidden="true"><path d="M -0.26 -0.12 L 0.26 -0.12 L 0.58 0.85 L -0.58 0.85 Z" fill="{h}" stroke="{ink}" stroke-width="0.11" stroke-linejoin="round"/><circle cx="0" cy="-0.48" r="0.3" fill="{h}" stroke="{ink}" stroke-width="0.11"/></svg>"#,
        h = color::css(hue),
        ink = color::css(color::INK)
    )
}

fn dash_array(token: u8, r: f32) -> String {
    let c = std::f32::consts::TAU * r;
    let seg = |n: f32, parts: &[f32]| -> String {
        parts
            .iter()
            .map(|p| format!("{:.3}", p * c / n))
            .collect::<Vec<_>>()
            .join(" ")
    };
    match token {
        2 => seg(6.0, &[0.7, 0.3]),
        3 => seg(6.0, &[0.5, 0.15, 0.1, 0.25]),
        4 => seg(16.0, &[0.35, 0.65]),
        6 => seg(5.0, &[0.45, 0.1, 0.07, 0.1, 0.07, 0.21]),
        7 => seg(6.0, &[0.16, 0.84]),
        _ => "none".into(),
    }
}

pub fn signal_svg(token: u8) -> String {
    let ink = color::css(color::INK_SOFT);
    let ring = |r: f32| {
        format!(
            r#"<circle r="{r}" fill="none" stroke="{ink}" stroke-width="0.07" stroke-dasharray="{}"/>"#,
            dash_array(token, r)
        )
    };
    let body = match token {
        5 => format!("{}{}", ring(0.7), ring(0.55)),
        8 => {
            let pts: Vec<String> = (0..=72)
                .map(|i| {
                    let a = i as f32 / 72.0 * std::f32::consts::TAU;
                    let r = 0.65 + (a * 9.0).sin() * 0.06;
                    format!("{:.3},{:.3}", r * a.cos(), r * a.sin())
                })
                .collect();
            format!(
                r#"<polyline points="{}" fill="none" stroke="{ink}" stroke-width="0.07"/>"#,
                pts.join(" ")
            )
        }
        _ => ring(0.7),
    };
    format!(r#"<svg viewBox="-1 -1 2 2" width="34" height="34" aria-hidden="true">{body}</svg>"#)
}

fn mark_svg(kind: &str) -> String {
    let ink = color::css(color::INK);
    let inner = match kind {
        "dot" => format!(
            r#"<circle r="0.5" fill="{}" stroke="{ink}" stroke-width="0.14"/>"#,
            color::css(color::lineage(2.0))
        ),
        "grain" => format!(
            r#"<g stroke="{g}" stroke-width="0.12" fill="{g}"><line x1="0" y1="0.8" x2="0.05" y2="-0.2"/><ellipse cx="0.05" cy="-0.45" rx="0.2" ry="0.38"/></g>"#,
            g = color::css(color::GRAIN)
        ),
        "fruit" => format!(
            r#"<g fill="{f}" stroke="{ink}" stroke-width="0.08"><circle cx="-0.3" cy="0.15" r="0.32"/><circle cx="0.3" cy="-0.12" r="0.32"/></g>"#,
            f = color::css(color::FRUIT)
        ),
        "ore" => format!(
            r#"<path d="M0 -0.5 L0.6 0 L0 0.5 L-0.6 0 Z" fill="{o}" stroke="{ink}" stroke-width="0.08"/>"#,
            o = color::css(color::ORE)
        ),
        "gather" => format!(
            r#"<g stroke="{g}" stroke-width="0.14" stroke-linecap="round"><line x1="0" y1="0.7" x2="-0.45" y2="-0.55"/><line x1="0" y1="0.7" x2="0" y2="-0.7"/><line x1="0" y1="0.7" x2="0.45" y2="-0.55"/><line x1="-0.3" y1="0.2" x2="0.3" y2="0.2"/></g>"#,
            g = color::css(color::GRAIN)
        ),
        "give" => format!(
            r#"<path d="M -0.85 0.4 Q 0 -0.75 0.85 0.4" fill="none" stroke="{l}" stroke-width="0.07"/><circle cx="0.15" cy="-0.15" r="0.16" fill="{f}"/>"#,
            l = color::css(color::mix(color::INK_SOFT, color::FRUIT, 0.7)),
            f = color::css(color::FRUIT)
        ),
        "strike" => {
            let pts: Vec<String> = (0..16)
                .map(|i| {
                    let a = i as f32 / 16.0 * std::f32::consts::TAU;
                    let r = if i % 2 == 0 { 0.8 } else { 0.28 };
                    format!("{:.3},{:.3}", r * a.cos(), r * a.sin())
                })
                .collect();
            format!(
                r#"<polygon points="{}" fill="{b}" stroke="{ink}" stroke-width="0.06"/>"#,
                pts.join(" "),
                b = color::css(color::BLOOD)
            )
        }
        "bloom" => {
            let petals: String = (0..5).map(|i| {
                let a = i as f32 / 5.0 * 360.0;
                format!(r#"<ellipse cx="0" cy="-0.38" rx="0.18" ry="0.32" transform="rotate({a})"/>"#)
            }).collect();
            format!(
                r#"<g fill="{g}" stroke="{ink}" stroke-width="0.06">{petals}</g>"#,
                g = color::css(color::mix(color::GRAIN, color::PAPER, 0.25))
            )
        }
        "death" => format!(
            r#"<g stroke="{ink}" stroke-width="0.14" stroke-linecap="round"><line x1="0" y1="-0.6" x2="0" y2="0.6"/><line x1="-0.3" y1="-0.2" x2="0.3" y2="-0.2"/></g>"#
        ),
        "scar" => format!(
            r#"<g fill="{b}" opacity="0.75"><path d="M0.4 0 C0.45 0.35 0.05 0.5 -0.25 0.4 C-0.55 0.25 -0.45 -0.2 -0.2 -0.4 C0.1 -0.55 0.35 -0.3 0.4 0Z"/><circle cx="0.6" cy="-0.35" r="0.1"/><circle cx="-0.55" cy="0.45" r="0.07"/></g>"#,
            b = color::css(color::BLOOD)
        ),
        "ring" => format!(r#"<circle r="0.75" fill="none" stroke="{ink}" stroke-width="0.12"/>"#),
        "halo" => format!(
            r#"<circle r="0.7" fill="none" stroke="{h}" stroke-width="0.3" opacity="0.5"/>"#,
            h = color::css(color::lineage(0.6))
        ),
        "coast" => format!(
            r#"<path d="M -0.9 0.3 C -0.4 -0.2 0.1 0.5 0.9 -0.1" fill="none" stroke="{ink}" stroke-width="0.1"/>"#
        ),
        "river" => format!(
            r#"<path d="M -0.9 -0.6 C -0.2 -0.3 0.0 0.4 0.9 0.6" fill="none" stroke="{w}" stroke-width="0.24"/><path d="M -0.9 -0.6 C -0.2 -0.3 0.0 0.4 0.9 0.6" fill="none" stroke="{s}" stroke-width="0.04" transform="translate(0,-0.12)"/><path d="M -0.9 -0.6 C -0.2 -0.3 0.0 0.4 0.9 0.6" fill="none" stroke="{s}" stroke-width="0.04" transform="translate(0,0.12)"/>"#,
            w = color::css(color::WATER),
            s = color::css(color::INK_SOFT)
        ),
        "forest" => {
            let dots: String = [
                (-0.5, -0.4),
                (0.1, -0.5),
                (0.55, -0.1),
                (-0.2, 0.1),
                (0.3, 0.45),
                (-0.6, 0.5),
            ]
            .iter()
            .map(|(x, y)| format!(r#"<circle cx="{x}" cy="{y}" r="0.11"/>"#))
            .collect();
            format!(
                r#"<rect x="-1" y="-1" width="2" height="2" fill="{f}"/><g fill="{d}">{dots}</g>"#,
                f = color::css(color::FOREST),
                d = color::css(color::hex(0x5D6B47))
            )
        }
        "mountain" => format!(
            r#"<rect x="-1" y="-1" width="2" height="2" fill="{m}"/><g stroke="{ink}" stroke-width="0.06" fill="none" stroke-linecap="round"><path d="M -0.6 0.4 L -0.05 -0.5 L 0.6 0.4"/><line x1="0.1" y1="-0.25" x2="-0.05" y2="-0.07"/><line x1="0.25" y1="0" x2="0.1" y2="0.18"/><line x1="0.4" y1="0.2" x2="0.25" y2="0.38"/></g>"#,
            m = color::css(color::MOUNTAIN)
        ),
        "plains" => format!(
            r#"<rect x="-1" y="-1" width="2" height="2" fill="{p}"/>"#,
            p = color::css(color::PLAINS)
        ),
        "sea" => format!(
            r#"<rect x="-1" y="-1" width="2" height="2" fill="{w}"/><path d="M -1 0.2 C -0.5 0 0.3 0.4 1 0.1" fill="none" stroke="{s}" stroke-width="0.05" opacity="0.5"/>"#,
            w = color::css(color::WATER),
            s = color::css(color::INK_SOFT)
        ),
        _ => String::new(),
    };
    format!(r#"<svg viewBox="-1 -1 2 2" width="34" height="34" aria-hidden="true">{inner}</svg>"#)
}

#[component]
fn KeyRow(
    mark: String,
    label: &'static str,
    #[prop(default = "")] note: &'static str,
) -> impl IntoView {
    view! {
        <div class="key-row">
            <span class="glyph" inner_html=mark></span>
            <span class="key-text"><span class="key-label">{label}</span><span class="key-note">{note}</span></span>
        </div>
    }
}

#[component]
fn KeyPage(ui: Ui) -> impl IntoView {
    view! {
        <article class="key">
            <h1>"Key to the map"</h1>
            <p class="lede">"Every mark the atlas can show. Zoom out to see where people live; zoom in to see what they are doing."</p>

            <h2>"The land"</h2>
            <KeyRow mark=mark_svg("sea") label="Sea" note="Faint contour lines run offshore. The sea is deep water: nobody can cross it." />
            <KeyRow mark=mark_svg("coast") label="Coast" note="Inked where land meets water." />
            <KeyRow mark=mark_svg("river") label="River" note="Rivers and shores make nearby land grow faster." />
            <KeyRow mark=mark_svg("plains") label="Plains" note="Grow grain." />
            <KeyRow mark=mark_svg("forest") label="Forest" note="Stippled. Grow fruit and offer partial shelter from winter cold." />
            <KeyRow mark=mark_svg("mountain") label="Mountains" note="Hatched peaks. Hold ore, which nobody can eat; dark arches mark natural caves that give full shelter from winter cold." />

            <h2>"What grows"</h2>
            <KeyRow mark=mark_svg("grain") label="Grain" note="More stalks, more grain. Bare fields have been eaten." />
            <KeyRow mark=mark_svg("fruit") label="Fruit" note="Berries thin out as the forest is picked." />
            <KeyRow mark=mark_svg("ore") label="Ore" note="Slow to return once taken." />
            <p class="note">"The land's colours change with the seasons: fresh in spring, rich in summer, ochre in autumn, pale in winter."</p>

            <h2>"People"</h2>
            <KeyRow mark=figure_svg(color::lineage(0.6), 34) label="A person" note="Coloured by family line: relatives share a hue, strangers differ. Dependent children appear smaller." />
            <KeyRow mark=mark_svg("dot") label="From further away" note="Each dot is one person." />
            <KeyRow mark=mark_svg("ring") label="Chosen" note="The person whose card is open." />
            <KeyRow mark=mark_svg("halo") label="Relatives & courting" note="Living relatives of the chosen person glow; courting adults pulse with a warm halo." />
            <p class="note">"From far away, shading shows how crowded each region is."</p>

            <h2>"What they do"</h2>
            <KeyRow mark=mark_svg("gather") label="Gathering" note="Taking grain, fruit or ore from the land." />
            <KeyRow mark=mark_svg("give") label="A gift" note="An arc from giver to receiver; the bead is the gift's colour." />
            <KeyRow mark=mark_svg("strike") label="A blow" note="One person striking another." />
            <KeyRow mark=mark_svg("bloom") label="A birth" />
            <KeyRow mark=mark_svg("death") label="A death" />
            <KeyRow mark=mark_svg("scar") label="Blood spilled" note="Where someone was killed. Fades after twenty days; clusters show where fighting is." />

            <h2>"Layers"</h2>
            <LayerToggles ui=ui />
            <p class="note">"In the Chronicle, the look-back slider shows the map as it was in an earlier year: territories, routes and names, under a sepia wash."</p>

            <h2>"Minds"</h2>
            <p class="note">{move || {
                let meta = ui.run_meta.get();
                let (ctrl, hidden) = meta
                    .as_ref()
                    .map(|m| (m.controller.as_str(), m.brain_hidden))
                    .unwrap_or(("neural2", 32));
                format!(
                    "Everyone thinks with a small {ctrl} network ({hidden} hidden units) inherited from their parents, which keeps rewiring itself as they live. Open any person's card to see what they are leaning toward doing, their mood, and their brain internals."
                )
            }}</p>
            <h2>"The Age of Plenty"</h2>
            <p class="note">{move || {
                let meta = ui.run_meta.get();
                let earned = meta.as_ref().is_none_or(|m| m.plenty_mode != "fixed");
                let taper = meta.as_ref().is_none_or(|m| m.asexual_taper);
                let fade = if earned {
                    "It fades only once people prove they can feed and replace themselves (or at the maximum year cap)."
                } else {
                    "It eases back to normal on a fixed schedule."
                };
                let mating = if taper {
                    " Lone reproduction tapers out with it until every birth requires two courting parents."
                } else {
                    ""
                };
                format!("During the Age of Plenty, living costs less so early minds can get a foothold. {fade}{mating} Track its progress in the Evolution tab.")
            }}</p>

            <h2>"Signals"</h2>
            {move || {
                let alpha = ui.run_meta.get().map(|m| m.alphabet.clamp(1, 8)).unwrap_or(8);
                view! {
                    <p class="note">{format!("People can call out one of {alpha} signals. The signals have no built-in meaning; whatever meaning they come to have, the people find it themselves.")}</p>
                    <div class="signals">
                        {(1u8..=alpha).map(|t| view! {
                            <div class="signal"><span class="glyph" inner_html=signal_svg(t)></span><span class="num">{t}</span></div>
                        }).collect_view()}
                    </div>
                }
            }}

            <h2>"Keys"</h2>
            <table class="shortcuts">
                <tr><td><kbd>"space"</kbd></td><td>"pause or play"</td></tr>
                <tr><td><kbd>"."</kbd></td><td>"step one tick while paused"</td></tr>
                <tr><td><kbd>"["</kbd>" "<kbd>"]"</kbd></td><td>"slower, faster"</td></tr>
                <tr><td><kbd>"←↑↓→"</kbd></td><td>"pan (or drag)"</td></tr>
                <tr><td><kbd>"+"</kbd>" "<kbd>"−"</kbd></td><td>"zoom (or scroll, or pinch)"</td></tr>
                <tr><td><kbd>"f"</kbd></td><td>"follow the chosen person"</td></tr>
                <tr><td><kbd>"a"</kbd></td><td>"ambient mode: hide everything and drift to where life is"</td></tr>
                <tr><td><kbd>"m"</kbd></td><td>"show or hide the almanac"</td></tr>
                <tr><td><kbd>"esc"</kbd></td><td>"let go of the chosen person"</td></tr>
            </table>
            <p class="colophon">{move || format!("Drawn with {}.", ui.backend.get())}</p>
        </article>
    }
}

/// A face as a small mark: three strokes whose lengths are the face's three
/// numbers. Two people with the same mark would look the same to each other.
pub fn face_svg(face: [f32; 3], px: u32) -> String {
    let c = px as f32 / 2.0;
    let strokes: String = face
        .iter()
        .enumerate()
        .map(|(k, v)| {
            let a = (k as f32 * 120.0 - 90.0).to_radians();
            let len = c * (0.25 + 0.6 * (v + 1.0) / 2.0);
            format!(
                r#"<line x1="{c}" y1="{c}" x2="{:.1}" y2="{:.1}"/>"#,
                c + a.cos() * len,
                c + a.sin() * len
            )
        })
        .collect();
    format!(
        r#"<svg viewBox="0 0 {px} {px}" width="{px}" height="{px}" class="face" stroke="currentColor" stroke-width="2" stroke-linecap="round"><circle cx="{c}" cy="{c}" r="{:.1}" fill="none" stroke-width="1" opacity="0.4"/>{strokes}</svg>"#,
        c - 1.0
    )
}

// ---------------------------------------------------------------- the Mind section

const HEAD_WORDS: [&[&str]; 4] = [
    &["rest", "move", "gather", "eat", "give", "strike", "court"],
    &["north", "east", "south", "west"],
    &["grain", "fruit", "ore"],
    &["silence", "1", "2", "3", "4", "5", "6", "7", "8"],
];
const HEAD_NAMES: [&str; 4] = ["Leaning to", "Facing", "Thinking of", "Calling"];
