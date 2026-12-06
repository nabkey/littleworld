//! Genome tools: the real breeding, mutation and
//! distance routines applied to genomes outside a world, and plain descriptions of what
//! the 805 inputs and the 6,581 genes are. Nothing here invents a rule: every function
//! calls the code the island itself runs.

use serde::Serialize;
use tank_brain::Neural2Controller;
use tank_brain::v2::{self, CrossoverMode, Layout2, MUT_GROUPS, patch5_pools, unused_self_inputs};
use tank_sim::config::Config;
use tank_sim::controller::Controller;
use tank_sim::observe as ob;
use tank_sim::rng::Rng;
use tank_sim::{Genome, Traits};

fn tpy(cfg: &Config) -> u64 {
    tank_sim::calendar::ticks_per_year(&cfg.calendar)
}

/// A random founder: the mind `Neural2Controller::random_mind` draws from `seed` (the
/// same mind an empty genome and that seed give the lab), with random body traits.
pub fn random_genome(cfg: &Config, seed: u64) -> Genome {
    let ctrl = Neural2Controller::new(cfg);
    let mind = ctrl.random_mind(&mut Rng::from_seed(seed));
    let traits = Traits::random(&mut Rng::from_seed(seed ^ 0x007B_A175), &cfg.body, tpy(cfg));
    Genome { traits, mind }
}

/// A child of two parents, made as a birth on the island makes it (`World::do_reproduce`):
/// body traits by `Traits::inherit`, then the mind by the controller's `breed` (the real
/// crossover, then the real mutation), all from one random stream.
pub fn breed(cfg: &Config, a: &Genome, b: &Genome, seed: u64) -> Genome {
    let ctrl = Neural2Controller::new(cfg);
    let mut rng = Rng::from_seed(seed);
    Genome {
        traits: Traits::inherit(&a.traits, Some(&b.traits), &mut rng, &cfg.body, tpy(cfg)),
        mind: ctrl.breed(&a.mind, Some(&b.mind), &mut rng),
    }
}

/// Where each gene of `breed(a, b, seed)`'s child came from: 0 parent A, 1 parent B,
/// 2 changed by mutation. (A gene both parents share counts as A's.)
pub fn breed_origin(cfg: &Config, a: &Genome, b: &Genome, seed: u64) -> Vec<u8> {
    let ctrl = Neural2Controller::new(cfg);
    let mut rng = Rng::from_seed(seed);
    let _ = Traits::inherit(&a.traits, Some(&b.traits), &mut rng, &cfg.body, tpy(cfg));
    let crossed = v2::crossover(&a.mind, &b.mind, &ctrl.layout, &mut rng);
    let mut child = crossed.clone();
    v2::mutate(&mut child, &ctrl.layout, &ctrl.cfg, &mut rng);
    (0..child.len())
        .map(|k| {
            if child[k] != crossed[k] {
                2
            } else if crossed[k] == a.mind[k] {
                0
            } else {
                1
            }
        })
        .collect()
}

/// One real mutation pass over a genome's mind. `sigmas`: the five mutation strengths to
/// start from instead of the genome's own (they self-adapt first, as always).
pub fn mutate(cfg: &Config, g: &Genome, seed: u64, sigmas: Option<[f32; MUT_GROUPS]>) -> Genome {
    let l = Layout2::for_config(cfg);
    let mut out = g.clone();
    if let Some(s) = sigmas {
        out.mind[l.sigmas.clone()].copy_from_slice(&s);
    }
    v2::mutate(&mut out.mind, &l, &cfg.brain, &mut Rng::from_seed(seed));
    out
}

/// The sim's own genetic distance. Unrelated random minds are about 1.95 apart.
pub fn distance(cfg: &Config, a: &Genome, b: &Genome) -> f32 {
    v2::distance(&a.mind, &b.mind, &Layout2::for_config(cfg))
}

#[derive(Serialize)]
pub struct TraitInfo {
    pub kin: [f32; 2],
    /// Family colour: the kin marker's angle in degrees.
    pub hue: f32,
    pub grain_skill: f32,
    pub lifespan_years: f32,
    /// Days of childhood in all (the config's minimum plus the inherited extra).
    pub childhood_days: f32,
    pub surname: String,
}

#[derive(Serialize)]
pub struct Rms {
    pub w_tile: f32,
    pub w_in: f32,
    pub w_rec: f32,
    pub w_out: f32,
    pub skip_say: f32,
}

#[derive(Serialize)]
pub struct GenomeInfo {
    pub traits: TraitInfo,
    /// Mutation strengths: spatial, core, output, plasticity, audio.
    pub sigmas: Vec<f32>,
    /// Root-mean-square size of the main weight blocks.
    pub rms: Rms,
    /// The direction scorer's sharpness as the mind uses it (`exp` of the clamped gene).
    pub dir_gain: f32,
}

pub fn info(cfg: &Config, g: &Genome) -> GenomeInfo {
    let l = Layout2::for_config(cfg);
    let rms = |r: std::ops::Range<usize>| {
        let s = &g.mind[r];
        (s.iter().map(|v| v * v).sum::<f32>() / s.len().max(1) as f32).sqrt()
    };
    let t = &g.traits;
    GenomeInfo {
        traits: TraitInfo {
            kin: t.kin,
            hue: t.kin[1].atan2(t.kin[0]).to_degrees().rem_euclid(360.0),
            grain_skill: t.grain_skill,
            lifespan_years: t.lifespan as f32 / tpy(cfg) as f32,
            childhood_days: cfg.body.childhood_min_days + t.childhood_days,
            surname: t.surname.clone(),
        },
        sigmas: g.mind[l.sigmas.clone()].to_vec(),
        rms: Rms {
            w_tile: rms(l.w_tile.clone()),
            w_in: rms(l.w_in.clone()),
            w_rec: rms(l.w_rec.clone()),
            w_out: rms(l.w_out.clone()),
            skip_say: rms(l.skip_say.clone()),
        },
        dir_gain: g.mind[l.dir_gain.start].clamp(-2.0, 2.5).exp(),
    }
}

#[derive(Serialize)]
pub struct BlockInfo {
    pub name: &'static str,
    pub offset: usize,
    pub len: usize,
    /// Mutation group: spatial, core, output, plasticity, audio (or sigmas).
    pub group: &'static str,
    /// The part of the mind it belongs to, in plain words.
    pub part: &'static str,
    /// How a child inherits it: "per memory unit", "per output", "whole block", "per gene".
    pub crossover: &'static str,
    pub what: &'static str,
}

#[derive(Serialize)]
pub struct GroupInfo {
    pub name: &'static str,
    pub len: usize,
    /// The mutation strength founders start with.
    pub sigma_init: f32,
}

#[derive(Serialize)]
pub struct GenomeLayout {
    pub len: usize,
    pub blocks: Vec<BlockInfo>,
    pub groups: Vec<GroupInfo>,
    /// `[offset, len]` runs of genes that cannot change behaviour under this config.
    pub dead: Vec<[usize; 2]>,
    pub dead_count: usize,
}

const GROUPS: [&str; MUT_GROUPS] = ["spatial", "core", "output", "plasticity", "audio"];

fn describe(name: &str) -> (&'static str, &'static str) {
    match name {
        "w_tile" => (
            "tile encoder",
            "Turns one tile's 30 numbers (plus 4 from face memory) into 8 features; the same weights are used on all 25 tiles.",
        ),
        "b_tile" => ("tile encoder", "Biases of the 8 tile features."),
        "w_dir_q" => (
            "direction scorer",
            "Turns the 32 memory values into an 8-number question asked of each direction.",
        ),
        "b_dir_q" => ("direction scorer", "Biases of that question."),
        "w_dir_k" => (
            "direction scorer",
            "Turns one direction's 24 inputs into an 8-number answer; the same weights for all four directions.",
        ),
        "b_dir_k" => ("direction scorer", "Biases of that answer."),
        "w_dir_direct" => (
            "direction scorer",
            "A direct score for each of a direction's 24 inputs.",
        ),
        "dir_gain" => (
            "direction scorer",
            "How sharply the direction scores are turned into odds.",
        ),
        "w_in" => (
            "core",
            "From the 87-number summary of the senses into the 32 memory units.",
        ),
        "b_h" => ("core", "Biases of the 32 memory units."),
        "w_rec" => (
            "core",
            "From each memory unit's last value to every unit's next value.",
        ),
        "w_gate" => (
            "core",
            "From memory to each unit's dial for how much to overwrite itself.",
        ),
        "gate_in" => ("core", "How much a unit's own drive opens its dial."),
        "b_gate" => ("core", "Resting position of each dial."),
        "w_out" => (
            "output",
            "From the 32 memory units to 24 scores: 7 actions, 3 items, silence and 8 words, the learning signal, 4 face-memory values.",
        ),
        "b_out" => ("output", "Biases of those 24 scores."),
        "skip_say" => (
            "need-to-speech shortcut",
            "A direct path from grain shortfall, fruit shortfall and injury to the scores of silence and words 1 to 4.",
        ),
        "rec_rule" => (
            "learning rules",
            "How connections between memory units shift during a life.",
        ),
        "out_rule" => (
            "learning rules",
            "How the output connections shift during a life.",
        ),
        "dir_rule" => (
            "learning rules",
            "How the direct direction scores shift during a life.",
        ),
        "soc_rule" => (
            "learning rules",
            "How fast face memory is written and fades.",
        ),
        "skip_rule" => (
            "learning rules",
            "How the need-to-speech shortcut would shift (unused: that learning is switched off).",
        ),
        "eta_rec" => ("learning rules", "A learning rate for each memory unit."),
        "eta_out" => ("learning rules", "A learning rate for each output."),
        _ => (
            "mutation strengths",
            "How strongly each gene group is mutated in this body's children.",
        ),
    }
}

/// What the 6,581 genes are, block by block.
pub fn genome_layout(cfg: &Config) -> GenomeLayout {
    let l = Layout2::for_config(cfg);
    let mut blocks: Vec<BlockInfo> = l
        .blocks()
        .into_iter()
        .map(|b| {
            let (part, what) = describe(b.name);
            BlockInfo {
                name: b.name,
                offset: b.range.start,
                len: b.range.len(),
                group: GROUPS[b.mut_group as usize],
                part,
                crossover: match b.crossover {
                    CrossoverMode::PerHidden => "per memory unit",
                    CrossoverMode::PerTrunkOut => "per output",
                    CrossoverMode::WholeBlock => "whole block",
                    CrossoverMode::PerGene => "per gene",
                },
                what,
            }
        })
        .collect();
    let (part, what) = describe("sigmas");
    blocks.push(BlockInfo {
        name: "sigmas",
        offset: l.sigmas.start,
        len: l.sigmas.len(),
        group: "sigmas",
        part,
        crossover: "per gene",
        what,
    });
    let b = &cfg.brain;
    let init = [
        b.sigma_init_out,
        b.sigma_init,
        b.sigma_init_out,
        b.sigma_init,
        b.sigma_init_audio,
    ];
    let groups = GROUPS
        .iter()
        .zip(init)
        .map(|(&name, sigma_init)| GroupInfo {
            name,
            len: blocks
                .iter()
                .filter(|b| b.group == name)
                .map(|b| b.len)
                .sum(),
            sigma_init,
        })
        .collect();
    let dead: Vec<[usize; 2]> = l
        .dead_genes(&cfg.brain)
        .into_iter()
        .map(|r| [r.start, r.len()])
        .collect();
    GenomeLayout {
        len: l.len(),
        blocks,
        groups,
        dead_count: dead.iter().map(|d| d[1]).sum(),
        dead,
    }
}

#[derive(Serialize)]
pub struct ChannelInfo {
    pub i: usize,
    pub key: String,
    pub name: String,
}

#[derive(Serialize)]
pub struct SelfInfo {
    pub i: usize,
    pub key: String,
    pub name: String,
    /// False for the 20 inputs the memory core never sees (they are zeroed first).
    pub used: bool,
    /// True if the direction scorer reads this input (per direction).
    pub scorer: bool,
}

#[derive(Serialize)]
pub struct PoolInfo {
    pub centre: usize,
    /// Tile indices of the N, E, S, W neighbours.
    pub adjacent: [usize; 4],
    /// Tile indices of the N, E, S, W far cones (7 each; corners are in two).
    pub cones: [Vec<usize>; 4],
}

#[derive(Serialize)]
pub struct ObsInfo {
    pub radius: u32,
    pub tiles: usize,
    pub tile_channels: usize,
    pub self_len: usize,
    pub len: usize,
    pub self_offset: usize,
    pub channels: Vec<ChannelInfo>,
    #[serde(rename = "self")]
    pub self_inputs: Vec<SelfInfo>,
    pub pools: PoolInfo,
}

const ABC: [&str; 3] = ["a", "b", "c"];
const COMPASS: [&str; 4] = ["north", "east", "south", "west"];
const LAND: [&str; 4] = ["plains", "forest", "mountain", "water"];

/// What the 805 inputs are, in plain words.
pub fn obs_layout(cfg: &Config) -> ObsInfo {
    let l = ob::ObsLayout::new(cfg.engine.sense_radius);
    let mut channels: Vec<ChannelInfo> = Vec::new();
    let mut ch = |i: usize, key: &str, name: &str| {
        channels.push(ChannelInfo {
            i,
            key: key.into(),
            name: name.into(),
        })
    };
    ch(ob::CH_DEEP, "deep", "deep water, or off the map");
    ch(ob::CH_PLAINS, "plains", "plains");
    ch(ob::CH_FOREST, "forest", "forest");
    ch(ob::CH_MOUNTAIN, "mountain", "mountain");
    ch(ob::CH_WET, "wet", "shallows or a river");
    ch(ob::CH_STOCK, "stock", "food growing here");
    ch(
        ob::CH_CACHE_GRAIN,
        "cache_grain",
        "grain lying on the ground",
    );
    ch(
        ob::CH_CACHE_FRUIT,
        "cache_fruit",
        "fruit lying on the ground",
    );
    ch(ob::CH_CACHE_ORE, "cache_ore", "ore lying on the ground");
    ch(ob::CH_BOUNTY, "bounty", "a bounty (share of its food left)");
    ch(ob::CH_OCCUPIED, "occupied", "someone is here");
    ch(ob::CH_KIN, "kin", "how related they look");
    ch(ob::CH_HEALTH, "health", "their health");
    ch(ob::CH_DEPENDENT, "dependent", "they are a child");
    ch(ob::CH_FACING_ME, "facing_me", "they are facing me");
    for (k, abc) in ABC.iter().enumerate() {
        ch(
            ob::CH_ACTION + k,
            &format!("action_{k}"),
            &format!("what they just did (code {})", abc),
        );
    }
    for (k, abc) in ABC.iter().enumerate() {
        ch(
            ob::CH_FACE + k,
            &format!("face_{k}"),
            &format!("their face (number {})", abc),
        );
    }
    ch(ob::CH_COURTING, "courting", "they are courting");
    ch(ob::CH_SOUND, "sound", "rustling");
    ch(ob::CH_AROMA, "aroma", "food smell");
    ch(ob::CH_PATH, "path", "worn path");
    ch(ob::CH_DEATH, "death", "death scent");
    ch(ob::CH_SHELTER, "shelter", "shelter and warmth");
    for (k, abc) in ABC.iter().enumerate() {
        ch(
            ob::CH_WORD + k,
            &format!("word_{k}"),
            &format!("word in the air here (number {})", abc),
        );
    }
    channels.sort_by_key(|c| c.i);

    let unused = unused_self_inputs();
    let mut selfs: Vec<SelfInfo> = Vec::new();
    let mut sf = |i: usize, key: String, name: String, scorer: bool| {
        selfs.push(SelfInfo {
            i,
            key,
            name,
            used: !unused.contains(&i),
            scorer,
        })
    };
    let plain: [(usize, &str, &str); 28] = [
        (ob::SELF_GRAIN, "grain", "my grain meter"),
        (ob::SELF_FRUIT, "fruit", "my fruit meter"),
        (ob::SELF_HEALTH, "health", "my health"),
        (ob::SELF_AGE, "age", "my age (share of my lifespan)"),
        (ob::SELF_INV_GRAIN, "inv_grain", "grain in my pack"),
        (ob::SELF_INV_FRUIT, "inv_fruit", "fruit in my pack"),
        (ob::SELF_INV_ORE, "inv_ore", "ore in my pack"),
        (
            ob::SELF_GRAIN_SKILL,
            "grain_skill",
            "my skill at gathering grain",
        ),
        (
            ob::SELF_FRUIT_SKILL,
            "fruit_skill",
            "my skill at gathering fruit",
        ),
        (ob::SELF_LAST_OK, "last_ok", "my last action worked"),
        (ob::SELF_GIFT, "gift", "I was just given something"),
        (ob::SELF_ATTACKED, "attacked", "I was just hit"),
        (ob::SELF_D_GRAIN, "d_grain", "my grain meter just changed"),
        (ob::SELF_D_FRUIT, "d_fruit", "my fruit meter just changed"),
        (ob::SELF_D_HEALTH, "d_health", "my health just changed"),
        (ob::SELF_SEASON_SIN, "season_sin", "time of year (sine)"),
        (ob::SELF_SEASON_COS, "season_cos", "time of year (cosine)"),
        (ob::SELF_PLENTY, "plenty", "Age of Plenty level"),
        (ob::SELF_DEPENDENT, "dependent", "I am a child"),
        (
            ob::SELF_HEAR_NEAR,
            "hear_near",
            "how near the nearest caller is",
        ),
        (
            ob::SELF_HEAR_KIN,
            "hear_kin",
            "how related the nearest caller is",
        ),
        (
            ob::SELF_LAST_ITEM,
            "last_item_grain",
            "the item I last chose was grain",
        ),
        (
            ob::SELF_LAST_ITEM + 1,
            "last_item_fruit",
            "the item I last chose was fruit",
        ),
        (
            ob::SELF_LAST_ITEM + 2,
            "last_item_ore",
            "the item I last chose was ore",
        ),
        (
            ob::SELF_HEAR_DX,
            "hear_dx",
            "direction of the nearest call (east-west)",
        ),
        (
            ob::SELF_HEAR_DY,
            "hear_dy",
            "direction of the nearest call (north-south)",
        ),
        (
            ob::SELF_LAST_DIR_DX,
            "last_dir_dx",
            "the direction I last chose (east-west)",
        ),
        (
            ob::SELF_LAST_DIR_DY,
            "last_dir_dy",
            "the direction I last chose (north-south)",
        ),
    ];
    for (i, key, name) in plain {
        sf(i, key.into(), name.into(), false);
    }
    for (at, key, name) in [
        (ob::SELF_GIFT_DX, "gift", "where the gift came from"),
        (ob::SELF_ATTACK_DX, "attack", "where the blow came from"),
    ] {
        sf(at, format!("{key}_dx"), format!("{name} (east-west)"), true);
        sf(
            at + 1,
            format!("{key}_dy"),
            format!("{name} (north-south)"),
            true,
        );
    }
    for (k, abc) in ABC.iter().enumerate() {
        sf(
            ob::SELF_HEAR_WORD + k,
            format!("hear_word_{k}"),
            format!("the nearest caller's word (number {})", abc),
            false,
        );
        sf(
            ob::SELF_LAST_ACTION + k,
            format!("last_action_{k}"),
            format!("what I just did (code {})", abc),
            false,
        );
    }
    for (d, compass) in COMPASS.iter().enumerate() {
        for (t, land) in LAND.iter().enumerate() {
            sf(
                ob::SELF_HORIZON + 4 * d + t,
                format!("horizon_{}_{}", compass, land),
                format!("far land to the {}: share of {}", compass, land),
                true,
            );
        }
    }
    sf(ob::SELF_BIAS, "bias".into(), "always 1".into(), false);
    selfs.sort_by_key(|s| s.i);

    let (centre, adjacent, cones) = patch5_pools();
    ObsInfo {
        radius: l.radius,
        tiles: l.tiles(),
        tile_channels: ob::TILE_CHANNELS,
        self_len: ob::SELF_LEN,
        len: l.len(),
        self_offset: l.self_offset(),
        channels,
        self_inputs: selfs,
        pools: PoolInfo {
            centre,
            adjacent,
            cones,
        },
    }
}
