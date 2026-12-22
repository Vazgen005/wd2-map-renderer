# Watch Dogs 2 Map Renderer

Render the native San Francisco map from a local **Watch Dogs 2 PC** installation into editable SVG.

Written in Rust. Runs offline after dependencies are installed. Reads game files without modifying them; the game does not need to be running.

## Features

- Real map geometry from game meshes, not traced screenshots.
- Separate land, water, parks, buildings, roads, and other editable layers.
- Day, night, blueprint, monochrome, tactical, print, and debug themes.
- Mesh-height-aware road crossings and continuous road outlines.
- SVG, local-coordinate JSON/GeoJSON, and PNG previews.
- Cached archive indexing and geometry for faster subsequent runs.

## Quick start

### Export from two directories

```sh
cargo build --release --locked
./target/release/wd2-map svg "/path/to/Watch_Dogs2" "$HOME/Maps"
```

`svg` accepts the installation directory containing `data_win64` and a
destination directory. Paths are relative to the calling directory or
absolute. It creates the destination if needed and writes only `map.svg`;
an existing file is never overwritten. The standalone executable includes
the default theme. It reads the patched archives directly, uses the system temporary directory for
intermediate data, and exports the full day map with native precision,
shared definitions and no hidden diagnostic layers.

### Orthographic day SVG with native mesh attributes

Run from the repository root. Keep the bundle local: it includes seven game
meshes alongside the matching geometry cache and decoded cloud ramp.

```sh
cargo build --release --locked
bin=target/release/wd2-map
dir=output/native-day
"$bin" build --game-root "/path/to/Watch_Dogs2" --no-loose --with-mesh --output "$dir"
"$bin" render --input "$dir/geometry.json" --mesh-dir "$dir" --detail raw --grid 0 \
  --bbox=-7896,-6352,3368,5424 --output "$dir/full.svg"
"$bin" validate "$dir/full.svg"
"$bin" render --input "$dir/geometry.json" --mesh-dir "$dir" --detail raw --grid 0 \
  --bbox=-478,107,-222,363 --output "$dir/interchange.svg"
"$bin" msaa --input "$dir/interchange.svg" --width 1024 --viewport 1920,1080 \
  --output "$dir/interchange.ppm"
```

`--no-loose` selects patched archive geometry, including revised water extents.
Use the same bundle for both render inputs. The mesh mode targets day maps at
2 or more pixels per world unit: borders expand by 0.5 units per side and
are clipped against higher surfaces. Park paths, railways, streets and
highways use interpolated world-space heights to keep higher buildings
and crossing decks visible. Water uses isolated per-channel SVG
gradients with screen blending. Each channel is assembled before blending;
gradient strokes underneath the faces prevent antialiasing gaps. Cloud
opacity gradients decoded from the SF texture form one SVG luminance mask
so that opacity is applied only once at shared edges. Nonzero compound
paths cancel shared interior edges without removing collinear vertices.
Partly hidden faces retain their original edges and use SVG clip paths;
`msaa` intersects coverage at each sample. Both `render`
and `msaa` accept `--output -` to stream SVG or binary PPM to stdout.

`msaa` reads only the resulting SVG. It implements the emitted polygon and
gradient subset, not arbitrary SVG edits, transforms or filters. It produces
opaque RGB PPM with four coverage samples per pixel and an empirical
fixed-point colour conversion. Cloud triangles use the first covered sample
for partial coverage and the pixel centre for full coverage. Default viewport
equals output size. Specify
`--viewport` only for a centered crop from a larger render target. Use tiles
for images above 8192 pixels on either axis. Standard SVG viewers can differ
in edge coverage, gradient rounding and compositing.

The standard SVG includes pairs of equal-offset stops at the water and
cloud quantization thresholds. The original knots define the editable
field; `data-step` marks derived stops for viewers. Regenerate after
changing the source material. For the day palette, `difference` paths
around the cloud mask apply opacity to the distance from the cloud grey.
The bright blue part of the water needs a second reflection. A discrete
alpha filter prevents antialiasing between the paired passes. `msaa`
evaluates the source knots and composites the original grey directly,
without replaying these viewer-specific operations.

For hardware interpolation, add `--vulkan-gradients` to `msaa` with a
fresh day mesh SVG, Python 3, NumPy, wgpu-py and a Vulkan adapter with
4× MSAA. The embedded worker receives the SVG water and cloud layers
and viewport only. Water `data-gain` values separate material multipliers
from normalized vertex colours. Rust composites the resulting samples
with the other vector layers. GPU precision is device-dependent; default
CPU rendering does not require Python.

Depth-crossing clip paths are generated for the 4 px/unit reference grid.
The exporter snaps triangle vertices before intersecting height planes;
`data-grid="1024"` marks masks whose intersections must not be snapped a
second time. For crossing faces, `data-depth` stores the original triangles
in SVG coordinates with world-space heights. `msaa` projects them onto the
current sample grid and compares interpolated D32 values at each sample.
The regular SVG path remains usable without the extra attributes. Distinct
collinear building vertices can form a visible triangle after snapping;
`data-cull="back"` defers their winding check until then. Stroke expansion
and cloud UV decompression use fused multiply-adds.

### With Nix

Run directly on Linux with flakes enabled:

```sh
nix run github:Vazgen005/wd2-map-renderer -- svg "/path/to/Watch_Dogs2" "$HOME/Maps"
```

In a checkout use `nix run . -- svg GAME_DIR OUTPUT_DIR` or `nix develop`
for the pinned Rust development shell with Inkscape.

### Portable x86-64 binaries

Download the Linux musl executable or Windows GNU `.exe` from
[Releases](https://github.com/Vazgen005/wd2-map-renderer/releases).
On Linux run `chmod +x wd2-map-linux-x86_64` before first use.
In Windows PowerShell:

```powershell
.\wd2-map-windows-x86_64.exe svg "D:\Games\Watch_Dogs2" "$HOME\Maps"
```

The SVG exporter needs no external programs. Windows uses operating system
DLLs. PNG previews and the optional Vulkan interpolation mode have separate
runtime requirements.

### With Cargo

Install a current stable Rust toolchain and Inkscape, then run:

```sh
cargo run --release --locked -- generate --game-root "/path/to/Watch_Dogs2"
```

Inkscape must be on `PATH` for PNG previews. `build` and `render` do not require it.
`Cargo.lock` pins Rust dependencies and `flake.lock` pins nixpkgs.

## Your map

Open **`output/watch-dogs-2-map-bay.svg`** for the populated Bay area, or
**`output/watch-dogs-2-map.svg`** for the complete map.
Use Inkscape's Layers and Objects panel to edit individual layers.

To show collectibles and track progress from a copied PC save, use `output/watch-dogs-2-map-bay.svg` with [wd2-collectible-map](https://github.com/Vazgen005/wd2-collectible-map).

Generation also produces editable and optimized variants, alternative themes,
individual layer SVGs, PNG previews (including 4K), geometry exports, and diagnostic reports.
SVGs are self-contained vector paths, without embedded screenshots.

## Common commands

Run these from the project directory after building:

```sh
# Regenerate everything, ignoring caches
./target/release/wd2-map generate --game-root "/path/to/Watch_Dogs2" --force

# Restyle existing geometry without reading game files
./target/release/wd2-map render --theme night --output output/night.svg

# Select layers
./target/release/wd2-map render --layers land,water,roads,four-lanes --output output/roads.svg

# Export geometry or create a preview
./target/release/wd2-map export --format geojson --output output/map.geojson
./target/release/wd2-map preview --input output/roads.svg --output output/roads.png --width 4096

# Explore the CLI
./target/release/wd2-map --help
```

`render` defaults to `output/geometry.json`, created by `build` or `generate`.
Customize colors in [`config/themes.json`](config/themes.json).
`--bbox=minX,minY,maxX,maxY` uses **source-local XY**, not coordinates displayed by an SVG editor.
Geometry is not georeferenced and does not provide routing connectivity or metric distances.

## Documentation

| Topic | Guide |
|---|---|
| Layers, styles, and SVG behavior | [Rendering](docs/rendering.md) |
| Formats and extraction | [Archives](docs/archive-format.md) · [Resources](docs/resource-formats.md) |
| Projection and road crossings | [Coordinates](docs/coordinate-system.md) · [Geometry pipeline](docs/geometry-pipeline.md) |
| Palette measurements | [Screenshot colors](docs/screenshot-colors.md) |
| Evidence and constraints | [Research journal](docs/research-journal.md) · [Limitations](docs/limitations.md) · [Sources](docs/sources.md) |
| Development and research tools | [Contributing](CONTRIBUTING.md) · [Tools](tools/README.md) |

## Troubleshooting

- **Missing installation:** `--game-root` must point to the directory containing `data_win64`, not `data_win64` itself.
- **Missing geometry:** run `build` or `generate` before `render`.
- **Missing Inkscape:** enter `nix-shell`, or install Inkscape and add it to `PATH`.
- **Stale results:** use `--force` to rebuild the local caches.
- **Blank crop:** check source-coordinate bounds and layer visibility.
- **Relative paths:** paths resolve from the working directory.

Application outputs are restricted to `output/`, `reports/`, `cache/`, and `extracted/`.
These directories, screenshots, scratch files, and build products are ignored by Git.
Only trust caches generated locally.

## Publication and game assets

This repository is intended to distribute **source, configuration, and documentation only**.
You must supply your own game installation. Do not commit extracted resources,
screenshots, generated maps, installation inventories, or third-party research checkouts.

Unofficial project; not affiliated with or endorsed by Ubisoft.
Watch Dogs and related game assets belong to their respective owners.

## License

The original project source, configuration, and documentation are licensed under
the **GNU General Public License, version 3 only** (`GPL-3.0-only`).
See [LICENSE](LICENSE) for the full terms.

This software is provided without warranty. This license does not grant rights
to game assets, screenshots, extracted resources, or third-party dependencies;
those remain subject to their respective owners' rights and licenses.
