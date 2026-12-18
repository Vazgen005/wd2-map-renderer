# Confirmed map XBG subset

Little endian. This reader is specific to `graphics\ingamemap\san_francisco\sanfrancisco_ingamemap_*.xbg`. Not a generic XBG importer. Header comparisons, material strings, counts, contiguous ranges and repeated vertex fields tested against the installation. `reports/coordinate_validation.json` is the run-specific evidence.

|Offset (decimal)|Type|Observation|
|---|---|---|
|0|4 bytes|MOEG|
|4|u32|0x00460089|
|24|u32|number N of materials|
|36|f32|common XY multiplier|
|68,72,80,84|f32 each|minX,minY,maxX,maxY (including clouds for water)|
|variable|u32, string, padding, u32|byte length including NUL immediately before InGameMap_ name; index after alignment to 4. **Not** string order.|

Find first descriptor D by its two words `0x018a0000,20`. These map exports repeat at 196 bytes. Verify all IDs and counts before use.

|Relative to descriptor|Type|Meaning|
|---|---|---|
|0|u32|layout with low 16-bit material slot|
|4|u32|stride 20|
|12,16,20|u32 each|triangle count, index count, first index|
|26,28|u16,u32|min and max referenced vertex|

Vertex array starts at `V=D+196*N-20`, size in bytes at V-4. Vertex +0 and +2 are signed i16 X,Y; +6 is i16 constant 1. Index array follows a u32 byte count immediately after vertices, three global u16 indices per triangle. No assumption about trailing padding or other vertex channels. Stroke exports use `0x078a0000,28`, N=1 and V=D+180. STRONGLY_SUPPORTED: triangles with two distinct projected points encode shader-expanded strokes. No width or district inference.

`minimapinfo.xml` lists seven GridElements and Z offsets, consistent with the number of exterior XBGs. `districts.lib` starts `nbCF` version 3 and contains readable internal keys. The string scan is not an object decoder. `uiingamemapzonesetting.lib` includes warning-zone and pulse settings. `roadnetwork.rnf` starts `1e 00 c1 00`; the routing format remains UNKNOWN.
