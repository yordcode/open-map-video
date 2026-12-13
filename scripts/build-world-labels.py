"""Build the offline name index from Natural Earth public domain data."""
import gzip
import json
from pathlib import Path
from urllib.request import urlopen


def properties(layer):
    url = f'https://raw.githubusercontent.com/nvkelso/natural-earth-vector/master/geojson/ne_{layer}.geojson'
    with urlopen(url) as data:
        return [item['properties'] for item in json.load(data)['features']]


countries = properties('110m_admin_0_countries')
cities = properties('10m_populated_places_simple')
labels = [(p['MIN_LABEL'], p['NAME_EN'].upper(), [p['LABEL_X'], p['LABEL_Y']])
          for p in sorted(countries, key=lambda p: p['LABELRANK'])]
labels.extend((p['min_zoom'], p['name'], [p['longitude'], p['latitude']])
              for p in sorted(cities, key=lambda p: -p['pop_max']))
labels.sort(key=lambda p: p[0])
out = Path(__file__).resolve().parents[1] / 'assets/world-labels.json.gz'
out.write_bytes(gzip.compress(json.dumps(labels, separators=(',', ':')).encode(), mtime=0))
