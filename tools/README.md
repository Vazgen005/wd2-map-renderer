# Research tools

Optional diagnostics, not required to build or render the map. Run from the
project directory using Python 3; image analysis also needs NumPy and Pillow.
Use local images and write results under the ignored `output/` directory.

| Script | Purpose |
|---|---|
| `align_screenshot.py` | Align a local screenshot with an export using water-mask overlap. |
| `local_offsets.py` | Measure residual displacement between aligned images. |
| `measure_widths.py` | Compare road and outline widths in aligned images. |
| `inspect_strokes.py` | Inspect an extracted stroke-mesh vertex layout (standard library only). |

Each script's module docstring describes its arguments. These are exploratory
utilities, not general-purpose image or binary parsers. Never run on untrusted inputs.

An optional filename dictionary can improve archive searches:

```sh
git clone https://github.com/gibbed/WD2FileLists temporary/names
git -C temporary/names checkout 75ba4d8b5cddcecd53d0a89e519879336ac82293
./target/release/wd2-map index --game-root "/path/to/Watch_Dogs2" --force
```

This third-party checkout is not bundled or covered by the project's GPL license.
