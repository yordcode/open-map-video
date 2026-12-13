#!/usr/bin/env python3
"""Compile Geofabrik Myanmar and Thailand OSM PBF extracts for offline animation routes.

Run with uv run --with 'osmium==4.3.0' python scripts/build-regional-roads.py
followed by an output path and the two PBF paths. Do not combine unrelated extracts.
"""
import argparse
from array import array
import gzip
import hashlib
from math import floor
from pathlib import Path
import struct
import sys

import osmium

CAR, MOTORBIKE, WALK = 1, 2, 4
REGIONAL = {"motorway", "trunk", "primary", "secondary", "tertiary"}
MAIN = REGIONAL | {"unclassified", "residential"}
# Local coverage around core destinations complements the countrywide trunk
# network and keeps the embedded graph small enough for desktop distribution.
LOCAL_AREAS = [
    (95.99, 16.69, 96.36, 17.02),  # Yangon and airport
    (95.85, 21.71, 96.27, 22.12),  # Mandalay
    (95.90, 19.51, 96.31, 19.92),  # Naypyidaw
    (94.71, 21.03, 95.02, 21.36),  # Bagan
    (97.48, 16.31, 97.84, 16.68),  # Mawlamyine
    (96.89, 20.62, 97.21, 20.96),  # Taunggyi
    (100.31, 13.47, 100.93, 14.01), # Bangkok and both airports
    (98.78, 18.60, 99.13, 18.98),  # Chiang Mai
    (99.68, 19.80, 100.03, 20.09), # Chiang Rai
    (98.22, 7.75, 98.48, 8.21),    # Phuket
    (100.46, 14.27, 100.71, 14.50), # Ayutthaya
    (100.70, 12.77, 100.99, 13.11), # Pattaya
    (100.27, 6.87, 100.58, 7.15),  # Hat Yai
    (101.98, 14.82, 102.26, 15.12), # Nakhon Ratchasima
]
LOCAL_GRID = {}
for bounds in LOCAL_AREAS:
    left, bottom, right, top = bounds
    for x in range(floor(left), floor(right) + 1):
        for y in range(floor(bottom), floor(top) + 1):
            LOCAL_GRID.setdefault((x, y), []).append(bounds)


def in_local_area(node):
    if not node.location.valid():
        return False
    lon, lat = node.lon, node.lat
    return any(
        left <= lon <= right and bottom <= lat <= top
        for left, bottom, right, top in LOCAL_GRID.get((floor(lon), floor(lat)), ())
    )


CARS = MAIN | {"motorway", "living_street", "service"}
FOOT = MAIN | {"living_street", "service", "track", "pedestrian", "footway", "path", "steps"}
DENIED = {"no", "private", "customers", "delivery", "agricultural", "forestry"}
ALLOWED = {"yes", "designated", "permissive", "destination"}


def access(tags, keys, default):
    for key in keys:
        value = tags.get(key)
        if value in DENIED:
            return False
        if value in ALLOWED:
            return True
    return default


def directions(tags):
    highway = tags.get("highway", "").removesuffix("_link")
    if highway not in CARS | FOOT or tags.get("area") == "yes":
        return 0, 0
    classes = [
        (CAR, ("motorcar", "motor_vehicle", "vehicle", "access"), highway in CARS),
        (MOTORBIKE, ("motorcycle", "motor_vehicle", "vehicle", "access"), highway in CARS),
        (WALK, ("foot", "access"), highway in FOOT and tags.get("motorroad") != "yes"),
    ]
    forward = backward = 0
    for mask, keys, default in classes:
        oneway = tags.get(f"oneway:{keys[0]}")
        if mask != WALK and oneway is None:
            oneway = tags.get("oneway")
            if oneway is None and (tags.get("junction") == "roundabout" or highway == "motorway"):
                oneway = "yes"
        if oneway != "-1" and access(tags, tuple(f"{key}:forward" for key in keys) + keys, default):
            forward |= mask
        if oneway not in {"yes", "1", "true"} and access(
            tags, tuple(f"{key}:backward" for key in keys) + keys, default
        ):
            backward |= mask
    return forward, backward



class TurnRelations(osmium.SimpleHandler):
    """Extract static, single-node turns and keep their access semantics."""

    def __init__(self):
        super().__init__()
        self.turns = []
        self.intersections = {}

    def relation(self, relation):
        tags = relation.tags
        if tags.get("type") != "restriction":
            return
        pairs = {"from": [], "via": [], "to": []}
        for member in relation.members:
            if member.role in pairs:
                pairs[member.role].append((member.type, member.ref))
        if any(len(items) != 1 for items in pairs.values()):
            return
        (from_type, source), (via_type, via), (to_type, target) = (
            pairs[role][0] for role in ("from", "via", "to")
        )
        if (from_type, via_type, to_type) != ("w", "n", "w"):
            return
        excluded = {tag.strip() for tag in tags.get("except", "").split(";")}
        mode_keys = (
            (CAR, ("motorcar", "motor_vehicle", "vehicle")),
            (MOTORBIKE, ("motorcycle", "motor_vehicle", "vehicle")),
            (WALK, ("foot",)),
        )
        before = len(self.turns)
        for mode, keys in mode_keys:
            if excluded.intersection(keys):
                continue
            restriction = next(
                (tags[f"restriction:{key}"] for key in keys if f"restriction:{key}" in tags),
                tags.get("restriction", "") if mode != WALK else "",
            )
            if restriction.startswith(("no_", "only_")):
                self.turns.append((source, via, target, mode, restriction))
        if len(self.turns) != before:
            self.intersections.setdefault(source, set()).add(via)
            self.intersections.setdefault(target, set()).add(via)


class Roads(osmium.SimpleHandler):
    def __init__(self):
        super().__init__()
        self.indices = {}
        self.coordinates = array("i")
        self.edges = bytearray()
        self.intersections = {}
        self.arms = {}
        self.turns = set()

    def index(self, location, node_id):
        ordinal = self.indices.get(node_id)
        if ordinal is not None:
            return ordinal
        ordinal = len(self.coordinates) // 2
        self.coordinates.extend((round(location.lon * 1e6), round(location.lat * 1e6)))
        self.indices[node_id] = ordinal
        return ordinal

    def way(self, way):
        forward, backward = directions(way.tags)
        if not (forward | backward):
            return
        highway = way.tags.get("highway", "").removesuffix("_link")
        if highway not in REGIONAL and not any(map(in_local_area, way.nodes)):
            return
        via_nodes = self.intersections.get(way.id)
        previous = None
        previous_ref = None
        for node in way.nodes:
            if not node.location.valid():
                previous = None
                continue
            current = self.index(node.location, node.ref)
            if previous is not None and previous != current:
                self.edges.extend(struct.pack("<IIB", previous, current, forward | (backward << 4)))
                if via_nodes:
                    if node.ref in via_nodes:
                        self.arms.setdefault((way.id, node.ref), []).append((previous, forward, backward))
                    if previous_ref in via_nodes:
                        self.arms.setdefault((way.id, previous_ref), []).append((current, backward, forward))
            previous = current
            previous_ref = node.ref

    def add_turns(self, relations):
        for source, via, target, mode, restriction in relations.turns:
            incoming = {
                node for node, towards, _ in self.arms.get((source, via), ())
                if towards & mode
            }
            outgoing = {
                node for node, _, away in self.arms.get((target, via), ())
                if away & mode
            }
            if source == target and restriction.endswith("u_turn"):
                turns = [(node, node) for node in incoming & outgoing]
            elif len(incoming) == len(outgoing) == 1:
                turns = [(next(iter(incoming)), next(iter(outgoing)))]
            else:
                continue
            flags = mode | (128 if restriction.startswith("only_") else 0)
            for from_node, to_node in turns:
                self.turns.add((from_node, self.indices[via], to_node, flags))


def main():
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("output", type=Path)
    cli.add_argument("extracts", type=Path, nargs=2)
    args = cli.parse_args()
    roads = Roads()
    for extract in sorted(args.extracts):
        with extract.open("rb") as source:
            digest = hashlib.file_digest(source, "sha256").hexdigest()
        print(f"{extract.name} sha256={digest}", flush=True)
        relations = TurnRelations()
        relations.apply_file(str(extract))
        roads.intersections = relations.intersections
        roads.arms.clear()
        roads.apply_file(str(extract), locations=True, idx="flex_mem")
        roads.add_turns(relations)
        print(
            f"Road nodes: {len(roads.coordinates)//2:,}, segments: {len(roads.edges)//9:,}, "
            f"turn rules: {len(roads.turns):,}",
            flush=True,
        )
    if sys.byteorder != "little":
        roads.coordinates.byteswap()
    with args.output.open("wb") as output:
        with gzip.GzipFile(fileobj=output, mode="wb", filename="", mtime=0, compresslevel=6) as archive:
            archive.write(struct.pack("<8sII", b"OMVRD2\0\0", len(roads.coordinates)//2, len(roads.edges)//9))
            archive.write(roads.coordinates)
            archive.write(roads.edges)
            archive.write(struct.pack("<I", len(roads.turns)))
            for rule in sorted(roads.turns):
                archive.write(struct.pack("<IIIB", *rule))


if __name__ == "__main__":
    main()
