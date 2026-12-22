use crate::{
    archive::{Entry, u},
    mesh::{P, triangles},
};
use anyhow::{Context, Result, bail, ensure};
use i_overlay::{
    core::{fill_rule::FillRule, overlay_rule::OverlayRule},
    float::{simplify::SimplifyShape, single::SingleFloatOverlay},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{collections::BTreeMap, path::Path};
pub type Shapes = Vec<Vec<Vec<P>>>;
pub type Bounds = [f64; 4];
#[derive(Serialize, Deserialize)]
pub struct Model {
    #[serde(default)]
    pub crossings: crate::crossings::Crossings,
    pub bridge_edges: BTreeMap<String, Vec<[P; 2]>>,
    #[serde(default)]
    pub materials: crate::material::Palettes,
    pub spawns: Vec<crate::spawn::Spawn>,
    pub strokes: Vec<[P; 2]>,
    pub bounds: Bounds,
    pub layers: BTreeMap<String, Shapes>,
    pub sources: BTreeMap<String, Vec<String>>,
    pub evidence: Vec<Value>,
}
pub fn bounds<'a>(points: impl Iterator<Item = &'a P>) -> Bounds {
    points.fold(
        [f64::MAX, f64::MAX, f64::MIN, f64::MIN],
        |[a, b, c, d], &[x, y]| [a.min(x), b.min(y), c.max(x), d.max(y)],
    )
}
pub fn project([x, y]: P) -> P {
    [-x, y]
}
/// Build the map model. With `prefer_loose`, a file under
/// `data_win64/<internal path>` replaces the newest archived copy, mirroring
/// how the engine mounts loose files; the choice is recorded per resource.
pub fn build(
    root: &Path,
    entries: &[Entry],
    prefer_loose: bool,
    bundle: Option<&Path>,
) -> Result<Model> {
    let mut evidence = vec![];
    let mut strokes = vec![];
    let mut groups: BTreeMap<String, Vec<Vec<P>>> = BTreeMap::new();
    let mut heights: BTreeMap<String, Vec<[i16; 3]>> = BTreeMap::new();
    let mut sources: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for kind in [
        "terrain",
        "roads",
        "water",
        "borders_00",
        "borders_01",
        "borders_02",
        "borders_03",
    ] {
        let suffix = format!("sanfrancisco_ingamemap_{kind}.xbg");
        let e = entries
            .iter()
            .filter(|e| e.name.ends_with(&suffix))
            .max_by_key(|e| match e.archive.as_str() {
                "data_win64/patch2.fat" => 3,
                "data_win64/patch.fat" => 2,
                "data_win64/common.fat" => 1,
                _ => 0,
            })
            .with_context(|| suffix.clone())?;
        let loose = root.join("data_win64").join(e.name.replace('\\', "/"));
        let base = entries
            .iter()
            .find(|x| x.id == e.id && x.archive == "data_win64/common.fat");
        let local = if loose.is_file() && loose.metadata()?.len() < 16 << 20 {
            Some(std::fs::read(&loose)?)
        } else {
            None
        };
        let archived = e.read(root)?;
        let same = match &local {
            Some(bytes) => Some(bytes == &base.context("missing common archive")?.read(root)?),
            None => None,
        };
        let loose_present = local.is_some();
        let used_loose = prefer_loose && loose_present;
        let b = if used_loose {
            local.unwrap_or(archived)
        } else {
            archived
        };
        let origin = if used_loose {
            format!("loose:{}", loose.display())
        } else {
            e.archive.clone()
        };
        if let Some(dir) = bundle {
            crate::write(dir.join(&suffix), &b)?;
        }
        evidence.push(json!({"path":e.name,"id":format!("{:016x}",e.id),"newest_archive":e.archive,"used":origin,"loose_present":loose_present,"loose_equals_common":same}));
        if kind.starts_with("borders") {
            let lines = crate::mesh::lines(&b)?;
            evidence.last_mut().unwrap()["segments"] = json!(lines.len());
            sources
                .entry("borders".into())
                .or_default()
                .push(format!("{origin}#{:016x}", e.id));
            strokes.extend(lines);
            continue;
        }
        let surfaces = triangles(&b).with_context(|| suffix.clone())?;
        let measured = bounds(surfaces.iter().flat_map(|(_, s, _)| s.iter().flatten()));
        let float = |i| f32::from_bits(u(&b, i)) as f64;
        let expected = [float(68), float(72), float(80), float(84)];
        let error = (0..4)
            .map(|i| (expected[i] - measured[i]).abs())
            .fold(0., f64::max);
        ensure!(
            expected.iter().all(|v| v.is_finite()) && error < 2. * float(36),
            "mesh bounds mismatch {suffix}: {measured:?} vs {expected:?}"
        );
        let mut materials = vec![];
        for (name, tris, z) in surfaces {
            let id = match name.as_str() {
                "InGameMap_Terrain_SF" => "land",
                "InGameMap_Terrain_Park_SF" => "parks",
                "InGameMap_Building_SF" => "buildings",
                "InGameMap_Building_LandMark_SF" => "landmarks",
                "InGameMap_Road_Default_SF" => "roads",
                "InGameMap_Road_4Lanes_SF" => "four-lanes",
                "InGameMap_Road_Park_SF" => "park-roads",
                "InGameMap_Road_RailRoad_SF" => "railways",
                "InGameMap_Water_SF" => "water",
                "InGameMap_Clouds_SF" => continue,
                _ => bail!("unknown map material {name}"),
            };
            let group = groups.entry(id.into()).or_default();
            let mut rejected = 0;
            let count = tris.len();
            for (mut t, mut height) in tris.into_iter().zip(z) {
                let [a, b, c] = [t[0], t[1], t[2]];
                let cross = (b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1]);
                if cross.abs() < 1e-10 {
                    rejected += 1;
                    continue;
                }
                if cross < 0. {
                    t.reverse();
                    height.reverse();
                }
                group.push(t);
                heights.entry(id.into()).or_default().push(height);
            }
            materials
                .push(json!({"material":name,"layer":id,"triangles":count,"degenerate":rejected}));
            sources
                .entry(id.into())
                .or_default()
                .push(format!("{origin}#{:016x}:{name}", e.id));
        }
        evidence.push(json!({"path":e.name,"id":format!("{:016x}",e.id),"used":origin,"scale":float(36),"bounds":measured,"header":expected,"max_error":error,"materials":materials,"loose_equals_common":same}));
    }
    let mut layers: BTreeMap<String, Shapes> = groups
        .iter()
        .map(|(k, s)| (k.clone(), s.simplify_shape(FillRule::NonZero)))
        .collect();
    let land = layers["land"].overlay(&layers["parks"], OverlayRule::Union, FillRule::NonZero);
    let water = layers["water"].overlay(&land, OverlayRule::Difference, FillRule::NonZero);
    let mut bridge_edges = BTreeMap::new();
    for key in ["roads", "four-lanes"] {
        let (decks, edges) = crate::bridges::extract(&groups[key], &heights[key], &water);
        let layer = format!("bridges-{key}");
        evidence.push(json!({"layer":layer,"method":"inferred_geometry","triangles":decks.len(),"side_edges":edges.len()}));
        if !decks.is_empty() {
            layers.insert(layer.clone(), decks.simplify_shape(FillRule::NonZero));
            sources.insert(layer.clone(), sources[key].clone());
            bridge_edges.insert(layer, edges);
        }
    }
    let crossings = crate::crossings::resolve(&groups, &heights);
    evidence.push(json!({"method":"road_depth","side_segments":crossings.sides.len(),"visible_highway_components":crossings.visible_highway.len()}));
    drop(groups);
    let extent = bounds(land.iter().flatten().flatten());
    layers.insert("water".into(), water);
    layers.insert("land".into(), land);
    let park_src = sources["parks"].clone();
    sources.get_mut("land").unwrap().extend(park_src);
    let land_src = sources["land"].clone();
    sources.get_mut("water").unwrap().extend(land_src);
    ensure!(layers.values().all(|s| {
        !s.is_empty()
            && s.iter()
                .flatten()
                .all(|r| r.len() >= 3 && r.iter().flatten().all(|v| v.is_finite()))
    }));
    let (spawns, score) = crate::spawn::analyze(root, entries, &layers)?;
    if let Some(archive) = score["archive"].as_str() {
        sources.insert(
            "spawn-points".into(),
            vec![format!(
                "{archive}#{}",
                score["id"].as_str().unwrap_or_default()
            )],
        );
    }
    evidence.push(score);
    Ok(Model {
        crossings,
        bridge_edges,
        materials: crate::material::load(root, entries)?,
        spawns,
        bounds: extent,
        layers,
        sources,
        evidence,
        strokes,
    })
}
impl Model {
    pub fn counts(&self) -> Value {
        let mut result = json!({});
        for (k, s) in &self.layers {
            result[k] = json!({"polygons":s.len(),"holes":s.iter().map(|p|p.len()-1).sum::<usize>(),"vertices":s.iter().flatten().map(Vec::len).sum::<usize>(),"bounds":bounds(s.iter().flatten().flatten())});
        }
        result
    }
    pub fn geojson(&self) -> Value {
        let mut features = vec![];
        for (i, p) in self.spawns.iter().enumerate() {
            features.push(json!({"type":"Feature","id":format!("spawn-{i}"),"geometry":{"type":"Point","coordinates":p.position},"properties":{"layer":"spawn-points","game_id":p.id.to_string(),"world_start":p.start,"sources":self.sources["spawn-points"]}}));
        }
        features.push(json!({"type":"Feature","id":"borders","geometry":{"type":"MultiLineString","coordinates":self.strokes},"properties":{"layer":"borders","sources":self.sources["borders"]}}));
        for (k, s) in &self.layers {
            for (i, p) in s.iter().enumerate() {
                let rings: Vec<Vec<P>> = p
                    .iter()
                    .map(|r| r.iter().chain(r.first()).copied().collect())
                    .collect();
                features.push(json!({"type":"Feature","id":format!("{k}-{i}"),"geometry":{"type":"Polygon","coordinates":rings},"properties":{"layer":k,"sources":self.sources[k],"method":if k.starts_with("bridges-"){"inferred_geometry"}else{"mesh_projection"}}}));
            }
        }
        json!({"type":"FeatureCollection","coordinate_space":"local XBG XY, not geographic","features":features})
    }
}
