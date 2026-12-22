//! Portable, archive-only export. The only persistent output is map.svg.
use crate::{archive, model, native_map, render};
use anyhow::{Context, Result, ensure};
use std::{
    collections::{HashMap, HashSet},
    env, fs,
    io::Write,
    path::Path,
};

pub fn export(game_dir: &Path, output_dir: &Path) -> Result<()> {
    let root = game_dir
        .canonicalize()
        .with_context(|| game_dir.display().to_string())?;
    ensure!(
        root.join("data_win64").is_dir(),
        "missing data_win64 under {}",
        root.display()
    );
    let destination = env::current_dir()?.join(output_dir).join("map.svg");
    ensure!(
        !destination.is_symlink() && !destination.try_exists()?,
        "{} already exists",
        destination.display()
    );

    // The existing archive/build pipeline uses relative output paths. Isolate
    // its scratch files and optional file lists from the caller's directory.
    let scratch = tempfile::Builder::new()
        .prefix("wd2-map-")
        .tempdir_in(if cfg!(windows) {
            env::temp_dir()
        } else {
            "/tmp".into()
        })?;
    let cwd = env::current_dir()?;
    env::set_current_dir(scratch.path())?;
    let result = build(&root);
    env::set_current_dir(cwd)?;
    let svg = result?;
    fs::create_dir_all(output_dir).with_context(|| output_dir.display().to_string())?;
    let mut file =
        fs::File::create_new(&destination).with_context(|| destination.display().to_string())?;
    file.write_all(svg.as_bytes())?;
    println!("{}", destination.display());
    Ok(())
}

fn build(root: &Path) -> Result<String> {
    let dir = Path::new("output");
    let entries = archive::index(root)?;
    ensure!(!entries.is_empty(), "no game archive entries");
    let map = model::build(root, &entries, false, Some(dir))?;
    native_map::bundle_clouds(root, &entries, dir)?;
    drop(entries);
    let style = render::Style {
        theme: "day",
        layers: &[],
        bbox: Some([-7896., -6352., 3368., 5424.]),
        precision: 8,
        grid: 0.,
        debug: false,
        compact: false,
    };
    let path = dir.join("full.svg");
    render::svg_with_mesh(&map, &style, &path, Some(dir))?;
    slim(&fs::read_to_string(path)?)
}

// Scope sharing to one layer. Equal painted paths may represent distinct
// compositing operations, so only deduplicate standalone definitions.
fn slim(svg: &str) -> Result<String> {
    let doc = roxmltree::Document::parse(svg)?;
    let mut removed = vec![];
    let mut hidden = HashSet::new();
    let mut aliases = HashMap::new();
    for layer in doc
        .root_element()
        .children()
        .filter(|n| n.has_tag_name("g"))
    {
        if layer.attribute("style") == Some("display:none") {
            hidden.insert(layer.attribute("class").context("missing layer class")?);
            removed.push(layer.range());
            continue;
        }
        let mut seen = HashMap::new();
        for node in layer
            .descendants()
            .filter(|n| n.has_tag_name("linearGradient") || n.has_tag_name("clipPath"))
        {
            let id = node.attribute("id").context("missing definition ID")?;
            let key = svg[node.range()].replacen(&format!(" id=\"{id}\""), "", 1);
            if let Some(&first) = seen.get(&key) {
                let defs = node.parent().context("missing defs")?;
                ensure!(
                    defs.has_tag_name("defs")
                        && defs.children().filter(|n| n.is_element()).count() == 1,
                    "unexpected shared defs"
                );
                removed.push(defs.range());
                aliases.insert(id, first);
            } else {
                seen.insert(key, id);
            }
        }
    }
    let mut out = String::with_capacity(svg.len());
    let mut start = 0;
    for span in removed {
        out.push_str(&svg[start..span.start]);
        start = span.end;
    }
    out.push_str(&svg[start..]);
    let mut result = String::with_capacity(out.len());
    for line in out.split_inclusive('\n') {
        if line
            .strip_prefix('.')
            .and_then(|s| s.split_once('{'))
            .is_some_and(|(k, _)| hidden.contains(k))
        {
            continue;
        }
        let mut rest = line;
        while let Some((before, after)) = rest.split_once("url(#") {
            let (id, tail) = after.split_once(')').context("invalid SVG URL")?;
            result.push_str(before);
            result.push_str("url(#");
            result.push_str(aliases.get(id).copied().unwrap_or(id));
            result.push(')');
            rest = tail;
        }
        result.push_str(rest);
    }
    render::validate(&result)?;
    Ok(result)
}
