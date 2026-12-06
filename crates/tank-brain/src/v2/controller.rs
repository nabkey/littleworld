//! neural2 as a `Controller` for the simulation.

use super::*;

impl Controller for Neural2Controller {
    fn name(&self) -> &'static str {
        "neural2"
    }

    fn think(&mut self, input: &ThinkInput, out: &mut [Choice]) {
        let len = input.layout.len();
        debug_assert_eq!(len, self.layout.obs_layout().len());
        debug_assert!(
            input.slots.windows(2).all(|w| w[0] < w[1]),
            "ThinkInput::slots must be strictly sorted"
        );

        let mut refs: Vec<(usize, &mut Mind2)> = Vec::with_capacity(input.slots.len());
        let mut want = input.slots.iter().enumerate().peekable();
        for (slot, m) in self.minds.iter_mut().enumerate() {
            while let Some(&(_, &s)) = want.peek() {
                if (s as usize) < slot {
                    want.next();
                } else {
                    break;
                }
            }
            if let Some(&(k, &s)) = want.peek()
                && s as usize == slot
                && let Some(m) = m.as_mut()
            {
                refs.push((k, m));
                want.next();
            }
        }

        let layout = &self.layout;
        let cfg = &self.cfg;
        let results: Vec<(usize, Choice)> = refs
            .par_chunks_mut(THINK_CHUNK)
            .flat_map_iter(|chunk| {
                let mut done = Vec::with_capacity(chunk.len());
                for at in 0..chunk.len() {
                    if let Some((_, next_m)) = chunk.get(at + 1) {
                        next_m.prefetch();
                    }
                    let (k, m) = &mut chunk[at];
                    let k = *k;
                    let obs = &input.obs[k * len..(k + 1) * len];
                    let mut rng =
                        Rng::stream(input.seed, input.tick, Purpose::Controller, input.ids[k]);
                    let c = m.step(obs, layout, cfg, &mut rng);
                    done.push((k, c));
                }
                done
            })
            .collect();
        for (k, c) in results {
            out[k] = c;
        }
    }

    fn random_mind(&self, rng: &mut Rng) -> Vec<f32> {
        random_genes(&self.layout, &self.cfg, rng)
    }

    fn breed(&self, a: &[f32], b: Option<&[f32]>, rng: &mut Rng) -> Vec<f32> {
        if a.len() != self.layout.len() {
            return self.random_mind(rng);
        }
        let mut child = match b {
            Some(b) if b.len() == a.len() => crossover(a, b, &self.layout, rng),
            _ => a.to_vec(),
        };
        mutate(&mut child, &self.layout, &self.cfg, rng);
        child
    }

    fn on_spawn(&mut self, slot: Slot, mind: &[f32]) {
        let i = slot as usize;
        if self.minds.len() <= i {
            self.minds.resize_with(i + 1, || None);
        }
        let m = if mind.len() == self.layout.len() {
            Mind2::new(mind, &self.layout, &self.cfg)
        } else {
            let mut rng = Rng::from_seed(slot as u64 ^ 0x5eed2);
            let g = random_genes(&self.layout, &self.cfg, &mut rng);
            Mind2::new(&g, &self.layout, &self.cfg)
        };
        self.minds[i] = Some(m);
    }

    fn on_despawn(&mut self, slot: Slot) {
        if let Some(m) = self.minds.get_mut(slot as usize) {
            *m = None;
        }
    }

    fn introspect(&self, slot: Slot) -> Option<MindState> {
        let m = self.mind(slot)?;
        Some(MindState {
            hidden: m.h().to_vec(),
            heads: [
                m.probs_act.to_vec(),
                m.probs_dir.to_vec(),
                m.probs_item.to_vec(),
                m.probs_sig.to_vec(),
            ],
            choice: m.last,
            modulation: m.last_mod,
            fast_norm: m.fast_norm(),
            locked_norm: m.locked_norm,
        })
    }

    fn save_state(&self) -> Vec<u8> {
        postcard::to_allocvec(&self.minds).expect("neural2 minds serialise")
    }

    fn load_state(&mut self, bytes: &[u8], living: &[(Slot, &[f32])]) -> Result<(), String> {
        if bytes.is_empty() {
            self.minds.clear();
            for &(s, mind) in living {
                self.on_spawn(s, mind);
            }
            return Ok(());
        }
        self.minds = postcard::from_bytes(bytes).map_err(|e| e.to_string())?;
        Ok(())
    }
}
