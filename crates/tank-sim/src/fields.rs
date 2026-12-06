//! Emergent landscape fields on the tile grid:
//! - `sound`: fast-diffusing, fast-decaying rustling / activity field
//! - `voice`: 3-channel acoustic word wave (cube-corner vector in `[-1, 1]^3`) that carries
//!   spoken words ~6–10 tiles, blurring naturally with distance and superposition
//! - `aroma`: medium-diffusing scent plume from bounties and food caches
//! - `paths`: slow-decaying worn-path stigmergy (reduces move cost)
//! - `death`: slow-diffusing, slow-decaying danger / death scent
//! - `shelter`: per-tile shelter & warmth (caves, forest canopy, and body huddling)

use serde::{Deserialize, Serialize};

use crate::body::Bodies;
use crate::terrain::{Kind, Terrain};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct LandscapeFields {
    /// Live rustling / sound intensity per tile in [0, 1].
    pub sound: Vec<f32>,
    /// 3-channel acoustic word wave per tile in [-1, 1]^3 (diffuses spoken `observe::word`).
    #[serde(default)]
    pub voice: [Vec<f32>; 3],
    /// Food / bounty aroma intensity per tile in [0, 1].
    pub aroma: Vec<f32>,
    /// Worn path intensity per tile in [0, 1].
    pub paths: Vec<f32>,
    /// Death / danger scent intensity per tile in [0, 1].
    pub death: Vec<f32>,
    /// Combined shelter & warmth per tile in [0, 1] (recomputed each tick; not saved).
    #[serde(skip)]
    pub shelter: Vec<f32>,
    #[serde(skip)]
    scratch: Vec<f32>,
}

impl LandscapeFields {
    pub fn new(len: usize) -> Self {
        LandscapeFields {
            sound: vec![0.0; len],
            voice: [vec![0.0; len], vec![0.0; len], vec![0.0; len]],
            aroma: vec![0.0; len],
            paths: vec![0.0; len],
            death: vec![0.0; len],
            shelter: vec![0.0; len],
            scratch: vec![0.0; len],
        }
    }

    pub fn ensure_len(&mut self, len: usize) {
        if self.sound.len() != len {
            self.sound.resize(len, 0.0);
        }
        for plane in &mut self.voice {
            if plane.len() != len {
                plane.resize(len, 0.0);
            }
        }
        if self.aroma.len() != len {
            self.aroma.resize(len, 0.0);
        }
        if self.paths.len() != len {
            self.paths.resize(len, 0.0);
        }
        if self.death.len() != len {
            self.death.resize(len, 0.0);
        }
        if self.shelter.len() != len {
            self.shelter.resize(len, 0.0);
        }
        if self.scratch.len() != len {
            self.scratch.resize(len, 0.0);
        }
    }

    #[inline]
    pub fn add_sound(&mut self, tile: usize, amount: f32) {
        if let Some(v) = self.sound.get_mut(tile) {
            *v = (*v + amount).min(1.0);
        }
    }

    #[inline]
    pub fn add_voice(&mut self, tile: usize, w: [f32; 3]) {
        for (plane, &val) in self.voice.iter_mut().zip(&w) {
            if let Some(v) = plane.get_mut(tile) {
                *v = (*v + val).clamp(-1.0, 1.0);
            }
        }
    }

    #[inline]
    pub fn add_aroma(&mut self, tile: usize, amount: f32) {
        if let Some(v) = self.aroma.get_mut(tile) {
            *v = (*v + amount).min(1.0);
        }
    }

    #[inline]
    pub fn add_path(&mut self, tile: usize, amount: f32) {
        if let Some(v) = self.paths.get_mut(tile) {
            *v = (*v + amount).min(1.0);
        }
    }

    #[inline]
    pub fn add_death(&mut self, tile: usize, amount: f32) {
        if let Some(v) = self.death.get_mut(tile) {
            *v = (*v + amount).min(1.0);
        }
    }

    /// Recompute per-tile shelter & warmth from terrain (caves, forest, mountains)
    /// plus short-range body heat from living bodies (huddling).
    pub fn update_shelter(&mut self, terrain: &Terrain, bodies: &Bodies) {
        let n = terrain.len();
        self.ensure_len(n);
        let w = terrain.width as usize;
        let h = terrain.height as usize;
        for i in 0..n {
            self.shelter[i] = if terrain.is_cave(i) {
                1.0
            } else {
                match terrain.kind[i] {
                    Kind::Forest => 0.50,
                    Kind::Mountain => 0.25,
                    _ => 0.0,
                }
            };
        }
        // Body heat: each living body warms its own tile and 4 cardinal neighbors.
        for s in bodies.living() {
            let pos = bodies.pos[s as usize] as usize;
            if pos >= n {
                continue;
            }
            let x = pos % w;
            let y = pos / w;
            self.shelter[pos] = (self.shelter[pos] + 0.18).min(1.0);
            if x > 0 {
                let nb = pos - 1;
                self.shelter[nb] = (self.shelter[nb] + 0.18).min(1.0);
            }
            if x + 1 < w {
                let nb = pos + 1;
                self.shelter[nb] = (self.shelter[nb] + 0.18).min(1.0);
            }
            if y > 0 {
                let nb = pos - w;
                self.shelter[nb] = (self.shelter[nb] + 0.18).min(1.0);
            }
            if y + 1 < h {
                let nb = pos + w;
                self.shelter[nb] = (self.shelter[nb] + 0.18).min(1.0);
            }
        }
    }

    /// Advance all physical tile fields by one tick (sources + diffusion + decay).
    pub fn step(&mut self, terrain: &Terrain, bounty_tiles: &[u32], caches: &[(u32, [f32; 3])]) {
        let n = terrain.len();
        self.ensure_len(n);
        let w = terrain.width as usize;
        let h = terrain.height as usize;

        // 1. Aroma sources: active bounties and food caches.
        for &tile in bounty_tiles {
            self.add_aroma(tile as usize, 0.85);
        }
        for &(tile, inv) in caches {
            let food = (inv[0] + inv[1]).min(1.0);
            if food > 0.01 {
                self.add_aroma(tile as usize, 0.30 * food);
            }
        }

        // 2. Sound: 2 fast diffusion passes so rustling propagates ~10-14 tiles quickly
        //    and decays rapidly when bodies hold still.
        diffuse_field(
            &mut self.sound,
            &mut self.scratch,
            terrain,
            w,
            h,
            0.22,
            0.84,
            0.35,
        );
        diffuse_field(
            &mut self.sound,
            &mut self.scratch,
            terrain,
            w,
            h,
            0.22,
            0.84,
            0.35,
        );

        // 2b. Voice: 2 fast diffusion passes per plane so spoken words carry ~6-8 tiles,
        //     fading smoothly with distance and superposing naturally across callers.
        for plane in &mut self.voice {
            diffuse_signed_field(plane, &mut self.scratch, terrain, w, h, 0.72, 0.92, 0.35);
            diffuse_signed_field(plane, &mut self.scratch, terrain, w, h, 0.72, 0.92, 0.35);
        }

        // 3. Aroma: medium diffusion, medium decay (~10-14 tile steady plume).
        diffuse_field(
            &mut self.aroma,
            &mut self.scratch,
            terrain,
            w,
            h,
            0.18,
            0.88,
            0.40,
        );

        // 4. Death scent: slow diffusion, slow decay (~2 days linger).
        diffuse_field(
            &mut self.death,
            &mut self.scratch,
            terrain,
            w,
            h,
            0.06,
            0.985,
            0.40,
        );

        // 5. Worn paths: zero diffusion, very slow regrowth decay (~15-day half-life).
        for v in &mut self.paths {
            let nv = *v * 0.9992;
            *v = if nv < 1e-4 { 0.0 } else { nv };
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn diffuse_field(
    field: &mut Vec<f32>,
    scratch: &mut Vec<f32>,
    terrain: &Terrain,
    w: usize,
    h: usize,
    rate: f32,
    decay: f32,
    mountain_damp: f32,
) {
    let n = w * h;
    if n == 0 {
        return;
    }
    let kind = &terrain.kind;
    for y in 0..h {
        let row = y * w;
        for x in 0..w {
            let i = row + x;
            if kind[i] == Kind::DeepWater {
                scratch[i] = 0.0;
                continue;
            }
            let c = field[i];
            let mut nb_sum = 0.0f32;
            let mut nb_wt = 0.0f32;
            if x > 0 {
                let k = kind[i - 1];
                if k != Kind::DeepWater {
                    let wt = if k == Kind::Mountain {
                        mountain_damp
                    } else {
                        1.0
                    };
                    nb_sum += field[i - 1] * wt;
                    nb_wt += wt;
                }
            }
            if x + 1 < w {
                let k = kind[i + 1];
                if k != Kind::DeepWater {
                    let wt = if k == Kind::Mountain {
                        mountain_damp
                    } else {
                        1.0
                    };
                    nb_sum += field[i + 1] * wt;
                    nb_wt += wt;
                }
            }
            if y > 0 {
                let k = kind[i - w];
                if k != Kind::DeepWater {
                    let wt = if k == Kind::Mountain {
                        mountain_damp
                    } else {
                        1.0
                    };
                    nb_sum += field[i - w] * wt;
                    nb_wt += wt;
                }
            }
            if y + 1 < h {
                let k = kind[i + w];
                if k != Kind::DeepWater {
                    let wt = if k == Kind::Mountain {
                        mountain_damp
                    } else {
                        1.0
                    };
                    nb_sum += field[i + w] * wt;
                    nb_wt += wt;
                }
            }
            let avg = if nb_wt > 0.0 { nb_sum / nb_wt } else { 0.0 };
            let next = (c * (1.0 - rate) + avg * rate) * decay;
            scratch[i] = if next < 1e-4 { 0.0 } else { next.min(1.0) };
        }
    }
    std::mem::swap(field, scratch);
}

#[allow(clippy::too_many_arguments)]
fn diffuse_signed_field(
    field: &mut Vec<f32>,
    scratch: &mut Vec<f32>,
    terrain: &Terrain,
    w: usize,
    h: usize,
    rate: f32,
    decay: f32,
    mountain_damp: f32,
) {
    let n = w * h;
    if n == 0 {
        return;
    }
    let kind = &terrain.kind;
    for y in 0..h {
        let row = y * w;
        for x in 0..w {
            let i = row + x;
            if kind[i] == Kind::DeepWater {
                scratch[i] = 0.0;
                continue;
            }
            let c = field[i];
            let mut nb_sum = 0.0f32;
            let mut nb_wt = 0.0f32;
            for (cond, ni) in [
                (x > 0, i.wrapping_sub(1)),
                (x + 1 < w, i + 1),
                (y > 0, i.wrapping_sub(w)),
                (y + 1 < h, i + w),
            ] {
                if cond {
                    let k = kind[ni];
                    if k != Kind::DeepWater {
                        let wt = if k == Kind::Mountain {
                            mountain_damp
                        } else {
                            1.0
                        };
                        nb_sum += field[ni] * wt;
                        nb_wt += wt;
                    }
                }
            }
            let avg = if nb_wt > 0.0 { nb_sum / nb_wt } else { 0.0 };
            let next = (c * (1.0 - rate) + avg * rate) * decay;
            scratch[i] = if next.abs() < 1e-4 {
                0.0
            } else {
                next.clamp(-1.0, 1.0)
            };
        }
    }
    std::mem::swap(field, scratch);
}
