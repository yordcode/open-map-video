#!/usr/bin/env python3
"""Redraw assets/country-flags.json.gz from lipis/flag-icons (MIT, docs/licenses/country-flags.txt).

Rows are [key, name, svg]. Keys and names stay as they are, so saved projects keep their flags;
only the drawing is taken from flag-icons' 4x3 set.
Usage: python3 -I scripts/build-country-flags.py path/to/flag-icons
"""
import gzip
import json
import pathlib
import sys
import unicodedata

# Our names where flag-icons' country.json words them differently.
CODES = {
    "Åland Islands": "ax", "British Virgin Islands": "vg", "Cape Verde": "cv",
    "Caribbean Netherlands": "bq", "Côte d'Ivoire": "ci", "Curaçao": "cw", "Europe": "eu",
    "Falkland Islands (Malvinas)": "fk", "Kingdom of Eswatini": "sz", "Macao": "mo",
    "Palestine": "ps", "Réunion": "re", "Russian Federation": "ru", "Saint Barthélemy": "bl",
    "Svalbard and Jan Mayen Islands": "sj", "Syrian Arab Republic": "sy", "Türkiye": "tr",
    "U.S. Virgin Islands": "vi", "United States": "us", "US Minor Outlying Islands": "um",
    "Vatican City": "va", "Wallis and Futuna Islands": "wf",
}


def main():
    source = pathlib.Path(sys.argv[1])
    nfc = lambda s: unicodedata.normalize("NFC", s)
    codes = {nfc(c["name"]): c["code"] for c in json.loads((source / "country.json").read_text())}
    codes.update({nfc(k): v for k, v in CODES.items()})
    out = pathlib.Path(__file__).resolve().parent.parent / "assets" / "country-flags.json.gz"
    rows = json.loads(gzip.decompress(out.read_bytes()))
    for row in rows:
        row[2] = (source / "flags" / "4x3" / f"{codes[nfc(row[1])]}.svg").read_text()
    out.write_bytes(gzip.compress(json.dumps(rows, ensure_ascii=False, separators=(",", ":")).encode(), 9, mtime=0))
    print(f"{len(rows)} flags from {source}")


if __name__ == "__main__":
    main()
