# Brand Assets

Source logo and app icon artwork for Cyclemetry.

The mark is a "C" drawn as a gauge: crimson `#DC143C` with a gray `#8A8A8A`
remainder, flat colors, no gradient. It has to read on both dark and light
backgrounds.

Treat this directory as the source of truth for brand images. Runtime delivery
copies still live where each surface expects them:

- `logo.svg` is the source vector for the logo, cropped close to the mark.
  `logo192.png`, `logo512.png`, and `cyclemetrylogo.ico` are exported from it.
- `cyclemetry-icon.svg` is the source vector for the app icon: the same paths
  with the wider margin an app icon needs. `cyclemetrylogo.png` and `logo.webp`
  are exported from it, and the `_circle_bg` and `_gh_light_bg` PNGs place it on
  a light background.
- `cyclemetry-icon-macos.svg` is the source vector for the macOS app icon: the
  mark on a dark `#1C1C1C` rounded square that follows Apple's icon grid (824 of
  1024). macOS puts icons of any other shape on a gray plate of its own.
- `app/public/logo192.png` (a copy of `logo192.png`) serves the in-app logo.
- `website/public/logo.svg` (nav logo, favicon), `logo.png`, and `favicon.ico`
  are exported from `logo.svg`.
- `src-tauri/icons/` contains generated platform icon outputs for the Tauri
  bundle.

To regenerate the in-app logo and the platform icons from the repo root:

```bash
rsvg-convert -w 192 -h 192 resources/brand/logo.svg -o resources/brand/logo192.png
cp resources/brand/logo192.png app/public/logo192.png
app/node_modules/.bin/tauri icon resources/brand/cyclemetry-icon.svg
```

`tauri icon` also writes a transparent `icon.icns`, so rebuild the macOS one
after it. Leave out the 16 and 32 px images: macOS doesn't recognize the rounded
square at those sizes and adds its gray plate, but scales down the larger images
cleanly.

```bash
set=$(mktemp -d)/icon.iconset && mkdir "$set"
render() { rsvg-convert -w "$1" -h "$1" resources/brand/cyclemetry-icon-macos.svg -o "$set/$2.png"; }
render 64 icon_32x32@2x
for s in 128 256 512; do render $s icon_${s}x$s; render $((s * 2)) icon_${s}x$s@2x; done
iconutil -c icns "$set" -o src-tauri/icons/icon.icns
```
