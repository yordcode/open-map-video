"""Pack Noto Emoji SVGs (github.com/googlefonts/noto-emoji, see docs/licenses/noto-emoji.txt)
into assets/animal-icons.json.gz, assets/military-icons.json.gz and assets/place-icons.json.gz
as [key, name, svg, tags] rows (place icons add a fifth field, their category), like
assets/country-flags.json.gz.

Usage: python3 -I scripts/build-animal-icons.py <empty download dir>
"""
import gzip
import json
import pathlib
import sys
import urllib.request

SOURCE = "https://raw.githubusercontent.com/googlefonts/noto-emoji/main/2D/svg/emoji_u{}.svg"

# (codepoints, name, extra search words)
ANIMALS = [
    # mammals
    ("1f412", "Monkey", "primate macaque"),
    ("1f98d", "Gorilla", "ape primate"),
    ("1f9a7", "Orangutan", "ape primate"),
    ("1f415", "Dog", "pet"),
    ("1f43a", "Wolf", "wild dog"),
    ("1f98a", "Fox", ""),
    ("1f99d", "Raccoon", ""),
    ("1f408", "Cat", "pet"),
    ("1f981", "Lion", "big cat"),
    ("1f405", "Tiger", "big cat wildlife"),
    ("1f406", "Leopard", "big cat panther"),
    ("1f40e", "Horse", ""),
    ("1f993", "Zebra", ""),
    ("1f98c", "Deer", "sambar"),
    ("1f9ac", "Bison", "gaur banteng"),
    ("1f402", "Ox", "bull cattle"),
    ("1f403", "Water buffalo", "buffalo farm"),
    ("1f404", "Cow", "cattle farm"),
    ("1f416", "Pig", "farm"),
    ("1f417", "Boar", "wild pig"),
    ("1f40f", "Ram", "sheep"),
    ("1f411", "Sheep", "farm"),
    ("1f410", "Goat", "farm"),
    ("1f42a", "Camel", "dromedary"),
    ("1f999", "Llama", ""),
    ("1f992", "Giraffe", ""),
    ("1f418", "Elephant", "asian elephant wildlife"),
    ("1f98f", "Rhinoceros", "rhino"),
    ("1f99b", "Hippopotamus", "hippo"),
    ("1f401", "Mouse", "rodent"),
    ("1f400", "Rat", "rodent"),
    ("1f407", "Rabbit", "hare"),
    ("1f43f", "Chipmunk", "squirrel"),
    ("1f9ab", "Beaver", ""),
    ("1f994", "Hedgehog", ""),
    ("1f987", "Bat", ""),
    ("1f43b", "Bear", "sun bear"),
    ("1f428", "Koala", ""),
    ("1f43c", "Panda", ""),
    ("1f9a5", "Sloth", ""),
    ("1f9a6", "Otter", ""),
    ("1f9a8", "Skunk", ""),
    ("1f998", "Kangaroo", ""),
    ("1f9a1", "Badger", ""),
    ("1f43e", "Paw prints", "tracks footprints"),
    # birds
    ("1f983", "Turkey", "bird"),
    ("1f414", "Chicken", "bird hen farm"),
    ("1f413", "Rooster", "bird cock"),
    ("1f425", "Chick", "bird baby"),
    ("1f426", "Bird", ""),
    ("1f427", "Penguin", "bird"),
    ("1f54a", "Dove", "bird peace pigeon"),
    ("1f985", "Eagle", "bird raptor"),
    ("1f986", "Duck", "bird"),
    ("1f9a2", "Swan", "bird"),
    ("1f989", "Owl", "bird"),
    ("1f9a9", "Flamingo", "bird"),
    ("1f99a", "Peacock", "bird peafowl myanmar"),
    ("1f99c", "Parrot", "bird"),
    ("1fabf", "Goose", "bird"),
    # reptiles and amphibians
    ("1f438", "Frog", "amphibian"),
    ("1f40a", "Crocodile", "reptile"),
    ("1f422", "Turtle", "reptile tortoise"),
    ("1f98e", "Lizard", "reptile gecko"),
    ("1f40d", "Snake", "reptile cobra python"),
    # sea life
    ("1f40b", "Whale", "sea marine"),
    ("1f42c", "Dolphin", "sea marine irrawaddy"),
    ("1f9ad", "Seal", "sea marine"),
    ("1f41f", "Fish", "sea river"),
    ("1f420", "Tropical fish", "sea reef"),
    ("1f421", "Blowfish", "pufferfish sea"),
    ("1f988", "Shark", "sea marine"),
    ("1f419", "Octopus", "sea marine"),
    ("1f41a", "Shell", "sea spiral"),
    ("1fab8", "Coral", "reef sea"),
    ("1fabc", "Jellyfish", "sea marine"),
    ("1f980", "Crab", "sea"),
    ("1f99e", "Lobster", "sea"),
    ("1f990", "Shrimp", "prawn sea"),
    ("1f991", "Squid", "sea"),
    ("1f9aa", "Oyster", "sea pearl"),
    # insects and bugs
    ("1f40c", "Snail", ""),
    ("1f98b", "Butterfly", "insect"),
    ("1f41b", "Caterpillar", "bug insect"),
    ("1f41c", "Ant", "insect"),
    ("1f41d", "Honeybee", "bee insect"),
    ("1fab2", "Beetle", "insect"),
    ("1f41e", "Ladybird", "lady beetle insect"),
    ("1f997", "Cricket", "grasshopper insect"),
    ("1fab3", "Cockroach", "insect"),
    ("1f577", "Spider", ""),
    ("1f982", "Scorpion", ""),
    ("1f99f", "Mosquito", "insect malaria dengue"),
    ("1fab0", "Fly", "insect"),
    ("1fab1", "Worm", ""),
]

MILITARY = [
    ("1f4a3", "Bomb", "explosive airstrike"),
    ("1fa96", "Military helmet", "soldier army troops"),
    ("1f396", "Military medal", "award honour"),
    ("1f4a5", "Explosion", "blast strike collision"),
    ("1f525", "Fire", "burning arson"),
    ("2694", "Crossed swords", "battle clash fighting"),
    ("1f5e1", "Dagger", "knife attack"),
    ("1f6e1", "Shield", "defence"),
    ("1f680", "Rocket", "missile launch"),
    ("1f681", "Helicopter", "air"),
    ("2708", "Airplane", "aircraft air"),
    ("1f6e9", "Small airplane", "aircraft light"),
    ("1fa82", "Parachute", "airborne drop"),
    ("1f6a8", "Siren", "alarm alert emergency"),
    ("1f6a9", "Marker flag", "position triangular"),
    ("1f3f4", "Black flag", "armed group"),
    ("1f3f3", "White flag", "surrender ceasefire truce"),
    ("2622", "Radioactive", "nuclear radiation"),
    ("2620", "Skull and crossbones", "danger death poison"),
    ("26a0", "Warning", "danger caution"),
    ("1f3af", "Direct hit", "target bullseye"),
    ("1f4e1", "Satellite dish", "radar antenna signals"),
    ("1f6f0", "Satellite", "space surveillance"),
    ("1f9e8", "Dynamite", "explosive firecracker"),
    ("1fa79", "Bandage", "wounded injured medical"),
    ("1f691", "Ambulance", "medical evacuation"),
    ("1f692", "Fire engine", "firefighters"),
    ("1f6a2", "Ship", "navy vessel"),
    ("1faa6", "Headstone", "grave memorial casualties"),
    ("1f9ed", "Compass", "navigation"),
]

PB, EI, ET, NE = "Places & Buildings", "Energy & Industry", "Economy & Trade", "Nature & Ecology"
PS = "People & Society"
MN = "Maps & Navigation"
# (codepoints, name, extra search words, category)
PLACES = [
    ("1f3e0", "Home", "house dwelling", PB),
    ("1f3e1", "House with garden", "home dwelling", PB),
    ("1f3d8", "Village", "houses settlement community", PB),
    ("1f6d6", "Hut", "village bamboo shelter", PB),
    ("1f3da", "Ruined house", "abandoned destroyed derelict", PB),
    ("1f3db", "Government building", "parliament ministry court classical", PB),
    ("1f3e2", "Office tower", "business building", PB),
    ("1f3d9", "Cityscape", "city skyline urban", PB),
    ("1f3d7", "Construction site", "building crane construction", PB),
    ("1f309", "Bridge at night", "bridge river crossing", PB),
    ("1f693", "Police car", "police station patrol", PB),
    ("1f46e", "Police officer", "police station", PB),
    ("26cf", "Pick", "mining pickaxe mine", EI),
    ("2692", "Hammer and pick", "mining mine tools", EI),
    ("1faa8", "Rock", "stone quarry ore jade", EI),
    ("1f48e", "Gem stone", "jade ruby sapphire gemstone mining", EI),
    ("1fa99", "Coin", "gold money", ET),
    ("1f6e2", "Oil drum", "oil barrel petroleum fuel", EI),
    ("26fd", "Fuel pump", "gas petrol station", EI),
    ("26a1", "High voltage", "electricity power grid", EI),
    ("1f50c", "Electric plug", "electricity power", EI),
    ("1f50b", "Battery", "electricity energy storage", EI),
    ("1f3ed", "Factory", "industry plant", EI),
    ("1f6a7", "Roadworks", "construction barrier", EI),
    ("1f69c", "Tractor", "farm agriculture", ET),
    ("1f4b0", "Money bag", "money wealth revenue", ET),
    ("1f4b5", "Banknote", "money cash dollar", ET),
    ("1f3e6", "Bank building", "bank finance", ET),
    ("1f4c8", "Rising chart", "growth economy increase", ET),
    ("1f4c9", "Falling chart", "decline economy decrease", ET),
    ("1f4e6", "Package", "trade goods cargo", ET),
    ("1f69a", "Delivery truck", "trade cargo transport", ET),
    ("1f332", "Evergreen tree", "forest pine", NE),
    ("1f333", "Tree", "forest deciduous", NE),
    ("1fab5", "Timber", "wood logging deforestation", NE),
    ("1f33e", "Rice", "paddy crop agriculture harvest", NE),
    ("1f331", "Seedling", "reforestation planting sprout", NE),
    ("1f30a", "Wave", "water flood sea", NE),
    ("1f3de", "National park", "protected area reserve", NE),
    ("26f0", "Mountain", "hill peak", NE),
    ("267b", "Recycling", "recycle waste environment", NE),
    # people, for infographics
    ("1f468", "Man", "male adult", PS),
    ("1f469", "Woman", "female adult", PS),
    ("1f9d1", "Person", "adult", PS),
    ("1f466", "Boy", "child male youth", PS),
    ("1f467", "Girl", "child female youth", PS),
    ("1f9d2", "Child", "children kid youth", PS),
    ("1f476", "Baby", "infant newborn", PS),
    ("1f474", "Older man", "elderly senior aged", PS),
    ("1f475", "Older woman", "elderly senior aged", PS),
    ("1f46a", "Family", "household parents children", PS),
    ("1f468_200d_1f469_200d_1f467_200d_1f466", "Family of four", "household parents children", PS),
    ("1f46b", "Couple", "man woman", PS),
    ("1f465", "Population", "people group crowd community", PS),
    ("1f9d1_200d_1f33e", "Farmer", "agriculture farming", PS),
    ("1f469_200d_1f33e", "Woman farmer", "agriculture female", PS),
    ("1f468_200d_1f33e", "Man farmer", "agriculture male", PS),
    ("1f9d1_200d_1f393", "Student", "youth education school", PS),
    ("1f9d1_200d_1f3eb", "Teacher", "education school", PS),
    ("1f9d1_200d_2695", "Health worker", "doctor nurse medical", PS),
    ("1f477", "Construction worker", "labour builder", PS),
    ("1f9d1_200d_1f3ed", "Factory worker", "labour industry", PS),
    ("1f9d1_200d_1f4bc", "Office worker", "employment business", PS),
    ("1f9d1_200d_1f692", "Firefighter", "emergency", PS),
    ("1f930", "Pregnant woman", "maternal health", PS),
    ("1f9d1_200d_1f9bd", "Wheelchair user", "disability", PS),
    ("1f6b6", "Walking person", "pedestrian migration", PS),
    ("2642", "Male sign", "male gender", PS),
    ("2640", "Female sign", "female gender", PS),
    ("1f6b9", "Men", "male sign", PS),
    ("1f6ba", "Women", "female sign", PS),
    ("1f91d", "Handshake", "agreement cooperation", PS),
    ("1f5e3", "Speaking head", "speech voice", PS),
    ("1f64b", "Raising hand", "volunteer vote", PS),
    # maps and navigation
    ("1f5fa", "World map", "map atlas", MN),
    ("1f30d", "Globe Europe Africa", "globe world earth", MN),
    ("1f30e", "Globe Americas", "globe world earth", MN),
    ("1f30f", "Globe Asia Australia", "globe world earth", MN),
    ("1f310", "Globe with meridians", "globe grid latitude longitude", MN),
    ("1f4cd", "Round pin", "pin location marker", MN),
    ("1f4cc", "Pushpin", "pin location marker", MN),
    ("1f9ed", "Compass", "navigation north bearing", MN),
    ("2b06", "North", "up arrow north direction", MN),
    ("1f3c1", "Finish flag", "chequered destination route end", MN),
    ("1f6e3", "Motorway", "road highway route", MN),
    ("1f6e4", "Railway track", "rail route train", MN),
    ("1f3d4", "Snow-capped mountain", "peak summit terrain", MN),
    ("1f30b", "Volcano", "terrain eruption", MN),
    ("1f3dd", "Desert island", "island coast", MN),
    ("1f3dc", "Desert", "terrain arid", MN),
    ("1f3d6", "Beach", "coast shore", MN),
    ("1f3d5", "Campsite", "camping tent", MN),
    ("1f52d", "Telescope", "lookout observation", MN),
    ("1f50d", "Magnifier", "zoom search inset", MN),
    ("1f4cf", "Straight ruler", "measure distance scale", MN),
    ("1f4d0", "Set square", "measure survey", MN),
]

SETS = [
    ("animal-icons.json.gz", "animal", ANIMALS),
    ("military-icons.json.gz", "military", MILITARY),
    ("place-icons.json.gz", "noto", PLACES),
]


def main(download: pathlib.Path) -> None:
    for archive, prefix, items in SETS:
        pack(download, archive, prefix, items)


def pack(download: pathlib.Path, archive: str, prefix: str, items) -> None:
    rows = []
    for code, name, tags, *category in items:
        target = download / f"{code}.svg"
        if not target.exists():
            urllib.request.urlretrieve(SOURCE.format(code), target)
        svg = target.read_text(encoding="utf-8")
        if "<svg" not in svg or not svg.rstrip().endswith("</svg>"):
            raise SystemExit(f"{code} is not an SVG")
        slug = name.lower().replace(" ", "-")
        rows.append([f"{prefix}:{slug}", name, svg, tags, *category])
    out = pathlib.Path(__file__).resolve().parent.parent / "assets" / archive
    out.write_bytes(gzip.compress(json.dumps(rows, separators=(",", ":")).encode(), 9, mtime=0))
    print(f"{archive}: {len(rows)} icons, {out.stat().st_size} bytes")


if __name__ == "__main__":
    main(pathlib.Path(sys.argv[1]))
