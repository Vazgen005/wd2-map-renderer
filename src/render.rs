use crate::{
    model::{Bounds, Model, Shapes, bounds, project},
    safe, write,
};
use anyhow::{Context, Result, ensure};
use i_overlay::{core::fill_rule::FillRule, float::simplify::SimplifyShape};
use std::{
    collections::{BTreeMap, HashSet},
    fmt::Write,
    fs,
    path::Path,
    process::Command,
};
/// Bottom-to-top painter order. Regular roads and highways cover the red band
/// in the reference screenshot, so railways draw beneath them.
pub const ORDER: [&str; 15] = [
    "background",
    "water",
    "land",
    "parks",
    "coastlines",
    "buildings",
    "landmarks",
    "casings",
    "park-roads",
    "railways",
    "roads",
    "four-lanes",
    "borders",
    "raw-borders",
    "spawn-points",
];
pub struct Style<'a> {
    pub theme: &'a str,
    pub layers: &'a [String],
    pub bbox: Option<Bounds>,
    pub precision: usize,
    pub grid: f64,
    pub debug: bool,
    pub compact: bool,
}
fn visible([a, b, c, d]: Bounds, [x, y, z, w]: Bounds) -> bool {
    a <= z && c >= x && b <= w && d >= y
}
const ROAD_LAYERS: [&str; 4] = ["park-roads", "railways", "roads", "four-lanes"];
// Each material union used its own floating-point grid. Reconcile shared
// endpoints before stroking, otherwise microscopic
// gaps between adjoining surfaces become full-width lines across the road.
pub(crate) fn road_outline(
    layers: &BTreeMap<String, Shapes>,
    strokes: &[[crate::mesh::P; 2]],
) -> Result<Shapes> {
    let mut polygons = vec![];
    for key in ROAD_LAYERS {
        let shapes = layers.get(key).context("missing road surface")?;
        if key != "park-roads" {
            polygons.extend_from_slice(shapes);
            continue;
        }
        // Piers share the park path material. Keep a waterfront component's
        // outline only if the native border mesh supports it. Allow for the
        // separate quantization grids of the stroke and surface meshes.
        let water = layers.get("water").context("missing water surface")?;
        let mut endpoints: Vec<_> = strokes.iter().flatten().copied().collect();
        endpoints.sort_unstable_by(|a, b| a[0].total_cmp(&b[0]));
        const TOL: f64 = 0.4;
        let bordered = |&[x, y]: &crate::mesh::P| {
            let start = endpoints.partition_point(|p| p[0] < x - TOL);
            endpoints[start..]
                .iter()
                .take_while(|p| p[0] <= x + TOL)
                .any(|p| (p[1] - y).abs() <= TOL)
        };
        for poly in shapes {
            if poly[0].iter().any(bordered)
                || !poly[0].iter().any(|&p| crate::spawn::contains(water, p))
            {
                polygons.push(poly.clone());
            }
        }
    }
    // Measured drift is ~5e-6 units. Check adjacent cells too, so a pair
    // straddling a grid boundary still shares one exact source endpoint.
    const EPS: f64 = 0.00002;
    let mut vertices = std::collections::HashMap::<(i64, i64), [f64; 2]>::new();
    for point in polygons.iter_mut().flatten().flatten() {
        let [x, y] = point.map(|v| (v / EPS).floor() as i64);
        let nearby = (x - 1..=x + 1)
            .flat_map(|i| (y - 1..=y + 1).map(move |j| (i, j)))
            .filter_map(|cell| vertices.get(&cell))
            .find(|p| (p[0] - point[0]).abs() <= EPS && (p[1] - point[1]).abs() <= EPS);
        if let Some(p) = nearby {
            *point = *p
        } else {
            vertices.insert((x, y), *point);
        }
    }
    Ok(polygons.simplify_shape(FillRule::NonZero))
}
fn hex(color: &str) -> Result<()> {
    ensure!(
        color.len() == 7
            && color.starts_with('#')
            && color[1..].bytes().all(|v| v.is_ascii_hexdigit()),
        "expected #rrggbb, got {color}"
    );
    Ok(())
}
/// Screen-space direction along which the map background lightens, measured in
/// the reference screenshot (pixels, y down): up and slightly to the right.
const LIGHT: (f64, f64) = (0.397, -0.918);

pub fn svg(m: &Model, s: &Style, path: &Path) -> Result<usize> {
    svg_with_mesh(m, s, path, None)
}

pub fn svg_with_mesh(m: &Model, s: &Style, path: &Path, mesh_dir: Option<&Path>) -> Result<usize> {
    let palettes: BTreeMap<String, BTreeMap<String, String>> = match fs::read("config/themes.json")
    {
        Ok(bytes) => serde_json::from_slice(&bytes)?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            serde_json::from_slice(include_bytes!("../config/themes.json"))?
        }
        Err(e) => return Err(e.into()),
    };
    let theme = match s.theme {
        "dark" => "night",
        "light" => "day",
        other => other,
    };
    let native = matches!(theme, "day" | "night");
    ensure!(
        mesh_dir.is_none() || (theme == "day" && s.grid == 0.),
        "mesh attributes require --theme day --grid 0"
    );
    let mut palette = BTreeMap::new();
    let mut water_opacity = 1.;
    if native {
        let materials = m
            .materials
            .get(theme)
            .context("rebuild geometry to load game materials")?;
        for (k, v) in materials {
            palette.insert(k.clone(), v.display.clone());
        }
        water_opacity = materials
            .get("water")
            .and_then(|p| p.opacity)
            .context("missing water opacity")? as f64;
        ensure!((0. ..=1.).contains(&water_opacity));
        for (k, source) in [
            ("background", "water"),
            ("coastlines", "borders"),
            ("casings", "borders"),
            ("spawn-points", "four-lanes"),
            ("raw-borders", "borders"),
        ] {
            palette.insert(
                k.into(),
                palette.get(source).context("missing material")?.clone(),
            );
        }
    } else {
        ensure!(palettes.contains_key(theme), "unknown theme");
    }
    // Optional per-theme configuration: colour overrides, background gradient,
    // and the outline width in map units.
    let config = palettes.get(theme).cloned().unwrap_or_default();
    let border_width: f64 = config
        .get("border_width")
        .map(|v| v.parse())
        .transpose()
        .context("border_width must be a number")?
        .unwrap_or(2.4);
    ensure!(border_width.is_finite() && (0.1..=50.).contains(&border_width));
    // Screenshot samples already include water compositing. Use those final
    // colors directly, including when exporting the water layer on its own.
    let sampled_water = mesh_dir.is_none()
        && (config.contains_key("water_from") || config.contains_key("water_to"));
    let (from_key, to_key) = if sampled_water {
        ("water_from", "water_to")
    } else {
        ("background_from", "background_to")
    };
    let gradient = match (config.get(from_key), config.get(to_key)) {
        (Some(from), Some(to)) => {
            hex(from)?;
            hex(to)?;
            Some((from.as_str(), to.as_str()))
        }
        (None, None) => None,
        _ => anyhow::bail!("set both {from_key} and {to_key}"),
    };
    for (k, v) in &config {
        if ORDER.contains(&k.as_str()) {
            palette.insert(k.clone(), v.clone());
        }
    }
    let [a, b, c, d] = s.bbox.unwrap_or(m.bounds);
    ensure!(
        a < c && b < d && [a, b, c, d, c - a, d - b].iter().all(|v| v.is_finite()),
        "invalid local XY bounds"
    );
    ensure!(
        s.layers.iter().all(|x| ORDER.contains(&x.as_str())),
        "unknown layer: {ORDER:?}"
    );
    let (w, h) = (c - a, d - b);
    let mut out = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:inkscape="http://www.inkscape.org/namespaces/inkscape" width="{w:.3}" height="{h:.3}" viewBox="{} {b:.3} {w:.3} {h:.3}" fill-rule="evenodd" stroke-linejoin="round" stroke-linecap="round">
<title>Watch Dogs 2 — San Francisco Bay</title>
<desc>Local in-game map meshes. Map XY = (-source X, source Y). Cartographic polygons, not routing edges.</desc>
<metadata>wd2-map {} | native mesh projection</metadata>
"#,
        -c,
        env!("CARGO_PKG_VERSION")
    );
    if let Some((from, to)) = gradient {
        // Viewport-space ramp from the bottom-left corner along LIGHT, long
        // enough to pass the farthest corner.
        let (dx, dy) = LIGHT;
        let t = dx * w - dy * h;
        writeln!(
            out,
            r#"<defs><linearGradient id="background-gradient" gradientUnits="userSpaceOnUse" x1="{}" y1="{d:.3}" x2="{}" y2="{}"><stop offset="0" stop-color="{from}"/><stop offset="1" stop-color="{to}"/></linearGradient></defs>"#,
            -c,
            -c + dx * t,
            d + dy * t
        )?;
    }
    out += "<style>\n";
    for k in ORDER {
        let key = match k {
            "spawn-points" if !palette.contains_key(k) => "four-lanes",
            "raw-borders" if !palette.contains_key(k) => "borders",
            _ => k,
        };
        let color = palette.get(key).context("missing theme color")?;
        hex(color)?;
        let css = match k {
            "background" if gradient.is_some() => "fill:url(#background-gradient)".to_string(),
            "water" if sampled_water => "fill:url(#background-gradient)".to_string(),
            "water" if native && water_opacity < 1. => {
                format!("fill:{color};fill-opacity:{water_opacity:.3}")
            }
            "coastlines" => format!("fill:none;stroke:{color};stroke-width:3"),
            // Previously half of the stroke was covered by the road fill.
            "borders" if mesh_dir.is_some() => format!("fill:{color};stroke:none"),
            "borders" => format!(
                "fill:none;stroke:{color};stroke-width:{}",
                border_width * 0.5
            ),
            "raw-borders" => format!("fill:none;stroke:{color};stroke-width:1.2"),
            "casings" => format!("fill:{color};stroke:{color};stroke-width:3"),
            "spawn-points" => {
                format!("fill:{color};stroke:{};stroke-width:2", palette["casings"])
            }
            _ => format!("fill:{color}"),
        };
        writeln!(out, ".{k}{{{css}}}")?;
    }
    out += "</style>\n";
    let mut paths = 0;
    let p = s.precision;
    let enabled = |key: &str| s.layers.is_empty() || s.layers.iter().any(|v| v == key);
    let depth =
        enabled("roads") && enabled("four-lanes") && !m.crossings.visible_highway.is_empty();
    for k in ORDER {
        if !(s.layers.is_empty() || s.layers.iter().any(|v| v == k)) {
            continue;
        }
        let hidden = if (k == "raw-borders" && !s.layers.iter().any(|v| v == k))
            || ((k == "spawn-points"
                || (!native && k == "borders")
                || (native && matches!(k, "casings" | "coastlines")))
                && s.layers.is_empty()
                && s.theme != "debug")
        {
            " style=\"display:none\""
        } else {
            ""
        };
        writeln!(
            out,
            r#"<g id="{k}" class="{k}" inkscape:groupmode="layer" inkscape:label="{k}"{hidden}>"#
        )?;
        match k {
            "water" if let Some(dir) = mesh_dir => {
                paths += crate::native_map::water(
                    &mut out,
                    dir,
                    [a, b, c, d],
                    m.materials[theme]["water"].rgb,
                )?;
            }
            "spawn-points" => {
                for (i, point) in m.spawns.iter().enumerate() {
                    let [x, y, z] = point.position;
                    if !visible([x, y, x, y], [a, b, c, d]) {
                        continue;
                    }
                    let [x, y] = project([x, y]);
                    let r = if point.start { 16 } else { 7 };
                    writeln!(
                        out,
                        r#"<circle id="spawn-{i}" cx="{x:.p$}" cy="{y:.p$}" r="{r}" data-game-id="{}" data-z="{z}"/>"#,
                        point.id
                    )?;
                }
            }
            "background" => writeln!(
                out,
                r#"<rect x="{}" y="{b:.3}" width="{w:.3}" height="{h:.3}"/>"#,
                -c
            )?,
            "raw-borders" => {
                for (i, chunk) in m.strokes.chunks(if s.debug { 1 } else { 256 }).enumerate() {
                    let mut data = String::new();
                    for segment in chunk {
                        if !visible(bounds(segment.iter()), [a, b, c, d]) {
                            continue;
                        }
                        let [[x, y], [z, w]] = segment.map(project);
                        write!(data, "M{x:.p$} {y:.p$}L{z:.p$} {w:.p$}")?;
                    }
                    if !data.is_empty() {
                        writeln!(out, r#"<path id="stroke-{i}" d="{data}"/>"#)?;
                        paths += 1
                    }
                }
            }
            _ => {
                let outline =
                    if (matches!(k, "land" | "parks" | "borders" | "buildings" | "landmarks")
                        || ROAD_LAYERS.contains(&k))
                        && let Some(dir) = mesh_dir
                    {
                        let visibility =
                            crate::native_map::exposed_layer(dir, [a, b, c, d], &enabled, k)?;
                        paths += crate::native_map::write_clips(&mut out, k, &visibility, p)?;
                        Some(visibility.polygons)
                    } else if k == "borders" {
                        Some(road_outline(&m.layers, &m.strokes)?)
                    } else {
                        None
                    };
                let targets = match k {
                    "coastlines" => vec!["land"],
                    "casings" => vec!["park-roads", "roads", "four-lanes"],
                    _ => vec![k],
                };
                for target in targets {
                    let mut merged = String::new();
                    let winding = outline.is_some() && mesh_dir.is_some();
                    let rule = if winding {
                        r#" fill-rule="nonzero""#
                    } else {
                        ""
                    };
                    for (i, poly) in outline
                        .as_ref()
                        .or_else(|| {
                            (target == "four-lanes" && k == "four-lanes" && depth)
                                .then_some(&m.crossings.visible_highway)
                        })
                        .or_else(|| m.layers.get(target))
                        .context("missing layer")?
                        .iter()
                        .enumerate()
                    {
                        ensure!(
                            !poly.is_empty() && poly.iter().all(|r| r.len() >= 3),
                            "malformed polygon"
                        );
                        if !winding && !visible(bounds(poly[0].iter()), [a, b, c, d]) {
                            continue;
                        }
                        let simplified;
                        let rings = if s.grid > 0. && !winding {
                            let snapped: Vec<Vec<_>> = poly
                                .iter()
                                .map(|r| {
                                    r.iter()
                                        .map(|p| p.map(|v| (v / s.grid).round() * s.grid))
                                        .collect()
                                })
                                .collect();
                            simplified = snapped
                                .simplify_shape(FillRule::EvenOdd)
                                .into_iter()
                                .flatten()
                                .collect::<Vec<_>>();
                            if simplified.is_empty() {
                                poly
                            } else {
                                &simplified
                            }
                        } else {
                            poly
                        };
                        for r in rings {
                            for (j, &pt) in r.iter().enumerate() {
                                let [x, y] = project(pt);
                                write!(
                                    merged,
                                    "{}{x:.p$} {y:.p$}",
                                    if j == 0 { "M" } else { " " }
                                )?;
                            }
                            merged.push('Z');
                        }
                        if !s.compact {
                            let meta = if s.debug {
                                let (sources, method) = if k == "borders" && mesh_dir.is_some() {
                                    (m.sources["borders"].join(";"), "expanded_xbg")
                                } else if k == "borders" {
                                    (
                                        ROAD_LAYERS
                                            .iter()
                                            .flat_map(|key| {
                                                m.sources.get(*key).into_iter().flatten()
                                            })
                                            .cloned()
                                            .collect::<Vec<_>>()
                                            .join(";"),
                                        "road_surface_union",
                                    )
                                } else {
                                    (
                                        m.sources.get(target).context("missing sources")?.join(";"),
                                        "mesh_projection",
                                    )
                                };
                                format!(
                                    r#" data-source="{}" data-method="{method}""#,
                                    sources
                                        .replace('&', "&amp;")
                                        .replace('"', "&quot;")
                                        .replace('<', "&lt;")
                                )
                            } else {
                                String::new()
                            };
                            writeln!(
                                out,
                                r#"<path id="{k}-{target}-{i}"{meta}{rule} d="{merged}"/>"#
                            )?;
                            merged.clear();
                            paths += 1;
                        }
                    }
                    if !merged.is_empty() {
                        writeln!(out, r#"<path{rule} d="{merged}"/>"#)?;
                        paths += 1
                    }
                }
            }
        }
        if let Some(dir) = mesh_dir
            && matches!(k, "land" | "parks")
        {
            paths += crate::native_map::terrain_tints(
                &mut out,
                dir,
                [a, b, c, d],
                k,
                m.materials[theme][k].rgb,
            )?;
        }
        if k == "borders" && mesh_dir.is_none() && (depth || s.layers == ["borders"]) {
            let mut data = String::new();
            for segment in &m.crossings.sides {
                if !visible(bounds(segment.iter()), [a, b, c, d]) {
                    continue;
                }
                let [[x, y], [z, w]] = segment.map(project);
                write!(data, "M{x:.p$} {y:.p$}L{z:.p$} {w:.p$}")?;
            }
            if !data.is_empty() {
                writeln!(
                    out,
                    r#"<path id="crossing-sides" data-method="mesh_depth" d="{data}"/>"#
                )?;
                paths += 1;
            }
        }
        out += "</g>\n";
    }
    if let Some(dir) = mesh_dir
        && s.layers.is_empty()
    {
        paths += crate::native_map::clouds(
            &mut out,
            dir,
            [a, b, c, d],
            m.materials[theme]["water"].rgb[2],
        )?;
    }
    out += "</svg>\n";
    validate(&out)?;
    write(path, out)?;
    Ok(paths)
}
pub fn validate(s: &str) -> Result<usize> {
    let doc = roxmltree::Document::parse(s)?;
    let root = doc.root_element();
    ensure!(root.has_tag_name(("http://www.w3.org/2000/svg", "svg")));
    let vb = root
        .attribute("viewBox")
        .context("no viewBox")?
        .split_whitespace()
        .map(str::parse::<f64>)
        .collect::<std::result::Result<Vec<_>, _>>()?;
    ensure!(vb.len() == 4 && vb.iter().all(|v| v.is_finite()) && vb[2] > 0. && vb[3] > 0.);
    let mut ids = HashSet::new();
    let mut paths = 0;
    for e in doc.descendants().filter(|e| e.is_element()) {
        ensure!(!matches!(
            e.tag_name().name(),
            "image" | "script" | "foreignObject" | "use"
        ));
        if let Some(id) = e.attribute("id") {
            ensure!(ids.insert(id), "duplicate {id}")
        }
        if e.has_tag_name("circle") {
            for name in ["cx", "cy", "r"] {
                let value = e
                    .attribute(name)
                    .context("missing circle coordinate")?
                    .parse::<f64>()?;
                ensure!(value.is_finite() && (name != "r" || value > 0.));
            }
        }
        if e.has_tag_name("path") {
            let data = e.attribute("d").context("missing d")?;
            ensure!(data.starts_with('M'));
            let mut vertices = 0;
            for segment in svgtypes::PathParser::from(data) {
                use svgtypes::PathSegment::*;
                match segment? {
                    MoveTo { x, y, .. } | LineTo { x, y, .. } => {
                        ensure!(x.is_finite() && y.is_finite());
                        vertices += 1
                    }
                    ClosePath { .. } => {}
                    _ => anyhow::bail!("unexpected non-linear output"),
                }
            }
            ensure!(vertices >= 2);
            paths += 1;
        }
    }
    Ok(paths)
}
pub fn preview(input: &Path, out: &Path, width: u32) -> Result<()> {
    ensure!((32..=16384).contains(&width));
    safe(out)?;
    let tmp = out.with_file_name(format!(".preview-{}.png", std::process::id()));
    ensure!(!tmp.exists() && !tmp.is_symlink());
    let status = Command::new("inkscape")
        .arg(input.canonicalize()?)
        .arg("-w")
        .arg(width.to_string())
        .arg("-o")
        .arg(&tmp)
        .status()
        .context("install inkscape via nix-shell")?;
    ensure!(
        status.success() && fs::read(&tmp)?.starts_with(b"\x89PNG"),
        "PNG rendering failed"
    );
    fs::rename(tmp, out)?;
    Ok(())
}
