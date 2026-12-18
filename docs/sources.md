# Sources

- https://github.com/gibbed/Gibbed.Disrupt at `8c41fe50fabf2eb5673919ef6b5fff1c09186381`, zlib license. Inspected BigFileV5.cs, Big/EntrySerializerV11.cs, CompressionSchemeV6.cs, Hashing/FNV1a64.cs and EntryDecompression.cs. The latter throws NotImplementedException for LZ4LW. This Rust decoder was developed from local observations. No third-party executable run.
- https://github.com/gibbed/WD2FileLists at `75ba4d8b5cddcecd53d0a89e519879336ac82293`, linked by that project's submodule. No redistribution license established; optional lookup metadata in ignored `temporary/names`, not bundled. Only hash-matched paths identify installed resources. No external map geometry.
- https://github.com/rootCBR/DisruptManager checked for codec sources; no usable implementation found. Not used by the build.
- Cargo.lock pins crates. In particular [i_overlay](https://github.com/iShape-Rust/iOverlay) 9.3.0 (MIT or Apache-2.0) handles planar boolean operations. [Inkscape](https://inkscape.org/) is an external renderer invoked only for previews. No native game library is loaded.

The original Rust sources, docs and theme configuration are separate from all installation content. Keep cache, extracted resources, inventories, generated derivatives and third-party checkouts local.
