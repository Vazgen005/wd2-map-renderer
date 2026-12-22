use crate::archive::u;
use anyhow::{Context, Result, ensure};
pub type P = [f64; 2];
pub type Surface = (String, Vec<Vec<P>>, Vec<[i16; 3]>);
pub fn triangles(b: &[u8]) -> Result<Vec<Surface>> {
    surfaces(b, |_, _, _, _| {})
}
pub fn surfaces(b: &[u8], mut vertex: impl FnMut(&str, P, [u8; 3], i16)) -> Result<Vec<Surface>> {
    ensure!(b.len() >= 136 && &b[..4] == b"MOEG" && u(b, 4) == 0x460089);
    let n = u(b, 24) as usize;
    ensure!((1..=16).contains(&n));
    let mut names = vec![String::new(); n];
    for (i, _) in b
        .windows(10)
        .enumerate()
        .filter(|(_, s)| *s == b"InGameMap_")
    {
        ensure!(i >= 4);
        let end = i + u(b, i - 4) as usize;
        let j = end.next_multiple_of(4);
        ensure!(end > i && j + 4 <= b.len() && (u(b, j) as usize) < n);
        names[u(b, j) as usize] = std::str::from_utf8(&b[i..end - 1])?.to_string();
    }
    let start = b
        .windows(8)
        .position(|s| s == [0, 0, 138, 1, 20, 0, 0, 0])
        .context("vertex layout")?;
    let vb = start + n * 196 - 20;
    ensure!(vb + 4 <= b.len());
    let size = u(b, vb - 4) as usize;
    let ib = vb + size + 4;
    ensure!(ib <= b.len() && size.is_multiple_of(20) && vb >= start + (n - 1) * 196 + 32);
    let sx = f32::from_bits(u(b, 36)) as f64;
    let sy = sx;
    ensure!(sx.is_finite() && sy.is_finite() && sx > 0. && sy > 0.);
    let mut out = vec![];
    let mut count = 0;
    for (k, name) in names.into_iter().enumerate() {
        let i = start + k * 196;
        ensure!(u(b, i) == 0x18a0000 + k as u32 && !name.is_empty());
        let len = u(b, i + 16) as usize;
        ensure!(len == u(b, i + 12) as usize * 3 && count == u(b, i + 20) as usize);
        let mut tris = vec![];
        let mut heights = vec![];
        for t in b
            .get(ib + count * 2..ib + (count + len) * 2)
            .context("index buffer")?
            .as_chunks::<6>()
            .0
        {
            let mut p = vec![];
            let mut height = [0; 3];
            for &x in t.as_chunks::<2>().0 {
                let idx = u16::from_le_bytes(x) as usize;
                ensure!(
                    idx < size / 20
                        && idx >= (u(b, i + 24) >> 16) as usize
                        && idx <= u(b, i + 28) as usize,
                    "{name} index {idx}"
                );
                let v = vb + idx * 20;
                let coord = |j: usize| i16::from_le_bytes([b[j], b[j + 1]]) as f64;
                ensure!(coord(v + 6) == 1.);
                height[p.len()] = coord(v + 4) as i16;
                let point = [coord(v) * sx, coord(v + 2) * sy];
                vertex(
                    &name,
                    point,
                    [b[v + 18], b[v + 17], b[v + 16]],
                    coord(v + 10) as i16,
                );
                p.push(point);
            }
            tris.push(p);
            heights.push(height);
        }
        count += len;
        out.push((name, tris, heights));
    }
    ensure!(u(b, ib - 4) as usize == count * 2);
    Ok(out)
}
/// Native stroke segments. Every triangle is one shader-extruded segment: an
/// apex and a pair of (nearly) coincident base vertices. Returns apex → base
/// midpoint pairs in map units, sorted and de-duplicated.
pub fn lines(b: &[u8]) -> Result<Vec<[P; 2]>> {
    let triangles = stroke_triangles(b, 0.)?;
    segments(triangles)
}

pub fn stroke_triangles(b: &[u8], radius: f32) -> Result<Vec<[[f64; 3]; 3]>> {
    ensure!(b.len() >= 136 && &b[..4] == b"MOEG" && u(b, 4) == 0x460089 && u(b, 24) == 1);
    let start = b
        .windows(8)
        .position(|s| s == [0, 0, 138, 7, 28, 0, 0, 0])
        .context("stroke layout")?;
    let vb = start + 180;
    ensure!(vb + 4 <= b.len());
    let size = u(b, vb - 4) as usize;
    let ib = vb + size + 4;
    let n = u(b, start + 16) as usize;
    ensure!(
        ib + n * 2 <= b.len()
            && size.is_multiple_of(28)
            && n.is_multiple_of(3)
            && u(b, ib - 4) as usize == n * 2
    );
    let scale = f32::from_bits(u(b, 36)) as f64;
    ensure!(scale.is_finite() && scale > 0.);
    let bias = f32::from_bits(u(b, 44));
    let step = f32::from_bits(u(b, 48));
    let point = |idx: usize| -> Result<[f64; 3]> {
        ensure!(idx < size / 28);
        let v = vb + idx * 28;
        let coord = |j: usize| i16::from_le_bytes([b[j], b[j + 1]]) as i32;
        // +6 is the homogeneous 1 of the i16 x,y,z,w position.
        ensure!(coord(v + 6) == 1);
        let pos = [coord(v), coord(v + 2), coord(v + 4)];
        if radius == 0. {
            return Ok(pos.map(|n| n as f64 * scale));
        }
        let uv_y = coord(v + 10) as f32 * step + bias;
        ensure!(uv_y.is_finite() && (-0.01..=1.01).contains(&uv_y));
        Ok(std::array::from_fn(|k| {
            let dir = b[v + 26 - k] as f32 / 255. * 2. - 1.;
            let origin = pos[k] as f32 * scale as f32 + if k == 2 { 0.2 } else { 0. };
            // The stroke vertex shader expands the position with one final
            // rounding. A separate multiply can move a subpixel tie by one ULP.
            // Use the same fused operation even on MinGW without native FMA.
            libm::fmaf(dir * radius, 1. - 2. * uv_y, origin) as f64
        }))
    };
    let mut triangles = Vec::with_capacity(n / 3);
    for tri in b[ib..ib + n * 2].as_chunks::<6>().0 {
        let p = [
            point(u16::from_le_bytes([tri[0], tri[1]]) as usize)?,
            point(u16::from_le_bytes([tri[2], tri[3]]) as usize)?,
            point(u16::from_le_bytes([tri[4], tri[5]]) as usize)?,
        ];
        triangles.push(p);
    }
    Ok(triangles)
}

fn segments(triangles: Vec<[[f64; 3]; 3]>) -> Result<Vec<[P; 2]>> {
    let dist = |a: P, b: P| (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2);
    let mut segments = Vec::new();
    for tri in triangles {
        let p = tri.map(|[x, y, _]| [x, y]);
        let d = [dist(p[0], p[1]), dist(p[1], p[2]), dist(p[2], p[0])];
        // The base pair is the closest two vertices; the remaining one is the apex.
        let (a, b, c) = if d[0] <= d[1] && d[0] <= d[2] {
            (p[2], p[0], p[1])
        } else if d[1] <= d[2] {
            (p[0], p[1], p[2])
        } else {
            (p[1], p[2], p[0])
        };
        let base = [(b[0] + c[0]) / 2., (b[1] + c[1]) / 2.];
        if base != a {
            segments.push([a, base]);
        }
    }
    // Finite coordinates: total order on x then y, then remove duplicates.
    let cmp = |a: &P, b: &P| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1]));
    for s in &mut segments {
        if cmp(&s[0], &s[1]) == std::cmp::Ordering::Greater {
            s.swap(0, 1);
        }
    }
    segments.sort_by(|a, b| cmp(&a[0], &b[0]).then(cmp(&a[1], &b[1])));
    segments.dedup();
    Ok(segments)
}
