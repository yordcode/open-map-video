<p align="center">
  <img src="assets/icons/app.png" width="96" alt="">
</p>

<h1 align="center">Open Map Video</h1>

<p align="center">
  <a href="https://github.com/yordcode/open-map-video/releases/download/untagged-8da374bc772fe933b363/Open-Map-Video_1.0.0_aarch64.dmg"><img src="site/download-macos.svg" width="184" alt="Download for macOS (Apple silicon)"></a>
  <a href="https://github.com/yordcode/open-map-video/releases/download/untagged-8da374bc772fe933b363/openmapvideo_1.0.0_x64-setup.exe"><img src="site/download-windows-x64.svg" width="184" alt="Download for Windows x64 (Intel / AMD)"></a>
  <a href="https://github.com/yordcode/open-map-video/releases/download/untagged-8da374bc772fe933b363/openmapvideo_1.0.0_arm64-setup.exe"><img src="site/download-windows-arm64.svg" width="184" alt="Download for Windows ARM64 (Arm processors)"></a>
</p>

Animate a journey, follow a river or show how a city grew. Open Map Video is a free desktop map editor for Apple silicon Macs and Windows 11. It runs locally without an account. The bundled atlas, route data and encoder let you work offline.

**[Install on macOS or Windows](docs/INSTALL.md)** · [Editor guide](docs/EDITOR.md) · [Build from source](docs/BUILD.md) · [Release notes](CHANGELOG.md)

Version 1.0 targets Apple silicon, Windows ARM64 and Windows x64. These builds have no verified publisher signature. Read the [download checks and security guidance](docs/INSTALL.md#verify-the-download) before installing.

![Open Map Video showing routes across Asia, a selected photo card, its settings and the timeline.](site/editor.jpg)

## Make a map video

1. Choose landscape, portrait or square. Find a place or zoom in on the map.
2. Draw a route, outline a region or import geographic data. Add pins, titles, callouts or media.
3. Set camera stops and arrange clips on the timeline. Preview the motion and adjust timing.
4. Save an `.omv` project or a portable bundle. Export MP4, WebM or GIF.

The project includes regional routes, roads and administrative boundaries for Myanmar and Thailand. You can also import GeoJSON, KML/KMZ, Shapefile, GPX and CSV data.

## Online and offline maps

Satellite starts with labels and country borders. Online tiles provide more detail. Without a connection, the editor uses available cached tiles, bundled NASA Blue Marble imagery and the regional atlas. High zoom levels lose detail offline. Search, routing and tile requests can reveal locations to the providers. See [online services and map behavior](docs/EDITOR.md) and [privacy and security](SECURITY.md).

## Credits

**Esri World Imagery** — Source: Esri, Vantor, Earthstar Geographics, and the GIS User Community.

**Esri Canvas and reference layers** — Esri, HERE, Garmin, © OpenStreetMap contributors, and the GIS user community.

Other sources include NASA Earth Observatory, Natural Earth, Mapzen, OpenFreeMap, OpenMapTiles and © OpenStreetMap contributors. [Full credits, permissions and licenses](THIRD_PARTY.md) apply to maps and included third-party materials. The separate FFmpeg encoder is distributed under the LGPL with its source and notices.

Developed by [Yord](https://yord.dev). Original code is available under the [MIT license](LICENSE). [Contributing](CONTRIBUTING.md) · [Report a security issue](SECURITY.md)
