"""Pack Natural Earth public domain linework for the satellite overlays."""
import gzip
import json
from pathlib import Path
from urllib.request import urlopen

for name, source in [('states', 'admin_1_states_provinces_lines'), ('roads', 'roads')]:
    url = f'https://raw.githubusercontent.com/nvkelso/natural-earth-vector/master/geojson/ne_10m_{source}.geojson'
    with urlopen(url) as data:
        features = json.load(data)['features']
    lines = []
    for feature in features:
        props, geom = feature['properties'], feature['geometry']
        if not geom or (name == 'roads' and (props['scalerank'] > 5 or props['type'] == 'Ferry Route')):
            continue
        coords = geom['coordinates']
        for line in coords if geom['type'] == 'MultiLineString' else [coords]:
            lines.append([[round(x, 4), round(y, 4)] for x, y in line])
    out = Path(__file__).resolve().parents[1] / f'assets/world-{name}.json.gz'
    out.write_bytes(gzip.compress(json.dumps(lines, separators=(',', ':')).encode(), mtime=0))
