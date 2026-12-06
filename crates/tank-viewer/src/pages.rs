//! The almanac's data pages.

use leptos::prelude::*;
use tank_proto::names;
use tank_proto::observe::{
    Entry, EntryKind, HistoryQuery, Importance, Origin, PeopleView, RelationState,
};

use crate::charts::{self, Line};
use crate::color;
use crate::engine::{self, Range, Ui};
use crate::prose;

mod ledgers;
mod relations;

pub use ledgers::{CensusPage, EconomyPage, LexiconPage, LineagesPage};
pub use relations::RelationsPage;
use relations::people_card;

fn tpy(ui: Ui) -> u64 {
    ui.calendar
        .get_untracked()
        .map(|c| c.ticks_per_year())
        .unwrap_or(2400)
}

fn year_of(tick: u64, tpy: u64) -> f32 {
    tick as f32 / tpy.max(1) as f32 + 1.0
}

fn when(ui: Ui, tick: u64) -> String {
    ui.calendar
        .get_untracked()
        .map(|c| prose::date_phrase(&c.date(tick)))
        .unwrap_or_default()
}

fn people_name(peoples: &[PeopleView], id: u64) -> String {
    peoples
        .iter()
        .find(|p| p.id == id)
        .map(|p| p.name.clone())
        .unwrap_or_else(|| "a people now gone".into())
}

/// Ask for the series a page needs whenever the range changes or a new day arrives
/// (at most every few seconds).
/// Run `ask` once the world has arrived, whenever the range changes, and on new days
/// (at most every few seconds), so charts fill even on a paused world.
fn when_history_due(ui: Ui, ask: impl Fn(Range) + Send + Sync + 'static) {
    let last: StoredValue<(Option<Range>, f64)> = StoredValue::new((None, -1e9));
    Effect::new(move |_| {
        let range = ui.range.get();
        let ready = ui.calendar.with(|c| c.is_some());
        let _ = ui.metrics.get();
        if !ready {
            return;
        }
        let now_ms = js_sys::Date::now();
        let (prev, at) = last.get_value();
        if prev == Some(range) && now_ms - at < 2000.0 {
            return;
        }
        last.set_value((Some(range), now_ms));
        ask(range);
    });
}

/// Ask for the series a page needs.
fn keep_series_fresh(ui: Ui, metrics: &'static [&'static str]) {
    when_history_due(ui, move |range| {
        let now = ui.tick.get_untracked();
        let (from, res) = range.span(now, tpy(ui));
        engine::with(|e| {
            for m in metrics {
                e.query(HistoryQuery::Series {
                    metric: m.to_string(),
                    from,
                    to: u64::MAX,
                    resolution: res,
                });
            }
        });
    });
}

/// The first tick of the chosen range, anchored to the newest available sample
/// (not live `ui.tick`, which outruns cached history between refreshes at `--speed max`).
fn range_from(ui: Ui, latest_tick: u64) -> u64 {
    ui.range.get().span(latest_tick, tpy(ui)).0
}

fn series(ui: Ui, metric: &str) -> Vec<(f32, f32)> {
    let t = tpy(ui);
    let raw = ui
        .series
        .with(|m| m.get(metric).cloned())
        .unwrap_or_default();
    let latest = raw.last().map_or(0, |&(tick, _)| tick);
    let from = range_from(ui, latest);
    raw.into_iter()
        .filter(|&(tick, _)| tick >= from)
        .map(|(tick, v)| (year_of(tick, t), v))
        .collect()
}

#[component]
pub fn RangePicker(ui: Ui) -> impl IntoView {
    view! {
        <div class="range">
            {Range::ALL.iter().map(|&r| view! {
                <button class:on=move || ui.range.get() == r on:click=move |_| ui.range.set(r)>{r.label()}</button>
            }).collect_view()}
        </div>
    }
}

/// A chart with a caption, optional inline colour legend, and a table view of its data.
#[component]
fn ChartBox(
    title: &'static str,
    note: &'static str,
    svg: Signal<String>,
    rows: Signal<Vec<(String, String)>>,
    #[prop(optional)] legend: Option<Signal<Vec<(String, String, String)>>>,
) -> impl IntoView {
    let table = RwSignal::new(false);
    view! {
        <figure class="chart-box">
            <figcaption>
                <span class="chart-title">{title}</span>
                <button class="table-toggle" on:click=move |_| table.update(|t| *t = !*t)>
                    {move || if table.get() { "chart" } else { "table" }}
                </button>
            </figcaption>
            {legend.map(|leg| view! {
                <div class="chart-legend">
                    {move || leg.get().into_iter().map(|(css, label, val)| view! {
                        <span class="leg-item">
                            <span class="leg-swatch" style=format!("background:{css}")></span>
                            <span>{label}</span>
                            {(!val.is_empty()).then(|| view! { <span class="leg-val">{val}</span> })}
                        </span>
                    }).collect_view()}
                </div>
            })}
            {move || if table.get() {
                view! {
                    <div class="table-wrap"><table class="data">
                        {rows.get().into_iter().map(|(a, b)| view! { <tr><td>{a}</td><td class="num">{b}</td></tr> }).collect_view()}
                    </table></div>
                }.into_any()
            } else {
                view! { <div inner_html=move || svg.get()></div> }.into_any()
            }}
            {(!note.is_empty()).then(|| view! { <p class="note small">{note}</p> })}
        </figure>
    }
}

fn line_box(
    ui: Ui,
    title: &'static str,
    note: &'static str,
    metrics: &'static [(&'static str, &'static str, color::Rgb)],
    unit: &'static str,
    zero: bool,
) -> impl IntoView {
    let svg = Signal::derive(move || {
        let lines: Vec<Line> = metrics
            .iter()
            .map(|(m, label, c)| Line {
                label: label.to_string(),
                colour: *c,
                points: series(ui, m),
            })
            .collect();
        charts::line_chart(&lines, 110.0, unit, zero)
    });
    let legend = Signal::derive(move || {
        metrics
            .iter()
            .map(|(m, label, c)| {
                let latest = series(ui, m)
                    .last()
                    .map(|(_, v)| charts::fmt_value(*v))
                    .unwrap_or_default();
                (color::css(*c), (*label).to_string(), latest)
            })
            .collect()
    });
    let rows = Signal::derive(move || {
        let all: Vec<(&str, Vec<(f32, f32)>)> = metrics
            .iter()
            .map(|(m, label, _)| (*label, series(ui, m)))
            .collect();
        let n = all.first().map(|(_, v)| v.len()).unwrap_or(0);
        (0..n)
            .rev()
            .take(60)
            .map(|idx| {
                let yr = all[0].1[idx].0;
                let vals = if all.len() == 1 {
                    charts::fmt_value(all[0].1[idx].1)
                } else {
                    all.iter()
                        .filter_map(|(lbl, pts)| {
                            pts.get(idx)
                                .map(|(_, v)| format!("{lbl}: {}", charts::fmt_value(*v)))
                        })
                        .collect::<Vec<_>>()
                        .join(" · ")
                };
                (format!("Year {:.2}", yr), vals)
            })
            .collect()
    });
    view! { <ChartBox title=title note=note svg=svg rows=rows legend=legend /> }
}

// ---------------------------------------------------------------- Chronicle

fn kind_glyph(k: EntryKind) -> &'static str {
    match k {
        EntryKind::WarBegan | EntryKind::WarEnded | EntryKind::Raids => "⚔",
        EntryKind::PeopleFounded | EntryKind::PeopleSplit | EntryKind::PeoplesMerged => "⚑",
        EntryKind::PeopleDissolved => "∅",
        EntryKind::FirstTrade | EntryKind::MoneyEmerged => "⇄",
        EntryKind::AllianceFormed | EntryKind::AllianceEnded => "∞",
        EntryKind::Famine => "✕",
        EntryKind::Boom => "✿",
        EntryKind::ChiefEmerged | EntryKind::ChiefDied => "♔",
        EntryKind::LineageEnded | EntryKind::EldestDied => "†",
        EntryKind::MigrantsArrived => "⛵",
        EntryKind::PlentyBegan | EntryKind::PlentyEnded => "❦",
        EntryKind::FoodKept => "⛁",
        EntryKind::FirstBounty => "⚒",
    }
}

#[component]
pub fn ChroniclePage(ui: Ui) -> impl IntoView {
    let min = RwSignal::new(Importance::Notable);
    let who: RwSignal<Option<u64>> = RwSignal::new(None);
    let entries = move || {
        let m = min.get();
        let w = who.get();
        let mut v: Vec<Entry> = ui
            .chronicle
            .get()
            .into_iter()
            .filter(|e| e.importance >= m)
            .filter(|e| w.is_none_or(|p| e.peoples.contains(&p)))
            .collect();
        v.sort_by(|a, b| b.tick.cmp(&a.tick).then(b.id.cmp(&a.id)));
        v
    };
    let t = tpy(ui);
    view! {
        <article class="chronicle">
            <h1>"The Chronicle"</h1>
            <LookBack ui=ui />
            <div class="filters">
                <select on:change=move |ev| min.set(match event_target_value(&ev).as_str() {
                    "minor" => Importance::Minor,
                    "major" => Importance::Major,
                    _ => Importance::Notable,
                })>
                    <option value="notable" selected>"Notable and major"</option>
                    <option value="minor">"Everything"</option>
                    <option value="major">"Only the great events"</option>
                </select>
                <select on:change=move |ev| who.set(event_target_value(&ev).parse().ok())>
                    <option value="">"All peoples"</option>
                    {move || {
                        let all = ui.peoples.get();
                        let mut living: Vec<_> = all.iter().filter(|p| p.dissolved.is_none()).cloned().collect();
                        living.sort_by_key(|p| std::cmp::Reverse(p.population));
                        let mut gone: Vec<_> = all.iter().filter(|p| p.dissolved.is_some()).cloned().collect();
                        gone.sort_by_key(|p| std::cmp::Reverse(p.dissolved.unwrap_or(0)));
                        gone.truncate(30);
                        living.into_iter().chain(gone).map(|p| {
                            let label = if p.dissolved.is_some() {
                                format!("{} (past)", p.name)
                            } else {
                                p.name
                            };
                            view! { <option value=p.id.to_string()>{label}</option> }
                        }).collect_view()
                    }}
                </select>
            </div>
            {move || {
                let list = entries();
                if list.is_empty() {
                    return view! { <p class="lede">"Nothing worth recording has happened yet."</p> }.into_any();
                }
                let fresh = ui.fresh_entries.get();
                let mut out = Vec::new();
                let mut year = u64::MAX;
                for e in list {
                    let y = e.tick / t + 1;
                    if y != year {
                        year = y;
                        out.push(view! { <h2 class="year">{format!("Year {y}")}</h2> }.into_any());
                    }
                    let (place, peoples) = (e.place, e.peoples.clone());
                    out.push(view! {
                        <p class="entry" class:major=e.importance == Importance::Major class:minor=e.importance == Importance::Minor
                            class:fresh=fresh.contains(&e.id)
                            on:click=move |_| { engine::with(|en| en.go_to(place, peoples.clone())); }>
                            <span class="glyph">{kind_glyph(e.kind)}</span>
                            <span class="text">{e.text.clone()}</span>
                        </p>
                    }.into_any());
                }
                out.collect_view().into_any()
            }}
        </article>
    }
}

#[component]
fn LookBack(ui: Ui) -> impl IntoView {
    let t = tpy(ui);
    let now_year = move || (ui.tick.get() / t + 1).max(1);
    view! {
        <div class="look-back">
            <span class="lb-label">"Look back"</span>
            <input type="range" min="1" prop:max=move || now_year().to_string()
                prop:value=move || ui.look_back.get().map(|k| (k / t + 1).to_string()).unwrap_or_else(|| now_year().to_string())
                on:change=move |ev| {
                    let y: u64 = event_target_value(&ev).parse().unwrap_or(1);
                    let target = if y >= now_year() { None } else { Some((y - 1) * t + t / 2) };
                    engine::with(|e| e.look_back(target));
                } />
            {move || ui.look_back.get().map(|k| view! {
                <span class="lb-year">{format!("Year {}", k / t + 1)}</span>
                <button on:click=move |_| { engine::with(|e| e.look_back(None)); }>"Return to now"</button>
            })}
        </div>
    }
}

// ---------------------------------------------------------------- Peoples

fn relation_words(s: RelationState) -> &'static str {
    match s {
        RelationState::War => "at war with",
        RelationState::Allied => "allied with",
        RelationState::Trading => "trading with",
        RelationState::Neutral => "at peace with",
    }
}

const SOCIETY_METRICS: &[&str] = &[
    "attacks_within",
    "attacks_between",
    "peoples",
    "unaffiliated_share",
];

#[component]
pub fn SocietyPage(ui: Ui) -> impl IntoView {
    keep_series_fresh(ui, SOCIETY_METRICS);
    let show_all_living = RwSignal::new(false);
    let show_all_gone = RwSignal::new(false);
    view! {
        <article class="peoples">
            <h1>"Society"</h1>
            <RelationsPage ui=ui />
            <LexiconPage ui=ui />
            <RangePicker ui=ui />
            {line_box(ui, "Violence", "Blows struck within the same people vs. between different peoples.", &[("attacks_within", "within", color::INK_SOFT), ("attacks_between", "between", color::BLOOD)], "per day", true)}
            {line_box(ui, "Social organisation", "Active peoples, and share of living souls belonging to none.", &[("peoples", "peoples", color::INK), ("unaffiliated_share", "unaffiliated", color::ORE)], "", true)}
            {move || {
                let all = ui.peoples.get();
                let mut living: Vec<PeopleView> = all.iter().filter(|p| p.dissolved.is_none()).cloned().collect();
                living.sort_by_key(|p| std::cmp::Reverse(p.population));
                let mut gone: Vec<PeopleView> = all.iter().filter(|p| p.dissolved.is_some()).cloned().collect();
                gone.sort_by_key(|p| std::cmp::Reverse(p.dissolved.unwrap_or(0)));
                let living_total = living.len();
                let gone_total = gone.len();
                let living_cap = if show_all_living.get() { living_total } else { 12 };
                let gone_cap = if show_all_gone.get() { gone_total } else { 25 };
                view! {
                    <h2>{format!("Living peoples ({living_total})")}</h2>
                    {if living.is_empty() {
                        view! { <p class="lede">"No peoples yet: everyone lives for themselves. A people forms when a group keeps sharing, trading and living side by side."</p> }.into_any()
                    } else {
                        view! {
                            {living.into_iter().take(living_cap).map(|p| people_card(ui, p, &all)).collect_view()}
                            {(living_total > 12).then(|| {
                                let expanded = show_all_living.get();
                                let label = if expanded {
                                    "Show top 12".to_string()
                                } else {
                                    format!("Show all {living_total} living peoples")
                                };
                                view! {
                                    <button class="show-more" on:click=move |_| show_all_living.update(|v| *v = !*v)>{label}</button>
                                }
                            })}
                        }.into_any()
                    }}
                    {(gone_total > 0).then(|| view! {
                        <details class="gone-details">
                            <summary>{format!("Peoples no more ({gone_total})")}</summary>
                            <ul class="gone">
                                {gone.into_iter().take(gone_cap).map(|p| view! {
                                    <li>{p.name.clone()}<span class="when">{format!("{} – {}", when(ui, p.founded), when(ui, p.dissolved.unwrap_or(0)))}</span></li>
                                }).collect_view()}
                            </ul>
                            {(gone_total > 25).then(|| {
                                let expanded = show_all_gone.get();
                                let label = if expanded {
                                    "Show latest 25".to_string()
                                } else {
                                    format!("Show all {gone_total} past peoples")
                                };
                                view! {
                                    <button class="show-more" on:click=move |_| show_all_gone.update(|v| *v = !*v)>{label}</button>
                                }
                            })}
                        </details>
                    })}
                }.into_any()
            }}
        </article>
    }
}

/// The hall of fame: ranked by raised (weaned) children, births, and years lived, with
/// yearly decay so it reflects the current era. Migrants at the floor are bred from here.
#[component]
fn HallOfFame(ui: Ui) -> impl IntoView {
    let open = RwSignal::new(false);
    view! {
        {move || {
            let hall = ui.hall.get();
            if hall.is_empty() {
                return ().into_any();
            }
            let days_per_year = ui.calendar.get_untracked().map(|c| 4.0 * c.days_per_season as f32).unwrap_or(240.0);
            let raised_n = hall.iter().filter(|h| h.raised > 0).count();
            let fertile = hall.iter().filter(|h| h.children > 0).count();
            let shown = if open.get() { hall.len() } else { hall.len().min(10) };
            let rows = hall.iter().take(shown).enumerate().map(|(k, h)| {
                let swatch = color::css(color::lineage(h.hue));
                let years = h.age_days / days_per_year;
                let life = if years >= 1.0 { format!("{years:.1}y") } else { format!("{:.0}d", h.age_days) };
                let kids = match (h.children, h.raised) {
                    (0, _) => "no children".to_string(),
                    (c, 0) => format!("{c} born, 0 raised"),
                    (c, r) => format!("{r} raised / {c} born"),
                };
                let death = match (&h.cause, h.died) {
                    (Some(c), Some(t)) => format!(" · {c}, {}", when(ui, t)),
                    _ => String::new(),
                };
                let generation = h.generation.map(|g| format!(" · gen {g}")).unwrap_or_default();
                view! {
                    <li class:barren=h.children == 0>
                        <span class="rank">{k + 1}</span>
                        <span class="swatch" style=format!("background:{swatch}")></span>
                        <span class="hall-name">{h.name.clone()}</span>
                        <span class="hall-facts">{format!("{life} · {kids}{generation}{death}")}</span>
                    </li>
                }
            }).collect_view();
            let more = hall.len() > 10;
            view! {
                <section class="hall">
                    <h2>"Hall of fame"</h2>
                    <p class="lede">{format!(
                        "Top {} lives (ranked by raised children × 100 + births × 5 + years lived, decaying 10%/yr). {} raised children; {} had births. Floor migrants breed from raised parents first.",
                        hall.len(), raised_n, fertile
                    )}</p>
                    <ol class="hall-list">{rows}</ol>
                    {more.then(|| view! {
                        <a href="#" class="hall-more" on:click=move |ev| { ev.prevent_default(); open.update(|o| *o = !*o); }>
                            {move || if open.get() { "Show the top ten".to_string() } else { "Show all".to_string() }}
                        </a>
                    })}
                </section>
            }.into_any()
        }}
    }
}

const EVOLUTION_METRICS: &[&str] = &[
    "births",
    "births_two_parent",
    "weaned",
    "dependents",
    "dependents_starved",
    "migrants",
    "childhood_days",
    "mean_generation",
    "diversity",
];

#[component]
fn PlentyCard(ui: Ui) -> impl IntoView {
    view! {
        {move || {
            let p = ui.plenty_status.get()?;
            let status = if p.level <= 0.0 {
                match p.ended_year {
                    Some(y) => format!("Ended in Year {y} (full metabolism, obligate two-parent)"),
                    None => "Over".to_string(),
                }
            } else if p.fading {
                format!("Fading · {:.0}% remaining (began Year {})", p.level * 100.0, p.fade_began_year.unwrap_or(1))
            } else {
                format!("Active · 100% ({} mode)", p.mode)
            };
            let hunger = match (p.last_hunger_rate, p.hunger_target) {
                (Some(cur), Some(tgt)) => format!("{cur:.2} (target ≤ {tgt:.2})"),
                (Some(cur), None) => format!("{cur:.2} (setting baseline)"),
                _ => "—".to_string(),
            };
            let streak = if p.mode == "fixed" {
                "fixed schedule".to_string()
            } else {
                format!("{} / {} good years", p.streak, p.streak_need)
            };
            Some(view! {
                <section class="plenty-card">
                    <h2>"Age of Plenty"</h2>
                    <p class="note">{status}</p>
                    <dl class="plenty-grid">
                        <div><dt>"Streak"</dt><dd>{streak}</dd></div>
                        <div><dt>"Adult hunger / yr"</dt><dd>{hunger}</dd></div>
                        <div><dt>"Last year births / deaths"</dt><dd>{format!("{} / {}", p.last_births, p.last_deaths)}</dd></div>
                        <div><dt>"Last year migrants"</dt><dd>{p.last_migrants.to_string()}</dd></div>
                    </dl>
                </section>
            })
        }}
    }
}

#[component]
pub fn EvolutionPage(ui: Ui) -> impl IntoView {
    keep_series_fresh(ui, EVOLUTION_METRICS);
    let floor_note = move || {
        let floor = ui
            .run_meta
            .get()
            .map(|m| m.childhood_min_days)
            .unwrap_or(60.0);
        format!(
            "Inherited days of childhood beyond the {floor:.0}-day minimum, averaged over the living."
        )
    };
    view! {
        <article class="evolution">
            <h1>"Evolution"</h1>
            <PlentyCard ui=ui />
            <RangePicker ui=ui />
            {line_box(ui, "Two-parent vs. all births", "Every birth vs. two-parent births; once plenty ends, all births require two courting parents.", &[("births", "all births", color::GRAIN), ("births_two_parent", "two-parent", color::FRUIT)], "per day", true)}
            {line_box(ui, "Child survival", "Children surviving past childhood (weaned) vs. dependents starving each day.", &[("weaned", "weaned", color::GRAIN), ("dependents_starved", "starved", color::BLOOD)], "per day", true)}
            {line_box(ui, "Migrants at the floor", "Strangers arriving from the sea when population dips to the floor.", &[("migrants", "migrants", color::ORE)], "per day", true)}
            {line_box(ui, "Dependent children", "Children currently too young to gather for themselves.", &[("dependents", "dependents", color::INK)], "souls", true)}
            {line_box(ui, "Length of childhood", "", &[("childhood_days", "inherited days", color::INK)], "days", true)}
            <p class="note small">{floor_note}</p>
            {line_box(ui, "Generation", "Mean generation of the living: how many parents back to the founders.", &[("mean_generation", "mean generation", color::GRAIN)], "", false)}
            {line_box(ui, "Genetic diversity", "How different two random people's inherited minds are, on average.", &[("diversity", "diversity", color::FRUIT)], "", true)}
            <HallOfFame ui=ui />
            <LineagesPage ui=ui />
        </article>
    }
}

// ---------------------------------------------------------------- Relations

// ---------------------------------------------------------------- Economy

const ECONOMY: &[&str] = &[
    "price_fruit",
    "price_ore",
    "exchanges",
    "sharing",
    "wealth_per_head",
    "gini",
    "money_index",
    "food_kept",
    "food_cached",
    "bounty_taken",
    "bounty_lost",
];

// ---------------------------------------------------------------- Census

const CENSUS: &[&str] = &[
    "births",
    "migrants",
    "deaths_hunger",
    "deaths_violence",
    "deaths_old_age",
    "mean_age_years",
    "population",
];

// ---------------------------------------------------------------- Lineages

// ---------------------------------------------------------------- Lexicon
