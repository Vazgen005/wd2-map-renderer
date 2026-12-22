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
    z: [f64; 3],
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
        let [x, y, z] = self.z;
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
fn above(top: &Face, bottom: &Face, tolerance: f64) -> Vec<P> {
    let mut poly = vec![];
    let diff = |i: usize| top.z[i] - bottom.height(top.p[i]) - tolerance;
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
                z: z.map(f64::from),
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
            let clip = above(g, f, 1.);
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

#[derive(Default)]
pub struct Visibility {
    pub polygons: Shapes,
    pub clipped: Vec<([P; 3], Shapes, Option<DepthFaces>)>,
    pub collinear: Vec<[P; 3]>,
}

// SVG coordinates plus the original pre-projection Z, for scale-dependent
// visibility. The ordinary clipPath remains the 4 px/unit vector fallback.
#[derive(Serialize, Deserialize)]
pub struct DepthFaces {
    pub subject: [[f64; 3]; 3],
    pub covers: Vec<([[f64; 3]; 3], bool)>,
}
impl Face {
    fn projected(&self) -> [[f64; 3]; 3] {
        std::array::from_fn(|i| [-self.p[i][0], self.p[i][1], self.z[i]])
    }
}

// Cancel only identical, oppositely directed edges. Polygon union would also
// split crossing edges and remove collinear vertices before viewport snapping.
pub fn boundary(rings: Vec<Vec<P>>) -> Shapes {
    let mut links = BTreeMap::<[u64; 2], Vec<[u64; 2]>>::new();
    for ring in rings {
        let mut a = ring.last().unwrap().map(f64::to_bits);
        for p in ring {
            let b = p.map(f64::to_bits);
            if let Some(back) = links.get_mut(&b)
                && let Some(i) = back.iter().position(|&k| k == a)
            {
                back.swap_remove(i);
                if back.is_empty() {
                    links.remove(&b);
                }
            } else {
                links.entry(a).or_default().push(b);
            }
            a = b;
        }
    }
    let mut paths = Vec::new();
    while let Some(&start) = links.keys().next() {
        let mut ring = vec![];
        let mut a = start;
        loop {
            ring.push(a.map(f64::from_bits));
            // A sum of closed cycles has equal in/out degrees at each vertex.
            let next = links.get_mut(&a).unwrap();
            let b = next.pop().unwrap();
            if next.is_empty() {
                links.remove(&a);
            }
            a = b;
            if a == start {
                break;
            }
        }
        paths.push(ring);
    }
    if paths.is_empty() {
        vec![]
    } else {
        vec![paths]
    }
}

/// Find the visible surfaces in world units without splitting their edges.
/// A face can run both under and over a deck in a single triangle.
pub fn exposed(subjects: Vec<[[f64; 3]; 3]>, surfaces: Vec<([[f64; 3]; 3], bool)>) -> Visibility {
    let face = |tri: [[f64; 3]; 3]| {
        let mut p = tri.map(|[x, y, _]| [x, y]);
        let mut z = tri.map(|v| v[2]);
        let area = cross(p[0], p[1], p[2]);
        if area.abs() < 1e-10 {
            return None;
        }
        if area < 0. {
            p.swap(1, 2);
            z.swap(1, 2);
        }
        Some(Face {
            p,
            z,
            highway: false,
        })
    };
    let mut grid = BTreeMap::new();
    let faces: Vec<_> = surfaces
        .into_iter()
        .filter_map(|(tri, tie)| face(tri).map(|f| (f, tie)))
        .collect();
    for (i, (f, _)) in faces.iter().enumerate() {
        for cell in f.cells() {
            grid.entry(cell).or_insert_with(Vec::new).push(i);
        }
    }
    let mut visible = vec![];
    let mut clipped = vec![];
    // At 4 px/unit the MSAA grid is 1024 steps per world unit. Depth
    // interpolation starts at snapped vertices, not at snapped intersections.
    let snapped = |f: &Face, steps: f32| Face {
        p: f.p
            .map(|p| p.map(|x| f64::from((x as f32 * steps).round_ties_even() / steps))),
        z: f.z,
        highway: f.highway,
    };
    for f in subjects.into_iter().filter_map(face) {
        let mut ids: Vec<usize> = f
            .cells()
            .filter_map(|c| grid.get(&c))
            .flatten()
            .copied()
            .collect();
        ids.sort_unstable();
        ids.dedup();
        let [a, b, c, d] = bounds(f.p.iter());
        ids.retain(|&j| {
            let [x, y, u, v] = bounds(faces[j].0.p.iter());
            x < c && y < d && u > a && v > b
        });
        let masks = |subject: &Face, steps: f32| {
            let mut crossing = false;
            let mut cuts = vec![];
            for &j in &ids {
                let (g, tie) = &faces[j];
                let projected;
                let g = if steps > 0. {
                    projected = snapped(g, steps);
                    &projected
                } else {
                    g
                };
                let cut = if *tie && subject.z == [subject.z[0]; 3] && g.z == subject.z {
                    g.p.to_vec()
                } else {
                    above(g, subject, 0.)
                };
                if cut.len() >= 3 {
                    crossing |= cut != g.p;
                    cuts.push(cut);
                }
            }
            (cuts, crossing)
        };
        let (mut cuts, crossing) = masks(&f, 0.);
        if cuts.is_empty() {
            visible.push(f.p.to_vec());
        } else {
            let parts =
                f.p.to_vec()
                    .overlay_as::<i64>(&cuts, OverlayRule::Difference, FillRule::NonZero);
            if parts.is_empty() {
                continue;
            }
            if parts.iter().flatten().flatten().any(|pt| {
                !f.p.iter()
                    .any(|v| (pt[0] - v[0]).abs() < 1e-8 && (pt[1] - v[1]).abs() < 1e-8)
            }) {
                // Preserve both sides of the visibility test. Splitting a long
                // edge here would snap its new endpoint instead of the original.
                let subject = snapped(&f, 1024.);
                let continuous = crossing && cross(subject.p[0], subject.p[1], subject.p[2]) > 0.;
                let detail = continuous.then(|| {
                    cuts = masks(&subject, 1024.).0;
                    DepthFaces {
                        subject: f.projected(),
                        covers: ids
                            .iter()
                            .map(|&j| (faces[j].0.projected(), faces[j].1))
                            .collect(),
                    }
                });
                clipped.push((
                    f.p,
                    cuts.simplify_shape_as::<i64>(FillRule::NonZero),
                    detail,
                ));
            } else {
                visible.push(f.p.to_vec());
            }
        }
    }
    let polygons = boundary(visible);
    Visibility {
        polygons,
        clipped,
        collinear: vec![],
    }
}

#[test]
fn tilted_park_path_crosses_building_height() {
    let path = [[0., 0., 0.], [4., 0., 4.], [0., 4., 0.]];
    let building = [[0., 0., 2.], [0., 4., 2.], [4., 0., 2.]];
    let visibility = exposed(vec![path], vec![(building, false)]);
    assert!(visibility.polygons.is_empty());
    assert_eq!(visibility.clipped.len(), 1);
    let (subject, mask, continuous) = &visibility.clipped[0];
    assert!(continuous.is_some());
    assert_eq!(*subject, path.map(|[x, y, _]| [x, y]));
    let ring = &mask[0][0];
    assert_eq!(ring.len(), 4);
    for expected in [[0., 0.], [2., 0.], [0., 4.], [2., 2.]] {
        assert!(ring.contains(&expected));
    }
}

#[test]
fn coplanar_draw_order_only_breaks_ties() {
    let face = [[0., 0., 1.], [2., 0., 1.], [0., 2., 1.]];
    assert!(exposed(vec![face], vec![(face, true)]).polygons.is_empty());
    assert!(!exposed(vec![face], vec![(face, false)]).polygons.is_empty());
    let lower = face.map(|[x, y, _]| [x, y, 0.]);
    assert!(!exposed(vec![face], vec![(lower, true)]).polygons.is_empty());
}

#[test]
fn shared_edge_cancels_without_losing_collinear_boundary_vertex() {
    let a = [0., 0.];
    let b = [1., 0.];
    let c = [2., 0.];
    let d = [0., 1.];
    let shapes = boundary(vec![vec![a, b, d], vec![b, c, d]]);
    assert_eq!(shapes, vec![vec![vec![a, b, c, d]]]);
}
