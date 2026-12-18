# Contributing

## Development

Use stable Rust. `nix-shell` includes Cargo, Rustfmt, Clippy, and Inkscape.

```sh
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo build --release --locked
```

The tests and GitHub CI do not require a game installation or Inkscape.
End-to-end generation requires your own PC installation:

```sh
./target/release/wd2-map generate --game-root "/path/to/Watch_Dogs2" --force
```

Inspect the resulting SVG and PNGs. For geometry changes, check bridges,
interchanges, material joins, and coastal structures. Keep regression tests small
and synthetic; do not add extracted game fixtures.

## Changes and bug reports

- Describe the behavior, reproduction command, and expected result.
- Include Rust/platform versions and whether geometry caches were rebuilt.
- For map issues, state the SVG filename and whether coordinates are SVG-editor
  positions or source XY.
- Remove local paths and identifying information from logs.
- Keep original game resources read-only. Do not upload archives, extracted
  assets, cache files, or generated maps to the source repository.
- Document evidence and uncertainty for newly decoded formats or semantics.

## Before publishing

- Include `LICENSE` and preserve existing license notices.
- Review `git status --short` and `git diff --cached` before committing.
- Confirm ignored local data is absent from the staged files.
- Run all four checks above.
- Review the repository's visibility and the rights to anything being uploaded.

Contributions to the original project code are provided under the project's
GPL-3.0-only license. Dependencies and third-party materials retain their own licenses.
