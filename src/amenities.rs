//! Amenity icons for markers: a searchable library of buildings, transport, mining, dams and hydropower,
//! geography, heritage and travel. Static icons are Phosphor glyphs or SVGs. Animated icons use
//! original vector geometry from the drawing catalogue.
use std::collections::HashMap;
use std::sync::LazyLock;

pub struct Amenity {
    /// A Phosphor glyph or a stable `svg:<id>` or `draw:<id>` key.
    pub key: &'static str,
    pub name: &'static str,
    pub category: &'static str,
    /// extra search words
    pub tags: &'static str,
}

/// Fourteen browsing categories, each big enough to scan. Old names stay searchable (`ALIASES`).
pub const CATEGORIES: &[&str] = &[
    "Places & Buildings",
    "Religion & Culture",
    "Transport",
    "Maps & Navigation",
    "Nature & Ecology",
    crate::noto_icons::ANIMALS,
    "Weather & Disasters",
    "Energy & Industry",
    "Economy & Trade",
    "People & Society",
    "Recreation & Tourism",
    "Military & Conflict",
    "Flags & Symbols",
    "Shapes",
];

/// Earlier category names and plain synonyms, so searches like "mining" still find their icons.
const ALIASES: &[(&str, &str)] = &[
    ("Places & Buildings", "buildings"),
    ("Religion & Culture", "culture history heritage religion"),
    ("Nature & Ecology", "geography nature ecology"),
    ("Weather & Disasters", "effects disasters weather"),
    (
        "Energy & Industry",
        "mining dams hydro utilities extractive industry",
    ),
    ("Economy & Trade", "commerce money"),
    ("People & Society", "people"),
    ("Recreation & Tourism", "recreation sports travel"),
    ("Military & Conflict", "military"),
    ("Flags & Symbols", "flags"),
    (crate::noto_icons::ANIMALS, "animal wildlife fauna"),
    ("Maps & Navigation", "mapping cartography map"),
];

pub(crate) const fn a(
    key: &'static str,
    name: &'static str,
    category: &'static str,
    tags: &'static str,
) -> Amenity {
    Amenity {
        key,
        name,
        category,
        tags,
    }
}

pub const AMENITIES: &[Amenity] = &[
    a(
        "svg:shape-warning",
        "Warning shape",
        "Shapes",
        "triangle warning caution pin shape",
    ),
    a(
        "svg:shape-blob",
        "Blob shape",
        "Shapes",
        "blob cloud pin shape",
    ),
    a(
        "svg:shape-hexagon",
        "Hexagon shape",
        "Shapes",
        "hexagon pin shape",
    ),
    a(
        "svg:shape-shield",
        "Shield shape",
        "Shapes",
        "shield pin shape",
    ),
    a(
        "svg:shape-rounded",
        "Rounded square shape",
        "Shapes",
        "rounded square pin shape",
    ),
    a(
        "svg:shape-moon",
        "Moon shape",
        "Shapes",
        "circle moon round pin shape",
    ),
    // Phosphor animals (line glyphs; the colour Noto animals come from `animals`)
    a("\u{E748}", "Cat", "Animals", "pet line"),
    a("\u{E74A}", "Dog", "Animals", "pet line"),
    a("\u{E72C}", "Bird", "Animals", "line"),
    a("\u{E72A}", "Fish", "Animals", "line simple"),
    a("\u{E2B0}", "Horse", "Animals", "line"),
    a("\u{EABE}", "Cow", "Animals", "cattle farm line"),
    a("\u{EAC2}", "Rabbit", "Animals", "hare line"),
    a("\u{EA6E}", "Butterfly", "Animals", "insect line"),
    a("\u{E5F4}", "Bug", "Animals", "insect line"),
    a("\u{E5F6}", "Beetle", "Animals", "insect bug line"),
    a("\u{EAB4}", "Shrimp", "Animals", "prawn line"),
    a("\u{E648}", "Paw print", "Animals", "tracks line"),
    a("\u{E9C0}", "Feather", "Animals", "bird line"),
    // maps and navigation
    a("svg:north-arrow", "North arrow", "Maps & Navigation", "north n arrow orientation"),
    a("svg:north-pointer", "North pointer", "Maps & Navigation", "north arrow orientation half"),
    a("svg:compass-rose-n", "Compass rose N", "Maps & Navigation", "compass north orientation directions"),
    a("svg:scale-bar", "Scale bar", "Maps & Navigation", "scale distance kilometres legend"),
    a("\u{E1C6}", "Compass rose", "Maps & Navigation", "compass directions north"),
    a("\u{E52E}", "North up", "Maps & Navigation", "north arrow up orientation"),
    a("\u{E0A4}", "Cardinal directions", "Maps & Navigation", "north south east west compass"),
    a("\u{EA0E}", "Drafting compass", "Maps & Navigation", "measure radius distance"),
    a("\u{E288}", "Globe", "Maps & Navigation", "world earth map"),
    a("\u{E28C}", "Globe Americas", "Maps & Navigation", "world earth hemisphere"),
    a("\u{E28E}", "Simple globe", "Maps & Navigation", "world earth"),
    a("\u{E290}", "Desk globe", "Maps & Navigation", "world earth atlas"),
    a("\u{E31A}", "Folded map", "Maps & Navigation", "map atlas"),
    a("\u{E316}", "Map pin", "Maps & Navigation", "pin location marker"),
    a("\u{EE3E}", "Simple pin", "Maps & Navigation", "pin location marker"),
    a("\u{E314}", "Add pin", "Maps & Navigation", "pin new location"),
    a("\u{EE3A}", "Pin area", "Maps & Navigation", "pin region zone location"),
    a("\u{EE3C}", "Simple pin area", "Maps & Navigation", "pin region zone"),
    a("\u{E318}", "Pin on line", "Maps & Navigation", "pin location ground"),
    a("\u{EE38}", "Simple pin on line", "Maps & Navigation", "pin location ground"),
    a("\u{EDD8}", "GPS", "Maps & Navigation", "gps location satellite position"),
    a("\u{EDD6}", "GPS fix", "Maps & Navigation", "gps location crosshair current position"),
    a("\u{EADE}", "Navigation arrow", "Maps & Navigation", "heading direction pointer gps"),
    a("\u{E39C}", "Route", "Maps & Navigation", "path journey trail"),
    a("\u{EA88}", "Footprints", "Maps & Navigation", "trail walking route"),
    a("\u{E89C}", "Signpost", "Maps & Navigation", "direction junction route"),
    a("\u{E6B8}", "Ruler", "Maps & Navigation", "measure distance scale"),
    a("\u{E6D0}", "Polygon", "Maps & Navigation", "area region boundary shape"),
    a("\u{E6D4}", "Line segments", "Maps & Navigation", "route path polyline"),
    a("\u{E296}", "Grid", "Maps & Navigation", "map grid coordinates graticule"),
    a("\u{E466}", "Layers", "Maps & Navigation", "map layers stack"),
    a("\u{E6CE}", "Bounding box", "Maps & Navigation", "extent area frame"),
    a("\u{EBE6}", "Perspective", "Maps & Navigation", "3d tilt view"),
    a("\u{E30C}", "Search", "Maps & Navigation", "magnifying glass zoom find"),
    a("\u{ECF0}", "Pennant", "Maps & Navigation", "flag marker point"),
    // original drawings for terms no open set covers
    a("svg:pylon", "Power pylon", "Energy & Industry", "electricity grid transmission tower line"),
    a("svg:jade", "Jade", "Energy & Industry", "jadeite gemstone bangle mining hpakant"),
    a("svg:gas-well", "Gas well", "Energy & Industry", "natural gas flare wellhead field"),
    a("svg:military-base", "Military base", "Military & Conflict", "army fort garrison headquarters"),
    a("svg:military-camp", "Military camp", "Military & Conflict", "army tents encampment bivouac"),
    // more Phosphor places and economy glyphs
    a("\u{E0FE}", "Apartment", "Places & Buildings", "housing flats residential"),
    a("\u{EA6A}", "City skyline", "Places & Buildings", "town urban"),
    a("\u{E546}", "Government", "Places & Buildings", "columns parliament ministry court"),
    a("\u{E2C4}", "Village house", "Places & Buildings", "home village rural"),
    a("\u{E2C6}", "Home", "Places & Buildings", "house simple"),
    a("\u{E9D0}", "Fort", "Military & Conflict", "castle tower military base"),
    a("\u{E9D8}", "Campfire", "Recreation & Tourism", "camp fire"),
    a("\u{ED48}", "Crane", "Energy & Industry", "construction building"),
    a("\u{ED49}", "Tower crane", "Energy & Industry", "construction building site"),
    a("\u{EC70}", "Farm", "Economy & Trade", "agriculture rural"),
    a("\u{EC6E}", "Tractor", "Economy & Trade", "farm agriculture"),
    a("\u{EC68}", "Grain", "Economy & Trade", "rice crop harvest agriculture"),
    a("\u{E624}", "Gas flame", "Energy & Industry", "natural gas fire"),
    a("\u{E60E}", "Gold coin", "Economy & Trade", "gold money"),
    a("\u{E588}", "Money", "Economy & Trade", "cash banknote"),
    a("\u{EA04}", "Savings", "Economy & Trade", "piggy bank money"),
    a("\u{E750}", "Justice", "Places & Buildings", "scales court law"),
    a("\u{EA32}", "Court", "Places & Buildings", "gavel judge law"),
    a("\u{E4B6}", "Truck trailer", "Transport", "lorry cargo freight"),
    a("\u{E9F8}", "Windmill", "Energy & Industry", "wind power"),
    a("\u{ED7C}", "Nuclear plant", "Energy & Industry", "power station reactor"),
    a("\u{E75A}", "Recycle", "Nature & Ecology", "recycling waste"),
    // people (line glyphs; colour people are Noto icons)
    a("\u{E3A8}", "Person", "People & Society", "human individual"),
    a("\u{E6E2}", "Male", "People & Society", "man gender"),
    a("\u{E6E0}", "Female", "People & Society", "woman gender"),
    a("\u{E6E8}", "Transgender", "People & Society", "gender"),
    a("\u{E6E4}", "Non-binary", "People & Society", "gender"),
    a("\u{E774}", "Infant", "People & Society", "baby newborn children"),
    a("\u{E818}", "Baby carriage", "People & Society", "pram children birth"),
    a("\u{E73E}", "Learner", "People & Society", "student youth education"),
    a("\u{E600}", "Teaching", "People & Society", "teacher education class"),
    a("\u{E4C2}", "Individual", "People & Society", "user person"),
    a("\u{E4D6}", "Two people", "People & Society", "pair couple"),
    a("\u{E68E}", "Group", "People & Society", "community people"),
    a("\u{E68C}", "People", "People & Society", "population crowd community"),
    a("\u{E73A}", "Pedestrian", "People & Society", "walking migration"),
    a("\u{E4E8}", "Wheelchair", "People & Society", "disability accessible"),
    a("\u{E582}", "Agreement", "People & Society", "handshake cooperation deal"),
    a("\u{E810}", "Aid", "People & Society", "humanitarian charity support"),
    a("\u{ECC8}", "Prayer", "Religion & Culture", "hands praying faith"),
    a("\u{E2AC}", "Health", "People & Society", "heartbeat medical"),
    a("\u{E56E}", "Medical aid", "People & Society", "first aid health"),
    // buildings and infrastructure
    a("\u{E100}", "Building", "Places & Buildings", "office tower"),
    a(
        "\u{E102}",
        "City",
        "Places & Buildings",
        "buildings town urban",
    ),
    a(
        "\u{E0FF}",
        "Office",
        "Places & Buildings",
        "government ministry",
    ),
    a(
        "\u{E844}",
        "Hospital",
        "Places & Buildings",
        "health clinic medical",
    ),
    a(
        "\u{E0B4}",
        "Bank",
        "Economy & Trade",
        "finance court parliament",
    ),
    a(
        "\u{E62C}",
        "School",
        "Places & Buildings",
        "university education",
    ),
    a("\u{ECEA}", "Church", "Religion & Culture", "religion"),
    a("\u{ECEE}", "Mosque", "Religion & Culture", "religion"),
    a(
        "svg:pagoda",
        "Pagoda",
        "Religion & Culture",
        "temple stupa buddhist religion monastery",
    ),
    a(
        "\u{E760}",
        "Factory",
        "Energy & Industry",
        "industry plant industrial",
    ),
    a(
        "\u{ECD4}",
        "Warehouse",
        "Places & Buildings",
        "storage depot logistics",
    ),
    a("\u{E470}", "Market", "Economy & Trade", "shop store trade"),
    a(
        "\u{E2C2}",
        "House",
        "Places & Buildings",
        "home village residential",
    ),
    a("\u{EC72}", "Farm", "Places & Buildings", "barn agriculture"),
    a("\u{E9F6}", "Lighthouse", "Places & Buildings", "coast"),
    a(
        "\u{EBAA}",
        "Cell tower",
        "Places & Buildings",
        "telecom mobile antenna",
    ),
    a(
        "\u{E0F2}",
        "Broadcast",
        "Places & Buildings",
        "radio tv station",
    ),
    a(
        "\u{E2DE}",
        "Power",
        "Energy & Industry",
        "electricity substation energy",
    ),
    a(
        "\u{ED7A}",
        "Solar farm",
        "Energy & Industry",
        "solar energy renewable",
    ),
    a(
        "\u{E5D2}",
        "Wind farm",
        "Energy & Industry",
        "wind energy turbine renewable",
    ),
    a("\u{ED86}", "Pipeline", "Energy & Industry", "gas oil pipe"),
    a("\u{E768}", "Fuel station", "Transport", "petrol gas pump"),
    a(
        "\u{E9DC}",
        "Nuclear",
        "Energy & Industry",
        "radioactive atom reactor",
    ),
    a(
        "\u{E574}",
        "Fire station",
        "Places & Buildings",
        "fire truck emergency",
    ),
    a(
        "\u{EC4A}",
        "Police",
        "Places & Buildings",
        "police car security station",
    ),
    a(
        "\u{E572}",
        "Ambulance",
        "Places & Buildings",
        "emergency medical",
    ),
    // transport
    a(
        "\u{E002}",
        "Airport",
        "Transport",
        "airplane flight aviation",
    ),
    a("\u{E504}", "Airfield", "Transport", "takeoff runway"),
    a("\u{E496}", "Railway", "Transport", "train station"),
    a("\u{E498}", "Metro", "Transport", "subway underground"),
    a("\u{E106}", "Bus", "Transport", "bus station"),
    a("\u{E4B4}", "Truck", "Transport", "lorry freight road"),
    a("\u{E838}", "Highway", "Transport", "road"),
    a("\u{EA68}", "Bridge", "Transport", "crossing river"),
    a(
        "\u{E514}",
        "Port",
        "Transport",
        "anchor harbour harbor seaport",
    ),
    a("\u{E786}", "Boat", "Transport", "ship ferry"),
    a("\u{E78C}", "Container", "Transport", "shipping cargo"),
    a(
        "\u{E9A8}",
        "Roadworks",
        "Transport",
        "traffic cone construction",
    ),
    a("\u{E948}", "Checkpoint", "Transport", "barricade roadblock"),
    // mining
    a(
        "svg:pickaxe",
        "Mine",
        "Energy & Industry",
        "pickaxe mining quarry",
    ),
    a("\u{E9E6}", "Excavation", "Energy & Industry", "shovel dig"),
    a(
        "\u{E1EC}",
        "Gems",
        "Energy & Industry",
        "jade ruby diamond gemstone",
    ),
    a("\u{E78E}", "Gold", "Energy & Industry", "coins gold mine"),
    a(
        "svg:oilrig",
        "Oil well",
        "Energy & Industry",
        "oil derrick drilling petroleum",
    ),
    a(
        "\u{ED46}",
        "Workers",
        "Energy & Industry",
        "hard hat safety",
    ),
    a(
        "\u{E80E}",
        "Processing",
        "Energy & Industry",
        "hammer smelter",
    ),
    a(
        "\u{E1DA}",
        "Stockpile",
        "Energy & Industry",
        "cube material ore",
    ),
    a(
        "\u{E680}",
        "Rare earth",
        "Energy & Industry",
        "magnet minerals",
    ),
    // dams and hydropower
    a("svg:dam", "Dam", "Energy & Industry", "reservoir barrage"),
    a(
        "svg:hydro",
        "Hydropower",
        "Energy & Industry",
        "hydroelectric power plant water energy",
    ),
    a(
        "\u{E210}",
        "Water",
        "Energy & Industry",
        "drop water supply",
    ),
    a("\u{E6DE}", "River", "Energy & Industry", "waves flow"),
    a(
        "\u{EA84}",
        "Power plant",
        "Energy & Industry",
        "lightning electricity generation",
    ),
    a(
        "\u{E946}",
        "Grid",
        "Energy & Industry",
        "plug electricity transmission",
    ),
    // geography
    a(
        "\u{E7AE}",
        "Mountain",
        "Nature & Ecology",
        "hills peak range",
    ),
    a("svg:volcano", "Volcano", "Weather & Disasters", "eruption"),
    a("\u{E6DA}", "Forest", "Nature & Ecology", "tree woods"),
    a(
        "\u{E6DC}",
        "Pine forest",
        "Nature & Ecology",
        "evergreen tree",
    ),
    a("\u{E91A}", "Palm", "Nature & Ecology", "tropical beach"),
    a("\u{EE06}", "Island", "Nature & Ecology", "isle"),
    a("\u{E28A}", "World", "Flags & Symbols", "globe earth"),
    a("\u{E1C8}", "Compass", "Flags & Symbols", "north direction"),
    a("\u{E472}", "Sun", "Weather & Disasters", "climate"),
    a("\u{E1AA}", "Cloud", "Weather & Disasters", "weather"),
    a("\u{E5AA}", "Snow", "Weather & Disasters", "cold ice"),
    a(
        "\u{E242}",
        "Fire",
        "Weather & Disasters",
        "wildfire burning",
    ),
    a("\u{E2DA}", "Leaf", "Nature & Ecology", "nature environment"),
    a("\u{EBAE}", "Plant", "Nature & Ecology", "agriculture crop"),
    a("\u{E728}", "Fishing", "Nature & Ecology", "fish"),
    a(
        "\u{E8BA}",
        "Camp",
        "Recreation & Tourism",
        "tent refugee shelter",
    ),
    a(
        "\u{EA64}",
        "Viewpoint",
        "Recreation & Tourism",
        "binoculars lookout",
    ),
    // military
    a(
        "svg:tank",
        "Tank",
        "Military & Conflict",
        "armour armor army vehicle",
    ),
    a(
        "svg:jet",
        "Fighter jet",
        "Military & Conflict",
        "air force aircraft plane",
    ),
    a("\u{ED74}", "Drone", "Military & Conflict", "uav unmanned"),
    a("svg:helicopter", "Helicopter", "Military & Conflict", "air"),
    a(
        "svg:artillery",
        "Artillery",
        "Military & Conflict",
        "gun howitzer cannon",
    ),
    a("svg:missile", "Missile", "Military & Conflict", "rocket"),
    a("svg:warship", "Warship", "Military & Conflict", "navy ship"),
    a(
        "svg:soldier",
        "Soldier",
        "Military & Conflict",
        "troops infantry army",
    ),
    a(
        "svg:rank",
        "Military rank",
        "Military & Conflict",
        "chevrons sergeant insignia",
    ),
    a("\u{E46A}", "Military star", "Military & Conflict", "star"),
    a(
        "\u{ECFC}",
        "Medal",
        "Military & Conflict",
        "military medal award",
    ),
    a(
        "\u{EC34}",
        "Military unit",
        "Military & Conflict",
        "shield star badge base",
    ),
    a(
        "\u{E40E}",
        "Defence",
        "Military & Conflict",
        "shield chevron defense",
    ),
    a(
        "\u{E5BA}",
        "Battle",
        "Military & Conflict",
        "sword clash conflict fighting",
    ),
    a(
        "\u{E1D6}",
        "Target",
        "Military & Conflict",
        "crosshair strike",
    ),
    a(
        "\u{EE0A}",
        "Bomb",
        "Military & Conflict",
        "explosion airstrike",
    ),
    a("\u{EA7C}", "Airborne", "Military & Conflict", "parachute"),
    a(
        "\u{E622}",
        "Front line",
        "Military & Conflict",
        "flag banner",
    ),
    a("\u{E9B8}", "Alert", "Military & Conflict", "siren alarm"),
    a(
        "\u{E916}",
        "Casualties",
        "Military & Conflict",
        "skull deaths",
    ),
    a("\u{E4FE}", "Aircraft", "Military & Conflict", "airplane in flight air force"),
    a("\u{E5D6}", "Air strike", "Military & Conflict", "airplane attack bombing"),
    a("\u{E3FE}", "Rocket launch", "Military & Conflict", "missile launcher"),
    a("\u{E3FC}", "Rocket", "Military & Conflict", "missile"),
    a("\u{E1D8}", "Crosshair", "Military & Conflict", "aim sniper target"),
    a("\u{E47C}", "Bullseye", "Military & Conflict", "target objective"),
    a("\u{E636}", "Knife", "Military & Conflict", "blade attack"),
    a("\u{E40A}", "Shield", "Military & Conflict", "defence protection"),
    a("\u{E412}", "Under threat", "Military & Conflict", "shield warning risk"),
    a("\u{E708}", "Security", "Military & Conflict", "shield checkered guard"),
    a("\u{E244}", "Position flag", "Military & Conflict", "flag captured held"),
    a("\u{E7FC}", "Hazard", "Military & Conflict", "warning diamond"),
    a("\u{E2D4}", "Military jeep", "Military & Conflict", "vehicle convoy"),
    a("\u{E570}", "First aid", "Military & Conflict", "medical kit wounded"),
    a("\u{E584}", "Communications", "Military & Conflict", "headset radio signals"),
    a("\u{E220}", "Surveillance", "Military & Conflict", "eye watch intelligence"),
    a("\u{E730}", "Fleeing civilians", "Military & Conflict", "displaced refugees running evacuation"),
    a("\u{E8CE}", "Fuel", "Military & Conflict", "gas can supply logistics"),
    a(
        "\u{E4E0}",
        "Danger",
        "Military & Conflict",
        "warning landmine",
    ),
    a(
        crate::regional_flags::MYANMAR,
        "Myanmar",
        "Flags & Symbols",
        "Burma national flag မြန်မာ",
    ),
    a(
        crate::regional_flags::THAILAND,
        "Thailand",
        "Flags & Symbols",
        "Thai national flag ไทย",
    ),
];

/// White silhouettes on a 24 x 24 grid, for icons Phosphor doesn't have.
const SVGS: &[(&str, &str)] = &[
    (
        "north-arrow",
        r##"<path d="M12 1.5l6 15-6-3.6-6 3.6z"/><path d="M8.6 23v-5.2l6.8 5.2v-5.2" fill="none" stroke="white" stroke-width="1.6" stroke-linejoin="round" stroke-linecap="round"/>"##,
    ),
    (
        "north-pointer",
        r##"<path d="M12 1.5l6.5 20.5L12 17.5z"/><path d="M12 1.5L5.5 22l6.5-4.5z" fill="none" stroke="white" stroke-width="1.4" stroke-linejoin="round"/>"##,
    ),
    (
        "compass-rose-n",
        r##"<g transform="translate(12 13.6) scale(1.3) translate(-12 -12)"><path d="M12 5.5l1.6 4.9 4.9 1.6-4.9 1.6L12 18.5l-1.6-4.9-4.9-1.6 4.9-1.6z"/><path d="M12 5.5l1.6 4.9L12 12zM18.5 12l-4.9 1.6L12 12zM12 18.5l-1.6-4.9L12 12zM5.5 12l4.9-1.6L12 12z" fill="black" fill-opacity=".45"/><path d="M15 8.8l2.7-1.6-1.6 2.7M9 15.2l-2.7 1.6 1.6-2.7M15 15.2l2.7 1.6-1.6-2.7M9 8.8L6.3 7.2l1.6 2.7" fill="none" stroke="white" stroke-width="1"/></g><path d="M9.9 4.3V.7l4.2 3.6V.7" fill="none" stroke="white" stroke-width="1.4" stroke-linejoin="round" stroke-linecap="round"/>"##,
    ),
    (
        "scale-bar",
        r##"<path d="M2 12.5h5v3.5H2z"/><path d="M12 12.5h5v3.5h-5z"/><rect x="2" y="12.5" width="20" height="3.5" fill="none" stroke="white" stroke-width="1.2"/><path d="M2 9.5v1.6M12 9.5v1.6M22 9.5v1.6" stroke="white" stroke-width="1.2" stroke-linecap="round"/>"##,
    ),
    (
        "pylon",
        r##"<g fill="none" stroke="white" stroke-width="1.7" stroke-linejoin="round" stroke-linecap="round"><path d="M8.5 22L11 3h2l2.5 19"/><path d="M3.5 8h17M6 12.5h12"/><path d="M9.9 12.5l4.6 5.5M14.1 12.5l-4.6 5.5"/><path d="M3.5 8v2.2M20.5 8v2.2M6 12.5v2.2M18 12.5v2.2"/></g>"##,
    ),
    (
        "jade",
        r##"<circle cx="8" cy="13" r="5.4" fill="none" stroke="white" stroke-width="2.6"/><path d="M15.6 9h5.6l2 3.4-4.8 6.8-4.8-6.8z"/>"##,
    ),
    (
        "gas-well",
        r##"<path d="M12 1.5c2.3 2.6 3.2 4.2 3.2 5.7a3.2 3.2 0 0 1-6.4 0c0-1.5.9-3.1 3.2-5.7z"/><rect x="10.6" y="11.5" width="2.8" height="8.5"/><rect x="6.5" y="13.5" width="11" height="2.6" rx="1.2"/><circle cx="6.5" cy="14.8" r="1.7"/><circle cx="17.5" cy="14.8" r="1.7"/><rect x="5.5" y="20" width="13" height="2.2" rx="1"/>"##,
    ),
    (
        "military-base",
        r##"<path d="M2.5 22v-8.5h3v-2h2.5v2h2.5v-2H13v2h2.5v-2H18v2h3.5V22h-7v-4.5h-5V22z"/><path d="M12 10V2.2" stroke="white" stroke-width="1.6" stroke-linecap="round"/><path d="M12.8 2.2h5.6l-1.4 1.8 1.4 1.8h-5.6z"/>"##,
    ),
    (
        "military-camp",
        r##"<path d="M1 21.5L6.5 11.5l5.5 10H8.2L6.5 17l-1.7 4.5z"/><path d="M12 21.5l5.5-10 5.5 10h-3.8L17.5 17l-1.7 4.5z"/><path d="M6.5 11.5V3" stroke="white" stroke-width="1.6" stroke-linecap="round"/><path d="M7.3 3h5.4l-1.4 1.8 1.4 1.8H7.3z"/>"##,
    ),
    (
        "shape-warning",
        r##"<g transform="scale(0.046875)"><path d="M507.521,427.394L282.655,52.617c-12.074-20.122-41.237-20.122-53.311,0L4.479,427.394
			c-12.433,20.72,2.493,47.08,26.655,47.08h449.732C505.029,474.474,519.955,448.114,507.521,427.394z"/></g>"##,
    ),
    (
        "shape-blob",
        r##"<g transform="scale(0.046875)"><path d="M498.523,246.291c37.941-67.923-8.514-149.499-85.88-157.204l-28.232-2.813c-20.59-2.053-38.982-10.974-54.263-28.128
			c-53.185-59.695-152.219-44.954-184.82,26.764c-7.94,17.466-22.298,31.438-40.428,39.344l-39.773,17.34
			c-63.399,27.64-84.894,104.334-44.848,159.183l25.236,34.563c5.481,7.508,9.482,15.807,11.893,24.666l12.532,46.073
			c17.167,63.115,88.755,97.22,151.241,70.693l5.35-2.271c15.901-6.751,33.992-8.387,50.932-4.616l82.048,18.269
			c79.933,17.798,150.39-51.574,132.54-127.825l-10.384-44.351c-4.203-17.953-1.524-36.78,7.544-53.012L498.523,246.291z"/></g>"##,
    ),
    (
        "shape-hexagon",
        r##"<g transform="scale(0.046875)"><path d="m485.3 355.5v-199c0-20.4-10.9-39.2-28.5-49.4l-172.3-99.5c-17.6-10.2-39.4-10.2-57 0l-172.3 99.5c-17.6 10.2-28.5 29-28.5 49.4v199c0 20.4 10.9 39.2 28.5 49.4l172.3 99.5c17.6 10.2 39.4 10.2 57 0l172.3-99.5c17.7-10.2 28.5-29 28.5-49.4z"/></g>"##,
    ),
    (
        "shape-shield",
        r##"<g transform="scale(0.046875)"><path d="M461.143,60.883l-200.83-60.25c-2.812-0.844-5.809-0.844-8.622,0L50.857,60.883c-6.344,1.903-10.689,7.743-10.689,14.367
			v220.916c0,28.734,11.633,58.148,34.574,87.425c17.521,22.36,41.762,44.813,72.047,66.736
			c50.877,36.828,100.976,59.42,103.084,60.363c1.949,0.873,4.039,1.31,6.129,1.31s4.18-0.436,6.129-1.31
			c2.107-0.943,52.205-23.535,103.082-60.363c30.285-21.923,54.525-44.376,72.047-66.736c22.941-29.276,34.572-58.69,34.572-87.425
			V75.25C471.832,68.626,467.489,62.786,461.143,60.883z"/></g>"##,
    ),
    (
        "shape-rounded",
        r##"<g transform="scale(0.054728)"><path d="M414.41,24.123C398.333,8.042,378.963,0,356.315,0H82.228C59.58,0,40.21,8.042,24.126,24.123
		C8.045,40.207,0.003,59.576,0.003,82.225v274.084c0,22.647,8.042,42.018,24.123,58.102c16.084,16.084,35.454,24.126,58.102,24.126
		h274.084c22.648,0,42.018-8.042,58.095-24.126c16.084-16.084,24.126-35.454,24.126-58.102V82.225
		C438.532,59.576,430.49,40.204,414.41,24.123z"/></g>"##,
    ),
    (
        "shape-moon",
        r##"<g transform="scale(0.046875)"><circle cx="256" cy="256" r="256"/></g>"##,
    ),
    (
        "tank",
        r##"<path d="M3 14h18a2.5 2.5 0 0 1 0 5H3a2.5 2.5 0 0 1 0-5z"/><rect x="6" y="9" width="9" height="4" rx="1"/><rect x="14" y="10" width="9" height="1.6" rx=".8"/>"##,
    ),
    (
        "jet",
        r##"<path d="M12 1l1.4 6v3l8.6 5v2l-8.6-2.5-.4 4.5 3 2.5V23l-4-1-4 1v-1.5l3-2.5-.4-4.5L2 17v-2l8.6-5V7z"/>"##,
    ),
    (
        "helicopter",
        r##"<ellipse cx="10" cy="13.5" rx="6" ry="4"/><rect x="14" y="12.4" width="9" height="2" rx="1"/><rect x="2" y="7" width="17" height="1.6" rx=".8"/><rect x="9.4" y="7" width="1.6" height="3.5"/><rect x="5" y="19" width="10" height="1.5" rx=".7"/>"##,
    ),
    (
        "artillery",
        r##"<g fill="none" stroke="white" stroke-width="2.4" stroke-linecap="round"><path d="M7 14L21 6"/><circle cx="8" cy="16" r="4"/><path d="M8 16L2 21"/></g>"##,
    ),
    (
        "missile",
        r##"<path d="M12 1c3 3 3 8 3 14l3 4h-3l-1 3h-4l-1-3H6l3-4c0-6 0-11 3-14z"/>"##,
    ),
    (
        "warship",
        r##"<path d="M2 15h20l-3 5H5z"/><rect x="8" y="10" width="7" height="5"/><rect x="11" y="5" width="1.6" height="5"/><rect x="14" y="12" width="8" height="1.3"/>"##,
    ),
    (
        "soldier",
        r##"<path d="M7 6.5Q12 0 17 6.5z"/><circle cx="12" cy="8" r="2.8"/><path d="M7 12h10l1.5 6h-3v5h-7v-5h-3z"/>"##,
    ),
    (
        "rank",
        r##"<g fill="none" stroke="white" stroke-width="2.6" stroke-linejoin="round" stroke-linecap="round"><path d="M4 9l8-5 8 5"/><path d="M4 14l8-5 8 5"/><path d="M4 19l8-5 8 5"/></g>"##,
    ),
    (
        "pagoda",
        r##"<path d="M12 1l1 4h-2zM8 8h8l-1-3H9zM6 13h12l-2-4H8zM4 19h16l-2-5H6zM3 21h18v2H3z"/>"##,
    ),
    (
        "pickaxe",
        r##"<path d="M3 8Q12 1 21 8" fill="none" stroke="white" stroke-width="2.6" stroke-linecap="round"/><rect x="11" y="5" width="2.2" height="18" rx="1.1"/>"##,
    ),
    (
        "oilrig",
        r##"<g fill="none" stroke="white" stroke-width="2" stroke-linejoin="round"><path d="M7 22L12 3l5 19"/><path d="M8.5 16h7M10 10h4M5 22h14"/></g>"##,
    ),
    (
        "dam",
        r##"<path d="M3 22L7 4h4v18z"/><g fill="none" stroke="white" stroke-width="1.8" stroke-linecap="round"><path d="M13 9q2-1.5 4 0t4 0"/><path d="M13 14q2-1.5 4 0t4 0"/><path d="M13 19q2-1.5 4 0t4 0"/></g>"##,
    ),
    (
        "hydro",
        r##"<path d="M12 2s-7 8-7 12.5a7 7 0 0 0 14 0C19 10 12 2 12 2z" fill="none" stroke="white" stroke-width="2"/><path d="M13 7l-4 7h3l-1 5 4-7h-3z"/>"##,
    ),
    (
        "volcano",
        r##"<path d="M2 22L9 10h6l7 12z"/><path d="M10 7q2-5 4 0" fill="none" stroke="white" stroke-width="1.8" stroke-linecap="round"/>"##,
    ),
];

/// SVG icons rendered once to base64 PNG, keyed by `svg:<id>`.
static RENDERED: LazyLock<HashMap<String, String>> = LazyLock::new(|| {
    SVGS.iter()
        .filter_map(|(id, body)| {
            let svg = format!(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" width="96" height="96" fill="white">{body}</svg>"#);
            let png = crate::import::png_base64(svg.as_bytes(), 96).ok()?;
            Some((format!("svg:{id}"), png))
        })
        .chain(crate::regional_flags::FLAGS.iter().filter_map(|(key, svg)| {
            let png = crate::import::png_base64(svg.as_bytes(), 180).ok()?;
            Some(((*key).into(), png))
        }))
        .collect()
});

static ANIMATED_THUMBNAILS: LazyLock<HashMap<&'static str, String>> = LazyLock::new(|| {
    crate::amenity_animation::DRAWINGS
        .iter()
        .filter_map(|drawing| {
            let svg = drawing.thumbnail();
            let png = crate::import::png_base64(svg.as_bytes(), 96).ok()?;
            Some((drawing.amenity.key, png))
        })
        .collect()
});

/// A raster thumbnail for a vector amenity icon.
pub fn svg_png(key: &str) -> Option<&'static str> {
    if is_animated(key) {
        return ANIMATED_THUMBNAILS.get(key).map(String::as_str);
    }
    RENDERED
        .get(key)
        .map(String::as_str)
        .or_else(|| crate::regional_flags::png(key))
        .or_else(|| crate::noto_icons::png(key))
}

/// Full-colour picture icons (flags, Noto animals and military): drawn as images, never tinted.
pub fn is_picture(key: &str) -> bool {
    crate::regional_flags::contains(key) || crate::noto_icons::contains(key)
}

/// Whether a marker icon key is one of the amenities.
pub fn known(key: &str) -> bool {
    find(key).is_some()
}

pub fn find(key: &str) -> Option<&'static Amenity> {
    if is_animated(key) {
        crate::amenity_animation::drawing(key).map(|drawing| &drawing.amenity)
    } else {
        AMENITIES
            .iter()
            .find(|a| a.key == key)
            .or_else(|| crate::regional_flags::amenities().find(|a| a.key == key))
            .or_else(|| crate::noto_icons::amenities().find(|a| a.key == key))
    }
}

pub(crate) fn is_animated(key: &str) -> bool {
    key.starts_with("draw:")
}

fn all() -> impl Iterator<Item = &'static Amenity> {
    AMENITIES
        .iter()
        .chain(crate::regional_flags::amenities())
        .chain(crate::noto_icons::amenities())
        .chain(
            crate::amenity_animation::DRAWINGS
                .iter()
                .map(|drawing| &drawing.amenity),
        )
}

/// Search names, categories and tags, optionally narrowing to one category or animated drawings.
pub fn search(query: &str, category: Option<&str>, animated_only: bool) -> Vec<&'static Amenity> {
    let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    all()
        .filter(|a| !animated_only || is_animated(a.key))
        .filter(|a| category.is_none_or(|c| a.category == c))
        .filter(|a| {
            let alias = ALIASES
                .iter()
                .find(|(c, _)| *c == a.category)
                .map_or("", |(_, w)| w);
            let hay = format!("{} {} {} {alias}", a.name, a.category, a.tags).to_lowercase();
            words.iter().all(|w| hay.contains(w.as_str()))
        })
        .collect()
}

/// Badge colour for a category.
pub fn category_color(category: &str) -> [u8; 4] {
    match category {
        "Places & Buildings" => [0x3b, 0x7b, 0xf0, 255],
        "Religion & Culture" => [0x74, 0x56, 0x94, 255],
        "Transport" => [0x5c, 0x6b, 0x80, 255],
        "Nature & Ecology" => [0x3f, 0xa3, 0x5b, 255],
        "Weather & Disasters" => [0xb3, 0x4a, 0x36, 255],
        "Energy & Industry" => [0xb4, 0x7a, 0x2e, 255],
        "Economy & Trade" => [0x3b, 0x79, 0x65, 255],
        "People & Society" => [0x96, 0x51, 0x78, 255],
        "Recreation & Tourism" => [0x35, 0x6b, 0x97, 255],
        "Military & Conflict" => [0x5b, 0x6b, 0x2f, 255],
        _ => [0xe2, 0x4b, 0x4a, 255],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_svg_icon_renders_and_is_listed() {
        for (id, _) in SVGS {
            let key = format!("svg:{id}");
            assert!(svg_png(&key).is_some(), "{key} did not render");
            assert!(known(&key), "{key} not in the library");
        }
        for a in AMENITIES.iter().filter(|a| a.key.starts_with("svg:")) {
            assert!(svg_png(a.key).is_some(), "{} has no drawing", a.key);
        }
    }

    #[test]
    fn animated_drawings_have_unique_geometry_and_searchable_thumbnails() {
        use std::collections::HashSet;
        let animated = search("", None, true);
        assert_eq!(animated.len(), 112);
        let mut thumbnails = HashSet::new();
        for amenity in animated {
            assert!(known(amenity.key));
            assert!(CATEGORIES.contains(&amenity.category));
            assert!(
                search(amenity.name, Some(amenity.category), true)
                    .iter()
                    .any(|a| a.key == amenity.key)
            );
            let thumbnail = svg_png(amenity.key).expect(amenity.key);
            assert!(
                thumbnails.insert(thumbnail),
                "Duplicate artwork: {}",
                amenity.key
            );
        }
        let results = search("Thailand", Some("Religion & Culture"), true);
        assert!(results.iter().any(|a| a.key == "draw:temple"));
        assert!(results.iter().any(|a| a.key == "draw:khon-mask"));
        assert!(
            results
                .iter()
                .all(|a| a.category == "Religion & Culture" && a.key.starts_with("draw:"))
        );
    }

    #[test]
    fn entire_animated_catalogue_round_trips_as_editable_markers() {
        use crate::project::{Layer, Project, load, save};
        let icons = search("", None, true);
        let mut project = Project::default();
        for icon in &icons {
            let mut marker = Layer::new_marker(
                [96.2, 19.7],
                icon.name.into(),
                category_color(icon.category),
                0.,
            );
            if let Layer::Marker { icon: key, .. } = &mut marker {
                *key = icon.key.into();
            }
            project.layers.push(marker);
        }
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("drawing-catalogue.omv");
        save(&project, &path).unwrap();
        let loaded = load(&path).unwrap();
        assert_eq!(loaded.layers.len(), icons.len());
        for (layer, amenity) in loaded.layers.iter().zip(icons) {
            assert!(
                matches!(layer, Layer::Marker { icon, label, .. } if icon == amenity.key && label == amenity.name)
            );
        }
    }

    #[test]
    fn search_matches_names_tags_and_categories() {
        assert!(search("tank", None, false).iter().any(|a| a.name == "Tank"));
        assert!(
            search("hydroelectric", None, false)
                .iter()
                .any(|a| a.name == "Hydropower"),
            "by tag"
        );
        assert!(
            search("", Some("Military & Conflict"), false)
                .iter()
                .all(|a| a.category == "Military & Conflict")
        );
        assert!(
            search("fighter jet", None, false)
                .iter()
                .any(|a| a.name == "Fighter jet"),
            "every word must match"
        );
        assert!(search("zzz", None, false).is_empty());
        let keys: Vec<_> = all().map(|a| a.key).collect();
        for (i, k) in keys.iter().enumerate() {
            assert!(!keys[i + 1..].contains(k), "duplicate icon {k}");
        }
    }

    #[test]
    fn every_icon_sits_in_one_of_fourteen_categories() {
        assert_eq!(CATEGORIES.len(), 14);
        for a in all() {
            assert!(
                CATEGORIES.contains(&a.category),
                "{} is in {}",
                a.key,
                a.category
            );
        }
        for category in CATEGORIES {
            assert!(
                !search("", Some(category), false).is_empty(),
                "{category} is empty"
            );
        }
    }

    #[test]
    fn animals_from_phosphor_and_noto_are_listed_searchable_and_drawn() {
        let animals = search("", Some("Animals"), false);
        let noto = animals.iter().filter(|a| a.key.starts_with("animal:")).count();
        assert!(noto >= 95, "{noto} Noto animals");
        assert!(animals.len() - noto >= 12, "Phosphor animals in the same category");
        let elephant = search("elephant", None, false);
        assert!(elephant.iter().any(|a| a.key == "animal:elephant"), "the animated elephant stays too");
        for animal in animals.iter().filter(|a| a.key.starts_with("animal:")) {
            assert!(svg_png(animal.key).is_some(), "{} draws", animal.key);
        }
        // Noto animals and flags draw as colour pictures; Phosphor animals stay tintable glyphs
        assert!(is_picture("animal:elephant") && is_picture("flag:japan"));
        let cat = animals.iter().find(|a| !a.key.contains(':') && a.name == "Cat").unwrap();
        assert!(!is_picture(cat.key));
        assert!(search("wildlife", None, false).len() > 20, "the category alias finds them");
    }

    #[test]
    fn military_icons_from_phosphor_and_noto_are_listed_and_drawn() {
        let military = search("", Some("Military & Conflict"), false);
        let noto: Vec<_> = military.iter().filter(|a| a.key.starts_with("military:")).collect();
        assert!(noto.len() >= 30, "{} Noto military icons", noto.len());
        for icon in &noto {
            assert!(svg_png(icon.key).is_some(), "{} draws", icon.key);
            assert!(is_picture(icon.key));
        }
        for name in ["Rocket launch", "Military jeep", "Knife", "First aid"] {
            let found = military.iter().find(|a| a.name == name).unwrap_or_else(|| panic!("{name}"));
            assert!(!is_picture(found.key), "{name} is a tintable glyph");
        }
        assert!(search("surrender", None, false).iter().any(|a| a.key == "military:white-flag"));
    }

    #[test]
    fn maps_and_navigation_icons_are_listed_searchable_and_drawn() {
        let maps = search("", Some("Maps & Navigation"), false);
        assert!(maps.len() >= 40, "{} map icons", maps.len());
        for icon in &maps {
            if icon.key.starts_with("svg:") || icon.key.starts_with("noto:") {
                assert!(svg_png(icon.key).is_some(), "{} draws", icon.key);
            }
        }
        for term in ["north", "compass", "scale bar", "map", "globe", "pin", "route", "gps"] {
            assert!(
                !search(term, Some("Maps & Navigation"), false).is_empty(),
                "{term}"
            );
        }
        for key in ["svg:north-arrow", "svg:north-pointer", "svg:compass-rose-n", "svg:scale-bar"] {
            assert_eq!(find(key).map(|a| a.category), Some("Maps & Navigation"), "{key}");
        }
    }

    #[test]
    fn environment_economy_and_construction_terms_all_find_icons() {
        for term in [
            "mining", "dam", "gold", "jade", "gas", "oil", "pipeline", "electricity", "grid",
            "government", "police station", "military camp", "military base", "village",
            "house", "bridge", "male", "female", "family", "children", "youth", "population",
            "farmer", "elderly", "disability",
        ] {
            assert!(!search(term, None, false).is_empty(), "{term}");
        }
        for key in [
            "svg:pylon", "svg:jade", "svg:gas-well", "svg:military-base", "svg:military-camp",
        ] {
            assert!(find(key).is_some() && svg_png(key).is_some(), "{key}");
        }
        let noto: Vec<_> = all().filter(|a| a.key.starts_with("noto:")).collect();
        assert!(noto.len() >= 74, "{} Noto place and people icons", noto.len());
        for icon in &noto {
            assert!(svg_png(icon.key).is_some() && is_picture(icon.key), "{}", icon.key);
        }
        assert_eq!(find("noto:village").unwrap().category, "Places & Buildings");
        assert_eq!(find("noto:timber").unwrap().category, "Nature & Ecology");
        assert_eq!(find("noto:farmer").unwrap().category, "People & Society");
    }

    #[test]
    fn country_flags_are_listed_searchable_and_drawn() {
        let flags = search("", Some("Flags & Symbols"), false);
        assert!(flags.iter().filter(|a| a.key.starts_with("flag:")).count() >= 255);
        let japan = search("Japan flag", None, false);
        assert_eq!(japan.len(), 1);
        assert_eq!(japan[0].key, "flag:japan");
        assert!(svg_png("flag:japan").is_some());
        assert!(find("flag:cote-d-ivoire").is_some());
        // saved projects keep the original Myanmar and Thailand keys
        assert!(find("flag:mm").is_some() && find("flag:th").is_some());
    }

    #[test]
    fn old_category_names_still_find_their_icons() {
        assert!(
            search("mining", None, false)
                .iter()
                .any(|a| a.name == "Mine")
        );
        assert!(
            search("dams", None, false)
                .iter()
                .any(|a| a.key == "svg:dam")
        );
        assert!(
            search("money", None, false)
                .iter()
                .any(|a| a.key == "draw:kyat-notes")
        );
    }
}
