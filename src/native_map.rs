//! Additional attributes discarded by the legacy polygon cache. The reference
//! PNG is deliberately not an input: all paths and paints come from XBG/MAT.
use crate::{
    archive::u,
    crossings,
    mesh::{self, P},
    model::{Bounds, bounds, project},
};
use anyhow::{Context, Result, ensure};
use i_overlay::{
    core::{fill_rule::FillRule, overlay_rule::OverlayRule},
    float::{simplify::SimplifyShape, single::SingleFloatOverlay},
};
use std::{fmt::Write, fs, path::Path};

fn read(dir: &Path, kind: &str) -> Result<Vec<u8>> {
    let path = dir.join(format!("sanfrancisco_ingamemap_{kind}.xbg"));
    ensure!(path.metadata()?.len() < 16 << 20, "unexpected mesh size");
    fs::read(&path).with_context(|| path.display().to_string())
}

fn intersects([a, b, c, d]: Bounds, [x, y, u, v]: Bounds) -> bool {
    x <= c && u >= a && y <= d && v >= b
}

// The orthographic map mirrors X. After extrusion, triangles at very
// tight bends can flip winding; cull them before normalizing for union.
fn front_facing([[x, y, _], [u, v, _], [a, b, _]]: &[[f64; 3]; 3]) -> bool {
    (u - x) * (b - y) < (v - y) * (a - x)
}

pub fn exposed_layer(
    dir: &Path,
    viewport: Bounds,
    enabled: &impl Fn(&str) -> bool,
    layer: &str,
) -> Result<crossings::Visibility> {
    let mut subjects = vec![];
    let mut covers = vec![];
    let mut collinear = vec![];
    // Only earlier layers can be hidden by this painter's pass. If they are
    // actually higher, cut their footprints out of the layer being painted.
    let order = crate::render::ORDER;
    let earlier = &order[..order
        .iter()
        .position(|&k| k == layer)
        .context("layer order")?];
    let visible =
        |t: &[[f64; 3]; 3]| intersects(viewport, bounds(t.map(|[x, y, _]| [x, y]).iter()));
    if layer == "borders" {
        for i in 0..4 {
            let b = read(dir, &format!("borders_{i:02}"))?;
            subjects.extend(
                mesh::stroke_triangles(&b, 0.5)?
                    .into_iter()
                    .filter(front_facing)
                    .filter(visible),
            );
        }
    }
    for kind in ["terrain", "roads"] {
        let b = read(dir, kind)?;
        let groups = mesh::triangles(&b)?;
        let scale = f32::from_bits(u(&b, 36));
        for (name, tris, z) in groups {
            let key = match name.as_str() {
                "InGameMap_Road_Default_SF" => "roads",
                "InGameMap_Road_4Lanes_SF" => "four-lanes",
                "InGameMap_Road_Park_SF" => "park-roads",
                "InGameMap_Road_RailRoad_SF" => "railways",
                "InGameMap_Building_SF" => "buildings",
                "InGameMap_Building_LandMark_SF" => "landmarks",
                "InGameMap_Terrain_SF" => "land",
                "InGameMap_Terrain_Park_SF" => "parks",
                _ => continue,
            };
            // Land includes the base beneath parks, as in the cached model.
            let subject = key == layer || (layer == "land" && key == "parks");
            if !subject
                && (!enabled(key)
                    || !earlier.contains(&key)
                    || matches!(layer, "land" | "parks" | "buildings" | "landmarks"))
            {
                continue;
            }
            for (p, h) in tris.into_iter().zip(z) {
                if intersects(viewport, bounds(p.iter())) {
                    let face =
                        std::array::from_fn(|i| [p[i][0], p[i][1], (h[i] as f32 * scale) as f64]);
                    if !front_facing(&face) {
                        // Three distinct collinear vertices can gain positive
                        // screen area on the GPU's fixed-point subpixel grid.
                        if subject
                            && matches!(layer, "buildings" | "landmarks")
                            && !front_facing(&[face[1], face[0], face[2]])
                            && p[0] != p[1]
                            && p[0] != p[2]
                            && p[1] != p[2]
                        {
                            collinear.push([p[0], p[1], p[2]]);
                        }
                        continue;
                    }
                    if subject {
                        subjects.push(face);
                    } else {
                        // The recorded road draw precedes both park-path draws.
                        // Let the path win coplanar ties despite SVG layer order.
                        covers.push((face, layer == "roads" && key == "park-roads"));
                    }
                }
            }
        }
    }
    let mut result = crossings::exposed(subjects, covers);
    result.collinear = collinear;
    Ok(result)
}

pub fn write_clips(
    out: &mut String,
    layer: &str,
    visibility: &crossings::Visibility,
    precision: usize,
) -> Result<usize> {
    for tri in &visibility.collinear {
        let [[a, b], [c, d], [e, f]] = tri.map(project);
        writeln!(
            out,
            r#"<path data-cull="back" d="M{a} {b}L{c} {d}L{e} {f}Z"/>"#
        )?;
    }
    for (i, (face, covers, detail)) in visibility.clipped.iter().enumerate() {
        let [a, b, c, d] = bounds(face.iter());
        let ring = |out: &mut String, points: &[P]| -> Result<()> {
            for (j, &pt) in points.iter().enumerate() {
                let [x, y] = project(pt);
                let op = if j == 0 { 'M' } else { 'L' };
                write!(out, "{op}{x:.precision$} {y:.precision$}")?;
            }
            out.push('Z');
            Ok(())
        };
        // Even-odd complement only needs to be defined over this face.
        let mask = |out: &mut String, shapes: &crate::model::Shapes| -> Result<()> {
            ring(
                out,
                &[
                    [a - 1., b - 1.],
                    [c + 1., b - 1.],
                    [c + 1., d + 1.],
                    [a - 1., d + 1.],
                ],
            )?;
            for r in shapes.iter().flatten() {
                ring(out, r)?;
            }
            Ok(())
        };
        write!(out, r#"<defs><clipPath id="{layer}-deck-{i}""#)?;
        if let Some(fine) = detail {
            write!(
                out,
                r#" data-grid="1024" data-depth='{}'"#,
                serde_json::to_string(fine)?
            )?;
        }
        out.push_str(r#"><path clip-rule="evenodd" d=""#);
        mask(out, covers)?;
        write!(
            out,
            r#""/></clipPath></defs><path clip-path="url(#{layer}-deck-{i})" d=""#
        )?;
        ring(out, face)?;
        out.push_str("\"/>\n");
    }
    Ok(visibility.clipped.len() * 2 + visibility.collinear.len())
}

// For t(p) = g·p + c, the SVG gradient vector is g / |g|².
fn axis([a, b, c]: [P; 3], [s, t, u]: [f64; 3]) -> Option<[P; 2]> {
    let (x, y) = (b[0] - a[0], b[1] - a[1]);
    let (v, w) = (c[0] - a[0], c[1] - a[1]);
    let det = x * w - y * v;
    if det.abs() < 1e-10 {
        return None;
    }
    let dx = ((t - s) * w - (u - s) * y) / det;
    let dy = ((u - s) * x - (t - s) * v) / det;
    let n = dx * dx + dy * dy;
    if n < 1e-22 {
        return None;
    }
    Some([0., 1.].map(|q| [a[0] + (q - s) * dx / n, a[1] + (q - s) * dy / n]))
}

// Cover the AA gaps underneath the exact faces, never over them. A gradient
// stroke continues both adjacent colours through the common edge. This also
// works in viewers that ignore vector-effect or shape-rendering.
#[derive(Default)]
struct Mosaic {
    seams: String,
    faces: String,
}
impl Mosaic {
    fn add(&mut self, fill: &str, [[a, b], [c, d], [e, f]]: [P; 3]) -> Result<()> {
        let path = format!("M{a} {b}L{c} {d}L{e} {f}Z");
        writeln!(
            self.seams,
            r#"<path fill="none" stroke="{fill}" stroke-width="32" d="{path}"/>"#
        )?;
        writeln!(self.faces, r#"<path fill="{fill}" d="{path}"/>"#)?;
        Ok(())
    }
    fn write(self, out: &mut String) {
        out.push_str(&self.seams);
        out.push_str(&self.faces);
    }
}

// Equal-offset stops express a discontinuity in standard SVG. Keep the
// original knots as well, so the editable field retains its source values.
fn step(out: &mut String, offset: f64, before: [u8; 3], after: [u8; 3]) -> Result<()> {
    for rgb in [before, after] {
        writeln!(
            out,
            r#"<stop data-step="1" offset="{offset}" stop-color="{}"/>"#,
            crate::material::css(rgb)
        )?;
    }
    Ok(())
}

pub fn water(out: &mut String, dir: &Path, viewport: Bounds, paint: [f32; 3]) -> Result<usize> {
    let mut vertices = vec![];
    mesh::surfaces(&read(dir, "water")?, |name, p, rgb, _| {
        if name == "InGameMap_Water_SF" {
            vertices.push((p, rgb));
        }
    })?;
    ensure!(!vertices.is_empty(), "no water vertex colours");
    let mut channels: [Mosaic; 3] = Default::default();
    let mut count = 0;
    for (i, tri) in vertices.as_chunks::<3>().0.iter().enumerate() {
        let xy = tri.map(|v| v.0);
        if !intersects(viewport, bounds(xy.iter())) {
            continue;
        }
        let p = xy.map(project);
        for (k, color) in ["#f00", "#0f0", "#00f"].iter().enumerate() {
            let values = tri.map(|v| f64::from(v.1[k]) * f64::from(paint[k]) / 255.);
            let fill = if let Some([[x, y], [u, v]]) = axis(p, values) {
                let id = format!("water-gradient-{i}-{k}");
                writeln!(
                    out,
                    r##"<defs><linearGradient id="{id}" gradientUnits="userSpaceOnUse" x1="{x}" y1="{y}" x2="{u}" y2="{v}"><stop offset="0" stop-color="#000"/>"##
                )?;
                let mut prev = [0; 3];
                for n in 1..=4096 {
                    let t = f64::from(n) / 4096.;
                    let mut next = [0; 3];
                    next[k] = crate::svg_msaa::export_unorm(t);
                    if next != prev {
                        step(out, t, prev, next)?;
                        prev = next;
                    }
                }
                writeln!(
                    out,
                    r#"<stop offset="1" stop-color="{color}"/></linearGradient></defs>"#
                )?;
                format!("url(#{id})")
            } else {
                let mut rgb = [0; 3];
                rgb[k] = crate::material::display(values[0] as f32);
                crate::material::css(rgb)
            };
            channels[k].add(&fill, p)?;
            count += 2;
        }
    }
    // Composite complete channels, so the three primaries share coverage.
    out.push_str("<g style=\"isolation:isolate;fill-opacity:1\">\n");
    for ((name, channel), gain) in ["red", "green", "blue"]
        .into_iter()
        .zip(channels)
        .zip(paint)
    {
        writeln!(
            out,
            r#"<g id="water-{name}" data-gain="{gain}" style="mix-blend-mode:screen">"#
        )?;
        channel.write(out);
        out.push_str("</g>\n");
    }
    out.push_str("</g>\n");
    Ok(count)
}

// The terrain mesh contains flat, non-white vertex tints that the legacy
// geometry cache merged into the surrounding material.
pub fn terrain_tints(
    out: &mut String,
    dir: &Path,
    viewport: Bounds,
    layer: &str,
    paint: [f32; 3],
) -> Result<usize> {
    let target = if layer == "parks" {
        "InGameMap_Terrain_Park_SF"
    } else {
        "InGameMap_Terrain_SF"
    };
    let mut vertices = vec![];
    mesh::surfaces(&read(dir, "terrain")?, |name, p, rgb, _| {
        if name == target {
            vertices.push((p, rgb));
        }
    })?;
    let mut batches = std::collections::BTreeMap::new();
    for tri in vertices.as_chunks::<3>().0 {
        let tint = tri[0].1;
        ensure!(tri.iter().all(|v| v.1 == tint), "non-flat terrain tint");
        if tint == [255; 3] {
            continue;
        }
        let xy = tri.map(|v| v.0);
        if !front_facing(&xy.map(|[x, y]| [x, y, 0.])) {
            continue;
        }
        if !intersects(viewport, bounds(xy.iter())) {
            continue;
        }
        let mut p = xy.map(project);
        let [a, b, c] = p;
        if (b[0] - a[0]) * (c[1] - a[1]) < (b[1] - a[1]) * (c[0] - a[0]) {
            p.swap(1, 2);
        }
        batches
            .entry(tint)
            .or_insert_with(Vec::new)
            .push(p.to_vec());
    }
    let mut count = 0;
    for (tint, paths) in batches {
        let color = crate::material::css(std::array::from_fn(|i| {
            crate::material::display(paint[i] * f32::from(tint[i]) / 255.)
        }));
        for shape in crossings::boundary(paths) {
            write!(out, r#"<path fill="{color}" fill-rule="nonzero" d=""#)?;
            for ring in shape {
                for (i, [x, y]) in ring.into_iter().enumerate() {
                    let op = if i == 0 { 'M' } else { 'L' };
                    write!(out, "{op}{x:.8} {y:.8}")?;
                }
                out.push('Z');
            }
            out.push_str("\"/>\n");
            count += 1;
        }
    }
    Ok(count)
}

// The SF cloud texture is a one-dimensional alpha ramp in an 8x64 BC3 image.
// Validate the repeated columns and constant neutral colour before reducing it.
pub fn bundle_clouds(root: &Path, entries: &[crate::archive::Entry], dir: &Path) -> Result<()> {
    let get = |path: &str| {
        let id = crate::archive::hash(path);
        entries
            .iter()
            .find(|e| e.id == id && e.archive == "data_win64/common.fat")
            .with_context(|| path.to_owned())?
            .read(root)
    };
    let mat = r"graphics\_materials\eboisvert-m-9223372067207465947.material.bin";
    let paint = crate::material::parse(&get(mat)?, mat.into())?;
    let texture = get(r"graphics\ingamemap\san_francisco\sanfrancisco_ingamemap_clouds.xbt")?;
    let offset = texture
        .windows(4)
        .position(|v| v == b"DDS ")
        .context("cloud DDS")?;
    let dds = texture
        .get(offset..offset + 128 + 512)
        .context("cloud mip")?;
    ensure!(u(dds, 12) == 64 && u(dds, 16) == 8 && &dds[84..88] == b"DXT5");
    let mut alpha = Vec::new();
    for row in dds[128..].as_chunks::<32>().0 {
        ensure!(
            row[..16] == row[16..]
                && row[8..16] == [0xbe, 0xf7, 0xbe, 0xf7, 0xaa, 0xaa, 0xaa, 0xaa]
        );
        let (a, b) = (row[0] as u16, row[1] as u16);
        let indices = u64::from_le_bytes(row[..8].try_into()?) >> 16;
        for y in 0..4 {
            let code = ((indices >> (12 * y)) & 7) as u16;
            ensure!(((indices >> (12 * y)) & 4095) == u64::from(code * 585));
            let level = match code {
                0 => a,
                1 => b,
                n if a > b => {
                    // Fixed-point BC3 weights measured with synthetic endpoint
                    // sweeps on NVIDIA Vulkan. Other decoders can differ by 1.
                    let weight = [289u32, 578, 892, 1156, 1470, 1759][usize::from(n - 2)];
                    (((2048 - weight) * u32::from(a) + weight * u32::from(b) + 1024) / 2048) as u16
                }
                6 => 0,
                7 => 255,
                n => ((6 - n) * a + (n - 1) * b + 2) / 5,
            };
            alpha.push(level as u8);
        }
    }
    let linear = ((247f32 / 255. + 0.055) / 1.055).powf(2.4);
    let rgb = paint.rgb.map(|v| crate::material::display(v * linear));
    crate::write(dir.join("clouds.json"), serde_json::to_vec(&(rgb, alpha))?)
}

// Polygon where a linear field exceeds a threshold, in SVG coordinates.
fn above_level(p: [P; 3], t: [f64; 3], level: f64) -> Vec<P> {
    let mut ring = vec![];
    for i in 0..3 {
        let j = (i + 1) % 3;
        if t[i] >= level {
            ring.push(p[i]);
        }
        if (t[i] >= level) != (t[j] >= level) {
            let w = (level - t[i]) / (t[j] - t[i]);
            ring.push(std::array::from_fn(|k| p[i][k] + w * (p[j][k] - p[i][k])));
        }
    }
    let area: f64 = ring
        .iter()
        .zip(ring.iter().cycle().skip(1))
        .map(|(a, b)| a[0] * b[1] - a[1] * b[0])
        .sum();
    if area < 0. {
        ring.reverse();
    }
    ring
}

fn difference_path(
    out: &mut String,
    id: &str,
    color: &str,
    shapes: &crate::model::Shapes,
) -> Result<()> {
    write!(
        out,
        r#"<path id="{id}" fill="{color}" shape-rendering="crispEdges" filter="url(#cloud-coverage)" style="mix-blend-mode:difference" d=""#
    )?;
    for ring in shapes.iter().flatten() {
        for (i, [x, y]) in ring.iter().enumerate() {
            let op = if i == 0 { 'M' } else { 'L' };
            write!(out, "{op}{x:.8} {y:.8}")?;
        }
        out.push('Z');
    }
    out.push_str("\"/>\n");
    Ok(())
}

// Only the blue water field can exceed the grey cloud colour in the
// outer cloud band. Subtract the opaque land and building footprints.
fn bright_water(
    dir: &Path,
    viewport: Bounds,
    domain: &crate::model::Shapes,
    blue: f32,
    cloud: u8,
) -> Result<crate::model::Shapes> {
    let mut water = vec![];
    mesh::surfaces(&read(dir, "water")?, |name, p, c, _| {
        if name == "InGameMap_Water_SF" {
            water.push((project(p), f64::from(c[2]) * f64::from(blue)));
        }
    })?;
    let bright: Vec<_> = water
        .as_chunks::<3>()
        .0
        .iter()
        .map(|tri| above_level(tri.map(|v| v.0), tri.map(|v| v.1), f64::from(cloud) + 0.5))
        .filter(|r| r.len() >= 3)
        .collect();
    let region = domain.overlay_as::<i64>(&bright, OverlayRule::Intersect, FillRule::NonZero);
    if region.is_empty() {
        return Ok(region);
    }
    let mut land = vec![];
    for kind in ["terrain", "roads"] {
        for (name, tris, _) in mesh::triangles(&read(dir, kind)?)? {
            if !matches!(
                name.as_str(),
                "InGameMap_Terrain_SF"
                    | "InGameMap_Terrain_Park_SF"
                    | "InGameMap_Building_SF"
                    | "InGameMap_Building_LandMark_SF"
            ) {
                continue;
            }
            for tri in tris {
                let tri: [P; 3] = tri
                    .try_into()
                    .map_err(|_| anyhow::anyhow!("expected terrain triangle"))?;
                if intersects(viewport, bounds(tri.iter()))
                    && front_facing(&tri.map(|[x, y]| [x, y, 0.]))
                {
                    land.push(tri.map(project).to_vec());
                }
            }
        }
    }
    Ok(region.overlay_as::<i64>(&land, OverlayRule::Difference, FillRule::NonZero))
}

pub fn clouds(out: &mut String, dir: &Path, viewport: Bounds, water_blue: f32) -> Result<usize> {
    let (rgb, alpha): ([u8; 3], Vec<u8>) =
        serde_json::from_slice(&fs::read(dir.join("clouds.json"))?)?;
    ensure!(alpha.len() == 64);
    let color = crate::material::css(rgb);
    let mut mask = Mosaic::default();
    let mut footprint = vec![];
    let b = read(dir, "water")?;
    let mut vertices = vec![];
    mesh::surfaces(&b, |name, p, _, v| {
        if name == "InGameMap_Clouds_SF" {
            // The UV multiply-add rounds only once. Rounding the product
            // first shifts low V values across the BC3 filter's half steps.
            let t = libm::fmaf(
                v as f32,
                f32::from_bits(u(&b, 48)),
                f32::from_bits(u(&b, 44)),
            );
            vertices.push((p, f64::from(t)));
        }
    })?;
    let mut count = 0;
    for (i, tri) in vertices.as_chunks::<3>().0.iter().enumerate() {
        let xy = tri.map(|v| v.0);
        if !intersects(viewport, bounds(xy.iter())) {
            continue;
        }
        let p = xy.map(project);
        let region = above_level(p, tri.map(|v| v.1), 1.5 / 64.);
        if region.len() >= 3 {
            footprint.push(region);
        }
        let gradient = axis(p, tri.map(|v| v.1));
        let [[x, y], [u, v]] = gradient.unwrap_or([[0., 0.], [1., 0.]]);
        let sample = (tri[0].1 * 64. - 0.5).clamp(0., 63.);
        let lo = sample as usize;
        let constant = f64::from(alpha[lo]) * (1. - sample.fract())
            + f64::from(alpha[(lo + 1).min(63)]) * sample.fract();
        if count == 0 {
            writeln!(
                out,
                r#"<g id="clouds" class="clouds" inkscape:groupmode="layer" inkscape:label="clouds">"#
            )?;
        }
        writeln!(
            out,
            r#"<defs><linearGradient id="cloud-{i}" gradientUnits="userSpaceOnUse" x1="{x}" y1="{y}" x2="{u}" y2="{v}">"#
        )?;
        for (j, a) in alpha.iter().enumerate() {
            let offset = (j as f64 + 0.5) / 64.;
            let level = if gradient.is_some() {
                f64::from(*a)
            } else {
                constant
            };
            let gray = crate::material::css([level.round() as u8; 3]);
            writeln!(out, r#"<stop offset="{offset}" stop-color="{gray}"/>"#)?;
            if gradient.is_some() && j + 1 < alpha.len() && alpha[j] != alpha[j + 1] {
                let mut prev = *a;
                for k in 1..=256u32 {
                    let value = (((256 - k) * u32::from(*a) + k * u32::from(alpha[j + 1])) * 257
                        + 128)
                        >> 8;
                    let next = crate::svg_msaa::export_unorm(f64::from(value) / 65535.);
                    if next != prev {
                        step(
                            out,
                            offset + (f64::from(k) - 0.5) / 16384.,
                            [prev; 3],
                            [next; 3],
                        )?;
                        prev = next;
                    }
                }
            }
        }
        out.push_str("</linearGradient></defs>\n");
        mask.add(&format!("url(#cloud-{i})"), p)?;
        count += 2;
    }
    if count != 0 {
        // Build opacity once; overlapping translucent fills would double it.
        // Keep the mask anchored to the field, including the overscan
        // beyond the page used when changing the viewBox for edge tiles.
        let [a, b, c, d] = bounds(vertices.iter().map(|v| &v.0));
        let area = format!(r#"x="{}" y="{b}" width="{}" height="{}""#, -c, c - a, d - b);
        writeln!(
            out,
            r#"<mask id="cloud-opacity" maskUnits="userSpaceOnUse" {area} color-interpolation="sRGB">"#
        )?;
        mask.write(out);
        out.push_str("</mask>\n");
        let domain = footprint.simplify_shape_as::<i64>(FillRule::NonZero);
        if domain.is_empty() || rgb != [rgb[0]; 3] || rgb[2] < 128 {
            writeln!(
                out,
                r#"<rect {area} mask="url(#cloud-opacity)" fill="{color}"/>"#
            )?;
        } else {
            // Some viewers antialias even crispEdges. Fractional coverage
            // between the two difference passes leaves an artificial seam.
            out.push_str(r#"<defs><filter id="cloud-coverage" color-interpolation-filters="sRGB"><feComponentTransfer><feFuncA type="discrete" tableValues="0 1"/></feComponentTransfer></filter></defs>"#);
            // Cairo rounds source and backdrop independently in source-over.
            // C - round((C-D)*(1-A)) needs just one rounded multiplication.
            difference_path(out, "cloud-distance", &color, &domain)?;
            writeln!(
                out,
                r##"<rect {area} mask="url(#cloud-opacity)" fill="#000"/>"##
            )?;
            difference_path(out, "cloud-restore", &color, &domain)?;
            count += 2;
            let high = bright_water(dir, viewport, &domain, water_blue, rgb[2])?;
            if !high.is_empty() {
                // For D>C reflect the folded channel around C: 2*C - result.
                let pivot = crate::material::css([0, 0, rgb[2] - (255 - rgb[2])]);
                difference_path(out, "cloud-blue-pivot", &pivot, &high)?;
                difference_path(out, "cloud-blue-restore", "#0000ff", &high)?;
                count += 2;
            }
        }
        out.push_str("</g>\n");
    }
    Ok(count)
}

#[test]
fn difference_cloud_has_one_rounding_for_both_sides_of_grey() {
    let c = 227i32;
    for d in 0..=255i32 {
        for a in 0..=255 {
            let folded = c - ((c - d).abs() * (255 - a) + 127) / 255;
            let result = if d > c {
                255 - (folded - (2 * c - 255)).abs()
            } else {
                folded
            };
            assert_eq!(result, (d * (255 - a) + c * a + 127) / 255);
        }
    }
}

#[test]
fn gradient_reproduces_vertex_values() {
    let p = [[25., -71.], [20., 50.], [-55., 0.]];
    let values = [0.6, 0.8, 0.9];
    let [[x, y], [u, v]] = axis(p, values).unwrap();
    for ([a, b], expected) in p.into_iter().zip(values) {
        let t = ((a - x) * (u - x) + (b - y) * (v - y)) / ((u - x).powi(2) + (v - y).powi(2));
        assert!((t - expected).abs() < 1e-10);
    }
    assert!(axis(p, [0.25; 3]).is_none());
}
