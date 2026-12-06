//! Where each gene block lives in a neural2 genome.

use super::*;

impl Layout2 {
    pub fn for_config(c: &Config) -> Layout2 {
        let obs_layout = ObsLayout::new(c.engine.sense_radius);
        let tile_ch = obs_layout.tc();
        let hidden = c.brain.hidden as usize;
        let words = if c.engine.alphabet == 4 { 4 } else { 8 };
        let comfort_share = (c.body.comfort / c.body.meter_max.max(1e-3)).clamp(0.01, 1.0);

        let tile_in = tile_ch + SOC_VAL;
        let dir_in = 2 * TILE_K + 8;
        let trunk_in = 4 * TILE_K + SELF_LEN;

        let mut at = 0usize;
        let mut take = |n: usize| -> Range<usize> {
            let r = at..at + n;
            at += n;
            r
        };

        let w_tile = take(TILE_K * tile_in);
        let b_tile = take(TILE_K);

        let w_dir_q = take(DIR_K * hidden);
        let b_dir_q = take(DIR_K);
        let w_dir_k = take(DIR_K * dir_in);
        let b_dir_k = take(DIR_K);
        let w_dir_direct = take(dir_in);
        let dir_gain = take(1);

        let w_in = take(trunk_in * hidden);
        let b_h = take(hidden);
        let w_rec = take(hidden * hidden);
        let w_gate = take(hidden * hidden);
        let gate_in = take(hidden);
        let b_gate = take(hidden);

        let w_out = take(TRUNK_OUT * hidden);
        let b_out = take(TRUNK_OUT);

        let skip_say = take(3 * SAY_OUT);

        let rec_rule = take(6);
        let out_rule = take(3);
        let dir_rule = take(3);
        let soc_rule = take(2);
        let skip_rule = take(2);

        let eta_rec = take(hidden);
        let eta_out = take(TRUNK_OUT);

        let sigmas = take(MUT_GROUPS);

        Layout2 {
            radius: c.engine.sense_radius,
            tile_ch,
            hidden,
            words,
            comfort_share,
            w_tile,
            b_tile,
            w_dir_q,
            b_dir_q,
            w_dir_k,
            b_dir_k,
            w_dir_direct,
            dir_gain,
            w_in,
            b_h,
            w_rec,
            w_gate,
            gate_in,
            b_gate,
            w_out,
            b_out,
            skip_say,
            rec_rule,
            out_rule,
            dir_rule,
            soc_rule,
            skip_rule,
            eta_rec,
            eta_out,
            sigmas,
        }
    }

    pub fn tile_in(&self) -> usize {
        self.tile_ch + SOC_VAL
    }

    pub fn dir_in(&self) -> usize {
        2 * TILE_K + 8
    }

    pub fn trunk_in(&self) -> usize {
        4 * TILE_K + SELF_LEN
    }

    pub fn len(&self) -> usize {
        self.sigmas.end
    }

    pub fn is_empty(&self) -> bool {
        false
    }

    pub fn obs_layout(&self) -> ObsLayout {
        ObsLayout::new(self.radius)
    }

    /// Declarative table of every non-sigma gene block in genome order.
    /// `mutate`, `crossover`, and `distance` all derive their behaviour from this table.
    pub fn blocks(&self) -> [BlockSpec; 24] {
        [
            BlockSpec {
                name: "w_tile",
                range: self.w_tile.clone(),
                crossover: CrossoverMode::WholeBlock,
                mut_group: MutGroup::Spatial,
            },
            BlockSpec {
                name: "b_tile",
                range: self.b_tile.clone(),
                crossover: CrossoverMode::WholeBlock,
                mut_group: MutGroup::Spatial,
            },
            BlockSpec {
                name: "w_dir_q",
                range: self.w_dir_q.clone(),
                crossover: CrossoverMode::WholeBlock,
                mut_group: MutGroup::Spatial,
            },
            BlockSpec {
                name: "b_dir_q",
                range: self.b_dir_q.clone(),
                crossover: CrossoverMode::WholeBlock,
                mut_group: MutGroup::Spatial,
            },
            BlockSpec {
                name: "w_dir_k",
                range: self.w_dir_k.clone(),
                crossover: CrossoverMode::WholeBlock,
                mut_group: MutGroup::Spatial,
            },
            BlockSpec {
                name: "b_dir_k",
                range: self.b_dir_k.clone(),
                crossover: CrossoverMode::WholeBlock,
                mut_group: MutGroup::Spatial,
            },
            BlockSpec {
                name: "w_dir_direct",
                range: self.w_dir_direct.clone(),
                crossover: CrossoverMode::PerGene,
                mut_group: MutGroup::Spatial,
            },
            BlockSpec {
                name: "dir_gain",
                range: self.dir_gain.clone(),
                crossover: CrossoverMode::PerGene,
                mut_group: MutGroup::Spatial,
            },
            BlockSpec {
                name: "w_in",
                range: self.w_in.clone(),
                crossover: CrossoverMode::PerHidden,
                mut_group: MutGroup::Core,
            },
            BlockSpec {
                name: "b_h",
                range: self.b_h.clone(),
                crossover: CrossoverMode::PerHidden,
                mut_group: MutGroup::Core,
            },
            BlockSpec {
                name: "w_rec",
                range: self.w_rec.clone(),
                crossover: CrossoverMode::PerHidden,
                mut_group: MutGroup::Core,
            },
            BlockSpec {
                name: "w_gate",
                range: self.w_gate.clone(),
                crossover: CrossoverMode::PerHidden,
                mut_group: MutGroup::Core,
            },
            BlockSpec {
                name: "gate_in",
                range: self.gate_in.clone(),
                crossover: CrossoverMode::PerHidden,
                mut_group: MutGroup::Core,
            },
            BlockSpec {
                name: "b_gate",
                range: self.b_gate.clone(),
                crossover: CrossoverMode::PerHidden,
                mut_group: MutGroup::Core,
            },
            BlockSpec {
                name: "w_out",
                range: self.w_out.clone(),
                crossover: CrossoverMode::PerTrunkOut,
                mut_group: MutGroup::Output,
            },
            BlockSpec {
                name: "b_out",
                range: self.b_out.clone(),
                crossover: CrossoverMode::PerTrunkOut,
                mut_group: MutGroup::Output,
            },
            BlockSpec {
                name: "skip_say",
                range: self.skip_say.clone(),
                crossover: CrossoverMode::PerGene,
                mut_group: MutGroup::Audio,
            },
            BlockSpec {
                name: "rec_rule",
                range: self.rec_rule.clone(),
                crossover: CrossoverMode::WholeBlock,
                mut_group: MutGroup::Plasticity,
            },
            BlockSpec {
                name: "out_rule",
                range: self.out_rule.clone(),
                crossover: CrossoverMode::WholeBlock,
                mut_group: MutGroup::Plasticity,
            },
            BlockSpec {
                name: "dir_rule",
                range: self.dir_rule.clone(),
                crossover: CrossoverMode::WholeBlock,
                mut_group: MutGroup::Plasticity,
            },
            BlockSpec {
                name: "soc_rule",
                range: self.soc_rule.clone(),
                crossover: CrossoverMode::WholeBlock,
                mut_group: MutGroup::Plasticity,
            },
            BlockSpec {
                name: "skip_rule",
                range: self.skip_rule.clone(),
                crossover: CrossoverMode::WholeBlock,
                mut_group: MutGroup::Audio,
            },
            BlockSpec {
                name: "eta_rec",
                range: self.eta_rec.clone(),
                crossover: CrossoverMode::PerHidden,
                mut_group: MutGroup::Plasticity,
            },
            BlockSpec {
                name: "eta_out",
                range: self.eta_out.clone(),
                crossover: CrossoverMode::PerTrunkOut,
                mut_group: MutGroup::Plasticity,
            },
        ]
    }
}
