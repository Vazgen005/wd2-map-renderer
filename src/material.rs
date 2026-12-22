use crate::archive::{Entry, hash, u};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::Path};

/// One in-game map material. `rgb` holds the stored float channels, which are
/// display-referred: `round(channel * 255)` is the colour the game shows.
#[derive(Serialize, Deserialize)]
pub struct Paint {
    pub name: String,
    pub resource: String,
    pub rgb: [f32; 3],
    pub display: String,
    pub opacity: Option<f32>,
}
pub type Palettes = BTreeMap<String, BTreeMap<String, Paint>>;

pub fn display(c: f32) -> u8 {
    (c.clamp(0., 1.) * 255.).round() as u8
}
pub fn css([r, g, b]: [u8; 3]) -> String {
    format!("#{r:02x}{g:02x}{b:02x}")
}

pub(crate) fn parse(b: &[u8], resource: String) -> Result<Paint> {
    ensure!(
        b.len() >= 76 && u(b, 0) == 0x004d4154 && u(b, 4) == 12,
        "unsupported material {resource}"
    );
    let end = 72 + u(b, 68) as usize;
    let name = std::str::from_utf8(b.get(72..end).context("material name")?)?.to_string();
    ensure!(name.starts_with("InGameMap_"));
    let stroke = name.contains("Borders");
    let field = |kind: u32, key: u32| -> Result<usize> {
        let pos = (end.next_multiple_of(4)..b.len() - 8)
            .step_by(4)
            .find(|&i| u(b, i) == kind && u(b, i + 4) == key)
            .context("missing material parameter")?;
        ensure!(pos + 8 + 4 * kind as usize <= b.len());
        Ok(pos + 8)
    };
    let i = field(3, if stroke { 0x0e44f777 } else { 0x9015351f })?;
    let rgb = [i, i + 4, i + 8].map(|j| f32::from_bits(u(b, j)));
    ensure!(rgb.iter().all(|c| (0.0..=1.0).contains(c)));
    let opacity = if stroke {
        None
    } else {
        Some(f32::from_bits(u(b, field(1, 0x8c4054fa)?)))
    };
    Ok(Paint {
        display: css(rgb.map(display)),
        name,
        resource,
        rgb,
        opacity,
    })
}

// Day slots from XBG material tables, night overrides from minimap_night_info models.
pub fn load(root: &Path, entries: &[Entry]) -> Result<Palettes> {
    let mut palettes = Palettes::new();
    for (layer, day, night) in [
        ("land", "0608201438199866", "9223372056070424952"),
        ("parks", "9223372046834424762", "9223372056070424718"),
        ("water", "0608201439345110", "9223372056070424489"),
        ("buildings", "9223372046834379695", "9223372056070424717"),
        ("landmarks", "9223372050014796949", "9223372056070424719"),
        ("roads", "0708201434541809", "9223372056070424715"),
        ("park-roads", "9223372046834449742", "9223372056070424260"),
        ("four-lanes", "9223372046834449743", "9223372056070424716"),
        ("railways", "9223372055701892031", "9223372056070424720"),
        ("borders", "9223372051490296210", "9223372056070424722"),
    ] {
        for (theme, num) in [("day", day), ("night", night)] {
            let author = if num.starts_with('0') {
                "madeslongchamps"
            } else {
                "eboisvert"
            };
            let path = format!(r"graphics\_materials\{author}-m-{num}.material.bin");
            let id = hash(&path);
            let e = entries
                .iter()
                .filter(|e| e.id == id)
                .max_by_key(|e| match e.archive.as_str() {
                    "data_win64/patch2.fat" => 3,
                    "data_win64/patch.fat" => 2,
                    "data_win64/common.fat" => 1,
                    _ => 0,
                })
                .with_context(|| path.clone())?;
            let paint = parse(&e.read(root)?, format!("{}#{id:016x} {path}", e.archive))?;
            ensure!(paint.name.contains("Night") == (theme == "night"));
            palettes
                .entry(theme.into())
                .or_default()
                .insert(layer.into(), paint);
        }
    }
    Ok(palettes)
}

#[test]
fn stored_channels_are_display_values() {
    // Every flat colour in the reference screenshot equals stored * 255.
    let day = |v: [f32; 3]| css(v.map(display));
    assert_eq!(day([0.806952, 0.806952, 0.806952]), "#cecece"); // land
    assert_eq!(day([0.630757, 0.854993, 0.679543]), "#a1daad"); // parks
    assert_eq!(day([0.745404, 0.737911, 0.730461]), "#bebcba"); // buildings
    assert_eq!(day([0.64448, 0.64448, 0.64448]), "#a4a4a4"); // landmarks
    assert_eq!(day([0.9559739, 0.9559739, 0.9559739]), "#f4f4f4"); // roads
    assert_eq!(day([0.973445, 0.8962699, 0.83076996]), "#f8e5d4"); // park roads / piers
    assert_eq!(day([0.9822509, 0.887923, 0.56471205]), "#fae290"); // highway
    assert_eq!(day([0.96468693, 0.53948, 0.48515]), "#f68a7c"); // red band
    assert_eq!(day([0.467784, 0.467784, 0.467784]), "#777777"); // borders
    assert_eq!(day([0.502886, 0.86315703, 0.99110204]), "#80dcfd"); // water plane
    assert_eq!(css([-0.5, 1., 7.].map(display)), "#00ffff");
    assert!(parse(&[0; 100], String::new()).is_err());
}
