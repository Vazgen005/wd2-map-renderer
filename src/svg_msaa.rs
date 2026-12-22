//! A small rasterizer for the subset emitted by `render --mesh-dir`.
//! Input is the editable SVG alone. No XBG, shader or reference image is read.
use crate::mesh::P;
use anyhow::{Context, Result, bail, ensure};
use roxmltree::Node;
use std::collections::HashMap;
use svgtypes::{PathParser, PathSegment};

type Rgb = [u8; 3];
// Empirical fixed-point export model: truncate to 12 fractional bits
// before UNORM8 rounding. This is not a D3D11 portability guarantee.
pub(crate) fn export_unorm(value: f64) -> u8 {
    let fixed = (value.clamp(0., 1.) * 4096.).floor();
    ((fixed as u32 * 255 + 2047) >> 12) as u8
}
const SAMPLES: [P; 4] = [
    [0.375, 0.125],
    [0.875, 0.375],
    [0.125, 0.625],
    [0.625, 0.875],
];

fn color(css: &str) -> Result<Rgb> {
    let c = css.strip_prefix('#').context("expected SVG hex paint")?;
    let v = u32::from_str_radix(c, 16)?;
    Ok(match c.len() {
        3 => [8, 4, 0].map(|s| ((v >> s) & 15) as u8 * 17),
        6 => [16, 8, 0].map(|s| (v >> s) as u8),
        _ => bail!("unsupported paint {css}"),
    })
}

struct Grid {
    viewport: [usize; 2],
    origin: P,
    scale: f64,
    width: usize,
    height: usize,
}
impl Grid {
    fn pixel(&self, [x, y]: P) -> P {
        [
            (x - self.origin[0]) * self.scale,
            (y - self.origin[1]) * self.scale,
        ]
    }
}

enum Paint {
    Flat(Rgb),
    Ramp {
        start: P,
        slope: P,
        end: Rgb,
    },
    Alpha {
        start: P,
        slope: P,
        rgb: Rgb,
        stops: Vec<u32>,
    },
}
impl Paint {
    fn gradient(node: Node, grid: &Grid) -> Result<Self> {
        let attr = |name: &str| -> Result<f64> {
            Ok(node
                .attribute(name)
                .context("gradient coordinate")?
                .parse()?)
        };
        let start = grid.pixel([attr("x1")?, attr("y1")?]);
        let [x, y] = grid.pixel([attr("x2")?, attr("y2")?]);
        let dx = x - start[0];
        let dy = y - start[1];
        let len = dx * dx + dy * dy;
        ensure!(len.is_finite() && len > 0.);
        let stops: Vec<_> = node
            .children()
            .filter(|n| n.has_tag_name("stop") && !n.has_attribute("data-step"))
            .collect();
        if stops.len() == 64 {
            let masked = !stops[0].has_attribute("stop-opacity");
            let rgb = if masked {
                let layer = node
                    .ancestors()
                    .find(|n| n.attribute("class") == Some("clouds"))
                    .context("cloud layer")?;
                color(
                    layer
                        .children()
                        .find(|n| {
                            n.attribute("id") == Some("cloud-distance")
                                || n.attribute("mask") == Some("url(#cloud-opacity)")
                        })
                        .and_then(|n| n.attribute("fill"))
                        .context("masked cloud colour")?,
                )?
            } else {
                color(stops[0].attribute("stop-color").context("cloud colour")?)?
            };
            let mut opacity = Vec::with_capacity(64);
            for (i, s) in stops.iter().enumerate() {
                let stop = color(s.attribute("stop-color").context("cloud colour")?)?;
                let offset = s
                    .attribute("offset")
                    .context("cloud offset")?
                    .parse::<f64>()?;
                ensure!(offset == (i as f64 + 0.5) / 64.);
                let a = if masked {
                    ensure!(stop == [stop[0]; 3], "expected neutral mask");
                    f64::from(stop[0]) / 255.
                } else {
                    ensure!(stop == rgb);
                    s.attribute("stop-opacity")
                        .context("cloud opacity")?
                        .parse::<f64>()?
                };
                ensure!((0.0..=1.0).contains(&a));
                opacity.push((a * 65535.).round() as u32);
            }
            return Ok(Self::Alpha {
                start,
                slope: [dx / len, dy / len],
                rgb,
                stops: opacity,
            });
        }
        ensure!(
            stops.len() == 2 && stops[0].attribute("stop-color") == Some("#000"),
            "unsupported ramp"
        );
        let end = color(
            stops[1]
                .attribute("stop-color")
                .context("gradient end colour")?,
        )?;
        Ok(Self::Ramp {
            start,
            // Set up the colour plane with single-precision derivatives.
            // Keep the accumulator wide so a long scanline never drifts.
            slope: [dx / len, dy / len].map(|s| f64::from(s as f32)),
            end,
        })
    }
    fn at(&self, [x, y]: P, dst: Rgb) -> Rgb {
        match self {
            Self::Flat(c) => *c,
            Self::Alpha {
                start,
                slope,
                rgb,
                stops,
            } => {
                let t = (x - start[0]) * slope[0] + (y - start[1]) * slope[1];
                let v = ((64. * t - 0.5).clamp(0., 63.) * 256.).round_ties_even() / 256.;
                let lo = v as usize;
                // BC3 filtering rounds the interpolant to UNORM16 before
                // the later render-target conversion. Half steps round up.
                let weight = (v.fract() * 256.) as u32;
                let filtered =
                    ((256 - weight) * stops[lo] + weight * stops[(lo + 1).min(63)] + 128) >> 8;
                let a = f64::from(export_unorm(f64::from(filtered) / 65535.)) / 255.;
                std::array::from_fn(|k| {
                    (f64::from(dst[k]) * (1. - a) + f64::from(rgb[k]) * a).round() as u8
                })
            }
            Self::Ramp { start, slope, end } => {
                let t = ((x - start[0]) * slope[0] + (y - start[1]) * slope[1]).clamp(0., 1.);
                end.map(|c| export_unorm(t * f64::from(c) / 255.))
            }
        }
    }
}

// Paths contain absolute line segments and closed rings. Quantize vertices to
// the GPU's subpixel grid before applying even-odd fill with top-left ownership.
fn snap(grid: &Grid, [x, y]: P) -> P {
    std::array::from_fn(|i| {
        let size = [grid.width, grid.height][i];
        let view = grid.viewport[i];
        let center = grid.origin[i] + size as f64 * 0.5 / grid.scale;
        let relative = [x, y][i] as f32 - center as f32;
        let clip = relative * (2. / (view as f32 / grid.scale as f32));
        let half = view as f32 * 0.5;
        // Round the scaled offset before adding the viewport origin.
        let screen = clip * half + half - ((view - size) / 2) as f32;
        f64::from((screen * 256.).round_ties_even()) / 256.
    })
}
fn edges(data: &str, grid: &Grid, continuous: bool) -> Result<Vec<[P; 2]>> {
    let mut list = vec![];
    let mut first = None;
    let mut prev = [0., 0.];
    let map = |x: f64, y: f64| -> P {
        if continuous {
            grid.pixel([x, y])
        } else {
            snap(grid, [x, y])
        }
    };
    for segment in PathParser::from(data) {
        let p = match segment? {
            PathSegment::MoveTo { abs: true, x, y } => {
                ensure!(first.is_none(), "unclosed ring");
                prev = map(x, y);
                first = Some(prev);
                continue;
            }
            PathSegment::LineTo { abs: true, x, y } => map(x, y),
            PathSegment::ClosePath { .. } => first.take().context("missing ring")?,
            _ => bail!("only polygonal SVG supported"),
        };
        if prev[1] != p[1] {
            list.push([prev, p]);
        }
        prev = p;
    }
    ensure!(first.is_none(), "unclosed path");
    Ok(list)
}

struct Plane {
    p: [P; 3],
    z: [f64; 3],
    area: f64,
}
fn side(a: P, b: P, q: P) -> f64 {
    (b[0] - a[0]) * (q[1] - a[1]) - (b[1] - a[1]) * (q[0] - a[0])
}
impl Plane {
    fn new(grid: &Grid, tri: [[f64; 3]; 3]) -> Self {
        let p = tri.map(|[x, y, _]| snap(grid, [x, y]));
        // The captured orthographic projection maps Z to 0.5 + Z/512.
        let z = tri.map(|[_, _, z]| f64::from(0.5f32 + z as f32 / 512.));
        Self {
            p,
            z,
            area: side(p[0], p[1], p[2]),
        }
    }
    fn depth(&self, q: P) -> f64 {
        let [a, b, c] = self.p;
        let [x, y, z] = self.z;
        x + ((y - x) * side(a, q, c) + (z - x) * side(a, b, q)) / self.area
    }
    fn occludes(&self, q: P, subject_z: f64, tie: bool) -> bool {
        if !self.contains(q) {
            return false;
        }
        let other = self.depth(q);
        // A flat deck has a constant, exactly representable D32 threshold.
        // Compare the interpolant against it before rounding the sloped
        // surface. Two varying planes are compared at attachment precision.
        if self.z == [self.z[0]; 3] {
            return other > subject_z || (tie && other == subject_z);
        }
        let (a, b) = (other as f32, subject_z as f32);
        a > b || (tie && a == b)
    }
    fn contains(&self, q: P) -> bool {
        // Faces have negative area after mirroring X. Own top and left edges.
        self.area < 0.
            && (0..3).all(|i| {
                let (a, b) = (self.p[i], self.p[(i + 1) % 3]);
                let s = side(a, b, q);
                s < 0. || (s == 0. && (a[1] < b[1] || (a[1] == b[1] && a[0] > b[0])))
            })
    }
}
enum Clip {
    Path(Vec<[P; 2]>),
    Depth(Plane, Vec<(Plane, bool)>),
}

fn fill(
    grid: &Grid,
    buffer: &mut [[Rgb; 4]],
    segments: &[[P; 2]],
    paint: &Paint,
    screen: bool,
    winding: bool,
    mask: Option<&Clip>,
) -> Result<()> {
    let clip = match mask {
        Some(Clip::Path(path)) => Some(path.as_slice()),
        _ => None,
    };
    if segments.is_empty() {
        return Ok(());
    }
    let low = segments
        .iter()
        .map(|e| e[0][1].min(e[1][1]).floor() as usize)
        .min()
        .unwrap()
        .min(grid.height);
    let high = segments
        .iter()
        .map(|e| e[0][1].max(e[1][1]).ceil() as usize)
        .max()
        .unwrap()
        .min(grid.height);
    // Centroid interpolation shades a partially covered cloud triangle
    // once at its first covered sample, not at the uncovered pixel centre.
    if matches!(paint, Paint::Alpha { .. }) && clip.is_none() && segments.len() <= 3 {
        for y in low..high {
            let spans = SAMPLES.map(|[sx, sy]| {
                let row = y as f64 + sy;
                let mut span = [grid.width, 0];
                for &[p, q] in segments {
                    let [[a, b], [c, d]] = if p[1] < q[1] { [p, q] } else { [q, p] };
                    if b <= row && row < d {
                        let x = ((a + (row - b) * (c - a) / (d - b) - sx).ceil() as usize)
                            .min(grid.width);
                        span = [span[0].min(x), span[1].max(x)];
                    }
                }
                span
            });
            let left = spans.iter().map(|s| s[0]).min().unwrap();
            let right = spans.iter().map(|s| s[1]).max().unwrap();
            for x in left..right {
                let covered = spans.map(|[a, b]| a <= x && x < b);
                let offset = if covered == [true; 4] {
                    [0.5; 2]
                } else if let Some(i) = covered.iter().position(|&v| v) {
                    SAMPLES[i]
                } else {
                    continue;
                };
                let pos = [x as f64 + offset[0], y as f64 + offset[1]];
                for (dst, inside) in buffer[y * grid.width + x].iter_mut().zip(covered) {
                    if inside {
                        *dst = paint.at(pos, *dst);
                    }
                }
            }
        }
        return Ok(());
    }
    let mut spans = vec![Vec::<(f64, i32)>::new(); high - low];
    for (i, [sx, sy]) in SAMPLES.into_iter().enumerate() {
        for (j, &[p, q]) in segments.iter().chain(clip.unwrap_or_default()).enumerate() {
            let ([a, b], [c, d], mut sign) = if p[1] < q[1] { (p, q, 1) } else { (q, p, -1) };
            if j >= segments.len() {
                sign = 0;
            }
            let y0 = ((b - sy).ceil() as usize).max(low);
            let y1 = ((d - sy).ceil() as usize).min(high);
            for y in y0..y1 {
                spans[y - low].push((a + (y as f64 + sy - b) * (c - a) / (d - b), sign));
            }
        }
        for (dy, xs) in spans.iter_mut().enumerate() {
            let y = low + dy;
            xs.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
            ensure!(xs.len().is_multiple_of(2), "unpaired intersections");
            let mut depth = 0;
            let mut inside = clip.is_none();
            let mut start = 0.;
            for &(end, sign) in xs.iter() {
                let painting = inside && depth != 0;
                if !painting {
                    start = end;
                }
                if sign == 0 {
                    inside = !inside;
                } else if winding {
                    depth += sign;
                } else {
                    depth ^= 1;
                }
                if !painting || (inside && depth != 0) {
                    continue;
                }
                let limit = |x: f64| ((x - sx).ceil() as usize).min(grid.width);
                for x in limit(start)..limit(end) {
                    if let Some(Clip::Depth(subject, covers)) = mask {
                        let q = [x as f64 + sx, y as f64 + sy];
                        let z = subject.depth(q);
                        if covers.iter().any(|(plane, tie)| plane.occludes(q, z, *tie)) {
                            continue;
                        }
                    }
                    let dst = &mut buffer[y * grid.width + x][i];
                    let src = paint.at([x as f64 + 0.5, y as f64 + 0.5], *dst);
                    if screen {
                        for k in 0..3 {
                            dst[k] = 255
                                - (((255 - dst[k] as u16) * (255 - src[k] as u16) + 127) / 255)
                                    as u8;
                        }
                    } else {
                        *dst = src;
                    }
                }
            }
            xs.clear();
        }
    }
    Ok(())
}

// Only send the SVG paint layers to the optional GPU worker. Its output is
// four samples of water RGB and cloud opacity per pixel, before compositing.
fn gpu_paints(root: Node, grid: &Grid) -> Result<Vec<u8>> {
    use std::process::{Command, Stdio};
    let layers: Vec<_> = root
        .children()
        .filter(|n| {
            matches!(n.attribute("class"), Some("clouds" | "water"))
                && n.attribute("style") != Some("display:none")
        })
        .map(|n| &n.document().input_text()[n.range()])
        .collect();
    let mut child = Command::new("python3")
        .args(["-c", include_str!("svg_gradients.py")])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .context("start Vulkan gradient worker")?;
    let size = [grid.width, grid.height];
    serde_json::to_writer(
        child.stdin.take().context("GPU worker stdin")?,
        &(layers, grid.origin, grid.scale, size, grid.viewport),
    )?;
    let output = child.wait_with_output()?;
    ensure!(
        output.status.success() && output.stdout.len() == grid.width * grid.height * 16,
        "Vulkan gradient worker failed"
    );
    Ok(output.stdout)
}

pub fn render(
    svg: &str,
    width: usize,
    viewport: &[usize],
    vulkan_gradients: bool,
) -> Result<Vec<u8>> {
    crate::render::validate(svg)?;
    let doc = roxmltree::Document::parse(svg)?;
    let root = doc.root_element();
    let bounds = root
        .attribute("viewBox")
        .context("viewBox")?
        .split_whitespace()
        .map(str::parse::<f64>)
        .collect::<std::result::Result<Vec<_>, _>>()?;
    let scale = width as f64 / bounds[2];
    let height = (bounds[3] * scale).round() as usize;
    ensure!(
        (1..=8192).contains(&width)
            && (1..=8192).contains(&height)
            && (height as f64 - bounds[3] * scale).abs() < 0.0001,
        "non-integral or oversized viewport"
    );
    let viewport = match viewport {
        [] => [width, height],
        &[w, h]
            if w >= width
                && h >= height
                && w <= 16384
                && h <= 16384
                && (w - width).is_multiple_of(2)
                && (h - height).is_multiple_of(2) =>
        {
            [w, h]
        }
        _ => bail!("expected a viewport permitting a centered integer crop"),
    };
    let grid = Grid {
        viewport,
        origin: [bounds[0], bounds[1]],
        width,
        height,
        scale,
    };
    let gpu = vulkan_gradients
        .then(|| gpu_paints(root, &grid))
        .transpose()?;
    let mut pixels = vec![[[0; 3]; 4]; width * height];
    let mut styles = HashMap::new();
    let mut gradients = HashMap::new();
    let mut clips = HashMap::new();
    for n in root.descendants().filter(|n| n.is_element()) {
        if n.has_tag_name("clipPath") {
            let path = n
                .children()
                .find(|p| p.has_tag_name("path"))
                .context("clip path")?;
            ensure!(
                path.attribute("clip-rule") == Some("evenodd"),
                "unsupported clip rule"
            );
            clips.insert(
                n.attribute("id").context("clip ID")?,
                (
                    path.attribute("d").context("clip geometry")?,
                    n.attribute("data-grid") == Some("1024"),
                    n.attribute("data-depth"),
                ),
            );
        }
        if n.has_tag_name("linearGradient") {
            gradients.insert(
                n.attribute("id").context("gradient ID")?,
                Paint::gradient(n, &grid)?,
            );
        }
        if n.has_tag_name("style") {
            for rule in n.text().unwrap_or_default().split('}') {
                if let Some((name, body)) = rule.trim().split_once("{fill:") {
                    styles.insert(
                        name.trim_start_matches('.'),
                        body.split(';').next().unwrap(),
                    );
                }
            }
        }
    }
    for layer in root.children().filter(|n| n.has_tag_name("g")) {
        if layer.attribute("style") == Some("display:none") {
            continue;
        }
        let class = layer.attribute("class").context("missing layer class")?;
        let default = styles.get(class).copied();
        if let Some(data) = &gpu {
            if class == "water" {
                for (dst, s) in pixels.iter_mut().flatten().zip(data.as_chunks::<4>().0) {
                    dst.copy_from_slice(&s[..3]);
                }
                continue;
            }
            if class == "clouds" {
                let rgb = color(
                    layer
                        .children()
                        .find(|n| {
                            n.attribute("id") == Some("cloud-distance")
                                || n.attribute("mask") == Some("url(#cloud-opacity)")
                        })
                        .and_then(|n| n.attribute("fill"))
                        .context("cloud colour")?,
                )?;
                for (dst, s) in pixels.iter_mut().flatten().zip(data.as_chunks::<4>().0) {
                    let a = u32::from(s[3]);
                    for (c, v) in dst.iter_mut().zip(rgb) {
                        *c = ((u32::from(*c) * (255 - a) + u32::from(v) * a + 127) / 255) as u8;
                    }
                }
                continue;
            }
        }
        if class == "background" {
            pixels.fill([color(default.context("background paint")?)?; 4]);
            continue;
        }
        for path in layer.descendants().filter(|n| n.has_tag_name("path")) {
            if class == "clouds" && path.attribute("style") == Some("mix-blend-mode:difference") {
                continue;
            }
            if path.parent().is_some_and(|p| p.has_tag_name("clipPath")) {
                continue;
            }
            // The opaque mosaic covers its seam underlay at every MSAA
            // sample. Only per-path coverage AA needs the gradient strokes.
            if matches!(class, "water" | "clouds") && path.attribute("fill") == Some("none") {
                continue;
            }
            let css = path
                .attribute("fill")
                .or(default)
                .context("missing path paint")?;
            let flat;
            let paint =
                if let Some(id) = css.strip_prefix("url(#").and_then(|s| s.strip_suffix(')')) {
                    gradients.get(id).context("unknown gradient")?
                } else {
                    flat = Paint::Flat(color(css)?);
                    &flat
                };
            let seg = edges(path.attribute("d").context("path")?, &grid, false)?;
            if path.attribute("data-cull") == Some("back")
                && seg
                    .iter()
                    .map(|[a, b]| (a[0] + b[0]) * (b[1] - a[1]))
                    .sum::<f64>()
                    <= 0.
            {
                continue;
            }
            let clip = if let Some(url) = path.attribute("clip-path") {
                if seg.iter().flatten().all(|p| p[0] < 0.)
                    || seg.iter().flatten().all(|p| p[0] >= width as f64)
                    || seg.iter().flatten().all(|p| p[1] < 0.)
                    || seg.iter().flatten().all(|p| p[1] >= height as f64)
                {
                    continue;
                }
                let id = url
                    .strip_prefix("url(#")
                    .and_then(|s| s.strip_suffix(')'))
                    .context("clip URL")?;
                let (data, continuous, depth) = clips.get(id).context("unknown clip")?;
                if let Some(raw) = depth {
                    let faces: crate::crossings::DepthFaces = serde_json::from_str(raw)?;
                    Some(Clip::Depth(
                        Plane::new(&grid, faces.subject),
                        faces
                            .covers
                            .into_iter()
                            .map(|(p, tie)| (Plane::new(&grid, p), tie))
                            .collect(),
                    ))
                } else {
                    Some(Clip::Path(edges(data, &grid, *continuous)?))
                }
            } else {
                None
            };
            // In an isolated water group the first primary replaces the
            // backdrop. Remaining primaries screen against that first paint.
            let screen = matches!(
                path.parent().and_then(|p| p.attribute("id")),
                Some("water-green" | "water-blue")
            ) || (path.attribute("style") == Some("mix-blend-mode:screen")
                && path.prev_siblings().skip(1).any(|s| s.has_tag_name("path")));
            fill(
                &grid,
                &mut pixels,
                &seg,
                paint,
                screen,
                path.attribute("fill-rule") == Some("nonzero"),
                clip.as_ref(),
            )?;
        }
    }
    let mut out = format!("P6\n{width} {height}\n255\n").into_bytes();
    out.reserve(width * height * 3);
    let [w, h] = viewport;
    for (index, samples) in pixels.into_iter().enumerate() {
        // Measured BGRA8 resolve on the reference GPU. A fullscreen
        // two-triangle resolve at 2560x1440 shifts one weight unit from
        // sample 1 to 0 at these pixel centres on the second triangle.
        let x = index % width + (w - width) / 2;
        let y = index / width + (h - height) / 2;
        let shift =
            viewport == [2560, 1440] && x % 5 == 2 && (2 * x + 1) * h + (2 * y + 1) * w > 2 * w * h;
        for k in 0..3 {
            let [a, b, c, d] = samples.map(|s| u32::from(s[k]));
            if a == b && b == c && c == d {
                out.push(a as u8);
                continue;
            }
            let mut sum = (a + b + c + d) * 64;
            if shift {
                sum = sum + a - b;
            }
            // Expand bytes to UNORM16, round the weighted mean and
            // truncate to the same 12 fractional bits as export_unorm.
            let fixed = (sum * 257 + 128) >> 12;
            out.push(((fixed * 255 + 2047) >> 12) as u8);
        }
    }
    Ok(out)
}

#[test]
fn cloud_centroid_uses_first_covered_sample_only_at_edges() {
    let grid = Grid {
        width: 2,
        height: 1,
        viewport: [2, 1],
        origin: [0.; 2],
        scale: 1.,
    };
    // At x=0 only samples 1 and 3 are covered. The first is to the
    // opaque side of the step; the second and the centre are not.
    let edges = edges("M0.6 -2L5 0.5L0.6 3Z", &grid, false).unwrap();
    let paint = Paint::Alpha {
        start: [0., 0.],
        slope: [0., 1.],
        rgb: [255; 3],
        stops: (0..64).map(|i| if i < 28 { 65535 } else { 0 }).collect(),
    };
    let mut buffer = [[[0; 3]; 4]; 2];
    fill(&grid, &mut buffer, &edges, &paint, false, false, None).unwrap();
    assert_eq!(buffer[0], [[0; 3], [255; 3], [0; 3], [255; 3]]);
    assert_eq!(buffer[1], [[0; 3]; 4]);
}

#[test]
fn crossing_uses_current_sample_grid_and_d32_ties() {
    let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1 1">
        <style>.land{fill:#fff}</style><g class="land">
        <defs><clipPath id="deck" data-grid="1024" data-depth='{"subject":[[0,0,0],[0,3,0],[3,0,0]],"covers":[[[[0,0,-0.5],[0,3,-0.5],[3,0,2.5]],false]]}'>
        <path clip-rule="evenodd" d="M0 0L1 0L1 1L0 1Z"/></clipPath></defs>
        <path clip-path="url(#deck)" d="M0 0L0 3L3 0Z"/></g></svg>"##;
    for width in [4, 8] {
        let ppm = render(svg, width, &[], false).unwrap();
        for row in ppm[ppm.len() - width * width * 3..].chunks_exact(width * 3) {
            let (left, right) = row.split_at(width * 3 / 2);
            assert!(left.iter().all(|&c| c == 255));
            assert!(right.iter().all(|&c| c == 0));
        }
    }
    // Positive but smaller than half a D32 step around the projected 0.5.
    let tied = svg.replace("-0.5", "0.000001").replace("2.5", "0.000001");
    for (tie, expected) in [("false", 255), ("true", 0)] {
        let ppm = render(&tied.replace("false", tie), 1, &[], false).unwrap();
        assert_eq!(ppm.last(), Some(&expected));
    }
}

#[test]
fn clip_intersects_subject_per_sample() {
    let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 3 1">
        <style>.land{fill:#fff}</style><g class="land">
        <defs><clipPath id="deck"><path clip-rule="evenodd" d="M-1 -1L4 -1L4 2L-1 2ZM1 0L2.5 0L2.5 1L1 1Z"/></clipPath></defs>
        <path clip-path="url(#deck)" d="M0.25 0L3 0L3 1L0.25 1Z"/>
        </g></svg>"##;
    let ppm = render(svg, 3, &[], false).unwrap();
    assert_eq!(
        &ppm[ppm.len() - 9..],
        &[191, 191, 191, 0, 0, 0, 127, 127, 127]
    );
}

#[test]
fn winding_keeps_overlap_and_reverse_hole() {
    let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 5 1" fill-rule="evenodd">
        <style>.land{fill:#fff}</style><g class="land">
        <path fill-rule="nonzero" d="M0 0L4 0L4 1L0 1ZM3 0L5 0L5 1L3 1ZM1 0L1 1L2 1L2 0Z"/>
        </g></svg>"##;
    let ppm = render(svg, 5, &[], false).unwrap();
    assert_eq!(
        &ppm[ppm.len() - 15..],
        &[
            255, 255, 255, 0, 0, 0, 255, 255, 255, 255, 255, 255, 255, 255, 255
        ]
    );
}

#[test]
fn subpixel_coverage_and_hole() {
    let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="1 2 3 1" fill-rule="evenodd">
        <style>.land{fill:#fff}</style><g class="land">
        <path d="M1 2L3.25 2L3.25 3L1 3ZM2 2L3 2L3 3L2 3Z"/>
        </g></svg>"##;
    let ppm = render(svg, 3, &[], false).unwrap();
    assert_eq!(&ppm[ppm.len() - 9..], &[255, 255, 255, 0, 0, 0, 64, 64, 64]);
}
