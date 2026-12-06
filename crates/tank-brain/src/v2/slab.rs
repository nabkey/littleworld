//! Cache-line-aligned slabs for the hot weights: bf16 (`u16`) and `f32`.

use super::*;

/// One 64-byte cache line of `u16` (32 bfloat16 values).
#[derive(Clone, Copy, Debug)]
#[repr(C, align(64))]
struct Line16([u16; 32]);

/// One 64-byte cache line of `f32` (16 floats).
#[derive(Clone, Copy, Debug)]
#[repr(C, align(64))]
struct Line32([f32; 16]);

/// 64-byte cache-line-aligned `u16` slab (so every 32-wide bf16 row is 1 cache line).
#[derive(Clone, Debug, Default)]
pub(super) struct Aligned16 {
    lines: Vec<Line16>,
    len: usize,
}

impl Aligned16 {
    pub(super) fn zeros(len: usize) -> Aligned16 {
        Aligned16 {
            lines: vec![Line16([0; 32]); len.div_ceil(32)],
            len,
        }
    }
    pub(super) fn from_slice(src: &[u16]) -> Aligned16 {
        let mut a = Self::zeros(src.len());
        a.copy_from_slice(src);
        a
    }
}

impl std::ops::Deref for Aligned16 {
    type Target = [u16];
    #[inline(always)]
    #[allow(unsafe_code)]
    fn deref(&self) -> &[u16] {
        // SAFETY: `Line16` is a `repr(C)` array of 32 `u16`s with no padding, so `lines`
        // is 32 * lines.len() contiguous `u16`s, and `len <= 32 * lines.len()`.
        unsafe { std::slice::from_raw_parts(self.lines.as_ptr() as *const u16, self.len) }
    }
}

impl std::ops::DerefMut for Aligned16 {
    #[inline(always)]
    #[allow(unsafe_code)]
    fn deref_mut(&mut self) -> &mut [u16] {
        // SAFETY: `Line16` is a `repr(C)` array of 32 `u16`s with no padding, so `lines`
        // is 32 * lines.len() contiguous `u16`s, and `len <= 32 * lines.len()`.
        unsafe { std::slice::from_raw_parts_mut(self.lines.as_mut_ptr() as *mut u16, self.len) }
    }
}

impl Serialize for Aligned16 {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        self.as_ref().serialize(s)
    }
}

impl<'de> Deserialize<'de> for Aligned16 {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let v = Vec::<u16>::deserialize(d)?;
        Ok(Aligned16::from_slice(&v))
    }
}

impl AsRef<[u16]> for Aligned16 {
    fn as_ref(&self) -> &[u16] {
        self
    }
}

/// 64-byte cache-line-aligned `f32` slab.
#[derive(Clone, Debug, Default)]
pub(super) struct Aligned32 {
    lines: Vec<Line32>,
    len: usize,
}

impl Aligned32 {
    pub(super) fn zeros(len: usize) -> Aligned32 {
        Aligned32 {
            lines: vec![Line32([0.0; 16]); len.div_ceil(16)],
            len,
        }
    }
    pub(super) fn from_slice(src: &[f32]) -> Aligned32 {
        let mut a = Self::zeros(src.len());
        a.copy_from_slice(src);
        a
    }
}

impl std::ops::Deref for Aligned32 {
    type Target = [f32];
    #[inline(always)]
    #[allow(unsafe_code)]
    fn deref(&self) -> &[f32] {
        // SAFETY: `Line32` is a `repr(C)` array of 16 `f32`s with no padding, so `lines`
        // is 16 * lines.len() contiguous `f32`s, and `len <= 16 * lines.len()`.
        unsafe { std::slice::from_raw_parts(self.lines.as_ptr() as *const f32, self.len) }
    }
}

impl std::ops::DerefMut for Aligned32 {
    #[inline(always)]
    #[allow(unsafe_code)]
    fn deref_mut(&mut self) -> &mut [f32] {
        // SAFETY: `Line32` is a `repr(C)` array of 16 `f32`s with no padding, so `lines`
        // is 16 * lines.len() contiguous `f32`s, and `len <= 16 * lines.len()`.
        unsafe { std::slice::from_raw_parts_mut(self.lines.as_mut_ptr() as *mut f32, self.len) }
    }
}

impl Serialize for Aligned32 {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        self.as_ref().serialize(s)
    }
}

impl<'de> Deserialize<'de> for Aligned32 {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let v = Vec::<f32>::deserialize(d)?;
        Ok(Aligned32::from_slice(&v))
    }
}

impl AsRef<[f32]> for Aligned32 {
    fn as_ref(&self) -> &[f32] {
        self
    }
}
