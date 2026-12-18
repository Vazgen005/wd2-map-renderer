use crate::{
    archive::{Entry, hash},
    mesh::P,
    model::Shapes,
};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{collections::BTreeMap, path::Path};

#[derive(Serialize, Deserialize)]
pub struct Spawn {
    pub id: u64,
    pub position: [f64; 3],
    pub start: bool,
}

pub fn contains(polys: &Shapes, [x, y]: P) -> bool {
    polys.iter().any(|poly| {
        let mut inside = false;
        for ring in poly {
            let mut last = ring[ring.len() - 1];
            for &[a, b] in ring {
                if (b > y) != (last[1] > y) && x < (last[0] - a) * (y - b) / (last[1] - b) + a {
                    inside = !inside
                }
                last = [a, b];
            }
        }
        inside
    })
}
pub fn analyze(
    root: &Path,
    entries: &[Entry],
    layers: &BTreeMap<String, Shapes>,
) -> Result<(Vec<Spawn>, Value)> {
    let path = r"worlds\san_francisco\generated\spawnpointlist.xml";
    let id = hash(path);
    let Some(e) = entries
        .iter()
        .filter(|e| e.id == id)
        .max_by_key(|e| match e.archive.as_str() {
            "data_win64/patch2.fat" => 2,
            "data_win64/patch.fat" => 1,
            _ => 0,
        })
    else {
        return Ok((vec![], json!({"missing":path})));
    };
    let bytes = e.read(root)?;
    let xml = roxmltree::Document::parse(std::str::from_utf8(&bytes)?)?;
    let mut points = vec![];
    for node in xml.descendants().filter(|n| n.has_tag_name("SpawnPoint")) {
        let position = node
            .attribute("Position")
            .context("missing XYZ")?
            .split(',')
            .map(str::parse::<f64>)
            .collect::<std::result::Result<Vec<_>, _>>()?;
        ensure!(position.len() == 3 && position.iter().all(|v| v.is_finite()));
        points.push(Spawn {
            id: node.attribute("UniqueId").context("missing ID")?.parse()?,
            position: [position[0], position[1], position[2]],
            start: node.attribute("WorldStart") == Some("1"),
        });
    }
    let mut scores = vec![];
    for swap in [false, true] {
        for sx in [1., -1.] {
            for sy in [1., -1.] {
                let mut score = json!({"swap":swap,"sx":sx,"sy":sy});
                for k in ["land", "buildings", "roads", "four-lanes", "park-roads"] {
                    let n = points
                        .iter()
                        .filter(|p| {
                            let [x, y, _] = p.position;
                            let (a, b) = if swap { (y, x) } else { (x, y) };
                            contains(&layers[k], [sx * a, sy * b])
                        })
                        .count();
                    score[k] = json!(n);
                }
                scores.push(score);
            }
        }
    }
    // Guard against an anisotropic map scale: world XY is isotropic, so the
    // land hit count should peak at a y factor of exactly 1.
    let count = |f: f64| -> Value {
        let mut score = json!({"y_scale":f});
        for k in ["land", "buildings", "roads", "four-lanes", "park-roads"] {
            score[k] = json!(
                points
                    .iter()
                    .filter(|p| contains(&layers[k], [p.position[0], p.position[1] * f]))
                    .count()
            );
        }
        score
    };
    let scales: Vec<Value> = [0.85, 0.9, 0.95, 1.0, 1.05, 1.1, 1.15]
        .into_iter()
        .map(count)
        .collect();
    let report = json!({"archive":e.archive,"id":format!("{id:x}"),"path":path,"points":points.len(),"xy_candidates":scores,"y_scale_candidates":scales,"xyz_bounds":(0..3).map(|i|points.iter().fold([f64::MAX,f64::MIN],|[a,b],p|[a.min(p.position[i]),b.max(p.position[i])])).collect::<Vec<_>>()});
    Ok((points, report))
}
