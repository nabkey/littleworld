//! The person page: a body's card, its mind and what it hears.

use super::*;

pub(super) fn bar(label: &'static str, v: f32, max: f32, tone: &'static str) -> impl IntoView {
    let pct = (v / max.max(1e-6) * 100.0).clamp(0.0, 100.0);
    view! {
        <div class="meter">
            <span class="meter-label">{label}</span>
            <span class="meter-track"><span class=format!("meter-fill {tone}") style=format!("width:{pct:.0}%")></span></span>
            <span class="meter-num">{format!("{pct:.0}")}</span>
        </div>
    }
}

pub(super) fn person_link(id: u64, name: String, alive: bool) -> impl IntoView {
    view! {
        <a href="#" class="person-link" class:dead=!alive
            on:click=move |ev| { ev.prevent_default(); engine::with(|e| e.select(id)); }>
            {name}{if alive { "" } else { " †" }}
        </a>
    }
}

#[component]
pub(super) fn PersonPage(ui: Ui) -> impl IntoView {
    view! {
        {move || {
            let Some(d) = ui.detail.get() else {
                return if ui.selected.get().is_some() {
                    view! { <p class="lede">"Looking them up…"</p> }.into_any()
                } else {
                    view! {
                        <article class="person empty">
                            <h1>"Nobody chosen"</h1>
                            <p class="lede">"Zoom in and click anyone on the map to meet them."</p>
                        </article>
                    }.into_any()
                };
            };
            let Some(cal) = ui.calendar.get() else { return ().into_any() };
            person_card(ui, d, cal).into_any()
        }}
    }
}

pub(super) fn person_card(ui: Ui, d: BodyDetail, cal: tank_proto::CalendarInfo) -> impl IntoView {
    let namer = prose::Namer::new(&d);
    let hue = color::lineage(d.kin[1].atan2(d.kin[0]));
    let name = names::full_with_surname(d.id, d.lineage_root, &d.surname);
    let now = ui.tick.get_untracked().max(d.born + d.age);
    let life_str = prose::age(d.lifespan as u64, &cal);
    let sub = if d.alive {
        format!(
            "{} / {} · gen {} · childhood {:.0}d",
            prose::age(d.age, &cal),
            life_str,
            d.generation,
            d.childhood_days
        )
    } else {
        format!(
            "lifespan {} · gen {} · childhood {:.0}d",
            life_str, d.generation, d.childhood_days
        )
    };
    let obit = prose::obituary(&d, &cal, &namer);
    let parents: Vec<_> = d
        .family
        .iter()
        .filter(|r| r.relation == Relation::Parent)
        .copied()
        .collect();
    let children: Vec<_> = d
        .family
        .iter()
        .filter(|r| r.relation == Relation::Child)
        .copied()
        .collect();
    // Coalesce consecutive identical Ate / Gathered sentences so social/life events aren't buried.
    let mut lines: Vec<(String, String)> = Vec::new();
    for e in d.recent.iter().rev() {
        let Some(s) = prose::event_sentence(d.id, e, &namer) else {
            continue;
        };
        let when = prose::ago(now, e.tick, &cal);
        let repeatable = matches!(
            e.kind,
            tank_proto::WireEventKind::Ate { .. } | tank_proto::WireEventKind::Gathered { .. }
        );
        if repeatable
            && let Some((prev_s, _)) = lines.last_mut()
            && (prev_s == &s || prev_s.starts_with(&format!("{s} (×")))
        {
            let count = prev_s
                .rsplit_once(" (×")
                .and_then(|(_, n)| n.strip_suffix(')'))
                .and_then(|n| n.parse::<u32>().ok())
                .unwrap_or(1)
                + 1;
            *prev_s = format!("{s} (×{count})");
            continue;
        }
        lines.push((s, when));
        if lines.len() >= 18 {
            break;
        }
    }
    let skill = (d.grain_skill * 100.0).round();
    let alive = d.alive;
    let id = d.id;
    let courting = d.courting;
    let raised = d.raised;
    view! {
        <article class="person">
            <div class="person-head">
                <span class="portrait" inner_html=figure_svg(hue, 56)></span>
                <div>
                    <h1 class="name">{name}</h1>
                    <div class="sub">{sub}</div>
                </div>
                <span class="face-mark" title="Their face: what others see of them, unique to this person" inner_html=face_svg(d.face, 30)></span>
            </div>
            {d.people.clone().map(|(pid, pname)| view! {
                <p class="belongs">
                    "Of "<a href="#" class="person-link" on:click=move |ev| { ev.prevent_default(); ui.page.set(Page::Society); engine::with(|e| e.go_to(None, vec![pid])); }>{pname}</a>
                    {d.is_chief.then(|| view! { <span class="chief">", and their candidate chief"</span> })}
                </p>
            })}
            {obit.map(|o| view! { <p class="obit">{o}</p> })}
            {alive.then(|| view! {
                <div class="follow-row">
                    <button class="follow" class:on=move || ui.following.get()
                        on:click=move |_| { let on = !ui.following.get_untracked(); engine::with(|e| e.set_follow(on)); }>
                        {move || if ui.following.get() { "Following" } else { "Follow" }}
                    </button>
                    <span class="doing">
                        {format!("Now {}", prose::action_name(d.last_action))}
                        {courting.then(|| view! { <span class="courting-badge">"Courting"</span> })}
                    </span>
                </div>
                <section class="meters">
                    {bar("Health", d.health, d.health_max, "health")}
                    {bar("Grain", d.grain, d.meter_max, "grain")}
                    {bar("Fruit", d.fruit, d.meter_max, "fruit")}
                </section>
                <MindSection ui=ui experience=d.experience.clone() />
            })}
            <section class="carry">
                <h2>"Carrying"</h2>
                <p>
                    <span class="item grain">{format!("{:.1} grain", d.inv[0])}</span>" · "
                    <span class="item fruit">{format!("{:.1} fruit", d.inv[1])}</span>" · "
                    <span class="item ore">{format!("{:.1} ore", d.inv[2])}</span>
                </p>
            </section>
            <section class="skills">
                <h2>"Hands"</h2>
                <div class="split">
                    <span class="split-grain" style=format!("width:{skill}%")></span>
                    <span class="split-fruit"></span>
                </div>
                <p class="note">{format!("{skill:.0}% better suited to grain, {:.0}% to fruit", 100.0 - skill)}</p>
            </section>
            <section class="family">
                <h2>"Family"</h2>
                {if parents.is_empty() {
                    view! { <p>"Came from the sea, or from the first days; no parents on record."</p> }.into_any()
                } else {
                    let kind = if parents.len() >= 2 { "Two-parent child of " } else { "Solo child of " };
                    view! { <p>{kind}{parents.iter().map(|r| person_link(r.id, namer.name(r.id), r.alive)).collect_view()}</p> }.into_any()
                }}
                {if children.is_empty() {
                    view! { <p class="note">"No children."</p> }.into_any()
                } else {
                    let n = children.len();
                    let raised_note = if raised > 0 { format!(" ({raised} raised)") } else { String::new() };
                    view! {
                        <p>{format!("{} {}{}: ", n, if n == 1 { "child" } else { "children" }, raised_note)}
                        {children.iter().map(|r| person_link(r.id, namer.name(r.id), r.alive)).collect_view()}</p>
                    }.into_any()
                }}
            </section>
            <section class="life">
                <h2>"Lately"</h2>
                <ol class="events">
                    {lines.into_iter().map(|(s, when)| view! {
                        <li><span class="what">{s}</span><span class="when">{when}</span></li>
                    }).collect_view()}
                </ol>
            </section>
            <p class="colophon">{format!("No. {id}")}</p>
        </article>
    }
}

/// A direction in words (map north is up).
pub(super) fn compass_word(dx: f32, dy: f32) -> &'static str {
    const WORDS: [&str; 8] = [
        "east",
        "south-east",
        "south",
        "south-west",
        "west",
        "north-west",
        "north",
        "north-east",
    ];
    let a = dy.atan2(dx).rem_euclid(std::f32::consts::TAU);
    WORDS[((a / std::f32::consts::FRAC_PI_4).round() as usize) % 8]
}

/// What they hear: the nearest call, in words.
pub(super) fn heard_words(heard: Option<(u8, i8, i8)>) -> String {
    match heard {
        None => "Hears no one calling".into(),
        Some((token, dx, dy)) => {
            let d = (dx as i32).abs().max((dy as i32).abs());
            let near = if d <= 1 {
                "right beside them".to_string()
            } else {
                format!("{d} tiles {}", compass_word(dx as f32, dy as f32))
            };
            format!("Hears {token} called, {near}")
        }
    }
}

pub(super) fn neuron_grid(hidden: &[i8]) -> String {
    let cols = 8;
    let rows = hidden.len().div_ceil(cols);
    let (cw, ch) = (18.0, 18.0);
    let mut dots = String::new();
    for (k, &a) in hidden.iter().enumerate() {
        let v = a as f32 / 127.0;
        let (cx, cy) = (
            (k % cols) as f32 * cw + cw / 2.0,
            (k / cols) as f32 * ch + ch / 2.0,
        );
        let r = 1.5 + 6.0 * v.abs();
        let fill = if v >= 0.0 {
            color::css(color::INK)
        } else {
            color::css(color::BLOOD)
        };
        let op = 0.25 + 0.75 * v.abs();
        dots.push_str(&format!(
            r#"<circle cx="{cx:.1}" cy="{cy:.1}" r="7" fill="none" stroke="{rule}" stroke-width="0.6"/><circle cx="{cx:.1}" cy="{cy:.1}" r="{r:.2}" fill="{fill}" fill-opacity="{op:.2}"/>"#,
            rule = "rgba(46,42,36,0.18)"
        ));
    }
    let (w, h) = (cols as f32 * cw, rows as f32 * ch);
    format!(
        r#"<svg viewBox="0 0 {w} {h}" width="{w}" height="{h}" role="img" aria-label="hidden neurons">{dots}</svg>"#
    )
}

pub(super) fn sparkline(values: &[f32]) -> String {
    let (w, h) = (300.0f32, 40.0f32);
    if values.len() < 2 {
        return format!(r#"<svg viewBox="0 0 {w} {h}" width="100%" height="{h}"></svg>"#);
    }
    let max = values.iter().cloned().fold(1e-6f32, f32::max);
    let n = values.len() as f32 - 1.0;
    let pts: Vec<String> = values
        .iter()
        .enumerate()
        .map(|(i, v)| {
            format!(
                "{:.1},{:.1}",
                i as f32 / n * w,
                h - 3.0 - v / max * (h - 6.0)
            )
        })
        .collect();
    let last = pts.last().cloned().unwrap_or_default();
    let (lx, ly) = last.split_once(',').unwrap_or(("0", "0"));
    format!(
        r#"<svg viewBox="0 0 {w} {h}" width="100%" height="{h}" preserveAspectRatio="none" role="img" aria-label="experience over life"><line x1="0" y1="{base}" x2="{w}" y2="{base}" stroke="rgba(46,42,36,0.2)" stroke-width="1"/><polyline points="{p}" fill="none" stroke="{ink}" stroke-width="1.4" vector-effect="non-scaling-stroke"/><circle cx="{lx}" cy="{ly}" r="2.5" fill="{ink}"/></svg>"#,
        base = h - 3.0,
        p = pts.join(" "),
        ink = color::css(color::INK)
    )
}

#[component]
pub(super) fn MindSection(ui: Ui, experience: Vec<f32>) -> impl IntoView {
    view! {
        <section class="mind">
            <h2>"Mind"</h2>
            {move || match ui.mind.get() {
                None => view! { <p class="note">"Reading their mind…"</p> }.into_any(),
                Some(m) => {
                    let leanings: Vec<(String, String)> = (0..4)
                        .map(|k| {
                            let mut pairs: Vec<(usize, u8)> = m.heads[k].iter().copied().enumerate().collect();
                            pairs.sort_by_key(|p| std::cmp::Reverse(p.1));
                            let words = pairs
                                .iter()
                                .take(3)
                                .filter(|(_, p)| *p > 0)
                                .map(|(i, p)| format!("{} {}%", HEAD_WORDS[k].get(*i).unwrap_or(&"?"), p))
                                .collect::<Vec<_>>()
                                .join(" · ");
                            (HEAD_NAMES[k].to_string(), words)
                        })
                        .collect();
                    let top = m.heads[0].iter().copied().max().unwrap_or(0);
                    let bars: Vec<(String, u8, bool)> = m.heads[0]
                        .iter()
                        .enumerate()
                        .map(|(i, &p)| (HEAD_WORDS[0][i].to_string(), p, p == top))
                        .collect();
                    let signal = m.choice[3];
                    let mood = m.modulation as f32 / 127.0;
                    view! {
                        <div class="mind-side">
                            <div class="signal-now">
                                {if signal == 0 {
                                    view! { <span class="note">"silent"</span> }.into_any()
                                } else {
                                    view! { <span class="glyph" inner_html=signal_svg(signal)></span><span class="note">{format!("calling {signal}")}</span> }.into_any()
                                }}
                            </div>
                            <div class="mood">
                                <span class="mood-label">"Mood"</span>
                                <span class="mood-track"><span class="mood-mark" style=format!("left:{:.0}%", (mood * 0.5 + 0.5) * 100.0)></span></span>
                            </div>
                            <div class="heard" title="The nearest call they hear">
                                {m.heard.map(|(t, _, _)| view! { <span class="glyph" inner_html=signal_svg(t)></span> })}
                                <span class="note small">{heard_words(m.heard)}</span>
                            </div>
                            {(m.dependent_days_left > 0).then(|| view! {
                                <p class="note small dependent">{format!("A child: can't gather yet, and must be fed for {} more days. Learning fast.", m.dependent_days_left)}</p>
                            })}
                        </div>
                        <div class="heads">
                            {bars.into_iter().map(|(w, p, top)| view! {
                                <div class="head-bar" class:top=top>
                                    <span class="hb-word">{w}</span>
                                    <span class="hb-track"><span class="hb-fill" style=format!("width:{p}%")></span></span>
                                    <span class="hb-num">{format!("{p}%")}</span>
                                </div>
                            }).collect_view()}
                        </div>
                        <details class="brain-details">
                            <summary>"Brain internals"</summary>
                            <div class="mind-top">
                                <span class="neurons" inner_html=neuron_grid(&m.hidden)></span>
                                <div class="mind-side">
                                    {(m.dependent_days_left == 0 && m.locked_norm > 0.0).then(|| view! {
                                        <p class="note small">{format!("Kept from childhood: {:.2}", m.locked_norm)}</p>
                                    })}
                                    <p class="note small">{format!("Learned in life: {:.3}", m.fast_norm)}</p>
                                </div>
                            </div>
                            <dl class="leanings">
                                {leanings.into_iter().skip(1).map(|(k, v)| view! { <dt>{k}</dt><dd>{v}</dd> }).collect_view()}
                            </dl>
                        </details>
                    }.into_any()
                }
            }}
            {if experience.len() >= 2 {
                view! {
                    <span class="spark" inner_html=sparkline(&experience)></span>
                    <p class="note small">"How much this mind has rewired itself, day by day, since birth."</p>
                }.into_any()
            } else {
                view! { <p class="note small">"Their day-by-day history of learning starts once the tank has watched them for a day."</p> }.into_any()
            }}
        </section>
    }
}
