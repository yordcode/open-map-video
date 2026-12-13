#!/usr/bin/env python3
"""Build simplified Myanmar and Thailand linework for the offline atlas.

Run with uv run --with 'osmium==4.3.0' python scripts/build-regional-road-map.py
followed by an output path and both Geofabrik extracts.
"""

import argparse
import gzip
import json
from pathlib import Path

import osmium


class RoadMap(osmium.SimpleHandler):
    def __init__(self):
        super().__init__()
        self.major = []
        self.secondary = []

    def way(self, way):
        highway = way.tags.get("highway", "").removesuffix("_link")
        if highway not in {"motorway", "trunk", "primary", "secondary"}:
            return
        if way.tags.get("area") == "yes":
            return
        lines = self.secondary if highway == "secondary" else self.major
        points = []
        for node in way.nodes:
            if node.location.valid():
                points.append([round(node.lon, 5), round(node.lat, 5)])
            else:
                self.add_line(lines, points)
                points = []
        self.add_line(lines, points)

    @staticmethod
    def add_line(lines, points):
        if len(points) < 2:
            return
        simplified = [points[0]]
        for point in points[1:-1]:
            dx = point[0] - simplified[-1][0]
            dy = point[1] - simplified[-1][1]
            if dx * dx + dy * dy >= 0.00012 ** 2:
                simplified.append(point)
        if simplified[-1] != points[-1]:
            simplified.append(points[-1])
        if len(simplified) > 1:
            lines.append(simplified)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path)
    parser.add_argument("extracts", nargs=2, type=Path)
    args = parser.parse_args()
    roads = RoadMap()
    for extract in sorted(args.extracts):
        roads.apply_file(str(extract), locations=True, idx="flex_mem")
    data = json.dumps([roads.major, roads.secondary], separators=(",", ":")).encode()
    args.output.write_bytes(gzip.compress(data, compresslevel=6, mtime=0))
    print(f"{len(roads.major):,} major and {len(roads.secondary):,} secondary road paths")


if __name__ == "__main__":
    main()
