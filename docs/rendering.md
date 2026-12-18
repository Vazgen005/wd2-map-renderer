# Rendering

Bridge crossings use the original road surfaces. Inferred bridge overlays are available in the geometry exports only.

Piers and inland paths share `park-roads`. For the generated `borders` layer, omit a component if an outer vertex lies in water and no outer vertex matches a native border endpoint within 0.4 units per axis. This is a geometric heuristic, not a game object label. Fills are preserved. See `output/debug/coast1-after.png` and `coast2-after.png` for the two verified locations.

Painter order: `background`, `water`, `land`, `parks`, `coastlines`, `buildings`, `landmarks`, `casings`, `park-roads`, `railways`, `roads`, `four-lanes`, `borders`, `raw-borders`, `spawn-points`. Where roads overlap four-lane surfaces, mesh depth controls visibility. Export `four-lanes` alone for complete unobscured highway geometry. `raw-borders` contains the original independent segments (called `strokes` in the model and `borders` in GeoJSON) and is hidden unless explicitly selected. `spawn-points` is hidden except in debug or explicit selections. Circles retain game IDs and Z; the larger radius marks WorldStart.

Themes: day (light), night (dark), tactical, print, monochrome, blueprint and debug. Day/night draw `borders` over the fills using closed road outlines and exposed upper crossing edges. Casings and coastline strokes are hidden for these themes unless explicitly selected. The [day palette](screenshot-colors.md) uses sampled display RGB and a fitted water gradient. Night uses material channels and water opacity over the configured background. Debug distinguishes material categories. `--debug-metadata` adds contributing sources for polygons and separates stroke segments. Source membership is per material, not exact per triangle. `--compact` combines paths within layer targets. SVG validation is specific to these linear paths: parse XML, viewBox, IDs, circles and path instructions; reject embedded images/scripts and nonfinite numbers. It does not certify arbitrary SVG.

|Detail|Decimals|Snap grid|
|---|---:|---:|
|raw|8|off|
|ultra|3|off|
|high|2|0.1|
|medium|1|0.5|
|low|1|2|

Override with `--precision` and `--grid`. Raw still uses a polygon union. Use ultra for editing. A browser displays a large intrinsic canvas; zoom out or open the PNG for an overview.
