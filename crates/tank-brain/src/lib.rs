//! Minds for Little World: spatially equivariant recurrent networks (`neural2`) with
//! evolved, neuromodulated Hebbian plasticity, and the controller that
//! runs them.

pub mod math;
pub mod v2;

pub use v2::Neural2Controller;

use tank_sim::config::Config;
use tank_sim::controller::Controller;

/// All controllers by configured name: `"neural2"` here, the rest from `tank-sim`.
pub fn controller_by_name(name: &str, config: &Config) -> Option<Box<dyn Controller>> {
    match name {
        "neural2" => Some(Box::new(Neural2Controller::new(config))),
        other => tank_sim::controller::by_name(other),
    }
}

/// A saved genome file: magic, version, then the postcard-encoded genome.
pub mod genome_file {
    use tank_sim::Genome;

    const MAGIC: &[u8; 4] = b"LWGN";

    pub fn encode(g: &Genome) -> Vec<u8> {
        let mut out = MAGIC.to_vec();
        out.extend_from_slice(&1u32.to_le_bytes());
        out.extend(postcard::to_allocvec(g).expect("genome serialises"));
        out
    }

    pub fn decode(bytes: &[u8]) -> Result<Genome, String> {
        if bytes.len() < 8 || &bytes[..4] != MAGIC {
            return Err("not a genome file".into());
        }
        postcard::from_bytes(&bytes[8..]).map_err(|e| format!("genome: {e}"))
    }
}

#[cfg(test)]
#[allow(
    clippy::disallowed_types,
    reason = "integration tests run minds in a real World"
)]
mod tests {
    use super::*;
    use tank_sim::rng::Rng;
    use tank_sim::{EventKind, World};

    fn small(seed: u64) -> Config {
        let mut c = Config {
            seed,
            ..Config::default()
        };
        c.world.width = 64;
        c.world.height = 64;
        c.engine.founders = 150;
        c
    }

    #[test]
    fn default_run_uses_brains() {
        let c = Config::default();
        assert_eq!(c.engine.controller, "neural2");
        let mut ctrl = controller_by_name(&c.engine.controller, &c).unwrap();
        assert_eq!(ctrl.name(), "neural2");
        let w = World::new(small(1), ctrl.as_mut()).unwrap();
        let s = w.bodies.living().next().unwrap();
        assert!(ctrl.introspect(s).is_some());
    }

    #[test]
    fn children_start_with_a_blank_mind() {
        let cfg = small(4);
        let mut ctrl = Neural2Controller::new(&cfg);
        let mut w = World::new(cfg, &mut ctrl).unwrap();
        for _ in 0..400 {
            let ev = w.step(&mut ctrl);
            for e in ev.events {
                if let EventKind::Born { id, parents, .. } = e.kind
                    && !parents[1].is_none()
                {
                    let s = w.slot_of(id).unwrap();
                    let m = ctrl.mind(s).unwrap();
                    assert!(m.h().iter().all(|&h| h == 0.0));
                    assert_eq!(m.fast_norm(), 0.0);
                    // A two-parent child's genome is a recombination plus mutation.
                    let pa = w.slot_of(parents[0]);
                    let pb = w.slot_of(parents[1]);
                    if let (Some(pa), Some(pb)) = (pa, pb) {
                        let g = &w.bodies.genome[s as usize].mind;
                        assert_ne!(g, &w.bodies.genome[pa as usize].mind);
                        assert_ne!(g, &w.bodies.genome[pb as usize].mind);
                    }
                    return;
                }
            }
        }
    }

    #[test]
    fn genome_files_round_trip() {
        let cfg = small(6);
        let mut ctrl = Neural2Controller::new(&cfg);
        let w = World::new(cfg, &mut ctrl).unwrap();
        let g = &w.bodies.genome[0];
        assert_eq!(&genome_file::decode(&genome_file::encode(g)).unwrap(), g);
        assert!(genome_file::decode(b"nope").is_err());
    }

    #[test]
    fn transplanted_founders_descend_from_the_seed() {
        let cfg = small(7);
        let mut ctrl = Neural2Controller::new(&cfg);
        let donor = World::new(cfg.clone(), &mut ctrl).unwrap().bodies.genome[0].clone();
        let mut c2 = small(8);
        c2.engine.founders = 30;
        let mut ctrl2 = Neural2Controller::new(&c2);
        let w = World::with_founders(c2, &mut ctrl2, std::slice::from_ref(&donor)).unwrap();
        let mut rng = Rng::from_seed(1);
        let stranger = v2::random_genes(&ctrl2.layout, &ctrl2.cfg, &mut rng);
        for s in w.bodies.living() {
            let g = &w.bodies.genome[s as usize].mind;
            assert_ne!(g, &donor.mind, "founders are mutated");
            let near = v2::distance(g, &donor.mind, &ctrl2.layout);
            let far = v2::distance(g, &stranger, &ctrl2.layout);
            assert!(near < far * 0.5);
        }
    }
}
