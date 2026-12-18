//! Visibility for overlapping road triangles in the same XBG coordinate frame.
use crate::{
    mesh::P,
    model::{Shapes, bounds},
};
use i_overlay::{
    core::{fill_rule::FillRule, overlay_rule::OverlayRule},
    float::{simplify::SimplifyShape, single::SingleFloatOverlay},
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Default, Serialize, Deserialize)]
pub struct Crossings {
    pub visible_highway: Shapes,
    pub sides: Vec<[P; 2]>,
}
struct Face {
    p: [P; 3],
    z: [i16; 3],
    highway: bool,
}
fn cross([x, y]: P, [u, v]: P, [a, b]: P) -> f64 {
    (u - x) * (b - y) - (v - y) * (a - x)
}
fn along(a: P, b: P, t: f64) -> P {
    [a[0] + t * (b[0] - a[0]), a[1] + t * (b[1] - a[1])]
}
impl Face {
    fn height(&self, q: P) -> f64 {
        let [a, b, c] = self.p;
        let [x, y, z] = self.z.map(f64::from);
        x + ((y - x) * cross(a, q, c) + (z - x) * cross(a, b, q)) / cross(a, b, c)
    }
    fn cells(&self) -> impl Iterator<Item = (i32, i32)> {
        let [a, b, c, d] = bounds(self.p.iter()).map(|v| (v / 64.).floor() as i32);
        (a..=c).flat_map(move |x| (b..=d).map(move |y| (x, y)))
    }
    // Fraction of a segment within the three CCW half-planes.
    fn interval(&self, a: P, b: P) -> Option<(f64, f64)> {
        let (mut lo, mut hi) = (0_f64, 1_f64);
        for i in 0..3 {
            let side = |q| cross(self.p[i], self.p[(i + 1) % 3], q);
            let (u, v) = (side(a), side(b));
            if u < 0. && v < 0. {
                return None;
            }
            if u < 0. {
                lo = lo.max(u / (u - v))
            }
            if v < 0. {
                hi = hi.min(u / (u - v))
            }
        }
        (hi - lo > 1e-9).then_some((lo, hi))
    }
}
// Clip a covering triangle to the portion above the subject's plane.
fn above(top: &Face, bottom: &Face) -> Vec<P> {
    let mut poly = vec![];
    let diff = |i: usize| f64::from(top.z[i]) - bottom.height(top.p[i]) - 1.;
    for i in 0..3 {
        let j = (i + 1) % 3;
        let (u, v) = (diff(i), diff(j));
        if u > 0. {
            poly.push(top.p[i])
        }
        if (u > 0.) != (v > 0.) {
            poly.push(along(top.p[i], top.p[j], u / (u - v)))
        }
    }
    poly
}
pub fn resolve(
    groups: &BTreeMap<String, Vec<Vec<P>>>,
    heights: &BTreeMap<String, Vec<[i16; 3]>>,
) -> Crossings {
    let mut faces = vec![];
    let mut grid = BTreeMap::new();
    let mut owners = BTreeMap::new();
    for key in ["roads", "four-lanes"] {
        for (p, &z) in groups[key].iter().zip(&heights[key]) {
            let face = Face {
                p: [p[0], p[1], p[2]],
                z,
                highway: key == "four-lanes",
            };
            for cell in face.cells() {
                grid.entry(cell).or_insert_with(Vec::new).push(faces.len())
            }
            for i in 0..3 {
                let mut edge = [i, (i + 1) % 3].map(|j| (p[j].map(f64::to_bits), z[j]));
                edge.sort();
                owners
                    .entry(edge)
                    .or_insert_with(Vec::new)
                    .push(faces.len());
            }
            faces.push(face);
        }
    }
    let nearby = |face: &Face| {
        let mut ids: Vec<_> = face
            .cells()
            .flat_map(|c| grid[&c].iter().copied())
            .collect();
        ids.sort_unstable();
        ids.dedup();
        ids
    };
    // Preserve the complete original surfaces for single-layer exports. Only
    // remove pixels from the last-painted class when a road is above it.
    let mut visible = vec![];
    for f in faces.iter().filter(|f| f.highway) {
        let [a, b, c, d] = bounds(f.p.iter());
        let mut cuts = vec![];
        for j in nearby(f) {
            let g = &faces[j];
            if g.highway {
                continue;
            }
            let [x, y, u, v] = bounds(g.p.iter());
            if x >= c || y >= d || u <= a || v <= b {
                continue;
            }
            let clip = above(g, f);
            if clip.len() >= 3 {
                cuts.push(clip)
            }
        }
        if cuts.is_empty() {
            visible.push(f.p.to_vec())
        } else {
            visible.extend(
                f.p.to_vec()
                    .overlay(&cuts, OverlayRule::Difference, FillRule::NonZero)
                    .into_iter()
                    .flatten(),
            )
        }
    }
    let mut sides = vec![];
    // Split exposed XYZ edges wherever another road enters/leaves or changes
    // depth. Draw only the top edge, and only over a distinct lower surface.
    for (edge, ids) in owners {
        let &[id] = ids.as_slice() else { continue };
        let [a, b] = edge.map(|(p, _)| p.map(f64::from_bits));
        let f = &faces[id];
        let mut spans = vec![];
        let mut ends = vec![];
        for j in nearby(f) {
            if j == id {
                continue;
            }
            let g = &faces[j];
            let Some((lo, hi)) = g.interval(a, b) else {
                continue;
            };
            let diff = |t| {
                let p = along(a, b, t);
                f.height(p) - g.height(p)
            };
            let (u, v) = (diff(lo), diff(hi));
            ends.extend([lo, hi]);
            for level in [0., 1.] {
                if (u > level) != (v > level) {
                    ends.push(lo + (hi - lo) * (level - u) / (v - u))
                }
            }
            spans.push((lo, hi, j));
        }
        ends.sort_by(f64::total_cmp);
        for pair in ends.windows(2) {
            let (lo, hi) = (pair[0], pair[1]);
            if hi - lo < 1e-8 {
                continue;
            }
            let t = (lo + hi) * 0.5;
            let p = along(a, b, t);
            let other = spans
                .iter()
                .filter(|&&(l, h, _)| l < t && t < h)
                .map(|&(_, _, j)| faces[j].height(p))
                .fold(f64::NEG_INFINITY, f64::max);
            if other.is_finite() && f.height(p) > other + 1. {
                sides.push([along(a, b, lo), along(a, b, hi)]);
            }
        }
    }
    Crossings {
        visible_highway: visible.simplify_shape(FillRule::NonZero),
        sides,
    }
}
