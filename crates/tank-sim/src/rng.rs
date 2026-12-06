//! Deterministic, keyed random streams.
//!
//! Every random decision draws from a stream keyed by `(seed, tick, purpose, id)`,
//! so parallel work never shares RNG state and results do not depend on thread count
//! or on the order streams are created in.

use serde::{Deserialize, Serialize};

/// What a random stream is used for. Part of the stream key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u64)]
pub enum Purpose {
    Order = 1,
    Controller = 2,
    Mutation = 3,
    Migrants = 4,
    Spawn = 5,
    Terrain = 6,
    Founders = 7,
    Births = 8,
    Probe = 9,
    Observe = 10,
    Bounty = 11,
}

#[inline]
fn splitmix(x: u64) -> u64 {
    let mut z = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// Hash several words into one, order-sensitively.
#[inline]
pub fn mix(words: &[u64]) -> u64 {
    let mut h = 0x243F_6A88_85A3_08D3u64;
    for &w in words {
        h = splitmix(h ^ w);
    }
    h
}

/// xoshiro256** generator. Small, fast and fully specified here so it can never
/// change underneath us with a dependency update.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Rng {
    s: [u64; 4],
    /// The second Box–Muller value, kept for the next call.
    #[serde(default)]
    spare: Option<f32>,
}

impl Rng {
    pub fn from_seed(seed: u64) -> Self {
        let mut x = seed;
        let mut s = [0u64; 4];
        for v in &mut s {
            x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
            *v = splitmix(x);
        }
        if s == [0; 4] {
            s[0] = 1;
        }
        Rng { s, spare: None }
    }

    /// The stream for one purpose at one tick for one subject.
    pub fn stream(seed: u64, tick: u64, purpose: Purpose, id: u64) -> Self {
        Self::from_seed(mix(&[seed, tick, purpose as u64, id]))
    }

    #[inline]
    pub fn next_u64(&mut self) -> u64 {
        let result = self.s[1].wrapping_mul(5).rotate_left(7).wrapping_mul(9);
        let t = self.s[1] << 17;
        self.s[2] ^= self.s[0];
        self.s[3] ^= self.s[1];
        self.s[1] ^= self.s[2];
        self.s[0] ^= self.s[3];
        self.s[2] ^= t;
        self.s[3] = self.s[3].rotate_left(45);
        result
    }

    /// Uniform in [0, 1).
    #[inline]
    pub fn f32(&mut self) -> f32 {
        (self.next_u64() >> 40) as f32 * (1.0 / (1u64 << 24) as f32)
    }

    /// Uniform in [0, 1) with double precision.
    #[inline]
    pub fn f64(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 * (1.0 / (1u64 << 53) as f64)
    }

    /// Uniform integer in [0, n). `n` must be > 0.
    #[inline]
    pub fn below(&mut self, n: u32) -> u32 {
        debug_assert!(n > 0);
        (((self.next_u64() >> 32) * n as u64) >> 32) as u32
    }

    #[inline]
    pub fn chance(&mut self, p: f32) -> bool {
        self.f32() < p
    }

    pub fn range_f32(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * self.f32()
    }

    /// Standard normal via Box–Muller, using both values it produces.
    pub fn normal(&mut self) -> f32 {
        if let Some(v) = self.spare.take() {
            return v;
        }
        let u1 = (self.f64()).max(1e-300);
        let u2 = self.f64();
        let r = (-2.0 * u1.ln()).sqrt();
        let (s, c) = (std::f64::consts::TAU * u2).sin_cos();
        self.spare = Some((r * s) as f32);
        (r * c) as f32
    }

    /// Number of failures before the next success in Bernoulli(p) trials.
    pub fn geometric(&mut self, p: f32) -> u64 {
        if p >= 1.0 {
            return 0;
        }
        if p <= 0.0 {
            return u64::MAX;
        }
        let u = self.f64().max(1e-300);
        (u.ln() / (1.0 - p as f64).ln())
            .floor()
            .min(u64::MAX as f64 / 2.0) as u64
    }

    pub fn shuffle<T>(&mut self, v: &mut [T]) {
        for i in (1..v.len()).rev() {
            let j = self.below(i as u32 + 1) as usize;
            v.swap(i, j);
        }
    }

    pub fn pick<'a, T>(&mut self, v: &'a [T]) -> Option<&'a T> {
        if v.is_empty() {
            None
        } else {
            Some(&v[self.below(v.len() as u32) as usize])
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::{prop_assert, prop_assert_ne, prop_assume, proptest};

    #[test]
    fn same_key_same_stream() {
        let mut a = Rng::stream(7, 3, Purpose::Order, 9);
        let mut b = Rng::stream(7, 3, Purpose::Order, 9);
        for _ in 0..100 {
            assert_eq!(a.next_u64(), b.next_u64());
        }
    }

    #[test]
    fn below_is_in_range_and_covers() {
        let mut r = Rng::from_seed(1);
        let mut seen = [false; 7];
        for _ in 0..1000 {
            let v = r.below(7);
            assert!(v < 7);
            seen[v as usize] = true;
        }
        assert!(seen.iter().all(|&s| s));
    }

    #[test]
    fn geometric_has_the_right_mean() {
        let mut r = Rng::from_seed(5);
        let p = 0.1;
        let n = 20_000;
        let mean = (0..n).map(|_| r.geometric(p) as f64).sum::<f64>() / n as f64;
        // Mean failures before success = (1 - p) / p = 9.
        assert!((mean - 9.0).abs() < 0.4, "{mean}");
    }

    #[test]
    fn normal_has_unit_moments() {
        let mut r = Rng::from_seed(2);
        let n = 20_000;
        let xs: Vec<f32> = (0..n).map(|_| r.normal()).collect();
        let mean = xs.iter().sum::<f32>() / n as f32;
        let var = xs.iter().map(|x| (x - mean).powi(2)).sum::<f32>() / n as f32;
        assert!(mean.abs() < 0.03, "mean {mean}");
        assert!((var - 1.0).abs() < 0.05, "var {var}");
    }

    proptest! {
        /// Streams for different keys do not collide on their first 1,000 draws.
        #[test]
        fn distinct_keys_distinct_streams(seed: u64, t1: u64, t2: u64, id1: u64, id2: u64) {
            prop_assume!((t1, id1) != (t2, id2));
            let mut a = Rng::stream(seed, t1, Purpose::Controller, id1);
            let mut b = Rng::stream(seed, t2, Purpose::Controller, id2);
            let xa: Vec<u64> = (0..1000).map(|_| a.next_u64()).collect();
            let xb: std::collections::BTreeSet<u64> = (0..1000).map(|_| b.next_u64()).collect();
            prop_assert!(xa.iter().all(|x| !xb.contains(x)));
        }

        #[test]
        fn purposes_are_independent(seed: u64, tick: u64, id: u64) {
            let a = Rng::stream(seed, tick, Purpose::Order, id).next_u64();
            let b = Rng::stream(seed, tick, Purpose::Spawn, id).next_u64();
            prop_assert_ne!(a, b);
        }
    }
}
