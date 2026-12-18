mod archive;
mod bridges;
mod crossings;
mod inventory;
mod material;
mod mesh;
mod model;
mod render;
mod spawn;
#[cfg(test)]
mod tests;
use anyhow::{Context, Result, ensure};
use clap::{Parser, Subcommand};
use render::{Style, preview, svg};
use serde_json::json;
use std::{
    fs,
    path::{Path, PathBuf},
};
pub fn write(path: impl AsRef<Path>, bytes: impl AsRef<[u8]>) -> Result<()> {
    let p = path.as_ref();
    safe(p)?;
    let tmp = p.with_file_name(format!(".wd2-{}.tmp", std::process::id()));
    use std::io::Write;
    fs::File::create_new(&tmp)?.write_all(bytes.as_ref())?;
    fs::rename(tmp, p)?;
    Ok(())
}
fn safe(p: &Path) -> Result<()> {
    let mut d = PathBuf::new();
    ensure!(
        p.components().next().is_some_and(|c| matches!(
            c.as_os_str().to_str(),
            Some("output" | "reports" | "cache" | "extracted")
        )),
        "use a relative project output path"
    );
    for c in p.components() {
        ensure!(matches!(c, std::path::Component::Normal(_)));
        d.push(c);
        ensure!(!d.is_symlink(), "symlink in output path");
    }
    fs::create_dir_all(p.parent().context("missing parent")?)?;
    Ok(())
}
#[derive(Parser)]
#[command(
    version,
    about = "Project local Watch Dogs 2 map meshes into editable SVG. Paths relative to project."
)]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
    #[arg(long, global = true, default_value = "..")]
    game_root: PathBuf,
    /// File under output/ or destination directory for generate
    #[arg(long, global = true)]
    output: Option<PathBuf>,
    /// day/light or night/dark use the game's map materials
    #[arg(long, global = true, default_value = "day")]
    theme: String,
    #[arg(long, global = true, value_delimiter = ',')]
    layers: Vec<String>,
    /// Source XY bounds: minX,minY,maxX,maxY
    #[arg(long, global = true, allow_hyphen_values = true)]
    bbox: Option<String>,
    #[arg(long,global=true,default_value="ultra",value_parser=["raw","ultra","high","medium","low"])]
    detail: String,
    #[arg(long, global = true)]
    precision: Option<usize>,
    /// Snap grid in local units (0 disables)
    #[arg(long, global = true)]
    grid: Option<f64>,
    #[arg(long, global = true)]
    debug_metadata: bool,
    /// Ignore loose files under data_win64 (normally they override archives)
    #[arg(long, global = true)]
    no_loose: bool,
    #[arg(long, global = true)]
    force: bool,
}
#[derive(Subcommand)]
enum Cmd {
    /// Inventory all installed files except this project
    Scan,
    /// Summarize archives or inspect one FAT
    Archives {
        #[command(subcommand)]
        action: Archives,
    },
    /// Build persistent hash index and reports
    Index,
    /// Regex over names, archive paths and hex IDs
    Search { pattern: String },
    /// Read a hash or internal path and display its decoded signature
    Inspect {
        #[arg(long)]
        resource: String,
        #[arg(long)]
        archive: Option<String>,
    },
    /// Decode matching resources into extracted/ (bounded count)
    Extract {
        #[arg(long)]
        filter: String,
        #[arg(long, default_value_t = 20)]
        limit: usize,
    },
    /// Verify meshes and report candidate resources
    Analyze,
    /// Build normalized geometry and validation reports
    Build,
    /// Render from output/geometry.json without opening game files
    Render {
        #[arg(long, default_value = "output/geometry.json")]
        input: PathBuf,
        #[arg(long)]
        compact: bool,
    },
    /// Export game-local coordinates
    Export {
        #[arg(long,default_value="geojson",value_parser=["geojson","json"])]
        format: String,
    },
    /// Render SVG through Inkscape
    Preview {
        #[arg(long)]
        input: PathBuf,
        #[arg(long, default_value_t = 4096)]
        width: u32,
    },
    /// Check generated SVG syntax, IDs and finite geometry
    Validate { input: PathBuf },
    /// Run scan, index, build, render and validate
    Generate,
}
#[derive(Subcommand)]
enum Archives {
    List,
    Inspect { path: PathBuf },
}
impl Cli {
    fn style(&self) -> Result<Style<'_>> {
        let bbox = self
            .bbox
            .as_ref()
            .map(|s| -> Result<model::Bounds> {
                let v = s
                    .split(',')
                    .map(str::parse::<f64>)
                    .collect::<std::result::Result<Vec<_>, _>>()?;
                v.try_into()
                    .map_err(|_| anyhow::anyhow!("expected 4 coordinates"))
            })
            .transpose()?;
        let (p, g) = match self.detail.as_str() {
            "raw" => (8, 0.),
            "ultra" => (3, 0.),
            "high" => (2, 0.1),
            "medium" => (1, 0.5),
            _ => (1, 2.),
        };
        let grid = self.grid.unwrap_or(g);
        let precision = self.precision.unwrap_or(p);
        ensure!(precision <= 12 && (grid == 0. || (0.000001..=100.).contains(&grid)));
        Ok(Style {
            bbox,
            theme: &self.theme,
            layers: &self.layers,
            precision,
            grid,
            debug: self.debug_metadata,
            compact: false,
        })
    }
    fn dest(&self, default: &str) -> PathBuf {
        self.output.clone().unwrap_or_else(|| default.into())
    }
}
fn main() -> Result<()> {
    std::env::set_current_dir(env!("CARGO_MANIFEST_DIR"))?;
    let start = std::time::Instant::now();
    let cli = Cli::parse();
    let style = cli.style()?;
    match &cli.cmd {
        Cmd::Validate { input } => {
            println!(
                "{} valid paths",
                render::validate(&fs::read_to_string(input)?)?
            );
            return Ok(());
        }
        Cmd::Preview { input, width } => {
            return preview(input, &cli.dest("output/preview.png"), *width);
        }
        Cmd::Render { input, compact } => {
            let m = serde_json::from_slice(&fs::read(input).context("run build first")?)?;
            svg(
                &m,
                &Style {
                    compact: *compact,
                    ..style
                },
                &cli.dest("output/map.svg"),
            )?;
            return Ok(());
        }
        Cmd::Export { format } => {
            let m: model::Model = serde_json::from_slice(&fs::read("output/geometry.json")?)?;
            return write(
                cli.dest(&format!("output/geometry.{format}")),
                if format == "json" {
                    serde_json::to_vec(&m)?
                } else {
                    serde_json::to_vec(&m.geojson())?
                },
            );
        }
        _ => {}
    }
    let root = cli.game_root.canonicalize()?;
    ensure!(
        root.join("data_win64").is_dir(),
        "missing data_win64 under {}",
        root.display()
    );
    if matches!(cli.cmd, Cmd::Scan | Cmd::Generate | Cmd::Analyze) {
        inventory::scan(&root)?;
        if matches!(cli.cmd, Cmd::Scan) {
            return Ok(());
        }
    }
    let (entries, key, hit) = inventory::load(&root, cli.force)?;
    eprintln!("{} entries, index cache hit: {hit}", entries.len());
    if matches!(cli.cmd, Cmd::Index | Cmd::Generate | Cmd::Analyze) {
        inventory::report(&root, &entries)?;
        write(
            "reports/archive_formats.md",
            include_str!("../docs/archive-format.md"),
        )?;
        if matches!(cli.cmd, Cmd::Index) {
            return Ok(());
        }
    }
    match &cli.cmd {
        Cmd::Archives { action } => {
            for file in walkdir::WalkDir::new(root.join("data_win64")).sort_by_file_name() {
                let f = file?;
                let p = f.path();
                if !p.extension().is_some_and(|s| s == "fat") {
                    continue;
                }
                let rel = p.strip_prefix(&root)?.to_string_lossy();
                if let Archives::Inspect { path } = action
                    && !p.ends_with(path)
                    && path.canonicalize().ok().as_deref() != Some(p)
                {
                    continue;
                }
                let count = entries.iter().filter(|e| e.archive == rel).count();
                println!(
                    "{rel} {count} entries {} payload bytes",
                    p.with_extension("dat").metadata()?.len()
                );
                if matches!(action, Archives::Inspect { .. }) {
                    let b = fs::read(p)?;
                    println!(
                        "version {} flags {:08x} dependencies {}",
                        archive::u(&b, 4),
                        archive::u(&b, 8),
                        archive::u(&b, 20)
                    );
                    return Ok(());
                }
            }
            ensure!(matches!(action, Archives::List), "archive not found");
            return Ok(());
        }
        Cmd::Search { pattern }
        | Cmd::Extract {
            filter: pattern, ..
        } => {
            let re = regex::RegexBuilder::new(pattern)
                .case_insensitive(true)
                .build()?;
            let mut n = 0;
            for e in &entries {
                let id = format!("{:016x}", e.id);
                if !(re.is_match(&e.name) || re.is_match(&id) || re.is_match(&e.archive)) {
                    continue;
                }
                if let Cmd::Extract { limit, .. } = cli.cmd {
                    if n >= limit {
                        break;
                    }
                    write(
                        format!("extracted/{id}-{}.bin", e.archive.replace('/', "_")),
                        e.read(&root)?,
                    )?;
                }
                println!("{id}\t{}\t{}\t{}", e.archive, e.size, e.name);
                n += 1;
            }
            ensure!(n > 0, "no matches");
            return Ok(());
        }
        Cmd::Inspect { resource, archive } => {
            let id = u64::from_str_radix(resource.trim_start_matches("0x"), 16)
                .unwrap_or_else(|_| archive::hash(resource));
            let mut found = false;
            for e in entries
                .iter()
                .filter(|e| e.id == id && archive.as_ref().is_none_or(|a| e.archive.ends_with(a)))
            {
                let b = e.read(&root)?;
                println!("{e:?} magic {:02x?}", &b[..b.len().min(24)]);
                found = true;
            }
            ensure!(found, "no matching resource");
            return Ok(());
        }
        _ => {}
    }
    let loose = !cli.no_loose;
    let cache = format!(
        "cache/geometry-v10-{key}{}.json",
        if loose { "" } else { "-archive" }
    );
    let model_hit = !cli.force && Path::new(&cache).is_file();
    let m: model::Model = if model_hit {
        serde_json::from_slice(&fs::read(&cache)?)?
    } else {
        let m = model::build(&root, &entries, loose)?;
        write(&cache, serde_json::to_vec(&m)?)?;
        m
    };
    drop(entries);
    write(
        "reports/material_colors.json",
        serde_json::to_vec_pretty(&m.materials)?,
    )?;
    write(
        "reports/world_bounds.json",
        serde_json::to_vec(&json!({"local_land_extent":m.bounds,"svg_transform":"(-x,y)"}))?,
    )?;
    write(
        "reports/coordinate_validation.json",
        serde_json::to_vec_pretty(&m.evidence)?,
    )?;
    write(
        "reports/coordinate_system.md",
        include_str!("../docs/coordinate-system.md"),
    )?;
    write(
        "reports/geometry_statistics.json",
        serde_json::to_vec_pretty(&m.counts())?,
    )?;
    let dir = cli.dest("output");
    write(dir.join("geometry.json"), serde_json::to_vec(&m)?)?;
    if !matches!(cli.cmd, Cmd::Generate) {
        return Ok(());
    }
    write(
        dir.join("geometry.geojson"),
        serde_json::to_vec(&m.geojson())?,
    )?;
    let stem = "watch-dogs-2-map";
    let file = |tag: &str| dir.join(format!("{stem}{tag}"));
    let primary = file(".svg");
    let paths = svg(&m, &style, &primary)?;
    svg(
        &m,
        &Style {
            debug: true,
            ..style
        },
        &file("-editable.svg"),
    )?;
    svg(
        &m,
        &Style {
            compact: true,
            precision: style.precision.min(2),
            ..style
        },
        &file("-optimized.svg"),
    )?;
    for theme in ["day", "night", "light", "monochrome", "blueprint", "debug"] {
        svg(
            &m,
            &Style { theme, ..style },
            &file(&format!("-{theme}.svg")),
        )?;
    }
    for k in render::ORDER {
        if !style.layers.is_empty() && !style.layers.iter().any(|v| v == k) {
            continue;
        }
        svg(
            &m,
            &Style {
                layers: &[k.into()],
                ..style
            },
            &dir.join(format!("layers/{k}.svg")),
        )?;
    }
    let focus = model::bounds(
        ["roads", "four-lanes", "park-roads"]
            .iter()
            .flat_map(|k| m.layers[*k].iter().flatten().flatten()),
    );
    let focus_path = dir.join("debug/road-extent.svg");
    svg(
        &m,
        &Style {
            bbox: Some(focus),
            ..style
        },
        &focus_path,
    )?;
    preview(&focus_path, &dir.join("debug/road-extent.png"), 1024)?;
    let [x, y, z, w] = focus;
    let pad = (w - y) * 0.065;
    let city = [x - pad, y - pad, z + pad, w + pad];
    svg(
        &m,
        &Style {
            bbox: Some(city),
            ..style
        },
        &file("-bay.svg"),
    )?;
    preview(&file("-bay.svg"), &file("-bay.png"), 2048)?;
    preview(&primary, &file("-preview.png"), 1536)?;
    preview(&file("-night.svg"), &file("-night.png"), 1536)?;
    preview(&primary, &file("-preview-4k.png"), 4096)?;
    let size = primary.metadata()?.len();
    let duration = start.elapsed().as_secs_f64();
    let vertices = m
        .layers
        .values()
        .flatten()
        .flatten()
        .map(Vec::len)
        .sum::<usize>();
    let report = json!({"theme":style.theme,"precision":style.precision,"grid":style.grid,"bbox":style.bbox,"layers":style.layers,"paths":paths,"polygon_vertices":vertices,"borders":m.strokes.len(),"spawn_points":m.spawns.len(),"seconds":duration,"svg_bytes":size,"index_cache_hit":hit,"model_cache_hit":model_hit,"sources":m.evidence,"counts":m.counts()});
    write(
        "reports/generation_report.json",
        serde_json::to_vec_pretty(&report)?,
    )?;
    let text = format!(
        "Generated {} ({size} bytes, {paths} paths) in {duration:.2}s. Model: {vertices} polygon vertices plus {} optional border segments. Local land extent {:?}. Validated XML and paths; rendered through Inkscape. See generation_report.json for mesh IDs, bounds, counts and tolerances. Cartographic surfaces only; graph connectivity, physical footprints, labels, north calibration and metric distances unresolved.\n",
        primary.display(),
        m.strokes.len(),
        m.bounds
    );
    println!("{text}");
    write("reports/final_report.md", text)
}
