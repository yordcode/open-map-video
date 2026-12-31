# Release notes

## 1.0.2 — 31 December 2026

- Fixed stray lines that could stretch across the map from sharp corners in country and area borders.
- Fixed border rendering for tiny islands that shrink to a single point when zoomed out.
- Existing projects use the fix automatically. You can keep your current layers.

## 1.0.1 — 14 December 2026

- Use the − and + buttons in the top-right corner of the map to zoom out or in.
- Pinch or scroll over the map while editing a layer, including when typing in a text box.
- Zooming pauses playback so the camera stays where you put it.

## 1.0.0

Create and export animated maps on macOS and Windows. The editor includes a timeline with multiple objects per track, camera moves, route animation, text editing on the map, media overlays, weather effects and 3D models.

- Build a scene with Satellite, Streets, Light, Dark, Terrain, Waterways or Detailed maps. Use bundled imagery and regional data offline.
- Import geographic files and plan routes using the included Myanmar and Thailand road network.
- Save editable `.omv` files and portable bundles. Export MP4, WebM and GIF in landscape, portrait or square layouts.

### Distribution and limitations

- [Installation and checksums](docs/INSTALL.md) cover Apple silicon, Windows ARM64 and Windows x64. These builds are unsigned by a verified publisher. The Mac app is not notarized.
- Windows x64 was tested under emulation in Windows 11 on Arm. Native Intel/AMD Windows hardware and a fresh internet download have not been validated.
- Offline maps have less detail at close zoom. Check [map credits and terms](THIRD_PARTY.md) before publishing footage.
- The separate [FFmpeg](https://ffmpeg.org/) executable uses LGPL 2.1 or later. Matching source archives and notices are included with the installers. The companion archive adds [rebuild instructions](docs/BUILD.md).
