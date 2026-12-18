# FAT5 v11

CONFIRMED on local PC pairs; little endian, byte offsets. No alignment rounding.

|Offset|Type|Meaning|
|---|---|---|
|0|u32|0x46415435|
|4|u32|11|
|8|u32|0x460601 Win64; 0x460000 generic allowed by reference|
|12|u64|archive ID per reference|
|20|u32|dependency count D|
|24|16 × D|archive/name u64 pairs per reference, skipped|
|24+16D|u32|entry count N|
|28+16D|20 × N|entries|
|28+16D+20N|u32|zero localization count required|

Entries: +0 u64 path hash, +8 u32 B, +12 u32 C, +16 u32 F. DAT byte position `4*C+(B>>30)`, length `B & 0x3fffffff`. `F>>2` decoded bytes (0 for stored); `F&3` codec. 0 stored, 2 empirical LZ4LW; other codecs not decoded. Hash lower-case backslash UTF-16 units, FNV multiply then XOR, replace top three bits with 101. Exact table consumption and payload bounds enforced.

STRONGLY_SUPPORTED subset: skip leading base-128 field; LZ4 token, extended lengths, little-endian distance extended by next byte ×8192 when ≥0xe000. Once input remaining covers output remaining use exact trailing suffix. Prefix meaning and general terminal rules UNKNOWN; use only with independent format checks. Limit 256 MiB per buffer. Seven local loose XBGs provide full byte comparisons against common. Patch2 > patch > common for map paths is a selection policy, not proof of runtime mounting.
