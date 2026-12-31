# Credits and distribution terms

The [MIT license](LICENSE) covers original Open Map Video code and original assets identified as MIT. Maps, third-party libraries, fonts, models, imagery and the separate encoder retain their own terms. Keep their notices with redistributed copies.

## Esri and data providers

- [World Imagery](https://server.arcgisonline.com/ArcGIS/rest/services/World_Imagery/MapServer) — Source: Esri, Vantor, Earthstar Geographics, and the GIS User Community.
- [Light Gray Canvas](https://server.arcgisonline.com/ArcGIS/rest/services/Canvas/World_Light_Gray_Base/MapServer), [Dark Gray Canvas](https://server.arcgisonline.com/ArcGIS/rest/services/Canvas/World_Dark_Gray_Base/MapServer), their reference layers and [World Boundaries and Places](https://server.arcgisonline.com/ArcGIS/rest/services/Reference/World_Boundaries_and_Places/MapServer) — Esri, HERE, Garmin, © OpenStreetMap contributors, and the GIS user community.
- Terrain may include reference labels from Esri. See [all service endpoints and credits](docs/licenses/map-sources.txt).

Esri and its licensors retain rights in their imagery. Credits can vary by location and zoom. Keep attribution visible and check the credits for the area you use. Consult the [Esri agreement](https://www.esri.com/en-us/legal/terms/full-master-agreement) and [static map guidance](https://doc.esri.com/en/arcgis-online/latest/reference/static-maps.html). The MIT license grants no right to access, cache, redistribute or publish third-party imagery. Check applicable permissions for animated and commercial uses before sharing a video. Do not distribute a local tile cache.

## Other sources

- Terrain: Mapzen elevation data, including USGS SRTM/GMTED and NOAA ETOPO1 ([sources and credits](https://github.com/tilezen/joerd/blob/master/docs/attribution.md)). Labels © Esri.
- Streets, Detailed and Waterways styles: [OpenFreeMap](https://openfreemap.org/) · © OpenMapTiles · © OpenStreetMap contributors ([copyright](https://www.openstreetmap.org/copyright)).
- Colour icons (animals, military, places, economy, people, maps): Noto Emoji © Google LLC (Apache 2.0). Interface and line icons: Phosphor Icons (MIT). Country flags: flag-icons by Panayiotis Lipiridis (MIT).
- Bundled maps: the country outlines and the Myanmar states, districts and townships were made for Open Map Video (MIT). Thailand provinces and places: Natural Earth (public domain). Roads © OpenStreetMap contributors (ODbL). Thailand districts: Royal Thai Survey Department, OCHA ROAP, via geoBoundaries (CC BY 3.0 IGO).
- App icon: original design by the Open Map Video author (MIT).
- Fonts: IBM Plex and Noto Sans Thai and Myanmar (SIL Open Font License 1.1).
- Video encoding: macOS and Windows bundle FFmpeg with source and notices. Linux uses the system FFmpeg package.
- Person masks on Windows: PP-HumanSeg (Apache 2.0).

## Software and assets

The [dependency inventory](docs/licenses/rust-crates.txt) records Rust crate versions and license texts. [Installer template credits](scripts/nsis/LICENSE-MIT) cover the adapted NSIS script. See the [PP-HumanSeg notice](docs/licenses/pphumanseg.txt) for model provenance and file hash. [Additional notices](docs/licenses/) include egui fonts and icon sources.

On Linux, the package manager supplies FFmpeg separately. See `/usr/share/doc/ffmpeg/copyright` for the terms of the installed build.

On macOS and Windows, FFmpeg runs as a separate executable under the GNU LGPL 2.1 or later. Its libraries include libvpx and Opus. See [rebuilding the encoder](docs/BUILD.md) and the [FFmpeg distribution checklist](https://ffmpeg.org/legal.html). The release companion archive contains source, build settings and notices. The installed copies are in `ffmpeg-sources` and `ffmpeg-notices` under the app's Resources folder on macOS or beside the executable on Windows. Keep the matching sources available with each binary distribution.

Tangent generation uses [bevy_mikktspace](https://github.com/bevyengine/bevy_mikktspace); its [third-party notice](docs/licenses/bevy_mikktspace.txt) retains the MikkTSpace and MIT notices.
Wavefront mesh parsing uses tobj. [tobj notice](docs/licenses/tobj.txt)
FBX scene parsing uses ufbx. [ufbx notice](docs/licenses/ufbx.txt)
COLLADA XML parsing uses roxmltree. [roxmltree notice](docs/licenses/roxmltree.txt)
7z archive import uses sevenz-rust2 and lzma-rust2. [Apache 2.0 license](docs/licenses/sevenz-rust2.txt)
RAR archive import uses rars. [Apache 2.0 license](docs/licenses/rars.txt)
Bundled Thai and Burmese fonts use the SIL Open Font License. [Noto Sans Thai notice](docs/licenses/noto-sans-thai.txt) · [Noto Sans Myanmar notice](docs/licenses/noto-sans-myanmar.txt)

Bundled road routing and route alignments use OpenStreetMap under ODbL 1.0. The bundled atlas, Thailand provinces and place names use public-domain Natural Earth data. [OpenStreetMap road data notice](docs/licenses/osm-regional-roads.txt) · [Natural Earth notice](docs/licenses/natural-earth-places.txt) · [IBM Plex font license](docs/licenses/ibm-plex.txt)

Terrain uses Mapzen Terrain Tiles from the AWS Open Data Registry. Open Map Video converts elevation values to shaded colours. [Terrain dataset](https://registry.opendata.aws/terrain-tiles/) · [Source attribution and terms](https://github.com/tilezen/joerd/blob/master/docs/attribution.md)

Streets, Detailed and Waterways render layers from OpenFreeMap tiles and cache the rendered tiles for offline use. The map data is credited to OpenFreeMap, © OpenMapTiles and © OpenStreetMap contributors. These styles and Satellite use bundled Natural Earth place names. Run `python3 scripts/build-world-labels.py` to regenerate the index. [OpenFreeMap](https://openfreemap.org/) · [OpenMapTiles schema](https://openmaptiles.org/docs/schema/) · [OpenStreetMap copyright](https://www.openstreetmap.org/copyright)
