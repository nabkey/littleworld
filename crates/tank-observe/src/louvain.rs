//! Louvain modularity on a weighted undirected graph, with a seeded node order so it is
//! deterministic.

use tank_sim::rng::Rng;

/// Community label per node (0..k), for `n` nodes and edges `(a, b, weight)` with a != b.
pub fn louvain(n: usize, edges: &[(u32, u32, f64)], resolution: f64, rng: &mut Rng) -> Vec<u32> {
    if n == 0 {
        return Vec::new();
    }
    // node -> final community, refined level by level.
    let mut membership: Vec<u32> = (0..n as u32).collect();
    let mut adj: Vec<Vec<(u32, f64)>> = vec![Vec::new(); n];
    for &(a, b, w) in edges {
        if w > 0.0 && a != b {
            adj[a as usize].push((b, w));
            adj[b as usize].push((a, w));
        }
    }
    let mut self_w = vec![0.0f64; n];
    for _level in 0..12 {
        let (comm, moved) = one_level(&adj, &self_w, resolution, rng);
        if !moved {
            break;
        }
        // Relabel to 0..k in order of first appearance.
        let mut map = vec![u32::MAX; comm.len()];
        let mut k = 0u32;
        for &c in &comm {
            if map[c as usize] == u32::MAX {
                map[c as usize] = k;
                k += 1;
            }
        }
        for m in membership.iter_mut() {
            *m = map[comm[*m as usize] as usize];
        }
        // Aggregate.
        let k = k as usize;
        let mut agg: std::collections::BTreeMap<(u32, u32), f64> =
            std::collections::BTreeMap::new();
        let mut new_self = vec![0.0f64; k];
        for (i, nb) in adj.iter().enumerate() {
            let ci = map[comm[i] as usize];
            new_self[ci as usize] += self_w[i];
            for &(j, w) in nb {
                let cj = map[comm[j as usize] as usize];
                if ci == cj {
                    // Each internal edge is seen twice; count it once as self weight.
                    new_self[ci as usize] += w / 2.0;
                } else if ci < cj {
                    *agg.entry((ci, cj)).or_default() += w;
                }
            }
        }
        let mut new_adj: Vec<Vec<(u32, f64)>> = vec![Vec::new(); k];
        for (&(a, b), &w) in &agg {
            new_adj[a as usize].push((b, w));
            new_adj[b as usize].push((a, w));
        }
        adj = new_adj;
        self_w = new_self;
    }
    membership
}

fn one_level(
    adj: &[Vec<(u32, f64)>],
    self_w: &[f64],
    resolution: f64,
    rng: &mut Rng,
) -> (Vec<u32>, bool) {
    let n = adj.len();
    let k: Vec<f64> = (0..n)
        .map(|i| adj[i].iter().map(|e| e.1).sum::<f64>() + 2.0 * self_w[i])
        .collect();
    let m2: f64 = k.iter().sum();
    let mut comm: Vec<u32> = (0..n as u32).collect();
    if m2 <= 0.0 {
        return (comm, false);
    }
    let mut tot: Vec<f64> = k.clone();
    let mut order: Vec<usize> = (0..n).collect();
    rng.shuffle(&mut order);
    let mut wc = vec![0.0f64; n];
    let mut touched: Vec<u32> = Vec::new();
    let mut any = false;
    for _pass in 0..20 {
        let mut moved = false;
        let mut moves = 0usize;
        for &i in &order {
            let ci = comm[i];
            touched.clear();
            for &(j, w) in &adj[i] {
                let c = comm[j as usize];
                if wc[c as usize] == 0.0 {
                    touched.push(c);
                }
                wc[c as usize] += w;
            }
            tot[ci as usize] -= k[i];
            let gain = |c: u32, wc: &[f64], tot: &[f64]| {
                wc[c as usize] - resolution * tot[c as usize] * k[i] / m2
            };
            let mut best = ci;
            let mut best_gain = gain(ci, &wc, &tot);
            for &c in &touched {
                let g = gain(c, &wc, &tot);
                if g > best_gain + 1e-12 || (g > best_gain - 1e-12 && c < best && g >= best_gain) {
                    best = c;
                    best_gain = g;
                }
            }
            tot[best as usize] += k[i];
            for &c in &touched {
                wc[c as usize] = 0.0;
            }
            if best != ci {
                comm[i] = best;
                moved = true;
                any = true;
                moves += 1;
            }
        }
        // Converged enough: fewer than 1% of nodes still moving.
        if !moved || moves * 100 < n {
            break;
        }
    }
    (comm, any)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_cliques_split_apart() {
        let mut edges = Vec::new();
        for a in 0..6u32 {
            for b in (a + 1)..6 {
                edges.push((a, b, 5.0));
                edges.push((a + 6, b + 6, 5.0));
            }
        }
        edges.push((0, 6, 0.5));
        let c = louvain(12, &edges, 1.0, &mut Rng::from_seed(1));
        assert!((0..6).all(|i| c[i] == c[0]));
        assert!((6..12).all(|i| c[i] == c[6]));
        assert_ne!(c[0], c[6]);
    }

    #[test]
    fn a_lone_chain_stays_whole_at_low_resolution() {
        let edges: Vec<(u32, u32, f64)> = (0..7u32).map(|i| (i, i + 1, 1.0)).collect();
        let c = louvain(8, &edges, 0.2, &mut Rng::from_seed(3));
        assert!(c.iter().all(|&x| x == c[0]), "{c:?}");
        let split = louvain(8, &edges, 1.0, &mut Rng::from_seed(3));
        assert!(
            split.iter().any(|&x| x != split[0]),
            "full resolution cuts a lone chain"
        );
    }

    #[test]
    fn deterministic() {
        let edges: Vec<(u32, u32, f64)> = (0..200u32)
            .map(|i| (i % 50, (i * 7 + 3) % 50, 1.0 + (i % 3) as f64))
            .collect();
        let a = louvain(50, &edges, 0.5, &mut Rng::from_seed(9));
        let b = louvain(50, &edges, 0.5, &mut Rng::from_seed(9));
        assert_eq!(a, b);
    }
}
