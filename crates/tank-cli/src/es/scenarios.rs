//! The ES training scenarios: small scripted worlds, each scoring one skill.

use super::*;

pub(super) fn eval_winter_caves(genome: &Genome, cfg: &Config, ep_seed: u64) -> f32 {
    let size = 21u32;
    let mut c = base_arena_config(cfg, size);
    c.seed = ep_seed;
    c.world.cold_cost = 0.35; // harsh winter cold on exposed plains!
    c.world.season_growth = [0.5, 0.5, 0.5, 0.5];
    let mut kind = vec![Kind::Plains; (size * size) as usize];
    let mut cave = vec![false; (size * size) as usize];
    for y in 0..size {
        for x in 0..size {
            let i = (y * size + x) as usize;
            if x == 0 || y == 0 || x == size - 1 || y == size - 1 {
                kind[i] = Kind::DeepWater;
            }
        }
    }
    // Place a mountain outcrop with a cave 3-5 tiles away in a random cardinal direction.
    let mut rng = Rng::stream(ep_seed, 1, Purpose::Terrain, 11);
    let dir = (rng.next_u64() % 4) as usize;
    let cx = size as i32 / 2;
    let cy = size as i32 / 2;
    let offsets = [(0, -4), (4, 0), (0, 4), (-4, 0)];
    let (mx, my) = (cx + offsets[dir].0, cy + offsets[dir].1);
    let mi = (my as u32 * size + mx as u32) as usize;
    kind[mi] = Kind::Mountain;
    cave[mi] = true;
    // Also place a small forest strip nearby for fruit balance.
    let fdir = (dir + 2) % 4;
    for d in -1..=1 {
        let fx = (cx + offsets[fdir].0 / 2 + if fdir.is_multiple_of(2) { d } else { 0 })
            .clamp(2, size as i32 - 3);
        let fy = (cy + offsets[fdir].1 / 2 + if fdir % 2 == 1 { d } else { 0 })
            .clamp(2, size as i32 - 3);
        kind[(fy as u32 * size + fx as u32) as usize] = Kind::Forest;
    }

    let mut terrain = Terrain::from_kinds(size, size, kind, vec![false; (size * size) as usize]);
    terrain.cave = cave;
    let mut ctrl = tank_brain::controller_by_name("neural2", &c).unwrap();
    let mut world = World::empty(c, terrain);
    // Start in Winter (season 3)!
    world.tick = world.ticks_per_year() * 3 / 4;
    let id = world
        .place(cx as u32, cy as u32, genome.clone(), ctrl.as_mut())
        .unwrap();

    let ticks = 360u64;
    let mut alive_ticks = 0u32;
    let mut shelter_sum = 0.0f32;
    let mut cave_ticks = 0u32;
    let mut energy_sum = 0.0f32;
    for _ in 0..ticks {
        world.step(ctrl.as_mut());
        let Some(s) = world.slot_of(id) else {
            break;
        };
        alive_ticks += 1;
        let i = s as usize;
        let pos = world.bodies.pos[i] as usize;
        shelter_sum += world.fields.shelter.get(pos).copied().unwrap_or(0.0);
        if world.terrain.is_cave(pos) {
            cave_ticks += 1;
        }
        energy_sum += (world.bodies.grain[i] + world.bodies.fruit[i]) / 200.0;
    }
    let surv = alive_ticks as f32 / ticks as f32;
    let mean_sh = shelter_sum / ticks as f32;
    let cave_frac = cave_ticks as f32 / ticks as f32;
    let mean_e = energy_sum / ticks as f32;
    surv * 1.5 + mean_sh * 1.5 + cave_frac * 2.0 + mean_e * 0.5
}

pub(super) fn eval_aroma_hunt(genome: &Genome, cfg: &Config, ep_seed: u64) -> f32 {
    let size = 25u32;
    let mut c = base_arena_config(cfg, size);
    c.seed = ep_seed;
    c.world.grain_cap = 0.0; // zero standing food — MUST find the bounty via aroma!
    c.world.fruit_cap = 0.0;
    c.world.bounty_solo_take = 4.0;
    c.world.bounty_any_side = true;
    let mut kind = vec![Kind::Plains; (size * size) as usize];
    for y in 0..size {
        for x in 0..size {
            let i = (y * size + x) as usize;
            if x == 0 || y == 0 || x == size - 1 || y == size - 1 {
                kind[i] = Kind::DeepWater;
            }
        }
    }
    let terrain = Terrain::from_kinds(size, size, kind, vec![false; (size * size) as usize]);
    let mut ctrl = tank_brain::controller_by_name("neural2", &c).unwrap();
    let mut world = World::empty(c, terrain);

    let cx = size as i32 / 2;
    let cy = size as i32 / 2;
    let mut rng = Rng::stream(ep_seed, 2, Purpose::Terrain, 22);
    let dir = (rng.next_u64() % 4) as usize;
    let dist = 7 + (rng.next_u64() % 4) as i32; // 7..=10 tiles away (well outside 5x5 sight!)
    let offsets = [(0, -dist), (dist, 0), (0, dist), (-dist, 0)];
    let (bx, by) = (cx + offsets[dir].0, cy + offsets[dir].1);
    let btile = world.terrain.idx(bx as u32, by as u32) as u32;
    world.bounties.push(Bounty {
        tile: btile,
        item: Item::Grain,
        food: 80.0,
        full: 80.0,
        until: 1000,
        recent: Vec::new(),
    });
    // Pre-diffuse aroma for 20 ticks so the plume already reaches spawn!
    for _ in 0..20 {
        world.fields.step(&world.terrain, &[btile], &[]);
    }
    let id = world
        .place(cx as u32, cy as u32, genome.clone(), ctrl.as_mut())
        .unwrap();

    let ticks = 300u64;
    let init_dist = dist as f32;
    let mut best_dist = init_dist;
    let mut bounty_food = 0.0f32;
    let mut alive_ticks = 0u32;
    for _ in 0..ticks {
        let te = world.step(ctrl.as_mut());
        for ev in &te.events {
            if let EventKind::WorkedBounty { amount, .. } = ev.kind {
                bounty_food += amount;
            }
        }
        let Some(s) = world.slot_of(id) else {
            break;
        };
        alive_ticks += 1;
        let (x, y) = world.terrain.xy(world.bodies.pos[s as usize] as usize);
        let d = ((x as i32 - bx).abs() + (y as i32 - by).abs()) as f32;
        best_dist = best_dist.min(d);
    }
    let closed = ((init_dist - best_dist) / init_dist).clamp(0.0, 1.0);
    let surv = alive_ticks as f32 / ticks as f32;
    closed * 2.0 + (bounty_food / 20.0).min(3.0) + surv * 0.5
}

pub(super) fn eval_rustle_rendezvous(genome: &Genome, cfg: &Config, ep_seed: u64) -> f32 {
    let size = 25u32;
    let mut c = base_arena_config(cfg, size);
    c.seed = ep_seed;
    let mut kind = vec![Kind::Plains; (size * size) as usize];
    for y in 0..size {
        for x in 0..size {
            let i = (y * size + x) as usize;
            if x == 0 || y == 0 || x == size - 1 || y == size - 1 {
                kind[i] = Kind::DeepWater;
            }
        }
    }
    let terrain = Terrain::from_kinds(size, size, kind, vec![false; (size * size) as usize]);
    let neural = tank_brain::controller_by_name("neural2", &c).unwrap();
    let mut world = World::empty(c, terrain);

    let cx = size as i32 / 2;
    let cy = size as i32 / 2;
    let mut rng = Rng::stream(ep_seed, 3, Purpose::Terrain, 33);
    let dir = (rng.next_u64() % 4) as usize;
    let dist = 7 + (rng.next_u64() % 3) as i32; // 7..=9 tiles away (outside 5x5 sight)
    let offsets = [(0, -dist), (dist, 0), (0, dist), (-dist, 0)];
    let (px, py) = (cx + offsets[dir].0, cy + offsets[dir].1);

    let mut pctrl = PartnerCtrl {
        neural,
        partner_slot: None,
        anchor: (px, py),
    };
    let id_me = world
        .place(cx as u32, cy as u32, genome.clone(), &mut pctrl)
        .unwrap();
    let id_other = world
        .place(px as u32, py as u32, genome.clone(), &mut pctrl)
        .unwrap();
    pctrl.partner_slot = world.slot_of(id_other);

    let ticks = 260u64;
    let init_dist = dist as f32;
    let mut best_dist = init_dist;
    let mut close_ticks = 0u32;
    for _ in 0..ticks {
        world.step(&mut pctrl);
        let (Some(s1), Some(s2)) = (world.slot_of(id_me), world.slot_of(id_other)) else {
            break;
        };
        let (x1, y1) = world.terrain.xy(world.bodies.pos[s1 as usize] as usize);
        let (x2, y2) = world.terrain.xy(world.bodies.pos[s2 as usize] as usize);
        let d = ((x1 as i32 - x2 as i32).abs() + (y1 as i32 - y2 as i32).abs()) as f32;
        best_dist = best_dist.min(d);
        if d <= 2.0 {
            close_ticks += 1;
        }
    }
    let closed = ((init_dist - best_dist) / init_dist).clamp(0.0, 1.0);
    let close_frac = close_ticks as f32 / ticks as f32;
    closed * 2.0 + close_frac * 3.0
}

pub(super) fn eval_path_forager(genome: &Genome, cfg: &Config, ep_seed: u64) -> f32 {
    let size = 25u32;
    let mut c = base_arena_config(cfg, size);
    c.seed = ep_seed;
    c.world.path_move_discount = 0.60;
    let mut kind = vec![Kind::Plains; (size * size) as usize];
    for y in 0..size {
        for x in 0..size {
            let i = (y * size + x) as usize;
            if x == 0 || y == 0 || x == size - 1 || y == size - 1 {
                kind[i] = Kind::DeepWater;
            }
        }
    }
    let terrain = Terrain::from_kinds(size, size, kind, vec![false; (size * size) as usize]);
    let mut ctrl = tank_brain::controller_by_name("neural2", &c).unwrap();
    let mut world = World::empty(c, terrain);

    let cx = size as i32 / 2;
    let cy = size as i32 / 2;
    let mut rng = Rng::stream(ep_seed, 4, Purpose::Terrain, 44);
    let dir = (rng.next_u64() % 4) as usize;
    let step = [(0, -1), (1, 0), (0, 1), (-1, 0)][dir];
    // Carve a clear worn path leading 9 tiles from spawn to a rich fruit/grain cache!
    for k in 1..=9 {
        let tx = (cx + step.0 * k) as u32;
        let ty = (cy + step.1 * k) as u32;
        let ti = world.terrain.idx(tx, ty);
        world.fields.paths[ti] = 0.95;
    }
    let gx = (cx + step.0 * 9) as u32;
    let gy = (cy + step.1 * 9) as u32;
    let gtile = world.terrain.idx(gx, gy) as u32;
    world.caches.push((gtile, [6.0, 6.0, 0.0]));

    let id = world
        .place(cx as u32, cy as u32, genome.clone(), ctrl.as_mut())
        .unwrap();
    let ticks = 220u64;
    let mut on_path_ticks = 0u32;
    let mut best_dist = 9.0f32;
    for _ in 0..ticks {
        world.step(ctrl.as_mut());
        let Some(s) = world.slot_of(id) else {
            break;
        };
        let pos = world.bodies.pos[s as usize] as usize;
        if world.fields.paths[pos] > 0.5 {
            on_path_ticks += 1;
        }
        let (x, y) = world.terrain.xy(pos);
        let d = ((x as i32 - gx as i32).abs() + (y as i32 - gy as i32).abs()) as f32;
        best_dist = best_dist.min(d);
    }
    let closed = ((9.0 - best_dist) / 9.0).clamp(0.0, 1.0);
    let path_frac = on_path_ticks as f32 / ticks as f32;
    closed * 2.0 + path_frac * 2.0
}

/// 4 copies of the candidate live together on an OPEN 41×41 plains/forest border with real
/// obligate 2-parent courting, giving, and childhood feeding. Unlike a cramped fenced box,
/// wandering off at 70% Move loses your newborns and tanks the score!
pub(super) fn eval_court_and_feed(genome: &Genome, cfg: &Config, ep_seed: u64) -> f32 {
    let size = 41u32;
    let mut c = base_arena_config(cfg, size);
    c.seed = ep_seed;
    c.actions.reproduce_threshold = cfg.actions.reproduce_threshold;
    c.actions.maturity_days = 0.0; // founders start as mature adults
    c.engine.childhood = true;
    c.body.childhood_min_days = 12.0; // 120 ticks so children can wean within a 280-tick episode
    c.body.start_meters = 0.85;
    let mut kind = vec![Kind::Plains; (size * size) as usize];
    for y in 0..size {
        for x in 0..size {
            let i = (y * size + x) as usize;
            if x == 0 || y == 0 || x == size - 1 || y == size - 1 {
                kind[i] = Kind::DeepWater;
            } else if x >= size / 2 {
                kind[i] = Kind::Forest;
            }
        }
    }
    let terrain = Terrain::from_kinds(size, size, kind, vec![false; (size * size) as usize]);
    let mut ctrl = tank_brain::controller_by_name("neural2", &c).unwrap();
    let mut world = World::empty(c, terrain);

    let cx = size / 2;
    let cy = size / 2;
    let starts = [(cx - 1, cy), (cx, cy), (cx - 1, cy + 1), (cx, cy + 1)];
    let mut founders = Vec::with_capacity(4);
    for &(x, y) in &starts {
        if let Some(id) = world.place(x, y, genome.clone(), ctrl.as_mut()) {
            if let Some(s) = world.slot_of(id) {
                world.bodies.inv[s as usize] = [2.0, 2.0, 0.0];
            }
            founders.push(id);
        }
    }

    let ticks = 280u64;
    let tpd = world.config.calendar.ticks_per_day.max(1) as u64;
    let mut two_parent_births = 0u32;
    let mut weaned = 0u32;
    let mut child_gifts = 0u32;
    let mut adult_gifts = 0u32;
    let mut alive_sum = 0u32;
    let mut near_home_sum = 0u32;

    for _ in 0..ticks {
        let te = world.step(ctrl.as_mut());
        if world.tick.is_multiple_of(tpd) {
            weaned += world.weaned_today;
        }
        for ev in &te.events {
            match ev.kind {
                EventKind::Born { parents, .. } => {
                    if parents[1] != tank_sim::BodyId::NONE {
                        two_parent_births += 1;
                    }
                }
                EventKind::Gave { to, .. } => {
                    if let Some(s) = world.slot_of(to) {
                        if world.is_dependent(s) {
                            child_gifts += 1;
                        } else {
                            adult_gifts += 1;
                        }
                    }
                }
                _ => {}
            }
        }
        for &id in &founders {
            if let Some(s) = world.slot_of(id) {
                alive_sum += 1;
                let (x, y) = world.terrain.xy(world.bodies.pos[s as usize] as usize);
                if (x as i32 - cx as i32)
                    .abs()
                    .max((y as i32 - cy as i32).abs())
                    <= 5
                {
                    near_home_sum += 1;
                }
            }
        }
    }

    let surv = alive_sum as f32 / (ticks as f32 * 4.0);
    let cohesion = near_home_sum as f32 / (ticks as f32 * 4.0);
    let b_score = (two_parent_births as f32 * 0.70).min(2.1);
    let w_score = (weaned as f32 * 1.50).min(3.0);
    let cg_score = (child_gifts as f32 * 0.25).min(1.5);
    let ag_score = (adult_gifts as f32 * 0.05).min(0.6);
    surv * 1.0 + cohesion * 1.0 + b_score + w_score + cg_score + ag_score
}

/// End-to-end 32×32 micro-island with caves, winter cold, bounties, worn paths, and
/// 12 clones of the candidate. Zero proxy hacking: scored directly on island survival,
/// two-parent births, weaned children, bounty foraging, and shelter.
pub(super) fn eval_mini_island(genome: &Genome, cfg: &Config, ep_seed: u64) -> f32 {
    let size = 32u32;
    let mut c = base_arena_config(cfg, size);
    c.seed = ep_seed;
    c.world.water_share = 0.30;
    c.world.mountain_share = 0.14;
    c.world.min_plains = 0.15;
    c.world.min_forest = 0.15;
    c.world.min_mountain = 0.06;
    c.world.elevation_scale = 14.0;
    c.world.moisture_scale = 24.0;
    c.world.rivers = 3;
    c.world.cave_density = 0.16;
    c.world.cold_cost = 0.16;
    c.world.bounty_per_day = 4.0;
    c.world.bounty_food = 60.0;
    c.world.bounty_take = 6.0;
    c.world.bounty_solo_take = 1.5;
    c.world.bounty_any_side = true;
    c.world.path_move_discount = 0.35;
    c.engine.founders = 12;
    c.engine.population_floor = 0;
    c.engine.childhood = true;
    c.body.childhood_min_days = 12.0;
    c.actions.reproduce_threshold = cfg.actions.reproduce_threshold;
    c.actions.maturity_days = 0.0;

    let mut ctrl = tank_brain::controller_by_name("neural2", &c).unwrap();
    let Ok(mut world) = World::with_founders(c, ctrl.as_mut(), std::slice::from_ref(genome)) else {
        return 0.0;
    };
    // Start in late Autumn so Winter cold hits mid-episode!
    world.tick = world.ticks_per_year() * 2 / 3;

    let ticks = 360u64;
    let tpd = world.config.calendar.ticks_per_day.max(1) as u64;
    let mut two_parent_births = 0u32;
    let mut weaned = 0u32;
    let mut bounty_food = 0.0f32;
    let mut shlt_sum = 0.0f32;
    let mut shlt_n = 0u32;

    for _ in 0..ticks {
        let te = world.step(ctrl.as_mut());
        if world.tick.is_multiple_of(tpd) {
            weaned += world.weaned_today;
        }
        for ev in &te.events {
            match ev.kind {
                EventKind::Born { parents, .. } if parents[1] != tank_sim::BodyId::NONE => {
                    two_parent_births += 1;
                }
                EventKind::WorkedBounty { amount, .. } => bounty_food += amount,
                _ => {}
            }
        }
        if world.tick.is_multiple_of(20) {
            for s in world.bodies.living() {
                let pos = world.bodies.pos[s as usize] as usize;
                shlt_sum += world.fields.shelter.get(pos).copied().unwrap_or(0.0);
                shlt_n += 1;
            }
        }
    }
    let pop_ratio = (world.bodies.living().count() as f32 / 12.0).min(2.5);
    let mean_sh = if shlt_n > 0 {
        shlt_sum / shlt_n as f32
    } else {
        0.0
    };
    pop_ratio * 1.5
        + (two_parent_births as f32 * 0.40).min(2.4)
        + (weaned as f32 * 1.20).min(3.6)
        + (bounty_food / 25.0).min(1.5)
        + mean_sh * 0.8
}

/// Honest 60-day-childhood weaning drill: 10 clones on a 25×25 plains/forest border island
/// with ZERO starter food, 100% obligate two-parent courting, real `childhood_min_days = 60`,
/// and 2,400 ticks (~100 days). No proxy bonuses for empty-air `Give` or unfed births:
/// scored on adult survival, 2-parent births, dependent child-days survived (smooth shaping),
/// 60-day weaned children, and final village population.
pub(super) fn eval_wean60(genome: &Genome, cfg: &Config, ep_seed: u64) -> f32 {
    let size = 25u32;
    let mut c = base_arena_config(cfg, size);
    c.seed = ep_seed;
    c.world.grain_cap = 10.0;
    c.world.fruit_cap = 10.0;
    c.world.grain_regrowth = 0.0012;
    c.world.fruit_regrowth = 0.0012;
    c.world.cold_cost = 0.06;
    c.world.bounty_per_day = 2.0;
    c.world.bounty_food = 60.0;
    c.world.bounty_take = 6.0;
    c.world.bounty_solo_take = 1.0;
    c.world.bounty_any_side = true;
    c.world.path_move_discount = 0.35;
    c.engine.childhood = true;
    c.engine.asexual_taper = true;
    c.body.childhood_min_days = 60.0;
    c.actions.reproduce_threshold = cfg.actions.reproduce_threshold;
    c.actions.maturity_days = 0.0;

    let mut kind = vec![Kind::Plains; (size * size) as usize];
    for y in 0..size {
        for x in 0..size {
            let i = (y * size + x) as usize;
            if x == 0 || y == 0 || x == size - 1 || y == size - 1 {
                kind[i] = Kind::DeepWater;
            } else if x >= size / 2 {
                kind[i] = Kind::Forest;
            }
        }
    }
    let terrain = Terrain::from_kinds(size, size, kind, vec![false; (size * size) as usize]);
    let mut ctrl = tank_brain::controller_by_name("neural2", &c).unwrap();
    let mut world = World::empty(c, terrain);

    let cx = size / 2;
    let cy = size / 2;
    let starts = [
        (cx - 2, cy - 1),
        (cx - 1, cy - 1),
        (cx, cy - 1),
        (cx + 1, cy - 1),
        (cx - 2, cy),
        (cx - 1, cy),
        (cx, cy),
        (cx + 1, cy),
        (cx - 1, cy + 1),
        (cx, cy + 1),
    ];
    let mut founders = Vec::with_capacity(starts.len());
    for &(x, y) in &starts {
        if let Some(id) = world.place(x, y, genome.clone(), ctrl.as_mut()) {
            founders.push(id);
        }
    }

    let ticks = 2_400u64; // 100 days at 24 ticks/day
    let tpd = world.config.calendar.ticks_per_day.max(1) as u64;
    let mut two_parent_births = 0u32;
    let mut weaned = 0u32;
    let mut child_surv_ticks = 0u64;

    for _ in 0..ticks {
        let te = world.step(ctrl.as_mut());
        if world.tick.is_multiple_of(tpd) {
            weaned += world.weaned_today;
        }
        for ev in &te.events {
            if let EventKind::Born { parents, .. } = ev.kind
                && parents[1] != tank_sim::BodyId::NONE
            {
                two_parent_births += 1;
            }
        }
        if world.tick.is_multiple_of(12) {
            for s in world.bodies.living() {
                if world.is_dependent(s) {
                    child_surv_ticks += 12;
                }
            }
        }
    }

    let founders_alive = founders
        .iter()
        .filter(|&&id| world.slot_of(id).is_some())
        .count() as f32;
    let adult_surv = founders_alive / founders.len().max(1) as f32;
    let end_pop_ratio = (world.bodies.living().count() as f32 / 10.0).min(2.5);
    let child_full_equiv = (child_surv_ticks as f32 / (tpd as f32 * 60.0)).min(4.0);
    let b_score = (two_parent_births as f32 * 0.25).min(2.0);
    let w_score = (weaned as f32 * 1.50).min(9.0);

    adult_surv * 1.5 + end_pop_ratio * 1.5 + b_score + child_full_equiv + w_score
}

pub(super) fn eval_scenario(
    genome: &Genome,
    cfg: &Config,
    sc: Scenario,
    episodes: usize,
    base_seed: u64,
) -> f32 {
    let mut sum = 0.0f32;
    for e in 0..episodes {
        let s = base_seed.wrapping_add(e as u64 * 1009);
        sum += match sc {
            Scenario::WinterCaves => eval_winter_caves(genome, cfg, s),
            Scenario::AromaHunt => eval_aroma_hunt(genome, cfg, s),
            Scenario::RustleRendezvous => eval_rustle_rendezvous(genome, cfg, s),
            Scenario::PathForager => eval_path_forager(genome, cfg, s),
            Scenario::CourtAndFeed => eval_court_and_feed(genome, cfg, s),
            Scenario::MiniIsland => eval_mini_island(genome, cfg, s),
            Scenario::Wean60 => eval_wean60(genome, cfg, s),
            Scenario::AllSenses => {
                eval_winter_caves(genome, cfg, s)
                    + eval_aroma_hunt(genome, cfg, s + 1)
                    + eval_rustle_rendezvous(genome, cfg, s + 2)
                    + eval_path_forager(genome, cfg, s + 3)
                    + 1.5 * eval_court_and_feed(genome, cfg, s + 4)
                    + 1.0 * eval_mini_island(genome, cfg, s + 5)
            }
        };
    }
    sum / episodes.max(1) as f32
}
