//! Shared numerical helpers for neural minds (bf16 conversion, softmax, sampling, transpose).

use tank_sim::rng::Rng;

/// Signal logits a speaker skip weight reaches: silence and words 1-4.
pub const SAY_OUT: usize = 5;

/// Round an f32 to bfloat16 (nearest, ties to even).
#[inline]
pub fn to_bf16(x: f32) -> u16 {
    let b = x.to_bits();
    ((b + 0x7FFF + ((b >> 16) & 1)) >> 16) as u16
}

#[inline]
pub fn from_bf16(u: u16) -> f32 {
    f32::from_bits((u as u32) << 16)
}

/// Transpose a `rows × cols` row-major matrix.
pub fn transpose(m: &[f32], rows: usize, cols: usize) -> Vec<f32> {
    let mut t = vec![0.0; m.len()];
    for r in 0..rows {
        for c in 0..cols {
            t[c * rows + r] = m[r * cols + c];
        }
    }
    t
}

pub fn softmax(logits: &[f32], temperature: f32, out: &mut [f32]) {
    let t = temperature.max(1e-3);
    let max = logits.iter().cloned().fold(f32::MIN, f32::max);
    let mut sum = 0.0;
    for (o, &l) in out.iter_mut().zip(logits) {
        *o = ((l - max) / t).exp();
        sum += *o;
    }
    for o in out.iter_mut() {
        *o /= sum;
    }
}

pub fn sample(probs: &[f32], rng: &mut Rng) -> usize {
    let r = rng.f32();
    let mut acc = 0.0;
    for (i, &p) in probs.iter().enumerate() {
        acc += p;
        if r < acc {
            return i;
        }
    }
    probs.len() - 1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bf16_round_trip_is_close() {
        for i in -200..=200 {
            let x = i as f32 * 0.017;
            let y = from_bf16(to_bf16(x));
            assert!((x - y).abs() <= x.abs() * 0.005 + 1e-6);
        }
    }
}
