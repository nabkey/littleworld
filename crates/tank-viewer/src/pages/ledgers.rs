//! Ledger pages: economy, census, lineages and the lexicon.

use super::*;

#[component]
pub fn EconomyPage(ui: Ui) -> impl IntoView {
    keep_series_fresh(ui, ECONOMY);
    let lorenz = Signal::derive(move || {
        let shares: Vec<f32> = ui
            .metrics
            .get()
            .map(|m| {
                (1..=10)
                    .filter_map(|k| {
                        tank_proto::observe::metric_index(&format!("wealth_d{k}"))
                            .and_then(|i| m.values.get(i).copied())
                    })
                    .collect()
            })
            .unwrap_or_default();
        if shares.len() == 10 {
            charts::lorenz(&shares, 150.0)
        } else {
            String::new()
        }
    });
    let lorenz_rows = Signal::derive(move || {
        ui.metrics
            .get()
            .map(|m| {
                (1..=10)
                    .filter_map(|k| {
                        tank_proto::observe::metric_index(&format!("wealth_d{k}")).map(|i| {
                            (
                                format!("tenth {k}"),
                                format!("{:.1}%", m.values.get(i).copied().unwrap_or(0.0) * 100.0),
                            )
                        })
                    })
                    .collect()
            })
            .unwrap_or_default()
    });
    view! {
        <article class="economy">
            <h1>"Economy"</h1>
            <RangePicker ui=ui />
            {line_box(ui, "Prices", "Grain per fruit, and grain per ore, from what changed hands in exchanges.", &[("price_fruit", "fruit", color::FRUIT), ("price_ore", "ore", color::ORE)], "grain", false)}
            {line_box(ui, "Exchanges and sharing", "Exchanges are gifts returned within two days; sharing is gifts that weren't.", &[("exchanges", "exchanges", color::INK), ("sharing", "sharing", color::GRAIN)], "per day", true)}
            {line_box(ui, "Food put by", "Food lying in caches: kept in the hills, where it barely rots, and put down anywhere else, where it rots in days.", &[("food_kept", "in the hills", color::GRAIN), ("food_cached", "elsewhere", color::INK_SOFT)], "units", true)}
            {line_box(ui, "Bounties", "Rich food that yields only to two or more working it together: what was taken, and what was left to spoil when a bounty expired.", &[("bounty_taken", "taken together", color::GRAIN), ("bounty_lost", "left to spoil", color::INK_SOFT)], "units per day", true)}
            {line_box(ui, "Wealth per head", "Mean food and ore carried per living soul.", &[("wealth_per_head", "wealth", color::INK)], "units", true)}
            {line_box(ui, "Inequality", "Gini coefficient of wealth: 0 when everyone holds the same, 1 when one holds all.", &[("gini", "gini", color::INK)], "", true)}
            <ChartBox title="Who holds what" note="Each point is a tenth of the population, poorest first; the dashed line is perfect equality." svg=lorenz rows=lorenz_rows />
            {line_box(ui, "Ore as money", "", &[("money_index", "money index", color::ORE)], "", true)}
            <p class="note">"Nobody can eat ore. The money index rises when ore is given in return for food, and rises faster when the ore is then passed on again: when it starts to be accepted because others will accept it."</p>
            <h2>"By people"</h2>
            {move || {
                let mut ps: Vec<PeopleView> = ui.peoples.get().into_iter().filter(|p| p.dissolved.is_none()).collect();
                ps.sort_by_key(|p| std::cmp::Reverse(p.population));
                let max_w = ps.iter().map(|p| p.wealth_per_head).fold(1e-6, f32::max);
                let max_r = ps.iter().map(|p| p.exchange_rate.max(p.sharing_rate)).fold(1e-6, f32::max);
                ps.into_iter().take(12).map(|p| view! {
                    <div class="multiple">
                        <span class="m-name">{p.name.trim_start_matches("the ").to_string()}</span>
                        <span class="m-bar wealth" style=format!("width:{:.0}%", p.wealth_per_head / max_w * 100.0) title="wealth per head"></span>
                        <span class="m-bar trade" style=format!("width:{:.0}%", p.exchange_rate / max_r * 100.0) title="exchanges"></span>
                        <span class="m-bar share" style=format!("width:{:.0}%", p.sharing_rate / max_r * 100.0) title="sharing"></span>
                    </div>
                }).collect_view()
            }}
            <p class="note small">"Bars: wealth per head (ink), exchanges (gold) and sharing (berry) per member per day."</p>
        </article>
    }
}

#[component]
pub fn CensusPage(ui: Ui) -> impl IntoView {
    keep_series_fresh(ui, CENSUS);
    let stream = Signal::derive(move || {
        let t = tpy(ui);
        let now = year_of(ui.tick.get(), t);
        let mut ps: Vec<PeopleView> = ui
            .peoples
            .get()
            .into_iter()
            .filter(|p| p.dissolved.is_none() && p.population_history.len() > 1)
            .collect();
        ps.sort_by_key(|p| std::cmp::Reverse(p.population));
        let n = ps
            .iter()
            .map(|p| p.population_history.len())
            .max()
            .unwrap_or(0);
        let layers: Vec<Line> = ps
            .iter()
            .take(10)
            .map(|p| {
                let pad = n - p.population_history.len();
                Line {
                    label: p.name.clone(),
                    colour: crate::atlas::wash(p.hue),
                    points: (0..n)
                        .map(|k| {
                            (
                                now - (n - 1 - k) as f32 / 4.0,
                                if k < pad {
                                    0.0
                                } else {
                                    p.population_history[k - pad] as f32
                                },
                            )
                        })
                        .collect(),
                }
            })
            .collect();
        charts::stream_chart(&layers, 130.0)
    });
    let stream_rows = Signal::derive(move || {
        ui.peoples
            .get()
            .into_iter()
            .filter(|p| p.dissolved.is_none())
            .map(|p| (p.name, p.population.to_string()))
            .collect()
    });
    let marks = move || {
        ui.chronicle
            .get()
            .into_iter()
            .filter(|e| {
                matches!(
                    e.kind,
                    EntryKind::PlentyEnded | EntryKind::MigrantsArrived | EntryKind::Famine
                )
            })
            .rev()
            .take(8)
            .map(|e| view! { <li>{e.text}</li> })
            .collect_view()
    };
    view! {
        <article class="census">
            <h1>"Census"</h1>
            <RangePicker ui=ui />
            <ChartBox title="The peoples, season by season" note="Each band is a people; the unaffiliated are not shown." svg=stream rows=stream_rows />
            {line_box(ui, "Population", "", &[("population", "souls", color::INK)], "souls", true)}
            {line_box(ui, "Births, migrants, and deaths", "", &[("births", "births", color::GRAIN), ("migrants", "migrants", color::FRUIT), ("deaths_hunger", "hunger", color::INK_SOFT), ("deaths_violence", "violence", color::BLOOD), ("deaths_old_age", "old age", color::ORE)], "per day", true)}
            {line_box(ui, "Age", "Mean age of the living.", &[("mean_age_years", "mean age", color::INK)], "years", true)}
            <h2>"Marks on the timeline"</h2>
            <ul class="marks">{marks}</ul>
        </article>
    }
}

#[component]
pub fn LineagesPage(ui: Ui) -> impl IntoView {
    let chosen: RwSignal<Option<u64>> = RwSignal::new(None);
    when_history_due(ui, move |range| {
        let now = ui.tick.get_untracked();
        let t = tpy(ui);
        let (from, _) = range.span(now, t);
        // Lineages are sampled once per season; ask for at least 2 seasons so stream_chart has >= 2 points.
        let from = from.min(now.saturating_sub(t / 2));
        engine::with(|e| e.query(HistoryQuery::Lineages { from, to: u64::MAX }));
    });
    let roots = move || {
        let data = ui.lineages.get();
        let mut peak: std::collections::BTreeMap<u64, (u32, f32)> = Default::default();
        for (_, row) in &data {
            for &(r, n, hue) in row {
                let e = peak.entry(r).or_insert((0, hue));
                e.0 = e.0.max(n);
            }
        }
        let mut v: Vec<(u64, u32, f32)> = peak.into_iter().map(|(r, (n, h))| (r, n, h)).collect();
        v.sort_by_key(|x| std::cmp::Reverse(x.1));
        v.truncate(10);
        v
    };
    let svg = Signal::derive(move || {
        let t = tpy(ui);
        let raw = ui.lineages.get();
        let latest = raw.last().map_or(0, |(tick, _)| *tick);
        let from = range_from(ui, latest);
        let data: Vec<_> = raw.into_iter().filter(|(tick, _)| *tick >= from).collect();
        let top = roots();
        let layers: Vec<Line> = top
            .iter()
            .map(|&(r, _, hue)| Line {
                label: names::family(r),
                colour: color::lineage(hue),
                points: data
                    .iter()
                    .map(|(tick, row)| {
                        (
                            year_of(*tick, t),
                            row.iter()
                                .find(|x| x.0 == r)
                                .map(|x| x.1 as f32)
                                .unwrap_or(0.0),
                        )
                    })
                    .collect(),
            })
            .collect();
        charts::stream_chart(&layers, 140.0)
    });
    let rows = Signal::derive(move || {
        roots()
            .into_iter()
            .map(|(r, n, _)| (names::family(r), format!("at most {n}")))
            .collect()
    });
    view! {
        <section class="lineages">
            <h2>"Lineages"</h2>
            <ChartBox title="Living descendants of each founder" note="The ten largest family lines; each band's colour is the family's hue on the map. Individual branches drift and fuse their surnames across generations." svg=svg rows=rows />
            <div class="lineage-list">
                {move || roots().into_iter().map(|(r, n, hue)| {
                    let on = move || chosen.get() == Some(r);
                    view! {
                        <button class="lineage" class:on=on on:click=move |_| {
                            let next = if chosen.get_untracked() == Some(r) { None } else { Some(r) };
                            chosen.set(next);
                            engine::with(|e| e.watch_lineage(next));
                        }>
                            <span class="swatch" style=format!("background:{}", color::css(color::lineage(hue)))></span>
                            {names::family(r)}<span class="num">{format!(" {n}")}</span>
                        </button>
                    }
                }).collect_view()}
            </div>
            {move || chosen.get().map(|r| view! { <p class="note">{format!("Living {}s in view glow on the map.", names::family(r))}</p> })}
        </section>
    }
}

#[component]
pub fn LexiconPage(ui: Ui) -> impl IntoView {
    view! {
        <section class="lexicon">
            <h2>"Lexicon"</h2>
            <p class="lede">"What each call seems to mean, judged by when it is used. Nobody gave the calls meanings; any meaning here was found by the people themselves."</p>
            {move || {
                let alpha = ui.run_meta.get().map(|m| m.alphabet).unwrap_or(8);
                ui.lexicon.get().into_iter().filter(move |l| l.token <= alpha).map(|l| {
                    let meaning = if l.associations.is_empty() {
                        view! { <span class="note">"no clear meaning yet"</span> }.into_any()
                    } else {
                        let words: Vec<String> = l.associations.iter().take(3).map(|(s, lift, _)| format!("used when {s} · {lift:.1}×")).collect();
                        view! { <span>{words.join("; ")}</span> }.into_any()
                    };
                    view! {
                        <div class="lex-row">
                            <span class="glyph" inner_html=crate::app::signal_svg(l.token)></span>
                            <span class="lex-num">{l.token}</span>
                            <span class="lex-meaning">{meaning}<span class="lex-use">{format!("{:.0} calls a day", l.uses_per_day)}</span></span>
                        </div>
                    }
                }).collect_view()
            }}
            <p class="note small">"“3.4×” means the situation is 3.4 times as likely when this call is made as at other calls."</p>
        </section>
    }
}
