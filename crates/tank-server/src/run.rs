//! Run directories and checkpoints.
//!
//! ```text
//! runs/<name>/
//!   config.toml        the run's own configuration (authoritative)
//!   origin.toml        for forks: parent run and tick
//!   heartbeat          last tick the sim reached (for crash reporting)
//!   checkpoints/<tick>.ckpt
//!   history/           chronicle and other run history
//! ```

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use tank_sim::{Config, Controller, World};

const MAGIC: &[u8; 4] = b"LWCK";
const FORMAT: u32 = 1;
const HEADER: usize = 4 + 4 + 8 + 4 + 8;

#[derive(Serialize, Deserialize)]
pub struct Payload {
    pub world: World,
    pub controller: Vec<u8>,
    pub observatory: tank_observe::Observatory,
}

#[derive(Debug)]
pub struct RunError(pub String);

impl std::fmt::Display for RunError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for RunError {}

fn io(p: &Path, e: std::io::Error) -> RunError {
    RunError(format!("{}: {e}", p.display()))
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Origin {
    pub parent: String,
    pub tick: u64,
    pub overrides: Option<String>,
}

#[derive(Clone, Debug)]
pub struct RunDir {
    pub path: PathBuf,
}

/// What `open` found and did.
pub struct Opened {
    pub world: World,
    pub controller: Box<dyn Controller>,
    pub observatory: tank_observe::Observatory,
    /// Human-readable notes (skipped checkpoints, ticks lost).
    pub notes: Vec<String>,
    pub resumed: bool,
}

impl RunDir {
    pub fn new(path: impl Into<PathBuf>) -> RunDir {
        RunDir { path: path.into() }
    }

    pub fn name(&self) -> String {
        self.path
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "tank".into())
    }

    pub fn exists(&self) -> bool {
        self.path.join("config.toml").exists()
    }

    pub fn config_path(&self) -> PathBuf {
        self.path.join("config.toml")
    }

    pub fn checkpoints(&self) -> PathBuf {
        self.path.join("checkpoints")
    }

    pub fn history(&self) -> PathBuf {
        self.path.join("history")
    }

    pub fn read_config(&self) -> Result<Config, RunError> {
        let p = self.config_path();
        let s = fs::read_to_string(&p).map_err(|e| io(&p, e))?;
        Config::from_toml(&s).map_err(|e| RunError(format!("{}: {e}", p.display())))
    }

    pub fn origin(&self) -> Option<Origin> {
        let s = fs::read_to_string(self.path.join("origin.toml")).ok()?;
        toml::from_str(&s).ok()
    }

    /// Create a new run directory with this configuration.
    pub fn create(&self, cfg: &Config) -> Result<(), RunError> {
        if self.exists() {
            return Err(RunError(format!("{} already exists", self.path.display())));
        }
        fs::create_dir_all(self.checkpoints()).map_err(|e| io(&self.path, e))?;
        fs::create_dir_all(self.history()).map_err(|e| io(&self.path, e))?;
        let p = self.config_path();
        fs::write(&p, cfg.to_toml()).map_err(|e| io(&p, e))
    }

    /// Open: create a fresh world for a new run, or resume from the newest intact checkpoint.
    pub fn open(&self) -> Result<Opened, RunError> {
        let cfg = self.read_config()?;
        let mut ctrl = make_controller(&cfg)?;
        let mut notes = Vec::new();
        for (tick, path) in self.list_checkpoints()?.into_iter().rev() {
            match read_checkpoint(&path) {
                Ok(p) => {
                    let mut world = p.world;
                    world.config = cfg.clone();
                    ctrl.load_state(&p.controller, &world.bodies.living_minds())
                        .map_err(|e| RunError(format!("controller state: {e}")))?;
                    if self.was_running() {
                        let lost = self.read_heartbeat().unwrap_or(tick).saturating_sub(tick);
                        notes.push(format!(
                            "the last session ended without a clean shutdown; resumed from tick {tick}, \
                             and about {lost} ticks since that checkpoint were lost"
                        ));
                    }
                    return Ok(Opened {
                        world,
                        controller: ctrl,
                        observatory: p.observatory,
                        notes,
                        resumed: true,
                    });
                }
                Err(e) => notes.push(format!("skipping checkpoint {}: {e}", path.display())),
            }
        }
        let seeds = self.read_founders()?;
        let world = World::with_founders(cfg, ctrl.as_mut(), &seeds)
            .map_err(|e| RunError(e.to_string()))?;
        let observatory = tank_observe::Observatory::new(&world);
        Ok(Opened {
            world,
            controller: ctrl,
            observatory,
            notes,
            resumed: false,
        })
    }

    /// Checkpoints sorted by tick ascending.
    pub fn list_checkpoints(&self) -> Result<Vec<(u64, PathBuf)>, RunError> {
        let dir = self.checkpoints();
        let mut out = Vec::new();
        let rd = match fs::read_dir(&dir) {
            Ok(rd) => rd,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(out),
            Err(e) => return Err(io(&dir, e)),
        };
        for entry in rd.flatten() {
            let p = entry.path();
            let name = p.file_name().unwrap_or_default().to_string_lossy();
            if let Some(stem) = name.strip_suffix(".ckpt")
                && let Ok(t) = stem.parse::<u64>()
            {
                out.push((t, p));
            }
        }
        out.sort();
        Ok(out)
    }

    /// Mark the run as running; a clean shutdown removes the marker.
    pub fn mark_running(&self) {
        let _ = fs::write(self.path.join("running"), "");
    }

    pub fn mark_stopped(&self) {
        let _ = fs::remove_file(self.path.join("running"));
    }

    fn was_running(&self) -> bool {
        self.path.join("running").exists()
    }

    /// Store genomes that a new run's founders will descend from.
    pub fn write_founders(&self, genomes: &[tank_sim::Genome]) -> Result<(), RunError> {
        let p = self.path.join("founders.bin");
        let bytes = postcard::to_allocvec(genomes).expect("genomes serialise");
        fs::write(&p, bytes).map_err(|e| io(&p, e))
    }

    fn read_founders(&self) -> Result<Vec<tank_sim::Genome>, RunError> {
        let p = self.path.join("founders.bin");
        match fs::read(&p) {
            Ok(b) => {
                postcard::from_bytes(&b).map_err(|e| RunError(format!("{}: {e}", p.display())))
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(e) => Err(io(&p, e)),
        }
    }

    /// Append chronicle entries to `history/chronicle.jsonl` (for grep; checkpoints hold the truth).
    pub fn append_chronicle(&self, entries: &[tank_proto::observe::Entry]) {
        if entries.is_empty() {
            return;
        }
        let _ = fs::create_dir_all(self.history());
        let p = self.history().join("chronicle.jsonl");
        if let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).open(&p) {
            for e in entries {
                if let Ok(line) = serde_json::to_string(e) {
                    let _ = writeln!(f, "{line}");
                }
            }
        }
    }

    pub fn write_heartbeat(&self, tick: u64) {
        let _ = fs::write(self.path.join("heartbeat"), tick.to_string());
    }

    pub fn read_heartbeat(&self) -> Option<u64> {
        fs::read_to_string(self.path.join("heartbeat"))
            .ok()?
            .trim()
            .parse()
            .ok()
    }

    /// Write a checkpoint atomically (temp file + rename), then apply retention.
    pub fn write_checkpoint(
        &self,
        tick: u64,
        bytes: &[u8],
        keep_recent: usize,
        ticks_per_decade: u64,
    ) -> Result<PathBuf, RunError> {
        self.write_checkpoint_smart(tick, bytes, keep_recent, ticks_per_decade, &[])
    }

    /// Write a checkpoint atomically, then apply adaptive retention that keeps:
    /// - the newest `keep_recent` checkpoints,
    /// - checkpoints within ±1 decade of any `important_ticks` (detected regime shifts),
    /// - 1/decade for the last 100 years, 1/50 years for 100–500 years ago, and 1/250 years
    ///   for older quiet stretches.
    pub fn write_checkpoint_smart(
        &self,
        tick: u64,
        bytes: &[u8],
        keep_recent: usize,
        ticks_per_decade: u64,
        important_ticks: &[u64],
    ) -> Result<PathBuf, RunError> {
        let dir = self.checkpoints();
        fs::create_dir_all(&dir).map_err(|e| io(&dir, e))?;
        let fin = dir.join(format!("{tick:012}.ckpt"));
        let tmp = dir.join(format!("{tick:012}.ckpt.tmp"));
        {
            let mut f = fs::File::create(&tmp).map_err(|e| io(&tmp, e))?;
            f.write_all(bytes).map_err(|e| io(&tmp, e))?;
            f.sync_all().map_err(|e| io(&tmp, e))?;
        }
        fs::rename(&tmp, &fin).map_err(|e| io(&fin, e))?;
        self.retain_smart(keep_recent, ticks_per_decade, important_ticks)?;
        Ok(fin)
    }

    /// Keep the newest `keep_recent` checkpoints plus the first one of each decade.
    pub fn retain(&self, keep_recent: usize, ticks_per_decade: u64) -> Result<(), RunError> {
        self.retain_smart(keep_recent, ticks_per_decade, &[])
    }

    /// Adaptive checkpoint retention: preserves recent checkpoints and shift-adjacent
    /// checkpoints at decade resolution, while thinning old quiet stretches to 50y / 250y.
    pub fn retain_smart(
        &self,
        keep_recent: usize,
        ticks_per_decade: u64,
        important_ticks: &[u64],
    ) -> Result<(), RunError> {
        let all = self.list_checkpoints()?;
        let n = all.len();
        if n == 0 {
            return Ok(());
        }
        let latest = all[n - 1].0;
        let dec = ticks_per_decade.max(1);
        let mut seen_decades = std::collections::BTreeSet::new();
        let mut seen_50y = std::collections::BTreeSet::new();
        let mut seen_250y = std::collections::BTreeSet::new();
        for (k, (tick, path)) in all.iter().enumerate() {
            let recent = k + keep_recent >= n;
            let near_shift = important_ticks.iter().any(|&imp| tick.abs_diff(imp) <= dec);
            let age = latest.saturating_sub(*tick);
            let keep_stride = if near_shift || age <= dec.saturating_mul(10) {
                seen_decades.insert(tick / dec)
            } else if age <= dec.saturating_mul(50) {
                seen_50y.insert(tick / dec.saturating_mul(5))
            } else {
                seen_250y.insert(tick / dec.saturating_mul(25))
            };
            if !recent && !keep_stride {
                let _ = fs::remove_file(path);
            }
        }
        Ok(())
    }

    /// Create a fork of `parent` from its checkpoint at or before `at` (or the newest).
    pub fn fork(
        &self,
        parent: &RunDir,
        at: Option<u64>,
        overrides: Option<&str>,
    ) -> Result<u64, RunError> {
        if self.exists() {
            return Err(RunError(format!("{} already exists", self.path.display())));
        }
        let cps = parent.list_checkpoints()?;
        let pick = cps
            .iter()
            .rev()
            .find(|(t, _)| at.is_none_or(|a| *t <= a))
            .ok_or_else(|| RunError("no checkpoint at or before that tick".into()))?;
        let payload = read_checkpoint(&pick.1)?;
        let mut cfg = parent.read_config()?;
        if let Some(ov) = overrides {
            cfg = merge_config(&cfg, ov)?;
        }
        self.create(&cfg)?;
        let bytes = encode_checkpoint(
            pick.0,
            &payload.world,
            &payload.controller,
            &payload.observatory,
        );
        self.write_checkpoint(pick.0, &bytes, 5, u64::MAX)?;
        let origin = Origin {
            parent: parent.path.display().to_string(),
            tick: pick.0,
            overrides: overrides.map(str::to_owned),
        };
        let p = self.path.join("origin.toml");
        fs::write(&p, toml::to_string(&origin).expect("origin serialises"))
            .map_err(|e| io(&p, e))?;
        Ok(pick.0)
    }
}

/// Apply a TOML snippet of overrides on top of a configuration.
pub fn merge_config(base: &Config, overrides: &str) -> Result<Config, RunError> {
    let mut v: toml::Table = toml::from_str(&base.to_toml()).expect("config is toml");
    let ov: toml::Table =
        toml::from_str(overrides).map_err(|e| RunError(format!("overrides: {e}")))?;
    fn merge(a: &mut toml::Table, b: toml::Table) {
        for (k, bv) in b {
            match (a.get_mut(&k), bv) {
                (Some(toml::Value::Table(at)), toml::Value::Table(bt)) => merge(at, bt),
                (_, bv) => {
                    a.insert(k, bv);
                }
            }
        }
    }
    merge(&mut v, ov);
    Config::from_toml(&toml::to_string(&v).expect("table is toml"))
        .map_err(|e| RunError(format!("overrides: {e}")))
}

pub fn make_controller(cfg: &Config) -> Result<Box<dyn Controller>, RunError> {
    tank_brain::controller_by_name(&cfg.engine.controller, cfg)
        .ok_or_else(|| RunError(format!("unknown controller {:?}", cfg.engine.controller)))
}

/// Serialise world + controller state into checkpoint file bytes.
pub fn encode_checkpoint(
    tick: u64,
    world: &World,
    controller: &[u8],
    observatory: &tank_observe::Observatory,
) -> Vec<u8> {
    #[derive(Serialize)]
    struct PayloadRef<'a> {
        world: &'a World,
        controller: &'a [u8],
        observatory: &'a tank_observe::Observatory,
    }
    let raw = postcard::to_allocvec(&PayloadRef {
        world,
        controller,
        observatory,
    })
    .expect("world serialises");
    let body = zstd::encode_all(&raw[..], 3).expect("zstd in memory");
    let crc = crc32fast::hash(&body);
    let mut out = Vec::with_capacity(HEADER + body.len());
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&FORMAT.to_le_bytes());
    out.extend_from_slice(&tick.to_le_bytes());
    out.extend_from_slice(&crc.to_le_bytes());
    out.extend_from_slice(&(body.len() as u64).to_le_bytes());
    out.extend_from_slice(&body);
    out
}

pub fn read_checkpoint(path: &Path) -> Result<Payload, RunError> {
    let bytes = fs::read(path).map_err(|e| io(path, e))?;
    decode_checkpoint(&bytes)
}

pub fn decode_checkpoint(bytes: &[u8]) -> Result<Payload, RunError> {
    if bytes.len() < HEADER || &bytes[0..4] != MAGIC {
        return Err(RunError("not a checkpoint (bad magic or too short)".into()));
    }
    let format = u32::from_le_bytes(bytes[4..8].try_into().unwrap());
    if format != FORMAT {
        return Err(RunError(format!("unsupported checkpoint format {format}")));
    }
    let crc = u32::from_le_bytes(bytes[16..20].try_into().unwrap());
    let len = u64::from_le_bytes(bytes[20..28].try_into().unwrap()) as usize;
    let body = &bytes[HEADER..];
    if body.len() != len {
        return Err(RunError(format!(
            "truncated: expected {len} bytes, found {}",
            body.len()
        )));
    }
    if crc32fast::hash(body) != crc {
        return Err(RunError("checksum mismatch".into()));
    }
    let raw = zstd::decode_all(body).map_err(|e| RunError(format!("zstd: {e}")))?;
    postcard::from_bytes(&raw).map_err(|e| RunError(format!("decode: {e}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retain_smart_thins_quiet_eras_and_keeps_shift_checkpoints() {
        let tmp = std::env::temp_dir().join(format!("lw-retain-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let rd = RunDir::new(&tmp);
        let dec = 1000u64;
        // Write 100 decades of checkpoints (0..100_000), with a shift at tick 33_000.
        for d in 0..=100u64 {
            let tick = d * dec;
            rd.write_checkpoint_smart(tick, b"dummy", 5, dec, &[33_000])
                .unwrap();
        }
        let kept: Vec<u64> = rd
            .list_checkpoints()
            .unwrap()
            .into_iter()
            .map(|(t, _)| t)
            .collect();
        let _ = fs::remove_dir_all(&tmp);
        // Should be dramatically fewer than 101 checkpoints!
        assert!(
            kept.len() < 35,
            "expected thinned checkpoints, got {}",
            kept.len()
        );
        // Must keep the shift-adjacent checkpoint at 33_000 and the latest 5.
        assert!(
            kept.contains(&33_000),
            "shift checkpoint 33_000 must be kept"
        );
        for d in 96..=100u64 {
            assert!(
                kept.contains(&(d * dec)),
                "recent checkpoint {} must be kept",
                d * dec
            );
        }
    }
}
