# Day map color calibration

Reference: local `output/sample.png`, 2355 × 1086. The dominant flat RGB values in the original PNG match the game's stored diffuse channels multiplied by 255 and rounded, without an additional gamma conversion. These measurements are explicit in `config/themes.json` under `day` (`light` alias).

|Layer|RGB hex|Exact pixels|
|---|---|---:|
|Land|#cecece|591338|
|Roads|#f4f4f4|304311|
|Parks|#a1daad|296740|
|Buildings|#bebcba|278215|
|Four lanes|#fae290|165237|
|Railways|#f68a7c|42966|
|Borders|#777777|39630|
|Landmarks|#a4a4a4|18059|
|Park roads and piers|#f8e5d4|14079|

Water is not flat. Fitting an RGB plane to 711681 pixels with R=100–115, G=198–210 and B=237–246 (inclusive) gives, for x and y measured from the top left as fractions of image width and height:

```
R = 105.557 + 7.608 x − 8.164 y
G = 202.050 + 5.996 x − 6.480 y
B = 240.747 + 4.027 x − 4.280 y
```

The bottom-left and top-right fitted colors round to #61c4ec and #71d0f5. The former is extrapolated across land. The SVG uses these colors directly in a screen-space gradient shared by water and background. Do not apply the material opacity again. This approximates the screenshot's water without embedding any pixels, labels or HUD markers. Night was not calibrated from the daytime screenshot.
