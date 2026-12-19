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

### With Nix

From the project directory:

```sh
nix-shell --run 'cargo run --release --locked -- generate --game-root "/path/to/Watch_Dogs2"'
```

Replace the path with your installation directory containing `data_win64`.
If this project is directly inside the game installation, omit `--game-root`.

### With Cargo

Install a current stable Rust toolchain and Inkscape, then run:

```sh
cargo run --release --locked -- generate --game-root "/path/to/Watch_Dogs2"
```

Inkscape must be on `PATH` for PNG previews. `build` and `render` do not require it.
Linux is the tested platform. `Cargo.lock` pins Rust dependencies; `shell.nix` uses your local, unpinned `<nixpkgs>`.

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
- **Moved binary:** paths currently resolve relative to the build-time project directory; rebuild after moving the project.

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
