//! Crucible Islands: fast headless ecological evolution & multi-tribe contact arenas.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

use serde::Serialize;
use tank_brain::genome_file;
use tank_sim::observe::{CH_AROMA, CH_DEATH, CH_PATH, CH_SHELTER, CH_SOUND, TILE_CHANNELS};
use tank_sim::{Config, EventKind, Genome, World};

pub struct CrucibleArgs {
    pub config: PathBuf,
    pub seed: Option<u64>,
    pub years: u64,
    pub every: u64,
    pub seed_genomes: Vec<PathBuf>,
    pub tribes: Vec<String>,
    pub out: Option<PathBuf>,
    pub export: usize,
    pub spatial_sigma: Option<f32>,
    pub cluster_origin: bool,
}

#[derive(Serialize)]
struct CrucibleSnapshot {
    year: u64,
    pop: usize,
    births_per_day: f32,
    two_parent_pct: f32,
    wean_pct: f32,
    migrants: u64,
    mean_shelter: f32,
    cave_pct: f32,
    on_path_pct: f32,
    field_rms: [f32; 5],
    tribes: BTreeMap<String, usize>,
}

#[derive(Serialize)]
struct CrucibleReport {
    config: String,
    seed: u64,
    years: u64,
    elapsed_secs: f64,
    final_pop: usize,
    exported: usize,
    snapshots: Vec<CrucibleSnapshot>,
}

fn load_genomes_from_path(p: &Path) -> Result<Vec<Genome>, String> {
    let mut out = Vec::new();
    if p.is_dir() {
        let mut files: Vec<PathBuf> = std::fs::read_dir(p)
            .map_err(|e| format!("{}: {e}", p.display()))?
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("bin"))
            .collect();
        files.sort();
        for f in files {
            let raw = std::fs::read(&f).map_err(|e| format!("{}: {e}", f.display()))?;
            out.push(genome_file::decode(&raw).map_err(|e| format!("{}: {e}", f.display()))?);
        }
    } else {
        let raw = std::fs::read(p).map_err(|e| format!("{}: {e}", p.display()))?;
        out.push(genome_file::decode(&raw).map_err(|e| format!("{}: {e}", p.display()))?);
    }
    Ok(out)
}

/// Compute RMS of the 5 landscape channels in `neural2`'s `w_tile` (8 rows × 34 cols).
pub fn landscape_rms(genomes: &[&Genome]) -> [f32; 5] {
    if genomes.is_empty() {
        return [0.0; 5];
    }
    let tile_in = TILE_CHANNELS + 4; // + SOC_VAL
    let cols = [CH_SOUND, CH_AROMA, CH_PATH, CH_DEATH, CH_SHELTER];
    let mut sum_sq = [0.0f64; 5];
    let mut count = 0usize;
    for g in genomes {
        if g.mind.len() < 8 * tile_in {
            continue;
        }
        for k in 0..8 {
            let row = k * tile_in;
            for (ci, &col) in cols.iter().enumerate() {
                let v = g.mind[row + col] as f64;
                sum_sq[ci] += v * v;
            }
        }
        count += 8;
    }
    if count == 0 {
        return [0.0; 5];
    }
    let mut out = [0.0f32; 5];
    for i in 0..5 {
        out[i] = (sum_sq[i] / count as f64).sqrt() as f32;
    }
    out
}

pub fn run(args: CrucibleArgs) -> Result<(), String> {
    let text = std::fs::read_to_string(&args.config)
        .map_err(|e| format!("{}: {e}", args.config.display()))?;
    let mut cfg = Config::from_toml(&text).map_err(|e| e.to_string())?;
    if let Some(s) = args.seed {
        cfg.seed = s;
    }

    // Load seed genomes (either plain paths or labeled `TribeName:path`).
    let mut seeds: Vec<Genome> = Vec::new();
    let mut tribe_names: Vec<String> = Vec::new();
    let mut tribe_centroids: Vec<(String, Vec<f32>)> = Vec::new();
    let landscape_vec = |g: &Genome| -> Vec<f32> {
        let tile_in = TILE_CHANNELS + 4;
        let cols = [CH_SOUND, CH_AROMA, CH_PATH, CH_DEATH, CH_SHELTER];
        let mut out = Vec::with_capacity(40);
        if g.mind.len() >= 8 * tile_in {
            for k in 0..8 {
                for &c in &cols {
                    out.push(g.mind[k * tile_in + c]);
                }
            }
        }
        out
    };
    for spec in &args.tribes {
        let Some((name, path_str)) = spec.split_once(':') else {
            return Err(format!("--tribe expects NAME:PATH, got {spec:?}"));
        };
        let mut gs = load_genomes_from_path(Path::new(path_str))?;
        if gs.is_empty() {
            return Err(format!("no .bin genomes found in {path_str}"));
        }
        tribe_names.push(name.to_string());
        // Compute founding landscape-weight centroid for direct introgression tracking.
        let mut mean = vec![0.0f32; 40];
        let mut cnt = 0usize;
        for g in &gs {
            let v = landscape_vec(g);
            if v.len() == 40 {
                for (a, b) in mean.iter_mut().zip(v.iter()) {
                    *a += *b;
                }
                cnt += 1;
            }
        }
        if cnt > 0 {
            for a in &mut mean {
                *a /= cnt as f32;
            }
            tribe_centroids.push((name.to_string(), mean));
        }
        // Tag initial surname with tribe prefix so we can track tribe survival & fusion!
        for g in &mut gs {
            g.traits.surname = name.to_string();
        }
        seeds.extend(gs);
    }
    for p in &args.seed_genomes {
        seeds.extend(load_genomes_from_path(p)?);
    }

    // Optionally boost spatial mutation sigma (last 5 floats of neural2 genome: Spatial is index 0).
    if let Some(sig) = args.spatial_sigma {
        for g in &mut seeds {
            let n = g.mind.len();
            if n >= 5 {
                let idx = n - 5; // MutGroup::Spatial
                g.mind[idx] = g.mind[idx].max(sig);
            }
        }
    }

    let mut ctrl = tank_brain::controller_by_name(&cfg.engine.controller, &cfg)
        .ok_or_else(|| format!("unknown controller {:?}", cfg.engine.controller))?;

    let mut world = if seeds.is_empty() {
        World::new(cfg.clone(), ctrl.as_mut()).map_err(|e| e.to_string())?
    } else {
        World::with_founders(cfg.clone(), ctrl.as_mut(), &seeds).map_err(|e| e.to_string())?
    };

    // Optional single-origin clustering for recolonization experiments: pack all founders
    // into one plains/forest border valley on the western half of the island.
    let origin: Option<(i32, i32)> = if args.cluster_origin {
        let w = world.terrain.width as i32;
        let h = world.terrain.height as i32;
        let mut best: Option<(i32, i32, i32)> = None;
        for y in 4..(h - 4) {
            for x in 4..(w / 2).max(5) {
                let ti = world.terrain.idx(x as u32, y as u32);
                if !world.terrain.kind[ti].is_land() {
                    continue;
                }
                let (mut p, mut f) = (0i32, 0i32);
                for dy in -3..=3 {
                    for dx in -3..=3 {
                        let k =
                            world.terrain.kind[world.terrain.idx((x + dx) as u32, (y + dy) as u32)];
                        if k == tank_sim::terrain::Kind::Plains {
                            p += 1;
                        }
                        if k == tank_sim::terrain::Kind::Forest {
                            f += 1;
                        }
                    }
                }
                let score = p.min(f) * 10 - x; // rich border, biased west
                if best.is_none_or(|b| score > b.2) {
                    best = Some((x, y, score));
                }
            }
        }
        let (ox, oy) = best.map(|b| (b.0, b.1)).unwrap_or((w / 4, h / 2));
        // Collect free passable tiles sorted by distance from (ox, oy).
        let mut tiles: Vec<(i32, u32, u32)> = Vec::new();
        for y in 1..(h - 1) {
            for x in 1..(w - 1) {
                let ti = world.terrain.idx(x as u32, y as u32);
                if world.terrain.kind[ti].passable() {
                    let d2 = (x - ox) * (x - ox) + (y - oy) * (y - oy);
                    tiles.push((d2, x as u32, y as u32));
                }
            }
        }
        tiles.sort_by_key(|t| t.0);
        let ids: Vec<_> = world
            .bodies
            .living()
            .map(|s| world.bodies.id[s as usize])
            .collect();
        // First clear occ via moving sequentially to nearest free tiles.
        let mut ti_cursor = 0usize;
        for id in ids {
            while ti_cursor < tiles.len() {
                let (_, tx, ty) = tiles[ti_cursor];
                ti_cursor += 1;
                if world.teleport(id, tx, ty) {
                    break;
                }
            }
        }
        eprintln!("clustered all founders at single western origin ({ox}, {oy})");
        Some((ox, oy))
    } else {
        None
    };

    let tpy = world.ticks_per_year().max(1);
    let tpd = world.config.calendar.ticks_per_day.max(1) as f32;
    let total_ticks = args.years * tpy;
    let every = args.every.max(1);

    eprintln!(
        "crucible: {}×{} seed={} years={} seeds={} controller={}",
        cfg.world.width,
        cfg.world.height,
        cfg.seed,
        args.years,
        seeds.len(),
        cfg.engine.controller
    );
    println!(
        "{:>5} {:>5} {:>6} {:>5} {:>6} {:>5} {:>5} {:>6} {:>6}  {:>29}",
        "year",
        "pop",
        "b/day",
        "2par",
        "wean%",
        "migr",
        "shlt",
        "cave%",
        "path%",
        "RMS(snd  arm  pth  dth  shl)"
    );

    let start = Instant::now();
    let mut snapshots = Vec::new();
    let mut win_births = 0u64;
    let mut win_two_parent = 0u64;
    let mut win_weaned = 0u64;
    let mut win_migrants = 0u64;
    let mut win_ticks = 0u64;

    for _ in 0..total_ticks {
        let te = world.step(ctrl.as_mut());
        win_ticks += 1;
        if world
            .tick
            .is_multiple_of(world.config.calendar.ticks_per_day.max(1) as u64)
        {
            win_weaned += world.weaned_today as u64;
        }
        for ev in &te.events {
            if let EventKind::Born { parents, .. } = ev.kind {
                if parents[0] == tank_sim::BodyId::NONE {
                    win_migrants += 1;
                } else {
                    win_births += 1;
                    if parents[1] != tank_sim::BodyId::NONE {
                        win_two_parent += 1;
                    }
                }
            }
        }

        if world.tick.is_multiple_of(tpy * every) {
            let year = world.tick / tpy;
            let days = (win_ticks as f32 / tpd).max(1.0);
            let b_day = win_births as f32 / days;
            let two_pct = if win_births > 0 {
                win_two_parent as f32 / win_births as f32 * 100.0
            } else {
                0.0
            };
            let wean_pct = if win_births > 0 {
                win_weaned as f32 / win_births as f32 * 100.0
            } else {
                0.0
            };

            let living: Vec<u32> = world.bodies.living().collect();
            let pop = living.len();
            let mut shlt_sum = 0.0f32;
            let mut cave_n = 0usize;
            let mut path_n = 0usize;
            let mut gs = Vec::with_capacity(pop);
            let mut tribes: BTreeMap<String, usize> = BTreeMap::new();
            for &s in &living {
                let i = s as usize;
                let pos = world.bodies.pos[i] as usize;
                shlt_sum += world.fields.shelter.get(pos).copied().unwrap_or(0.0);
                if world.terrain.is_cave(pos) {
                    cave_n += 1;
                }
                if world.fields.paths.get(pos).copied().unwrap_or(0.0) > 0.15 {
                    path_n += 1;
                }
                gs.push(&world.bodies.genome[i]);
                if !tribe_names.is_empty() {
                    let sur = &world.bodies.genome[i].traits.surname;
                    let matched = tribe_names
                        .iter()
                        .find(|t| {
                            sur.to_lowercase()
                                .starts_with(&t[..t.len().min(3)].to_lowercase())
                        })
                        .cloned()
                        .unwrap_or_else(|| "Other/Fused".into());
                    *tribes.entry(matched).or_default() += 1;
                }
            }
            let mean_shlt = if pop > 0 { shlt_sum / pop as f32 } else { 0.0 };
            let cave_pct = if pop > 0 {
                cave_n as f32 / pop as f32 * 100.0
            } else {
                0.0
            };
            let path_pct = if pop > 0 {
                path_n as f32 / pop as f32 * 100.0
            } else {
                0.0
            };
            let rms = landscape_rms(&gs);

            println!(
                "{:>5} {:>5} {:>6.2} {:>4.0}% {:>5.1}% {:>5} {:>5.2} {:>5.1}% {:>5.1}%  {:>5.3} {:>4.2} {:>4.2} {:>4.2} {:>4.2}",
                year,
                pop,
                b_day,
                two_pct,
                wean_pct,
                win_migrants,
                mean_shlt,
                cave_pct,
                path_pct,
                rms[0],
                rms[1],
                rms[2],
                rms[3],
                rms[4]
            );
            if let Some((ox, oy)) = origin {
                let mut cells: BTreeMap<(u32, u32), usize> = BTreeMap::new();
                let mut far_n = 0usize;
                let mut max_d = 0i32;
                let mut stock_sum = 0.0f32;
                let mut stock_n = 0usize;
                for &s in &living {
                    let pos = world.bodies.pos[s as usize] as usize;
                    let (x, y) = world.terrain.xy(pos);
                    *cells.entry((x / 16, y / 16)).or_default() += 1;
                    let d = (x as i32 - ox).abs().max((y as i32 - oy).abs());
                    if d > 20 {
                        far_n += 1;
                    }
                    max_d = max_d.max(d);
                    let cap = world.cap[pos];
                    if cap > 0.0 {
                        stock_sum += world.stock[pos] / cap;
                        stock_n += 1;
                    }
                }
                let colonies = cells.values().filter(|&&c| c >= 5).count();
                let far_pct = far_n as f32 / pop.max(1) as f32 * 100.0;
                let stock_pct = if stock_n > 0 {
                    stock_sum / stock_n as f32 * 100.0
                } else {
                    0.0
                };
                println!(
                    "      spread: colonies={colonies} (cells>=5) · far(>20t)={far_n} ({far_pct:.1}%) · maxDist={max_d} · localStock={stock_pct:.1}%"
                );
            }
            if !tribes.is_empty() {
                let summary: Vec<String> = tribes
                    .iter()
                    .map(|(k, v)| {
                        format!("{k}:{v} ({:.0}%)", *v as f32 / pop.max(1) as f32 * 100.0)
                    })
                    .collect();
                println!("      surnames: {}", summary.join(" · "));
                if !tribe_centroids.is_empty() {
                    let mut gene_votes: BTreeMap<&str, usize> = BTreeMap::new();
                    for g in &gs {
                        let v = landscape_vec(g);
                        if v.len() == 40
                            && let Some((best_name, _)) = tribe_centroids.iter().min_by(|a, b| {
                                let da: f32 =
                                    a.1.iter().zip(&v).map(|(x, y)| (x - y).powi(2)).sum();
                                let db: f32 =
                                    b.1.iter().zip(&v).map(|(x, y)| (x - y).powi(2)).sum();
                                da.total_cmp(&db)
                            })
                        {
                            *gene_votes.entry(best_name.as_str()).or_default() += 1;
                        }
                    }
                    let gsum: Vec<String> = gene_votes
                        .iter()
                        .map(|(k, v)| format!("{k}:{:.0}%", *v as f32 / pop.max(1) as f32 * 100.0))
                        .collect();
                    println!("      sensory-genes: {}", gsum.join(" · "));
                }
            }

            snapshots.push(CrucibleSnapshot {
                year,
                pop,
                births_per_day: b_day,
                two_parent_pct: two_pct,
                wean_pct,
                migrants: win_migrants,
                mean_shelter: mean_shlt,
                cave_pct,
                on_path_pct: path_pct,
                field_rms: rms,
                tribes,
            });

            win_births = 0;
            win_two_parent = 0;
            win_weaned = 0;
            win_migrants = 0;
            win_ticks = 0;
        }
    }

    let elapsed = start.elapsed().as_secs_f64();
    let mut exported = 0usize;
    if let Some(out_dir) = &args.out {
        std::fs::create_dir_all(out_dir).map_err(|e| format!("{}: {e}", out_dir.display()))?;
        let mut living: Vec<u32> = world.bodies.living().collect();
        // Prefer proven parents (raised > children > age).
        living.sort_by_key(|&s| {
            let i = s as usize;
            std::cmp::Reverse((
                world.bodies.raised.get(i).copied().unwrap_or(0),
                world.bodies.children[i],
                world.tick.saturating_sub(world.bodies.born[i]),
            ))
        });
        for &s in living.iter().take(args.export) {
            let i = s as usize;
            let id = world.bodies.id[i].0;
            let bytes = genome_file::encode(&world.bodies.genome[i]);
            let p = out_dir.join(format!("{id}.bin"));
            std::fs::write(&p, bytes).map_err(|e| format!("{}: {e}", p.display()))?;
            exported += 1;
        }
        let report = CrucibleReport {
            config: args.config.display().to_string(),
            seed: cfg.seed,
            years: args.years,
            elapsed_secs: elapsed,
            final_pop: living.len(),
            exported,
            snapshots,
        };
        let rpath = out_dir.join("report.json");
        let json = serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?;
        std::fs::write(&rpath, json).map_err(|e| format!("{}: {e}", rpath.display()))?;
        eprintln!(
            "done in {elapsed:.1}s ({:.0} ticks/s): exported {exported} genomes -> {}",
            total_ticks as f64 / elapsed.max(1e-6),
            out_dir.display()
        );
    } else {
        eprintln!(
            "done in {elapsed:.1}s ({:.0} ticks/s)",
            total_ticks as f64 / elapsed.max(1e-6)
        );
    }
    Ok(())
}
