//! Run directory, checkpoint and resume scenarios.

mod common;

use std::time::Duration;

use common::*;
use tank_proto::{ClientMsg, ControlCmd, Speed};
use tank_server::run::{self, RunDir};

#[tokio::test(flavor = "multi_thread")]
async fn new_run_and_resume_after_restart() {
    let dir = tempfile::tempdir().unwrap();
    let rd = new_run(dir.path(), &small_config(3));
    let mut o = opts(&rd, Speed::Max);
    o.stop_at = Some(3000);
    let h = start(o).await;
    assert!(h.resumed_at.is_none());
    let (t, hash) = wait_tick(&h, 3000).await;
    assert_eq!(t, 3000);
    assert_eq!(h.shutdown().await, Some(3000));

    let h = start(opts(&rd, Speed::Paused)).await;
    assert_eq!(h.resumed_at, Some(3000));
    assert_eq!(h.hash().await, Some((3000, hash)));
    h.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn deterministic_continuation() {
    let cfg = small_config(5);
    let a_dir = tempfile::tempdir().unwrap();
    let a = new_run(a_dir.path(), &cfg);
    let mut o = opts(&a, Speed::Max);
    o.stop_at = Some(20_000);
    let h = start(o).await;
    let (_, hash_a) = wait_tick(&h, 20_000).await;
    h.shutdown().await;

    let b_dir = tempfile::tempdir().unwrap();
    let b = new_run(b_dir.path(), &cfg);
    let mut o = opts(&b, Speed::Max);
    o.stop_at = Some(10_000);
    let h = start(o).await;
    wait_tick(&h, 10_000).await;
    h.shutdown().await;
    let mut o = opts(&b, Speed::Max);
    o.stop_at = Some(20_000);
    let h = start(o).await;
    assert_eq!(h.resumed_at, Some(10_000));
    let (_, hash_b) = wait_tick(&h, 20_000).await;
    h.shutdown().await;
    assert_eq!(hash_a, hash_b);
}

#[tokio::test(flavor = "multi_thread")]
async fn crash_recovery_reports_lost_ticks() {
    let dir = tempfile::tempdir().unwrap();
    let rd = new_run(dir.path(), &small_config(7));
    let mut o = opts(&rd, Speed::Max);
    o.checkpoint_every = Some(500);
    let h = start(o).await;
    wait_tick(&h, 1700).await;
    tokio::time::sleep(Duration::from_millis(1200)).await; // let a heartbeat land
    h.abort();
    tokio::time::sleep(Duration::from_millis(300)).await;

    let h = start(opts(&rd, Speed::Paused)).await;
    let at = h.resumed_at.expect("resumed");
    assert!(at >= 1500 && at % 500 == 0, "resumed at {at}");
    assert!(
        h.notes.iter().any(|n| n.contains("lost")),
        "notes: {:?}",
        h.notes
    );
    h.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn corrupt_checkpoint_is_skipped() {
    let dir = tempfile::tempdir().unwrap();
    let rd = new_run(dir.path(), &small_config(9));
    let mut o = opts(&rd, Speed::Max);
    o.checkpoint_every = Some(400);
    o.stop_at = Some(1200);
    let h = start(o).await;
    wait_tick(&h, 1200).await;
    h.shutdown().await;
    let cps = rd.list_checkpoints().unwrap();
    let (newest, path) = cps.last().unwrap().clone();
    let bytes = std::fs::read(&path).unwrap();
    std::fs::write(&path, &bytes[..bytes.len() / 2]).unwrap();

    let h = start(opts(&rd, Speed::Paused)).await;
    let at = h.resumed_at.unwrap();
    assert!(at < newest, "resumed at {at}, newest {newest}");
    assert!(
        h.notes.iter().any(|n| n.contains("skipping")),
        "{:?}",
        h.notes
    );
    h.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn fork_with_overrides_records_origin() {
    let dir = tempfile::tempdir().unwrap();
    let rd = new_run(dir.path(), &small_config(11));
    let mut o = opts(&rd, Speed::Max);
    o.checkpoint_every = Some(600);
    o.stop_at = Some(2400);
    let h = start(o).await;
    wait_tick(&h, 2400).await;
    h.shutdown().await;

    let child = RunDir::new(dir.path().join("harsh"));
    let tick = child
        .fork(
            &rd,
            Some(1900),
            Some("[world]\nseason_growth = [1.0, 1.3, 0.55, 0.01]\n"),
        )
        .unwrap();
    assert_eq!(tick, 1800);
    let origin = child.origin().unwrap();
    assert_eq!(origin.tick, 1800);
    assert!(origin.parent.ends_with("run"));
    assert_eq!(child.read_config().unwrap().world.season_growth[3], 0.01);
    let h = start(opts(&child, Speed::Paused)).await;
    assert_eq!(h.resumed_at, Some(1800));
    h.shutdown().await;
}

#[test]
fn retention_keeps_recent_and_one_per_decade() {
    let dir = tempfile::tempdir().unwrap();
    let rd = RunDir::new(dir.path());
    for t in (0..30).map(|k| k * 100) {
        rd.write_checkpoint(t, b"x", 3, 1000).unwrap();
    }
    let kept: Vec<u64> = rd
        .list_checkpoints()
        .unwrap()
        .into_iter()
        .map(|c| c.0)
        .collect();
    assert_eq!(kept, vec![0, 1000, 2000, 2700, 2800, 2900]);
}

#[test]
fn bad_files_are_rejected() {
    assert!(run::decode_checkpoint(b"nope").is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn pause_and_step() {
    let dir = tempfile::tempdir().unwrap();
    let rd = new_run(dir.path(), &small_config(13));
    let h = start(opts(&rd, Speed::Paused)).await;
    let (mut c, _) = Client::connect(h.addr).await;
    let t0 = c.frame().await.tick;
    c.send(&ClientMsg::Control {
        token: None,
        cmd: ControlCmd::Step,
    })
    .await;
    let mut f = c.frame().await;
    while f.tick == t0 {
        f = c.frame().await;
    }
    assert_eq!(f.tick, t0 + 1);
    assert_eq!(f.speed, Speed::Paused);
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(h.hash().await.unwrap().0, t0 + 1);
    h.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn fast_forward_reports_real_speed() {
    let dir = tempfile::tempdir().unwrap();
    let rd = new_run(dir.path(), &small_config(15));
    let h = start(opts(&rd, Speed::Max)).await;
    let (mut c, _) = Client::connect(h.addr).await;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
    let mut tps = 0.0;
    while tokio::time::Instant::now() < deadline && tps == 0.0 {
        tps = c.frame().await.tps;
    }
    assert!(tps > 100.0, "tps {tps}");
    h.shutdown().await;
}

#[test]
fn ctrl_c_checkpoints_and_config_mismatch_is_refused() {
    use std::process::{Command, Stdio};
    let dir = tempfile::tempdir().unwrap();
    let run = dir.path().join("first");
    let cfg_path = dir.path().join("tank.toml");
    std::fs::write(&cfg_path, small_config(1).to_toml()).unwrap();
    let bin = env!("CARGO_BIN_EXE_tank");
    let child = Command::new(bin)
        .args(["serve", "--speed", "max", "--bind", "127.0.0.1:0", "--run"])
        .arg(&run)
        .arg("--config")
        .arg(&cfg_path)
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    std::thread::sleep(Duration::from_millis(2500));
    Command::new("kill")
        .args(["-INT", &child.id().to_string()])
        .status()
        .unwrap();
    let out = child.wait_with_output().unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{err}");
    let line = err
        .lines()
        .find(|l| l.starts_with("checkpointed at tick"))
        .unwrap_or_else(|| panic!("no checkpoint line in {err}"));
    let tick: u64 = line.rsplit(' ').next().unwrap().parse().unwrap();
    assert!(tick > 0);
    let rd = RunDir::new(&run);
    assert_eq!(rd.list_checkpoints().unwrap().last().unwrap().0, tick);

    // A different config for an existing run is refused, pointing at fork.
    let other = dir.path().join("other.toml");
    std::fs::write(&other, small_config(2).to_toml()).unwrap();
    let out = Command::new(bin)
        .args(["serve", "--bind", "127.0.0.1:0", "--run"])
        .arg(&run)
        .arg("--config")
        .arg(&other)
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("tank fork"));
}
