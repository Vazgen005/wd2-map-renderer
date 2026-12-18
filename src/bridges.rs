use crate::{mesh::P, model::Shapes, spawn::contains};
use std::collections::{BTreeMap, VecDeque};

/// Keep the deck as a separate cartographic overlay, not a routing junction.
/// Only shared source edges propagate a span onto land, never XY crossings.
pub fn extract(tris: &[Vec<P>], z: &[[i16; 3]], water: &Shapes) -> (Vec<Vec<P>>, Vec<[P; 2]>) {
    let mut owners = BTreeMap::new();
    let mut centers = vec![];
    let mut distance = vec![f64::INFINITY; tris.len()];
    let mut queue = VecDeque::new();
    for (i, t) in tris.iter().enumerate() {
        let center = [0, 1].map(|j| (t[0][j] + t[1][j] + t[2][j]) / 3.);
        centers.push(center);
        if contains(water, center) {
            distance[i] = 0.;
            queue.push_back(i);
        }
        for j in 0..3 {
            let mut edge = [j, (j + 1) % 3].map(|v| (t[v].map(f64::to_bits), z[i][v]));
            edge.sort();
            owners.entry(edge).or_insert_with(Vec::new).push(i);
        }
    }
    let mut adjacent = vec![vec![]; tris.len()];
    for (edge, ids) in &owners {
        if let &[a, b] = ids.as_slice() {
            let [p, q] = edge.map(|(p, _)| p.map(f64::from_bits));
            let midpoint = [(p[0] + q[0]) * 0.5, (p[1] + q[1]) * 0.5];
            adjacent[a].push((b, midpoint));
            adjacent[b].push((a, midpoint));
        }
    }
    while let Some(i) = queue.pop_front() {
        for &(j, midpoint) in &adjacent[i] {
            // The common street level in this export is -9. Stop at lower
            // approaches and bound propagation even on elevated interchanges.
            if z[j].iter().all(|&h| h <= -6) {
                continue;
            }
            let [x, y] = if distance[i] == 0. {
                midpoint
            } else {
                centers[i]
            };
            let [a, b] = centers[j];
            let next = distance[i] + (x - a).hypot(y - b);
            if next <= 180. && next < distance[j] {
                distance[j] = next;
                queue.push_back(j);
            }
        }
    }
    // Discard isolated shoreline slivers, not supported as spans.
    let mut seen = vec![false; tris.len()];
    for seed in 0..tris.len() {
        if seen[seed] || distance[seed] != 0. {
            continue;
        }
        let mut component = vec![];
        queue.push_back(seed);
        seen[seed] = true;
        while let Some(i) = queue.pop_front() {
            component.push(i);
            for &(j, _) in &adjacent[i] {
                if !seen[j] && distance[j].is_finite() {
                    seen[j] = true;
                    queue.push_back(j);
                }
            }
        }
        let wet: Vec<_> = component.iter().filter(|&&i| distance[i] == 0.).collect();
        let [a, b, c, d] = crate::model::bounds(wet.iter().flat_map(|&&i| tris[i].iter()));
        if wet.len() < 2 || (c - a).hypot(d - b) < 45. {
            for i in component {
                distance[i] = f64::INFINITY;
            }
        }
    }
    let mut decks = vec![];
    let mut edges = vec![];
    for (i, t) in tris.iter().enumerate() {
        if distance[i].is_finite() {
            decks.push(t.clone());
        }
    }
    // Exclude shared edges even at the boundary with an ordinary road. This
    // leaves the approach open instead of drawing a bar across the carriageway.
    for (edge, ids) in owners {
        if ids.len() == 1 && distance[ids[0]].is_finite() {
            edges.push(edge.map(|(p, _)| p.map(f64::from_bits)));
        }
    }
    (decks, edges)
}
