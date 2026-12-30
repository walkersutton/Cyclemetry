<div align="center">
  <img src="resources/brand/logo192.png" width="68" alt="Cyclemetry">
  <h1>Cyclemetry</h1>
  <p><strong>Open-source desktop app for creating cycling telemetry video overlays from GPS data.</strong><br>
  Import a ride, design your overlay in a live editor, and export a finished video — no subscription, no cloud.</p>

[![License: MIT](https://img.shields.io/badge/license-MIT-crimson?style=flat-square)](LICENSE)
[![macOS](https://img.shields.io/badge/macOS-supported-333?style=flat-square&logo=apple&logoColor=white)](https://cyclemetry.walkersutton.com/install)
[![Windows](https://img.shields.io/badge/Windows-supported-333?style=flat-square&logo=windows&logoColor=0078D4)](https://cyclemetry.walkersutton.com/install)
[![Linux](https://img.shields.io/badge/Linux-supported-333?style=flat-square&logo=linux&logoColor=white)](https://cyclemetry.walkersutton.com/install)

</div>

<div align="center">
  <img src="resources/demo/demo.gif" alt="Cyclemetry editor demo">
</div>

<br>

## What it does

Cyclemetry reads a GPX, FIT, or TCX ride file and renders cycling metrics — **speed, power, heart rate, elevation, cadence, gradient, and live map position** — directly into your video as a customizable overlay. Export a transparent overlay (ProRes 4444 or QuickTime Animation) for your editor, or a finished H.264 video with the overlay burned onto your footage.

**Key details:**

- Drag-and-drop overlay editor with a live preview canvas
- Template system: start from a built-in template or build your own from scratch
- Native Rust rendering pipeline — fast
- FFmpeg-based export at your chosen resolution
- Runs entirely on your machine — no account, no internet connection, no recurring cost

## Install

Download for **macOS** (Apple Silicon & Intel), **Windows**, or **Linux**:

**→ [cyclemetry.walkersutton.com/install](https://cyclemetry.walkersutton.com/install)**

## Command-line workflows

See [Headless telemetry overlays](docs/headless-overlays.md) for batch rendering,
compositing consecutive video chapters, and inspecting GoPro telemetry.

## Templates

Built-in templates give you a starting point. Drag elements, adjust colors and typography, and save your own.

<table>
  <tr>
    <td align="center"><img src="https://raw.githubusercontent.com/walkersutton/cyclemetry/main/templates/safa/preview.jpg" width="280" alt="Safa template"><br><sub>Safa</sub></td>
    <td align="center"><img src="https://raw.githubusercontent.com/walkersutton/cyclemetry/main/templates/norcal/preview.jpg" width="280" alt="NorCal template"><br><sub>NorCal</sub></td>
    <td align="center"><img src="https://raw.githubusercontent.com/walkersutton/cyclemetry/main/templates/will/preview.jpg" width="280" alt="Will template"><br><sub>Will</sub></td>
  </tr>
  <tr>
    <td align="center"><img src="https://raw.githubusercontent.com/walkersutton/cyclemetry/main/templates/jeff/preview.jpg" width="280" alt="Jeff template"><br><sub>Jeff</sub></td>
    <td align="center"><img src="https://raw.githubusercontent.com/walkersutton/cyclemetry/main/templates/crit/preview.jpg" width="280" alt="Crit template"><br><sub>Crit</sub></td>
    <td align="center"><img src="https://raw.githubusercontent.com/walkersutton/cyclemetry/main/templates/aaron/preview.jpg" width="280" alt="Aaron template"><br><sub>Aaron</sub></td>
  </tr>
</table>

## Videos

Videos made with Cyclemetry. Click any thumbnail to watch on YouTube.

<table>
  <tr>
    <td align="center">
      <a href="https://www.youtube.com/watch?v=i2vdPIfIswc">
        <img src="https://img.youtube.com/vi/i2vdPIfIswc/hqdefault.jpg" width="280" alt="Descent into Rincon">
      </a><br><sub><b>Descent into Rincon</b> · Walker Sutton</sub>
    </td>
    <td align="center">
      <a href="https://www.youtube.com/watch?v=gKugPA0xGhw">
        <img src="https://img.youtube.com/vi/gKugPA0xGhw/hqdefault.jpg" width="280" alt="Seward Park Crit">
      </a><br><sub><b>Seward Park Crit</b> · Walker Sutton</sub>
    </td>
  </tr>
  <tr>
    <td align="center">
      <a href="https://www.youtube.com/watch?v=96_nwEF-Bfc">
        <img src="https://img.youtube.com/vi/96_nwEF-Bfc/hqdefault.jpg" width="280" alt="Stunt Descent">
      </a><br><sub><b>Stunt Descent</b> · Walker Sutton</sub>
    </td>
    <td align="center">
      <a href="https://www.youtube.com/watch?v=JmavtEU6Vvo">
        <img src="https://img.youtube.com/vi/JmavtEU6Vvo/hqdefault.jpg" width="280" alt="Testing Cyclemetry">
      </a><br><sub><b>Testing Cyclemetry</b> · Paolo Tagliaferri</sub>
    </td>
  </tr>
</table>

→ **[cyclemetry.walkersutton.com/videos](https://cyclemetry.walkersutton.com/videos)** · submit your own video

## Star History

<div align="center">
<a href="https://www.star-history.com/?type=date&repos=walkersutton%2Fcyclemetry">
 <picture>
   <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/chart?repos=walkersutton/cyclemetry&type=date&theme=dark&legend=top-left&sealed_token=C_wPtdJfn-R4duwKvzICzM-Z5oamESqYb2tQ4JkTkhxxihEDmua5myAqphau9WoqW5RQLqLLqzV3qprj2-IJ7JWedYd3xrlUY93fsrlOuxM5Gd_j953g3D2uTieTtRkGnaiIWS5oCsj82P2cRqcpK-wq8Bwoz11pGYri6OdHTAzfxSF3gK_ikzrm-ere" />
   <source media="(prefers-color-scheme: light)" srcset="https://api.star-history.com/chart?repos=walkersutton/cyclemetry&type=date&legend=top-left&sealed_token=C_wPtdJfn-R4duwKvzICzM-Z5oamESqYb2tQ4JkTkhxxihEDmua5myAqphau9WoqW5RQLqLLqzV3qprj2-IJ7JWedYd3xrlUY93fsrlOuxM5Gd_j953g3D2uTieTtRkGnaiIWS5oCsj82P2cRqcpK-wq8Bwoz11pGYri6OdHTAzfxSF3gK_ikzrm-ere" />
   <img alt="Star History Chart" src="https://api.star-history.com/chart?repos=walkersutton/cyclemetry&type=date&legend=top-left&sealed_token=C_wPtdJfn-R4duwKvzICzM-Z5oamESqYb2tQ4JkTkhxxihEDmua5myAqphau9WoqW5RQLqLLqzV3qprj2-IJ7JWedYd3xrlUY93fsrlOuxM5Gd_j953g3D2uTieTtRkGnaiIWS5oCsj82P2cRqcpK-wq8Bwoz11pGYri6OdHTAzfxSF3gK_ikzrm-ere" />
 </picture>
</a>
</div>

## Developing

Local setup, resource bundling, and release steps: **[cyclemetry.walkersutton.com/developing](https://cyclemetry.walkersutton.com/developing)**

```bash
pnpm dev      # run with hot-reload
pnpm build    # full distribution build
pnpm lint     # ESLint
pnpm format   # Prettier
```

## Code signing policy

Free code signing provided by [SignPath.io](https://about.signpath.io/), certificate by [SignPath Foundation](https://signpath.org/). Team roles and the privacy policy: **[cyclemetry.walkersutton.com/code-signing](https://cyclemetry.walkersutton.com/code-signing/)**

## Contributing

Pull requests are welcome. For larger changes, open an issue first to discuss direction.
