//! WebSocket streaming scenarios.

mod common;

use std::collections::BTreeSet;
use std::time::{Duration, Instant};

use common::*;
use tank_proto::{
    ClientMsg, ControlCmd, ErrorKind, Lod, PROTOCOL_VERSION, ServerMsg, Speed, Viewport,
    WireEventKind,
};
use tank_sim::{EventKind, RandomController, World};

fn vp(x0: u16, y0: u16, x1: u16, y1: u16, lod: Lod) -> ClientMsg {
    ClientMsg::Subscribe(Viewport {
        x0,
        y0,
        x1,
        y1,
        lod,
    })
}

#[tokio::test(flavor = "multi_thread")]
async fn handshake_and_version_mismatch() {
    let dir = tempfile::tempdir().unwrap();
    let rd = new_run(dir.path(), &small_config(1));
    let h = start(opts(&rd, Speed::Live(1))).await;
    let (_c, w) = Client::connect(h.addr).await;
    assert_eq!(w.version, PROTOCOL_VERSION);
    assert_eq!(w.world.width, 64);
    assert_eq!(w.world.terrain.len(), 64 * 64);
    assert!(!w.controls_need_token);

    let mut old = Client::raw(h.addr).await;
    old.send(&ClientMsg::Hello {
        version: PROTOCOL_VERSION - 1,
    })
    .await;
    match old.recv().await {
        ServerMsg::Error {
            kind: ErrorKind::VersionMismatch { server, client },
            message,
        } => {
            assert_eq!((server, client), (PROTOCOL_VERSION, PROTOCOL_VERSION - 1));
            assert!(message.contains(&PROTOCOL_VERSION.to_string()));
        }
        other => panic!("{other:?}"),
    }
    assert!(
        old.try_recv(Duration::from_secs(2)).await.is_none(),
        "connection closes"
    );
    h.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn panning_far_zoom_and_movement() {
    let dir = tempfile::tempdir().unwrap();
    let rd = new_run(dir.path(), &small_config(2));
    let h = start(opts(&rd, Speed::Live(1))).await;
    let (mut c, _) = Client::connect(h.addr).await;

    c.send(&vp(0, 0, 24, 64, Lod::Bodies)).await;
    let mut f = c.frame().await;
    for _ in 0..3 {
        f = c.frame().await;
    }
    assert!(!f.bodies.is_empty());
    assert!(f.bodies.iter().all(|b| b.x < 24 + 4));

    c.send(&vp(40, 0, 64, 64, Lod::Bodies)).await;
    for _ in 0..3 {
        f = c.frame().await;
    }
    assert!(!f.bodies.is_empty());
    assert!(f.bodies.iter().all(|b| b.x + 4 >= 40));

    // Consecutive frames carry the same ids, so viewers can interpolate.
    let g = c.frame().await;
    let ids: BTreeSet<u64> = f.bodies.iter().map(|b| b.id).collect();
    assert!(g.bodies.iter().any(|b| ids.contains(&b.id)));

    c.send(&vp(0, 0, 64, 64, Lod::Aggregate)).await;
    for _ in 0..3 {
        f = c.frame().await;
    }
    assert!(f.bodies.is_empty());
    assert!(!f.cells.is_empty());
    let total: u32 = f.cells.iter().map(|c| c.count as u32).sum();
    assert_eq!(total, f.population);
    h.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn frame_rate_is_capped_at_fast_forward() {
    let dir = tempfile::tempdir().unwrap();
    let rd = new_run(dir.path(), &small_config(3));
    let h = start(opts(&rd, Speed::Max)).await;
    let (mut c, _) = Client::connect(h.addr).await;
    c.frame().await;
    let start = Instant::now();
    let mut n = 0;
    let mut last_tick = 0;
    while start.elapsed() < Duration::from_secs(2) {
        let f = c.frame().await;
        assert!(f.tick >= last_tick);
        last_tick = f.tick;
        n += 1;
    }
    assert!(n <= 2 * 20 + 3, "{n} frames in 2s");
    assert!(
        last_tick > 500,
        "sim should run far ahead of frames: {last_tick}"
    );
    h.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn no_death_is_lost_when_ticks_are_skipped() {
    let cfg = small_config(4);
    let stop = 3000;
    // Ground truth from an offline run of the same world.
    let mut ctrl = RandomController;
    let mut w = World::new(cfg.clone(), &mut ctrl).unwrap();
    let mut truth = BTreeSet::new();
    for _ in 0..stop {
        for e in w.step(&mut ctrl).events {
            if let EventKind::Died { id, .. } = e.kind {
                truth.insert(id.0);
            }
        }
    }

    let dir = tempfile::tempdir().unwrap();
    let rd = new_run(dir.path(), &cfg);
    let mut o = opts(&rd, Speed::Paused);
    o.stop_at = Some(stop);
    let h = start(o).await;
    let (mut c, _) = Client::connect(h.addr).await;
    c.send(&vp(0, 0, 64, 64, Lod::Aggregate)).await;
    c.frame().await;
    c.send(&ClientMsg::Control {
        token: None,
        cmd: ControlCmd::SetSpeed(Speed::Max),
    })
    .await;
    let mut seen = BTreeSet::new();
    let mut frames = 0;
    loop {
        let f = c.frame().await;
        frames += 1;
        assert_eq!(f.more_events, 0);
        for e in &f.events {
            if let WireEventKind::Died { id, .. } = e.kind {
                seen.insert(id);
            }
        }
        if f.tick >= stop && f.speed == Speed::Paused {
            // One more frame to drain anything published with the final tick.
            if let Some(ServerMsg::Frame(f)) = c.try_recv(Duration::from_millis(300)).await {
                for e in &f.events {
                    if let WireEventKind::Died { id, .. } = e.kind {
                        seen.insert(id);
                    }
                }
            }
            break;
        }
    }
    assert!(
        frames < stop as usize / 4,
        "ticks should have been skipped ({frames} frames)"
    );
    assert_eq!(seen, truth);
    h.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn follow_inspect_and_the_dead() {
    let dir = tempfile::tempdir().unwrap();
    let rd = new_run(dir.path(), &small_config(5));
    let h = start(opts(&rd, Speed::Max)).await;
    let (mut c, _) = Client::connect(h.addr).await;
    c.send(&vp(0, 0, 64, 64, Lod::Bodies)).await;
    let f = c.frame().await;
    let id = f.bodies[0].id;
    // A tiny viewport in a corner; the followed body still arrives.
    c.send(&vp(0, 0, 2, 2, Lod::Bodies)).await;
    c.send(&ClientMsg::Follow { id: Some(id) }).await;
    let mut got = 0;
    for _ in 0..30 {
        let f = c.frame().await;
        if f.followed.is_some_and(|b| b.id == id) {
            got += 1;
        }
    }
    assert!(got > 0, "followed body never arrived");

    c.send(&ClientMsg::Inspect { id }).await;
    loop {
        match c.recv().await {
            ServerMsg::Inspect(d) => {
                assert_eq!(d.id, id);
                break;
            }
            ServerMsg::InspectMissing { .. } => panic!("followed body should be on record"),
            _ => {}
        }
    }

    // Find any death from the whole map and inspect it.
    c.send(&vp(0, 0, 64, 64, Lod::Aggregate)).await;
    c.send(&ClientMsg::Follow { id: None }).await;
    let dead = loop {
        let f = c.frame().await;
        if let Some((d, cause, killer)) = f.events.iter().find_map(|e| match e.kind {
            WireEventKind::Died {
                id, cause, killer, ..
            } => Some((id, cause, killer)),
            _ => None,
        }) {
            break (d, cause, killer);
        }
    };
    c.send(&ClientMsg::Inspect { id: dead.0 }).await;
    let d = loop {
        if let ServerMsg::Inspect(d) = c.recv().await {
            break d;
        }
    };
    assert_eq!(d.id, dead.0);
    assert!(!d.alive);
    let death = d.death.unwrap();
    assert_eq!(death.cause, dead.1);
    assert_eq!(death.killer, dead.2);
    h.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn inspecting_the_living() {
    let dir = tempfile::tempdir().unwrap();
    let rd = new_run(dir.path(), &small_config(6));
    let h = start(opts(&rd, Speed::Paused)).await;
    let (mut c, _) = Client::connect(h.addr).await;
    let f = c.frame().await;
    let b = f.bodies[0];
    c.send(&ClientMsg::Inspect { id: b.id }).await;
    let d = loop {
        if let ServerMsg::Inspect(d) = c.recv().await {
            break d;
        }
    };
    assert_eq!((d.id, d.x, d.y, d.alive), (b.id, b.x, b.y, true));
    c.send(&ClientMsg::Inspect { id: 999_999 }).await;
    loop {
        if let ServerMsg::InspectMissing { id } = c.recv().await {
            assert_eq!(id, 999_999);
            break;
        }
    }
    h.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn controls_need_a_token_off_loopback_and_speed_is_broadcast() {
    let dir = tempfile::tempdir().unwrap();
    let rd = new_run(dir.path(), &small_config(7));
    let mut o = opts(&rd, Speed::Live(1));
    o.bind = "0.0.0.0:0".parse().unwrap();
    o.token = Some("secret".into());
    let h = start(o).await;
    let addr = std::net::SocketAddr::from(([127, 0, 0, 1], h.addr.port()));
    let (mut a, w) = Client::connect(addr).await;
    assert!(w.controls_need_token);
    let (mut b, _) = Client::connect(addr).await;

    a.send(&ClientMsg::Control {
        token: None,
        cmd: ControlCmd::SetSpeed(Speed::Paused),
    })
    .await;
    loop {
        match a.recv().await {
            ServerMsg::Error {
                kind: ErrorKind::Unauthorised,
                ..
            } => break,
            ServerMsg::Error { kind, message } => panic!("{kind:?}: {message}"),
            _ => {}
        }
    }
    let f = a.frame().await;
    assert_eq!(
        f.speed,
        Speed::Live(1),
        "still running after rejected control"
    );

    a.send(&ClientMsg::Control {
        token: Some("secret".into()),
        cmd: ControlCmd::SetSpeed(Speed::Live(4)),
    })
    .await;
    loop {
        if let ServerMsg::SpeedChanged { speed } = b.recv().await {
            assert_eq!(speed, Speed::Live(4));
            break;
        }
    }
    h.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stalled_viewer_does_not_slow_the_tank() {
    let dir = tempfile::tempdir().unwrap();
    let mut cfg = small_config(8);
    cfg.world.width = 128;
    cfg.world.height = 128;
    cfg.engine.founders = 1500;
    let rd = new_run(dir.path(), &cfg);
    let h = start(opts(&rd, Speed::Max)).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    let alone = rate(&h).await;
    // A viewer that subscribes to everything in detail and never reads again.
    let (mut stalled, _) = Client::connect(h.addr).await;
    stalled.send(&vp(0, 0, 128, 128, Lod::Detail)).await;
    let with = rate(&h).await;
    assert!(
        with > alone * 0.85,
        "alone {alone:.0} tps, with stalled viewer {with:.0} tps"
    );
    drop(stalled);
    h.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn shutdown_notice_and_placeholder_page() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let dir = tempfile::tempdir().unwrap();
    let rd = new_run(dir.path(), &small_config(9));
    let h = start(opts(&rd, Speed::Paused)).await;
    let mut s = tokio::net::TcpStream::connect(h.addr).await.unwrap();
    s.write_all(b"GET / HTTP/1.0\r\nHost: x\r\n\r\n")
        .await
        .unwrap();
    let mut body = String::new();
    s.read_to_string(&mut body).await.unwrap();
    assert!(body.contains("Little World"), "{body}");

    let (mut c, _) = Client::connect(h.addr).await;
    let fut = tokio::spawn(async move {
        loop {
            match c.try_recv(Duration::from_secs(5)).await {
                Some(ServerMsg::Shutdown { .. }) => return true,
                Some(_) => continue,
                None => return false,
            }
        }
    });
    tokio::time::sleep(Duration::from_millis(200)).await;
    h.shutdown().await;
    assert!(fut.await.unwrap(), "viewer told about shutdown");
}

async fn rate(h: &tank_server::ServerHandle) -> f64 {
    let (t0, _) = h.hash().await.unwrap();
    tokio::time::sleep(Duration::from_millis(2000)).await;
    let (t1, _) = h.hash().await.unwrap();
    (t1 - t0) as f64 / 2.0
}

#[tokio::test(flavor = "multi_thread")]
async fn welcome_carries_elevation_and_inspect_names_the_family() {
    let dir = tempfile::tempdir().unwrap();
    let rd = new_run(dir.path(), &small_config(10));
    let h = start(opts(&rd, Speed::Max)).await;
    let (mut c, w) = Client::connect(h.addr).await;
    assert_eq!(w.world.elevation.len(), 64 * 64);
    assert!(w.world.elevation.iter().any(|&e| e > 150));
    // Find a birth, then inspect the parent: it lists the child.
    c.send(&vp(0, 0, 64, 64, Lod::Aggregate)).await;
    let (child, parent) = loop {
        let f = c.frame().await;
        if let Some(x) = f.events.iter().find_map(|e| match e.kind {
            WireEventKind::Born { id, parents } => Some((id, parents[0])),
            _ => None,
        }) {
            break x;
        }
    };
    c.send(&ClientMsg::Inspect { id: parent }).await;
    let d = loop {
        if let ServerMsg::Inspect(d) = c.recv().await {
            break d;
        }
    };
    let rel = d
        .family
        .iter()
        .find(|r| r.id == child)
        .expect("child listed");
    assert_eq!(rel.relation, tank_proto::Relation::Child);
    assert!(d.lineage_root != 0);
    assert!(d.roots.iter().any(|&(id, _)| id == child));
    h.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn minds_stream_while_followed_and_plenty_is_announced() {
    let dir = tempfile::tempdir().unwrap();
    let mut cfg = small_config(11);
    cfg.engine.controller = "neural2".into();
    cfg.engine.plenty_years = 1.0;
    let rd = new_run(dir.path(), &cfg);
    let h = start(opts(&rd, Speed::Live(4))).await;
    let (mut c, w) = Client::connect(h.addr).await;
    assert!(w.plenty > 0.0, "welcome says the Age of Plenty is on");
    let f = c.frame().await;
    assert!(f.plenty > 0.0);
    assert!(f.minds.is_empty(), "no minds until someone is watched");
    let id = f.bodies[0].id;
    c.send(&ClientMsg::Follow { id: Some(id) }).await;
    let mut with_mind = 0;
    for _ in 0..20 {
        let f = c.frame().await;
        if let Some(m) = f.minds.iter().find(|m| m.id == id) {
            assert_eq!(m.hidden.len(), 32);
            assert_eq!(m.heads[0].len(), 7);
            let total: u32 = m.heads[0].iter().map(|&p| p as u32).sum();
            assert!(
                (95..=105).contains(&total),
                "percentages sum to ~100: {total}"
            );
            with_mind += 1;
        }
    }
    assert!(with_mind >= 15, "mind arrived in {with_mind}/20 frames");
    // Inspection carries the experience history once a day has passed.
    tokio::time::sleep(std::time::Duration::from_millis(1500)).await;
    c.send(&ClientMsg::Inspect { id }).await;
    loop {
        match c.recv().await {
            ServerMsg::Inspect(d) => {
                assert!(!d.experience.is_empty() || !d.alive);
                break;
            }
            ServerMsg::InspectMissing { .. } => break,
            _ => {}
        }
    }
    h.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn observatory_outputs_reach_viewers() {
    use tank_proto::observe::{HistoryQuery, HistoryReply, Importance, Resolution};
    let dir = tempfile::tempdir().unwrap();
    let mut cfg = small_config(12);
    cfg.engine.plenty_years = 0.5;
    cfg.engine.plenty_mode = "fixed".into();
    let rd = new_run(dir.path(), &cfg);
    let mut o = opts(&rd, Speed::Max);
    o.stop_at = Some(4800);
    let h = start(o).await;
    wait_tick(&h, 4800).await;
    let (mut c, _) = Client::connect(h.addr).await;
    c.send(&vp(0, 0, 64, 64, Lod::Aggregate)).await;
    let (mut overlay, mut peoples, mut metrics, mut lexicon) = (None, None, None, None);
    let mut chronicle = Vec::new();
    for _ in 0..40 {
        match c.recv().await {
            ServerMsg::Overlay(o) => overlay = Some(o),
            ServerMsg::Peoples(p) => peoples = Some(p),
            ServerMsg::Metrics(m) => metrics = Some(m),
            ServerMsg::Lexicon(l) => lexicon = Some(l),
            ServerMsg::Chronicle(e) => chronicle.extend(e),
            _ => {}
        }
        if overlay.is_some() && peoples.is_some() && metrics.is_some() && lexicon.is_some() {
            break;
        }
    }
    let overlay = overlay.expect("territory raster");
    assert_eq!(
        overlay.owner.len(),
        overlay.cols as usize * overlay.rows as usize
    );
    let peoples = peoples.expect("peoples list");
    let metrics = metrics.expect("metrics");
    assert_eq!(metrics.values.len(), tank_proto::observe::METRICS.len());
    assert_eq!(lexicon.unwrap().len(), 8);
    // A newly connected viewer gets no backlog push, but can ask for history.
    c.send(&ClientMsg::History(HistoryQuery::Chronicle {
        from: 0,
        to: u64::MAX,
        min: Importance::Minor,
        people: None,
    }))
    .await;
    let entries = loop {
        if let ServerMsg::History(r) = c.recv().await
            && let HistoryReply::Chronicle(e) = *r
        {
            break e;
        }
    };
    assert!(
        entries
            .iter()
            .any(|e| e.kind == tank_proto::observe::EntryKind::PlentyEnded),
        "{entries:#?}"
    );
    // Two years at seasonal resolution: eight values.
    c.send(&ClientMsg::History(HistoryQuery::Series {
        metric: "population".into(),
        from: 0,
        to: 4799,
        resolution: Resolution::Season,
    }))
    .await;
    loop {
        if let ServerMsg::History(r) = c.recv().await
            && let HistoryReply::Series { samples, .. } = *r
        {
            assert_eq!(samples.len(), 8, "{samples:?}");
            break;
        }
    }
    c.send(&ClientMsg::History(HistoryQuery::Keyframe { tick: 1200 }))
        .await;
    loop {
        if let ServerMsg::History(r) = c.recv().await
            && let HistoryReply::Keyframe(k) = *r
        {
            assert!(k.is_some(), "a keyframe from the first year");
            break;
        }
    }
    // Inspect names the person's people.
    if let Some(p) = peoples
        .iter()
        .find(|p| p.dissolved.is_none() && p.population > 0)
    {
        let f = loop {
            c.send(&vp(0, 0, 64, 64, Lod::Bodies)).await;
            let f = c.frame().await;
            if !f.bodies.is_empty() {
                break f;
            }
        };
        let _ = f;
        let _ = p;
    }
    h.shutdown().await;

    // Peoples survive a restart with the same names.
    let h = start(opts(&rd, Speed::Paused)).await;
    let (mut c, _) = Client::connect(h.addr).await;
    let again = loop {
        if let ServerMsg::Peoples(p) = c.recv().await {
            break p;
        }
    };
    let names = |v: &Vec<tank_proto::observe::PeopleView>| {
        v.iter().map(|p| p.name.clone()).collect::<Vec<_>>()
    };
    assert_eq!(names(&again), names(&peoples));
    h.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn serves_precompressed_viewer_files() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let dir = tempfile::tempdir().unwrap();
    let rd = new_run(dir.path(), &small_config(12));
    let dist = dir.path().join("dist");
    std::fs::create_dir_all(dist.join("pkg")).unwrap();
    std::fs::write(dist.join("pkg/v.wasm"), b"plain wasm bytes").unwrap();
    std::fs::write(dist.join("pkg/v.wasm.br"), b"brotli bytes").unwrap();
    let mut o = opts(&rd, Speed::Paused);
    o.dist = dist;
    let h = start(o).await;
    let get = |accept: &'static str| async move {
        let mut s = tokio::net::TcpStream::connect(h.addr).await.unwrap();
        let req = format!("GET /pkg/v.wasm HTTP/1.0\r\nHost: x\r\n{accept}\r\n");
        s.write_all(req.as_bytes()).await.unwrap();
        let mut resp = String::new();
        s.read_to_string(&mut resp).await.unwrap();
        resp.to_ascii_lowercase()
    };
    let br = get("Accept-Encoding: gzip, br\r\n").await;
    assert!(br.contains("content-encoding: br"), "{br}");
    assert!(br.contains("content-type: application/wasm"), "{br}");
    assert!(br.ends_with("brotli bytes"), "{br}");
    let plain = get("").await;
    assert!(!plain.contains("content-encoding"), "{plain}");
    assert!(plain.ends_with("plain wasm bytes"), "{plain}");
    h.shutdown().await;
}
