//! `tank-cli analyze` (a summary of a run's telemetry) and printing a chronicle as a book.

pub(super) fn analyze_run(run_dir: &std::path::Path, every_years: u64) -> Result<(), String> {
    use tank_server::telemetry::{ProbeRecord, SeasonRecord, ShiftEvent};
    let hist = run_dir.join("history");
    let seasons_path = hist.join("seasons.jsonl");
    let seasons: Vec<SeasonRecord> = match std::fs::read_to_string(&seasons_path) {
        Ok(text) => text
            .lines()
            .filter_map(|l| serde_json::from_str::<SeasonRecord>(l).ok())
            .collect(),
        Err(_) => Vec::new(),
    };
    if seasons.is_empty() {
        println!("No seasonal telemetry yet in {}", seasons_path.display());
    } else {
        println!(
            "{:>10} {:>6} {:>7} {:>6} {:>7} {:>6} {:>7} {:>7} {:>5}  top surname",
            "years", "pop", "births", "2par%", "wean%", "migr", "cEat%", "aGive%", "surn"
        );
        let mut by_bin: std::collections::BTreeMap<u64, Vec<&SeasonRecord>> =
            std::collections::BTreeMap::new();
        for r in &seasons {
            let bin = (r.year.saturating_sub(1) / every_years) * every_years + 1;
            by_bin.entry(bin).or_default().push(r);
        }
        for (start, grp) in by_bin {
            let n = grp.len() as f32;
            let avg = |f: fn(&SeasonRecord) -> f32| grp.iter().map(|r| f(r)).sum::<f32>() / n;
            let births = avg(|r| r.births);
            let two_p = if births > 1e-4 {
                100.0 * avg(|r| r.births_two_parent) / births
            } else {
                0.0
            };
            let wean = if births > 1e-4 {
                100.0 * avg(|r| r.weaned) / births
            } else {
                0.0
            };
            let last = grp.last().unwrap();
            let top = last
                .top_surnames
                .first()
                .map(|(s, c)| format!("{s} ({c})"))
                .unwrap_or_else(|| "-".into());
            println!(
                "{:>4}-{:<5} {:>6.0} {:>7.2} {:>5.0}% {:>6.1}% {:>6.2} {:>6.1}% {:>6.1}% {:>5}  {}",
                start,
                start + every_years - 1,
                avg(|r| r.pop),
                births,
                two_p,
                wean,
                avg(|r| r.migrants),
                avg(|r| r.child_actions[3]) * 100.0,
                avg(|r| r.adult_actions[4]) * 100.0,
                last.unique_surnames,
                top,
            );
        }
    }

    let shifts_path = hist.join("shifts.jsonl");
    if let Ok(text) = std::fs::read_to_string(&shifts_path) {
        let shifts: Vec<ShiftEvent> = text
            .lines()
            .filter_map(|l| serde_json::from_str(l).ok())
            .collect();
        if !shifts.is_empty() {
            println!("\nDetected regime shifts ({}):", shifts.len());
            for sh in shifts {
                println!("  Year {:>4} [{:<18}] {}", sh.year, sh.kind, sh.summary);
            }
        }
    }

    let probes_path = hist.join("probes.jsonl");
    if let Ok(text) = std::fs::read_to_string(&probes_path) {
        let probes: Vec<ProbeRecord> = text
            .lines()
            .filter_map(|l| serde_json::from_str(l).ok())
            .collect();
        if !probes.is_empty() {
            println!(
                "\nBackground brain probes ({}):\n{:>6} {:>4} {:>8} {:>8} {:>8} {:>8} {:>8}",
                probes.len(),
                "year",
                "n",
                "forage%",
                "eaten",
                "kinBias",
                "atkSurv%",
                "recDiff"
            );
            for p in probes {
                println!(
                    "{:>6} {:>4} {:>7.0}% {:>8.2} {:>8.2} {:>7.0}% {:>8.2}",
                    p.year,
                    p.sampled,
                    p.forage_survived * 100.0,
                    p.forage_eaten,
                    p.kin_bias,
                    p.under_attack_survived * 100.0,
                    p.recognition_diff
                );
            }
        }
    }
    Ok(())
}

/// Print entries as a book: oldest first, grouped under year headings.
pub(super) fn print_book(
    entries: &[tank_proto::observe::Entry],
    min: tank_proto::observe::Importance,
    peoples: Option<&[u64]>,
    cal: &tank_sim::config::CalendarConfig,
) {
    use tank_proto::observe::Importance;
    let mut year = 0;
    let mut n = 0;
    for e in entries
        .iter()
        .filter(|e| e.importance >= min)
        .filter(|e| peoples.is_none_or(|ids| e.peoples.iter().any(|p| ids.contains(p))))
    {
        let y = tank_sim::calendar::Date::from_tick(e.tick, cal).year;
        if y != year {
            println!("\n  YEAR {y}\n");
            year = y;
        }
        let mark = match e.importance {
            Importance::Major => "❧",
            Importance::Notable => "·",
            Importance::Minor => " ",
        };
        println!("  {mark} {}", e.text);
        n += 1;
    }
    if n == 0 {
        println!("(nothing worth recording yet)");
    }
}
