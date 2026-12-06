//! Configuration.
//!
//! Every tunable lives here with a documented default. Unknown keys are rejected
//! by name.

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Config {
    /// World seed. Same seed + same config + same build = same history.
    pub seed: u64,
    pub world: WorldConfig,
    pub body: BodyConfig,
    pub actions: ActionConfig,
    pub engine: EngineConfig,
    pub calendar: CalendarConfig,
    pub brain: BrainConfig,
    pub observatory: ObservatoryConfig,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            seed: 1,
            world: WorldConfig::default(),
            body: BodyConfig::default(),
            actions: ActionConfig::default(),
            engine: EngineConfig::default(),
            calendar: CalendarConfig::default(),
            brain: BrainConfig::default(),
            observatory: ObservatoryConfig::default(),
        }
    }
}

#[derive(Debug)]
pub struct ConfigError(pub String);

impl std::fmt::Display for ConfigError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ConfigError {}

impl Config {
    pub fn from_toml(s: &str) -> Result<Config, ConfigError> {
        let cfg: Config = toml::from_str(s).map_err(|e| ConfigError(e.to_string()))?;
        cfg.validate()?;
        Ok(cfg)
    }

    pub fn to_toml(&self) -> String {
        toml::to_string_pretty(self).expect("config serialises")
    }

    pub fn validate(&self) -> Result<(), ConfigError> {
        let w = &self.world;
        if w.width < 16 || w.height < 16 || w.width > 4096 || w.height > 4096 {
            return Err(ConfigError(
                "world.width and world.height must be 16..=4096".into(),
            ));
        }
        if self.calendar.ticks_per_day == 0 || self.calendar.days_per_season == 0 {
            return Err(ConfigError(
                "calendar.ticks_per_day and calendar.days_per_season must be > 0".into(),
            ));
        }
        if self.engine.sense_radius > 6 {
            return Err(ConfigError("engine.sense_radius must be <= 6".into()));
        }
        if self.body.inventory_capacity <= 0.0 {
            return Err(ConfigError("body.inventory_capacity must be > 0".into()));
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct WorldConfig {
    pub width: u32,
    pub height: u32,
    /// Thickness of the guaranteed deep-water border, in tiles.
    pub border: u32,
    /// Share of the map that is water (deep or shallow).
    pub water_share: f32,
    /// Share of land that is mountain.
    pub mountain_share: f32,
    /// Minimum shares of land that generation must meet, or retry.
    pub min_plains: f32,
    pub min_forest: f32,
    pub min_mountain: f32,
    /// Feature size of elevation noise, in tiles.
    pub elevation_scale: f32,
    /// Feature size of moisture noise, in tiles. Large = plains and forest form separate regions.
    pub moisture_scale: f32,
    /// How strongly land falls off toward the edges (island shape).
    pub falloff: f32,
    pub rivers: u32,
    /// Regrowth multiplier near rivers or shallows, and the radius it applies within.
    pub river_boost: f32,
    pub river_boost_radius: u32,
    pub max_gen_attempts: u32,
    pub grain_cap: f32,
    pub fruit_cap: f32,
    pub ore_cap: f32,
    /// Regrowth per tick as a fraction of cap, before the season factor.
    pub grain_regrowth: f32,
    pub fruit_regrowth: f32,
    /// Ore regrowth per tick as a fraction of cap; season independent.
    pub ore_regrowth: f32,
    /// Seasonal regrowth multipliers: spring, summer, autumn, winter.
    pub season_growth: [f32; 4],
    /// Days at the start of summer (grain) and of autumn (fruit) when gathering that food
    /// yields `glut_factor` times as much (0: no gluts).
    pub glut_days: u32,
    pub glut_factor: f32,
    /// Bounties: rich, short-lived food that appears at random on plains
    /// (grain) and forest (fruit), seen only up close, and yields only to two or more
    /// people working it in the same tick. How many appear across the island per day.
    pub bounty_per_day: f32,
    /// Food a bounty holds when it appears.
    pub bounty_food: f32,
    /// Units each worker takes per tick when at least two work it together.
    pub bounty_take: f32,
    /// Days a bounty lasts before whatever is left is lost.
    pub bounty_days: u32,
    /// Communication lab: units a lone worker takes per tick (0 = a lone
    /// worker gets nothing, as before).
    pub bounty_solo_take: f32,
    /// Units each worker takes per tick when three or more work it (0 = `bounty_take`).
    pub bounty_take3: f32,
    /// Ticks over which workers count as working a bounty together (0 = the same tick
    /// only, as before). A worker counts the distinct people who worked it within this
    /// many ticks, itself included.
    pub bounty_window: u32,
    /// Communication lab: a gather works a bounty on any side of the gatherer,
    /// not only the one it faces (facing wins if there are two).
    pub bounty_any_side: bool,
    /// Share of mountain tiles marked as sheltered caves (preferring foothill edges).
    pub cave_density: f32,
    /// Extra winter cold metabolism cost on fully exposed tiles (0 = no cold drain).
    /// Reduced by shelter (caves = 1.0, forest = 0.5, mountains = 0.25, huddling = +0.18/body).
    pub cold_cost: f32,
    /// Maximum fraction of move energy saved when stepping onto a fully worn path.
    pub path_move_discount: f32,
    /// Enable physical landscape fields (rustling sound, bounty aroma, worn paths, death scent, shelter).
    pub landscape_fields: bool,
    /// Frontier shyness for bounty spawns (0 = uniform; >0 biases bounties away from worn paths and sound).
    pub bounty_shyness: f32,
    /// Extra cold shelter for a dependent child adjacent to a living adult (0 = none).
    pub child_tuck_warmth: f32,
    /// Extra metabolic drain per tick on full `death` scent (0 = none; turns crowded die-offs into emigration pressure).
    pub death_miasma_cost: f32,
    /// Fraction of monolithic riverbank tiles flipped to the opposite food biome (Plains <-> Forest)
    /// to form natural dual-nutrient riparian migration corridors (0 = disabled).
    pub river_riparian: f32,
}

impl Default for WorldConfig {
    fn default() -> Self {
        WorldConfig {
            width: 256,
            height: 256,
            border: 2,
            water_share: 0.42,
            mountain_share: 0.12,
            min_plains: 0.2,
            min_forest: 0.2,
            min_mountain: 0.06,
            elevation_scale: 48.0,
            moisture_scale: 110.0,
            falloff: 1.4,
            rivers: 20,
            river_boost: 1.6,
            river_boost_radius: 2,
            max_gen_attempts: 8,
            grain_cap: 10.0,
            fruit_cap: 10.0,
            ore_cap: 5.0,
            grain_regrowth: 0.0012,
            fruit_regrowth: 0.0012,
            ore_regrowth: 0.00006,
            season_growth: [1.0, 1.25, 0.8, 0.35],
            glut_days: 10,
            glut_factor: 4.0,
            bounty_per_day: 6.0,
            bounty_food: 60.0,
            bounty_take: 6.0,
            bounty_days: 15,
            bounty_solo_take: 0.0,
            bounty_take3: 0.0,
            bounty_window: 0,
            bounty_any_side: false,
            cave_density: 0.06,
            cold_cost: 0.06,
            path_move_discount: 0.30,
            landscape_fields: true,
            bounty_shyness: 0.0,
            child_tuck_warmth: 0.0,
            death_miasma_cost: 0.0,
            river_riparian: 0.0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct BodyConfig {
    /// Maximum of each nutrient meter.
    pub meter_max: f32,
    /// Drain per tick from each nutrient meter while resting.
    pub metabolism_cost: f32,
    /// Both meters above this level: health recovers.
    pub comfort: f32,
    pub health_max: f32,
    /// Health lost per tick while either meter is empty.
    pub starve_damage: f32,
    /// Health regained per tick while comfortable.
    pub recover_rate: f32,
    /// Total units an inventory holds (grain + fruit + ore).
    pub inventory_capacity: f32,
    /// Fraction of carried or cached food lost per tick.
    pub spoil_rate: f32,
    /// Caches on mountain tiles spoil at this fraction of `spoil_rate` (keeping ground).
    pub keep_factor: f32,
    /// Meter points per unit of food eaten.
    pub nutrition_per_unit: f32,
    pub lifespan_mean_years: f32,
    pub lifespan_sd_years: f32,
    /// Upper bound on inherited lifespan, in years (0 = uncapped).
    pub lifespan_max_years: f32,
    /// Inheritance noise for skills and lifespan (relative).
    pub trait_noise: f32,
    /// Inheritance noise for each kin marker component.
    pub kin_noise: f32,
    /// Starting meters for founders and migrants, as a fraction of max.
    pub start_meters: f32,
    /// Inherited childhood: founders draw up to this many days; each child
    /// varies from its parent by this many days (standard deviation); never above the max.
    pub childhood_founder_days: f32,
    pub childhood_noise_days: f32,
    pub childhood_max_days: f32,
    /// Every childhood lasts at least this many days, on top of the inherited length:
    /// a floor evolution cannot remove, set past the newborn's food so that
    /// every child has to be fed.
    pub childhood_min_days: f32,
}

impl Default for BodyConfig {
    fn default() -> Self {
        BodyConfig {
            meter_max: 100.0,
            metabolism_cost: 0.05,
            comfort: 30.0,
            health_max: 100.0,
            starve_damage: 0.15,
            recover_rate: 0.2,
            inventory_capacity: 20.0,
            spoil_rate: 0.007,
            keep_factor: 0.05,
            nutrition_per_unit: 10.0,
            lifespan_mean_years: 4.0,
            lifespan_sd_years: 0.5,
            lifespan_max_years: 10.0,
            trait_noise: 0.04,
            kin_noise: 0.05,
            start_meters: 0.8,
            childhood_founder_days: 10.0,
            childhood_noise_days: 4.0,
            childhood_max_days: 180.0,
            childhood_min_days: 60.0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct ActionConfig {
    /// Extra drain per meter for each action, on top of metabolism.
    pub cost_move: f32,
    pub cost_gather: f32,
    pub cost_eat: f32,
    pub cost_give: f32,
    pub cost_attack: f32,
    pub cost_reproduce: f32,
    /// Units taken by one gather at average skill.
    pub gather_base: f32,
    /// Units of ore taken by one gather (skill independent).
    pub ore_gather: f32,
    /// Units eaten per eat action.
    pub bite: f32,
    /// Units passed per give.
    pub give_amount: f32,
    pub attack_damage: f32,
    /// Both meters must be above this to reproduce.
    pub reproduce_threshold: f32,
    /// Meter points the child starts with in each meter, paid by the parent(s).
    pub endowment: f32,
    /// Days of age before a body can reproduce (0: from birth).
    pub maturity_days: f32,
    /// Ticks a mature, fed body stays receptive/courting (`CH_COURTING`) after choosing
    /// `Action::Reproduce` without an immediate partner (0 disables the courting window).
    pub courting_ticks: u16,
    /// Periodic `CH_SOUND` beacon emitted by a courting body every 4 ticks (0 = silent).
    pub courting_sound: f32,
}

impl Default for ActionConfig {
    fn default() -> Self {
        ActionConfig {
            cost_move: 0.05,
            cost_gather: 0.05,
            cost_eat: 0.0,
            cost_give: 0.02,
            cost_attack: 0.4,
            cost_reproduce: 0.1,
            gather_base: 1.0,
            ore_gather: 0.3,
            bite: 2.0,
            give_amount: 1.0,
            attack_damage: 8.0,
            reproduce_threshold: 75.0,
            endowment: 15.0,
            maturity_days: 120.0,
            courting_ticks: 25,
            courting_sound: 0.0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct EngineConfig {
    pub founders: u32,
    /// Below this population, migrants arrive. 0 disables.
    pub population_floor: u32,
    /// Radius of the observation patch (2 = 5x5).
    pub sense_radius: u32,
    pub hall_of_fame: u32,
    /// Which controller drives bodies: `"neural2"` (default) or `"random"`.
    pub controller: String,
    /// Years of reduced metabolism at the start of a run (0 = none). With `plenty_mode =
    /// "earned"` this is the least time at full plenty before it may start to fade.
    pub plenty_years: f32,
    /// "earned" (default): plenty fades only once people feed and replace themselves;
    /// "fixed": it ends on schedule after `plenty_years`.
    pub plenty_mode: String,
    /// Earned fade: adult hunger deaths per adult-year must fall to this share of the
    /// early baseline (years 2–4).
    pub plenty_hunger_ratio: f32,
    /// Earned fade: births must be at least this share of deaths...
    pub plenty_birth_ratio: f32,
    /// ...with migrants at most this share of births.
    pub plenty_migrant_share: f32,
    /// Earned fade: years in a row both must hold before the fade starts or resumes.
    pub plenty_streak_years: u32,
    /// Earned fade: from this year plenty fades regardless.
    pub plenty_max_years: f32,
    /// Metabolism multiplier during the Age of Plenty.
    pub plenty_factor: f32,
    /// Years over which plenty fades (metabolism eases back to normal, lone breeding
    /// stops): the end of a fixed Age of Plenty, or the length of an earned fade.
    pub plenty_taper_years: f32,
    /// When true, 1-parent asexual reproduction is allowed during the Age of Plenty and
    /// tapers linearly from 1.0 to 0.0 over `plenty_taper_years`, becoming obligate
    /// two-parent once Age of Plenty ends. When false, 1-parent fallback is always allowed.
    pub asexual_taper: bool,
    /// How far a call carries, in tiles: each body hears the nearest
    /// signalling neighbour within this many tiles (Chebyshev distance). 0 = none.
    pub hear_radius: u32,
    /// Whether neighbours' faces are visible. Off is for experiments: the face
    /// channels read zero. Not saved or read from TOML, so checkpoints keep their layout;
    /// set it in code (e.g. `tank-cli probe --no-faces`).
    #[serde(skip, default = "yes")]
    pub faces: bool,
    /// Whether childhood applies. Off for probe arenas and scripted tests,
    /// whose bodies are placed newborn. Not saved or read from TOML.
    #[serde(skip, default = "yes")]
    pub childhood: bool,
    /// Communication lab. Food burnt per tick of calling (0 = calls are free).
    pub call_cost: f32,
    /// How many distinct words there are: 8, or 4 (tokens 5-8 then sound like 1-4).
    pub alphabet: u8,
    /// Hearing inputs read zero (a control arm).
    pub deaf: bool,
    /// Neighbours' health is not visible: a parent can't see that a
    /// child is starving.
    pub hide_health: bool,
    /// Food burnt per tick of calling by a dependent child (negative = `call_cost`).
    pub child_call_cost: f32,
    /// Dependent children cannot call (the muted-infant control).
    pub child_mute: bool,
    /// Dependent children can move only on ticks divisible by this (1 = every tick):
    /// slow, altricial infants.
    pub child_move_every: u32,
    /// A newborn's grain and fruit differ by up to this much either way (summing to twice
    /// the endowment), so parents can't feed by a fixed recipe.
    pub endowment_spread: f32,
    /// Gifts to a dependent child go straight onto its food meter, not into its pack;
    /// whatever doesn't fit is lost. The wrong food, or food for a fed child,
    /// is wasted.
    pub child_hand_fed: bool,
    /// Health a dependent child loses per tick with a meter empty (negative = the
    /// ordinary `body.starve_damage`).
    pub child_starve_damage: f32,
    /// With `child_hand_fed`, a dependent child's meters can be filled by gifts only up to
    /// this much (0 = `body.meter_max`); the rest is lost.
    pub child_meter_cap: f32,
    /// With `child_hand_fed`, how much a parent hands a dependent child at once (0 =
    /// `actions.give_amount`): smaller bites give a child more feedings to learn from
    ///.
    pub child_give_amount: f32,
}

fn yes() -> bool {
    true
}

impl Default for EngineConfig {
    fn default() -> Self {
        EngineConfig {
            founders: 500,
            population_floor: 50,
            sense_radius: 2,
            hall_of_fame: 64,
            controller: "neural2".into(),
            plenty_years: 25.0,
            plenty_mode: "earned".into(),
            plenty_hunger_ratio: 0.5,
            plenty_birth_ratio: 0.9,
            plenty_migrant_share: 0.1,
            plenty_streak_years: 3,
            plenty_max_years: 300.0,
            plenty_factor: 0.4,
            plenty_taper_years: 40.0,
            asexual_taper: true,
            hear_radius: 6,
            faces: true,
            childhood: true,
            call_cost: 0.0,
            alphabet: 8,
            deaf: false,
            hide_health: false,
            child_call_cost: -1.0,
            child_mute: false,
            child_move_every: 1,
            endowment_spread: 0.0,
            child_hand_fed: false,
            child_starve_damage: 0.40,
            child_meter_cap: 0.0,
            child_give_amount: 0.0,
        }
    }
}

/// Thresholds for society metrics, tribe detection and the chronicle.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct ObservatoryConfig {
    /// Days of full-resolution (daily) history kept; older history is kept per season.
    pub recent_days: u32,
    /// Half-life of social ties, in days.
    pub tie_half_life_days: f32,
    /// How often peoples are recomputed, in days.
    pub partition_every_days: u32,
    /// Smallest group that counts as a people.
    pub min_people: u32,
    /// Modularity resolution: below 1 favours larger peoples, so a close-knit society
    /// isn't cut into arbitrary pieces just because it is alone on the island.
    pub people_resolution: f32,
    /// Share of a people's members that must continue for it to keep its identity.
    pub identity_overlap: f32,
    /// Partitions a new group must survive before it is announced.
    pub people_hysteresis: u32,
    /// Peoples at least this large make notable news when they form, split, merge or
    /// scatter; smaller bands are minor entries.
    pub notable_people: u32,
    /// Partitions a people may go unseen (its members scattered among other groups)
    /// before it is declared dissolved or merged; it can be found again until then.
    pub people_grace: u32,
    /// Territory cell size, in tiles.
    pub territory_cell: u32,
    /// Half-life of time spent in a place, in days.
    pub territory_half_life_days: f32,
    /// Share of a people's peak occupancy a cell needs to count as its territory.
    pub territory_threshold: f32,
    /// How many times the runner-up's occupancy the owner needs.
    pub territory_dominance: f32,
    /// A return gift within this many ticks makes an exchange.
    pub exchange_window_ticks: u32,
    /// Half-life of relation rates, in days.
    pub relation_half_life_days: f32,
    /// Attacks per member per day between two peoples that count as raiding.
    pub war_rate: f32,
    /// Days raiding must last for war to be declared, and calm days to end it.
    pub war_enter_days: u32,
    pub war_exit_days: u32,
    /// The eldest's death is only recorded from this age (years).
    pub eldest_min_years: f32,
    /// Food a people's members must put down on keeping ground in one season for the
    /// chronicle to say they keep food.
    pub kept_min: f32,
    /// Exchanges per member per day that count as trading.
    pub trade_rate: f32,
    /// Gifts per member per day, with no attacks, that count toward alliance.
    pub alliance_rate: f32,
    pub alliance_days: u32,
    /// Candidate chief: z-score needed on both tribute and influence, lead over the
    /// runner-up, and days it must hold.
    pub chief_z: f32,
    pub chief_lead: f32,
    pub chief_days: u32,
    /// Lexicon: uses needed before a token's association is reported, and lift needed.
    pub lexicon_min_count: u32,
    pub lexicon_lift: f32,
    /// Famine: share of the population dying of hunger in one season.
    pub famine_share: f32,
    /// …and at least this many times the average hunger of the previous four seasons.
    pub famine_anomaly: f32,
    /// Boom: population growth in one season.
    pub boom_growth: f32,
    /// Money index above which ore is said to circulate as payment.
    pub money_threshold: f32,
    /// A lineage this large that dies out makes the chronicle.
    pub big_lineage: u32,
    /// Most minor chronicle entries per season.
    pub minor_per_season: u32,
    /// Random pairs of bodies compared for genetic diversity.
    pub diversity_sample: u32,
    /// Map keyframes, every this many days.
    pub keyframe_every_days: u32,
}

impl Default for ObservatoryConfig {
    fn default() -> Self {
        ObservatoryConfig {
            recent_days: 480,
            tie_half_life_days: 60.0,
            partition_every_days: 5,
            min_people: 8,
            people_resolution: 0.2,
            identity_overlap: 0.3,
            people_hysteresis: 4,
            people_grace: 6,
            notable_people: 20,
            territory_cell: 4,
            territory_half_life_days: 60.0,
            territory_threshold: 0.15,
            territory_dominance: 1.5,
            exchange_window_ticks: 20,
            relation_half_life_days: 30.0,
            war_rate: 0.005,
            war_enter_days: 30,
            war_exit_days: 45,
            eldest_min_years: 2.0,
            kept_min: 40.0,
            trade_rate: 0.0003,
            alliance_rate: 0.002,
            alliance_days: 60,
            chief_z: 2.0,
            chief_lead: 1.0,
            chief_days: 20,
            lexicon_min_count: 30,
            lexicon_lift: 1.5,
            famine_share: 0.25,
            famine_anomaly: 1.5,
            boom_growth: 0.3,
            money_threshold: 0.2,
            big_lineage: 50,
            minor_per_season: 6,
            diversity_sample: 64,
            keyframe_every_days: 60,
        }
    }
}

/// Neural controller settings. Read by `tank-brain`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct BrainConfig {
    /// Hidden (recurrent) units.
    pub hidden: u32,
    /// Softmax temperature for every head.
    pub temperature: f32,
    /// Bound on each fast (plastic) weight.
    pub fast_bound: f32,
    /// Largest Hebbian learning rate a gene can express.
    pub max_eta: f32,
    /// Largest per-tick decay of fast weights a gene can express.
    pub max_decay: f32,
    /// During childhood, learning (Hebbian and imitation) runs this many times faster
    ///.
    pub child_learning_boost: f32,
    /// Largest imitation rate a gene can express (learning by watching).
    pub max_imitation: f32,
    /// Founders' starting mutation strength for the input, recurrent and plasticity blocks.
    pub sigma_init: f32,
    /// Founders' starting mutation strength for the output block.
    pub sigma_init_out: f32,
    pub sigma_min: f32,
    pub sigma_max: f32,
    /// Self-adaptation rate shared by all of a genome's mutation strengths.
    pub tau: f32,
    /// Self-adaptation rate of each block's strength on its own.
    pub tau_block: f32,
    /// Chance that each gene is perturbed when a child is made.
    pub mutation_prob: f32,
    /// Communication lab, random founders only: added to the silence logit, so
    /// founders start mostly quiet.
    pub founder_silence_bias: f32,
    /// With directional hearing: the founders' starting strength of the audio block's own
    /// mutation rate (hearing inputs, the signal head and the hearing-to-action skip).
    pub sigma_init_audio: f32,
    /// The skip weights are plastic: fast weights driven by an eligibility trace of what
    /// was actually chosen, and mood; locked in at the end of childhood.
    pub plastic_skip: bool,
    /// How much of the eligibility trace carries to the next tick (0.88 ≈ an 8-tick memory).
    pub trace_lambda: f32,
    /// Relief learning: some skip weights learn from the body's own relief from
    /// hunger instead of mood. The food and health inputs to the words, and the words heard
    /// close by to the food chosen when eating, are updated only when a meal or a gift
    /// arrives, against a running baseline.
    pub relief_learning: bool,
    /// Step size of relief learning at full strength.
    pub relief_eta: f32,
    /// Bound on each relief-learned fast weight.
    pub relief_bound: f32,
    /// What a relief-learned fast weight keeps at each meal or gift.
    pub relief_keep: f32,
    /// Trace carry-over per tick for the food and health inputs to the words.
    pub relief_lambda: f32,
    /// How fast the relief baseline follows the relief received.
    pub relief_baseline_rate: f32,
    /// The baseline a newborn starts from (and an adult restarts from).
    pub relief_baseline_init: f32,
}

impl Default for BrainConfig {
    fn default() -> Self {
        BrainConfig {
            hidden: 32,
            temperature: 1.0,
            fast_bound: 1.0,
            max_eta: 0.05,
            max_decay: 0.05,
            child_learning_boost: 3.0,
            max_imitation: 0.02,
            sigma_init: 0.05,
            sigma_init_out: 0.2,
            sigma_min: 0.01,
            sigma_max: 0.5,
            tau: 0.1,
            tau_block: 0.2,
            mutation_prob: 0.1,
            founder_silence_bias: 0.0,
            sigma_init_audio: 0.1,
            plastic_skip: false,
            trace_lambda: 0.88,
            relief_learning: false,
            relief_eta: 2.0,
            relief_bound: 3.0,
            relief_keep: 0.98,
            relief_lambda: 0.90,
            relief_baseline_rate: 0.15,
            relief_baseline_init: 0.15,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct CalendarConfig {
    pub ticks_per_day: u32,
    pub days_per_season: u32,
}

impl Default for CalendarConfig {
    fn default() -> Self {
        CalendarConfig {
            ticks_per_day: 10,
            days_per_season: 60,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_config_is_default() {
        assert_eq!(Config::from_toml("").unwrap(), Config::default());
    }

    #[test]
    fn typo_is_caught_by_name() {
        let err = Config::from_toml("[body]\nmetabolsim_cost = 0.1\n").unwrap_err();
        assert!(err.0.contains("metabolsim_cost"), "{}", err.0);
    }

    #[test]
    fn unknown_top_level_key() {
        let err = Config::from_toml("sead = 3\n").unwrap_err();
        assert!(err.0.contains("sead"), "{}", err.0);
    }

    #[test]
    fn round_trip() {
        let c = Config::default();
        assert_eq!(Config::from_toml(&c.to_toml()).unwrap(), c);
    }

    #[test]
    fn partial_override() {
        let c = Config::from_toml("seed = 42\n[world]\nwidth = 64\nheight = 64\n").unwrap();
        assert_eq!(c.seed, 42);
        assert_eq!(c.world.width, 64);
        assert_eq!(c.world.rivers, WorldConfig::default().rivers);
    }
}
