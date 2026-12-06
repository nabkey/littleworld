//! The wasm shell's own tests (native): the bundled config loads and every call answers.

use super::*;
use tank_probe::lab::scenes;

/// A genome pack (see `decode_pack`) of the random genomes for `seeds`.
fn pack_of(seeds: &[u32]) -> Vec<u8> {
    let mut out = (seeds.len() as u32).to_le_bytes().to_vec();
    for &s in seeds {
        let file = random_genome(s);
        out.extend((file.len() as u32).to_le_bytes());
        out.extend(file);
    }
    out
}

#[test]
fn the_bundled_config_loads_and_every_call_answers() {
    let cfg = base_config();
    decode(&cfg, &random_genome(1), 1).unwrap();
    assert!(decode(&cfg, b"LWGN\x01\0\0\0junk", 1).is_err());
    let mut s = LabSession::new(&[], 3).unwrap();
    for (id, _) in scenes::SCENES {
        for token in [0, 2] {
            assert!(s.load_scene(id, token), "{id}");
            s.step(5);
            assert!(s.view().contains("\"subject\":{"));
            assert_eq!(s.stats().len(), 48);
            assert_eq!(s.hidden().len(), 32);
            assert_eq!(s.face_memory().len(), 16);
            assert_eq!(s.what_if(&s.seen()).len(), 23);
            assert!(s.explain().contains("\"dir_scores\""));
        }
    }
    assert_eq!(s.apply("voice", 3, 3, 2, "kin", 1.0), "");
    assert_eq!(s.apply("shout", 4, 4, 5, "kin", 1.0), "");
    assert_eq!(s.apply("helper", 5, 5, 0, "neighbour", 1.0), "");
    assert_ne!(s.apply("nope", 3, 3, 2, "kin", 1.0), "");
    let r = s.probe("far:2", 1, 1).unwrap();
    assert!(r.contains("distance to caller"));
    assert_eq!(decode(&cfg, &s.genome_bytes(), 0).unwrap().mind.len(), 6581);
}

#[test]
fn a_pack_holds_its_genomes() {
    let cfg = base_config();
    let g = decode_pack(&cfg, &pack_of(&[1, 2, 3])).unwrap();
    assert_eq!(g.len(), 3);
    assert_eq!(g[1].mind, genome_genes(&[], 2).unwrap());
    assert!(decode_pack(&cfg, &[]).unwrap().is_empty());
    assert!(decode_pack(&cfg, &[3, 0, 0, 0, 9]).is_err());
}

#[test]
fn layouts_describe_the_real_sizes() {
    let o: serde_json::Value = serde_json::from_str(&obs_layout()).unwrap();
    assert_eq!(o["len"], 805);
    assert_eq!(o["channels"].as_array().unwrap().len(), 30);
    let selfs = o["self"].as_array().unwrap();
    assert_eq!(selfs.len(), 55);
    assert_eq!(selfs.iter().filter(|s| s["used"] == false).count(), 20);
    for (i, s) in selfs.iter().enumerate() {
        assert_eq!(s["i"], i);
    }
    for (i, c) in o["channels"].as_array().unwrap().iter().enumerate() {
        assert_eq!(c["i"], i);
    }
    for cone in o["pools"]["cones"].as_array().unwrap() {
        assert_eq!(cone.as_array().unwrap().len(), 7);
    }
    let g: serde_json::Value = serde_json::from_str(&genome_layout()).unwrap();
    assert_eq!(g["len"], 6581);
    assert_eq!(g["dead_count"], 653);
    let blocks = g["blocks"].as_array().unwrap();
    let mut at = 0;
    for b in blocks {
        assert_eq!(b["offset"], at, "blocks are contiguous");
        at += b["len"].as_u64().unwrap();
    }
    assert_eq!(at, 6581);
    let groups: u64 = g["groups"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x["len"].as_u64().unwrap())
        .sum();
    assert_eq!(
        groups, 6576,
        "every gene but the 5 sigmas is in a mutation group"
    );
}

#[test]
fn breeding_uses_the_real_routines() {
    let a = random_genome(11);
    let b = random_genome(12);
    let ga = genome_genes(&a, 0).unwrap();
    let gb = genome_genes(&b, 0).unwrap();
    let child = genome_genes(&breed(&a, &b, 5).unwrap(), 0).unwrap();
    let origin = breed_origin(&a, &b, 5).unwrap();
    assert_eq!(origin.len(), 6581);
    let mut n = [0usize; 3];
    for k in 0..6581 {
        n[origin[k] as usize] += 1;
        match origin[k] {
            0 => assert_eq!(child[k], ga[k]),
            1 => assert_eq!(child[k], gb[k]),
            _ => assert!(child[k] != ga[k] || child[k] != gb[k]),
        }
    }
    // Roughly half from each parent, and about one gene in ten nudged.
    assert!(n[0] > 2000 && n[1] > 2000, "{n:?}");
    assert!(n[2] > 300 && n[2] < 1200, "{n:?}");
    assert_eq!(breed(&a, &b, 5).unwrap(), breed(&a, &b, 5).unwrap());
    assert_ne!(breed(&a, &b, 5).unwrap(), breed(&a, &b, 6).unwrap());

    // Mutation: the genome's own strengths move it less than much larger ones.
    let own = genome_genes(&mutate(&a, 3, &[]).unwrap(), 0).unwrap();
    let wild = genome_genes(&mutate(&a, 3, &[0.5; 5]).unwrap(), 0).unwrap();
    let moved = |g: &[f32]| -> f32 { g.iter().zip(&ga).map(|(x, y)| (x - y).abs()).sum() };
    assert!(moved(&own) > 0.0 && moved(&wild) > moved(&own));

    assert_eq!(genome_distance(&a, &a).unwrap(), 0.0);
    let d = genome_distance(&random_genome(1), &random_genome(2)).unwrap();
    // Unrelated random minds sit near 1.95.
    assert!(
        (1.7..2.2).contains(&d),
        "random pairs sit near 1.95, got {d}"
    );
    // A random genome's mind is the lab's random mind for that seed.
    assert_eq!(
        genome_genes(&random_genome(7), 0).unwrap(),
        genome_genes(&[], 7).unwrap()
    );
    let info: serde_json::Value = serde_json::from_str(&genome_info(&a, 0).unwrap()).unwrap();
    assert_eq!(info["sigmas"].as_array().unwrap().len(), 5);
    assert!(info["rms"]["skip_say"].as_f64().is_some());
}

#[test]
fn the_real_island_matches_its_measured_shape() {
    // 60% land; plains and forest 44% each of the land, mountain 12%.
    let t = terrain_map(256, 9).unwrap();
    assert_eq!(t.len(), 256 * 256);
    let count = |k: u8| t.iter().filter(|&&c| c & 7 == k).count() as f32;
    let land = count(2) + count(3) + count(4) + count(5);
    assert!((land / t.len() as f32 - 0.60).abs() < 0.01);
    assert!((count(2) / land - 0.44).abs() < 0.01);
    assert!((count(3) / land - 0.44).abs() < 0.01);
    assert!(((count(4) + count(5)) / land - 0.12).abs() < 0.01);
    assert!(t.iter().any(|&c| c & 8 != 0), "rivers are marked");
    assert!(terrain_map(48, 9).is_ok());
}

#[test]
fn an_island_session_runs_and_reports() {
    let pack = pack_of(&[1, 2, 3, 4]);
    let opts = r#"{"seed":9,"size":32,"founders":40,"plenty":0,"floor":0}"#;
    let mut s = IslandSession::new(opts, &pack).unwrap();
    assert_eq!(s.size(), 32);
    assert_eq!(s.terrain().len(), 32 * 32);
    assert_eq!(s.bodies().len(), 40 * 12);
    s.step(300);
    assert_eq!(s.tick(), 300.0);
    let st: serde_json::Value = serde_json::from_str(&s.stats()).unwrap();
    assert_eq!(st["tick"], 300);
    assert_eq!(st["day"], 30);
    assert_eq!(st["plenty"], 0.0);
    assert_eq!(
        st["actions"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_u64().unwrap())
            .sum::<u64>(),
        st["words"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_u64().unwrap())
            .sum::<u64>()
    );
    let b = s.bodies();
    let id = b[0] as f64;
    assert_eq!(s.body_at(b[1] as u32, b[2] as u32), id);
    let info: serde_json::Value = serde_json::from_str(&s.body(id)).unwrap();
    assert_eq!(info["id"].as_f64().unwrap(), id);
    assert_eq!(info["say"].as_array().unwrap().len(), 9);
    assert_eq!(
        decode(&base_config(), &s.genome(id), 0).unwrap().mind.len(),
        6581
    );
    assert_eq!(s.body(-1.0), "");
    assert!(s.genome(1e9).is_empty());
    assert!(s.events().starts_with('['));
    assert_eq!(s.events(), "[]");
    assert_eq!(s.things().len() % 4, 0);
    assert_eq!(s.field("voice").len(), 32 * 32);
    s.set_deaf(true);
    s.set_plenty(1.0);
    s.step(1);
    let st: serde_json::Value = serde_json::from_str(&s.stats()).unwrap();
    assert_eq!(st["plenty"], 1.0);
    // Error paths build a JsError, which only exists in a browser; tank-probe tests them.
    // Same options, same island.
    let mut a = IslandSession::new(opts, &pack).unwrap();
    let mut b = IslandSession::new(opts, &pack).unwrap();
    a.step(200);
    b.step(200);
    assert_eq!(a.bodies(), b.bodies());
    assert_eq!(a.stats(), b.stats());
}
