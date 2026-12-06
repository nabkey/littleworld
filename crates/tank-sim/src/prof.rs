//! Coarse phase timers for `TANK_PROFILE=1 tank-cli bench` (not simulation state).
//! Compiled out unless built with `--features tank-sim/profile`, so normal builds read
//! no clocks inside the simulation.
#![allow(
    clippy::disallowed_methods,
    reason = "profiler clocks only add to counters; they never feed simulation state"
)]
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Instant;

pub const NAMES: [&str; 20] = [
    "scent",
    "sense",
    "think",
    "resolve",
    "metabolise",
    "regrow",
    "deaths",
    "migrants",
    "think:pair",
    "think:step(sum over threads)",
    "sense:build(sum over threads)",
    "resolve:reproduce",
    "step:input (cycles)",
    "step:recurrent dot",
    "step:tanh",
    "step:output dot",
    "step:plasticity",
    "step:softmax+sample",
    "step:nonzero inputs (count)",
    "step:calls",
];
pub static ON: AtomicBool = AtomicBool::new(false);
pub static NS: [AtomicU64; 20] = [const { AtomicU64::new(0) }; 20];

#[inline]
pub fn on() -> bool {
    cfg!(feature = "profile") && ON.load(Ordering::Relaxed)
}
#[inline]
pub fn start() -> Option<Instant> {
    on().then(Instant::now)
}
#[inline]
pub fn stop(k: usize, t: Option<Instant>) {
    if let Some(t) = t {
        NS[k].fetch_add(t.elapsed().as_nanos() as u64, Ordering::Relaxed);
    }
}
/// Stop phase `k` and start the next.
#[inline]
pub fn lap(k: usize, t: &mut Option<Instant>) {
    if let Some(t0) = t {
        let now = Instant::now();
        NS[k].fetch_add((now - *t0).as_nanos() as u64, Ordering::Relaxed);
        *t = Some(now);
    }
}
pub fn reset() {
    for n in &NS {
        n.store(0, Ordering::Relaxed);
    }
}

/// Cycle counter for fine sections (0 when profiling is off or not on x86-64).
#[inline(always)]
pub fn tsc() -> u64 {
    #[cfg(target_arch = "x86_64")]
    if on() {
        // SAFETY: `rdtsc` only reads the time-stamp counter, which every x86-64 CPU has.
        #[allow(unsafe_code)]
        return unsafe { core::arch::x86_64::_rdtsc() };
    }
    0
}
/// Add the cycles since `*t` to slot `k` and restart the clock.
#[inline(always)]
pub fn cyc(k: usize, t: &mut u64) {
    if *t != 0 {
        let n = tsc();
        NS[k].fetch_add(n.wrapping_sub(*t), Ordering::Relaxed);
        *t = n;
    }
}
#[inline(always)]
pub fn count(k: usize, n: u64) {
    if on() {
        NS[k].fetch_add(n, Ordering::Relaxed);
    }
}
