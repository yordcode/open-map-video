//! Editable TextFX looks grouped by their underlying animation.
use crate::project::{Layer, TEXT_FX, TextFxPreset, TextFxStyle};

#[derive(Clone, Copy)]
struct Format {
    size: f32,
    speed: f32,
    weight: u16,
    tracking: f32,
    italic: bool,
    underline: bool,
    rotation: f32,
    curve: f32,
}

const DISPLAY: Format = Format {
    size: 130.,
    speed: 0.9,
    weight: 900,
    tracking: -1.5,
    italic: false,
    underline: false,
    rotation: 0.,
    curve: 0.,
};
const SPACED: Format = Format {
    size: 106.,
    speed: 1.15,
    weight: 700,
    tracking: 7.,
    ..DISPLAY
};
const EDITORIAL: Format = Format {
    size: 114.,
    speed: 1.25,
    weight: 600,
    tracking: 1.5,
    italic: true,
    ..DISPLAY
};
const LABEL: Format = Format {
    size: 102.,
    speed: 0.82,
    weight: 800,
    tracking: 3.,
    ..DISPLAY
};
const RULED: Format = Format {
    size: 110.,
    speed: 1.02,
    weight: 600,
    tracking: 4.,
    underline: true,
    ..DISPLAY
};
const SLANTED: Format = Format {
    size: 114.,
    speed: 0.92,
    tracking: -2.,
    italic: true,
    rotation: -6.,
    ..DISPLAY
};
const ARCHED: Format = Format {
    size: 116.,
    speed: 1.1,
    weight: 800,
    tracking: 2.,
    curve: 0.42,
    ..DISPLAY
};
const TERMINAL: Format = Format {
    size: 100.,
    speed: 0.78,
    weight: 500,
    tracking: 3.5,
    ..DISPLAY
};

struct Look {
    name: &'static str,
    ink: [u32; 3],
    format: Format,
}

const fn look(name: &'static str, ink: [u32; 3], format: Format) -> Look {
    Look { name, ink, format }
}

// Foreground, accent and shadow for each finish. The shared format controls affect
// the actual layer, so a look remains portable and editable after insertion.
const LOOKS: [(TextFxStyle, [Look; 5]); 17] = [
    (
        TextFxStyle::Headline,
        [
            look("Chalk headline", [0xf8f3e4, 0xbae1e9, 0x1c293c], RULED),
            look("Sea glass headline", [0xc4fcec, 0x35ceb2, 0x102b42], SPACED),
            look(
                "Electric pink headline",
                [0xffddeb, 0xf651ab, 0x572047],
                SLANTED,
            ),
            look("Citrus sprint", [0xffedb4, 0xfca350, 0x553422], LABEL),
            look(
                "Midnight amber headline",
                [0xf9d48e, 0xf1aa65, 0x322b4e],
                DISPLAY,
            ),
        ],
    ),
    (
        TextFxStyle::Stamp,
        [
            look("Indigo seal", [0xc7c5ff, 0x938eff, 0x26214e], SPACED),
            look("Clay mark", [0xffc2a5, 0xf08d7d, 0x511f23], SLANTED),
            look("Jade stamp", [0xabf3d1, 0x72d3a4, 0x173d33], LABEL),
            look("Plum seal", [0xe2c2ff, 0xc67bdc, 0x4b2354], ARCHED),
            look("Coral imprint", [0xffd5b9, 0xff9885, 0x4f2a30], DISPLAY),
        ],
    ),
    (
        TextFxStyle::Neon,
        [
            look("Mint neon", [0xe0fff5, 0x0cecac, 0x09363b], SPACED),
            look("Violet tube", [0xf0e8ff, 0x966bff, 0x2a1348], LABEL),
            look("Amber filament", [0xffffd8, 0xffad40, 0x52292e], EDITORIAL),
            look("Pink arc", [0xffe5f0, 0xff63a6, 0x4b153e], ARCHED),
            look("Ice blue neon", [0xe3f8ff, 0x59bcff, 0x12354b], TERMINAL),
        ],
    ),
    (
        TextFxStyle::Gold,
        [
            look(
                "Champagne lettering",
                [0xf6e3bd, 0xfff2d7, 0x6e4842],
                EDITORIAL,
            ),
            look("Copper leaf", [0xe9916b, 0xffdbb1, 0x582b27], RULED),
            look("Frosted silver", [0xbfcfda, 0xf7fdff, 0x3b4659], SPACED),
            look("Rose gilt", [0xf8c1b2, 0xffe2dd, 0x632f44], SLANTED),
            look("Honey engraving", [0xe9b868, 0xffe5a0, 0x52382a], ARCHED),
        ],
    ),
    (
        TextFxStyle::Block3D,
        [
            look("Terracotta block", [0xffe2cc, 0xe9b097, 0xa55246], DISPLAY),
            look("Poolside block", [0xd8fbf7, 0x75e5df, 0x247599], SLANTED),
            look("Plum block", [0xf2ddff, 0xd6baff, 0x6d4d97], LABEL),
            look("Sunbeam block", [0xffecb2, 0xfac978, 0xbb6b38], ARCHED),
            look("Polar block", [0xf1f8fc, 0xc0dbe8, 0x506889], SPACED),
        ],
    ),
    (
        TextFxStyle::Ticker,
        [
            look("Ochre ticker", [0x35232c, 0xe8b458, 0x503632], LABEL),
            look("Aqua ticker", [0x152e3d, 0x84e4db, 0x19363c], TERMINAL),
            look(
                "Rose desk ticker",
                [0x372134, 0xf4aec3, 0x662849],
                EDITORIAL,
            ),
            look("Ice ticker", [0x253042, 0xc6dcea, 0x2a4058], SPACED),
            look("Citrus bulletin", [0x302719, 0xf7dc76, 0x564023], SLANTED),
        ],
    ),
    (
        TextFxStyle::Pills,
        [
            look("Mint tabs", [0x17312e, 0xa7ead6, 0x235951], LABEL),
            look("Blush tabs", [0x422a3b, 0xf2c3d2, 0x673e56], EDITORIAL),
            look("Blue enamel tabs", [0x202b42, 0xbcd9fa, 0x344f81], SPACED),
            look("Daffodil tabs", [0x3d2a26, 0xffdb79, 0x674530], ARCHED),
            look("Pale stone tabs", [0x35333b, 0xe3dbd0, 0x64564c], RULED),
        ],
    ),
    (
        TextFxStyle::ScriptBold,
        [
            look(
                "Terracotta script",
                [0xf8e0c6, 0xf1a384, 0x55282a],
                EDITORIAL,
            ),
            look("Jasmine script", [0xf7f5e4, 0xcce1a8, 0x334c3a], SPACED),
            look("Orchid signature", [0xffedf5, 0xf5b2da, 0x572e54], RULED),
            look("River script", [0xe7f7fc, 0x8ecadd, 0x234663], LABEL),
            look("Copperplate title", [0xffe6cc, 0xf7bd94, 0x58392f], ARCHED),
        ],
    ),
    (
        TextFxStyle::PriceTag,
        [
            look("Saffron offer", [0xfff1bb, 0xd68c32, 0x59412c], DISPLAY),
            look("Jade offer", [0xedfff5, 0x29836c, 0x143832], LABEL),
            look("Berry discount", [0xffe9f3, 0xc14f90, 0x592942], SLANTED),
            look("Ice blue price", [0xeafaff, 0x437faa, 0x243d62], TERMINAL),
            look("Copper ticket", [0xffe7cc, 0xb7714e, 0x593828], RULED),
        ],
    ),
    (
        TextFxStyle::SlideUp,
        [
            look("Cloudline rise", [0xf4f6f4, 0xbfd7e8, 0x3a4b56], SPACED),
            look("Orchid rise", [0xf7e9ff, 0xdc9bdd, 0x5a3459], EDITORIAL),
            look("Rainforest rise", [0xe3f7ea, 0x85d4a3, 0x33564a], LABEL),
            look("Citrus underline", [0xffedaf, 0xeec15d, 0x603c2a], SLANTED),
            look("Coral horizon", [0xffe6d8, 0xf1a090, 0x5a3241], ARCHED),
        ],
    ),
    (
        TextFxStyle::Typewriter,
        [
            look("Field notes", [0xf5e9c8, 0xeac56c, 0x635546], EDITORIAL),
            look("Mint terminal", [0xc6ffd9, 0x66e4af, 0x17514c], TERMINAL),
            look("Blueprint typing", [0xdef4ff, 0x83cdfa, 0x254969], RULED),
            look("Petal letter", [0xffe8ed, 0xeca9c9, 0x654052], SPACED),
            look("Amber dispatch", [0xffe9b3, 0xffb85f, 0x6f471f], LABEL),
        ],
    ),
    (
        TextFxStyle::Glitch,
        [
            look(
                "Ultraviolet glitch",
                [0xf3eaff, 0x936eff, 0xf982d6],
                SLANTED,
            ),
            look("Aqua scan", [0xe7fefa, 0x38ddc2, 0x488bff], TERMINAL),
            look("Polar interference", [0xe9f3ff, 0x85bcff, 0xaa95f5], SPACED),
            look("Warm signal", [0xffefda, 0xfbaa58, 0xf0718b], LABEL),
            look("Red channel", [0xffedf4, 0x6bc5e6, 0xe34663], DISPLAY),
        ],
    ),
    (
        TextFxStyle::BrushedMetal,
        [
            look("Warm brass", [0xecc376, 0xffedbd, 0x76523b], RULED),
            look("Blue steel", [0x9bb9cd, 0xe1f6ff, 0x244461], SPACED),
            look("Pink nickel", [0xd6acba, 0xffe6f1, 0x74475f], EDITORIAL),
            look("Black titanium", [0x8da5b6, 0xdbe7ef, 0x1b2d3d], LABEL),
            look("Bright bronze", [0xdba084, 0xffd9ba, 0x633c39], SLANTED),
        ],
    ),
    (
        TextFxStyle::Marquee,
        [
            look(
                "Red velvet marquee",
                [0xffeee0, 0xffc380, 0x752f43],
                EDITORIAL,
            ),
            look("Midnight marquee", [0xe6f9ff, 0x89cfff, 0x143a56], SPACED),
            look("Orchid lights", [0xffeafa, 0xfc9de2, 0x542e5a], ARCHED),
            look("Teal marquee", [0xe3fcf5, 0x77f0ce, 0x204950], LABEL),
            look("Amber bulbs", [0xfff2be, 0xffdc8a, 0x51403b], DISPLAY),
        ],
    ),
    (
        TextFxStyle::OffsetPrint,
        [
            look("Coastal print", [0xf7edd4, 0x59b4c9, 0xd67973], EDITORIAL),
            look("Mulberry print", [0xffe6e4, 0xc291e4, 0xda7757], SLANTED),
            look("Aqua registration", [0xecfaf2, 0x6ac0aa, 0x7088d3], RULED),
            look("Saffron ink", [0xffecc3, 0xeab665, 0xad6ec2], DISPLAY),
            look("Blue risograph", [0xe9f4fd, 0x648eef, 0x50c6c2], SPACED),
        ],
    ),
    (
        TextFxStyle::Pennant,
        [
            look(
                "Blue harbour pennant",
                [0x193547, 0xaed9eb, 0x438aaa],
                SPACED,
            ),
            look("Rose pennant", [0x482936, 0xf8c3cc, 0xc77691], EDITORIAL),
            look("Orchard pennant", [0x2f3c28, 0xd0e5a8, 0x7ca47a], ARCHED),
            look("Cream pennant", [0x4c342a, 0xffebbf, 0xb18a65], RULED),
            look("Coral pennant", [0x492c3d, 0xffb8a3, 0xce6b75], SLANTED),
        ],
    ),
    (
        TextFxStyle::SplitFlap,
        [
            look("Amber departures", [0xfff0c0, 0xffc86f, 0x493628], TERMINAL),
            look("Indigo timetable", [0xe7ecff, 0x9cb2ff, 0x283359], SPACED),
            look("Mint station board", [0xe4fff1, 0x8ee6bf, 0x254737], LABEL),
            look("Rose timetable", [0xffecf2, 0xf7a8c5, 0x52344a], EDITORIAL),
            look("Pale steel board", [0xf1f8fa, 0xadc8d4, 0x3c4b54], RULED),
        ],
    ),
];

#[derive(Clone, Copy)]
pub(crate) struct Entry {
    preset: &'static TextFxPreset,
    look: Option<&'static Look>,
}

impl Entry {
    pub(crate) fn name(self) -> &'static str {
        self.look.map_or(self.preset.name, |look| look.name)
    }

    pub(crate) fn layer(self) -> Layer {
        let mut layer = Layer::new_text_fx(self.preset, [0.5, 0.5]);
        if let Some(look) = self.look
            && let Layer::TextFx {
                color,
                accent,
                shadow,
                size,
                speed,
                text_style,
                rotation,
                curve,
                ..
            } = &mut layer
        {
            let rgba = |rgb: u32| {
                let [_, r, g, b] = rgb.to_be_bytes();
                [r, g, b, 255]
            };
            [*color, *accent, *shadow] = look.ink.map(rgba);
            let format = look.format;
            *size = format.size;
            *speed = format.speed;
            *rotation = format.rotation;
            *curve = format.curve;
            text_style.weight = format.weight;
            text_style.letter = format.tracking;
            text_style.italic = format.italic;
            text_style.underline = format.underline;
        }
        layer
    }
}

pub(crate) fn entries(query: &str, family: Option<TextFxStyle>) -> Vec<Entry> {
    let query = query.trim().to_lowercase();
    let mut entries = Vec::new();
    let mut alternate_looks = Vec::new();
    for preset in &TEXT_FX {
        if family.is_some_and(|style| style != preset.style) {
            continue;
        }
        let family_matches = query.is_empty()
            || preset.name.to_lowercase().contains(&query)
            || preset.tags.contains(&query)
            || preset.sample.to_lowercase().contains(&query);
        if family_matches {
            entries.push(Entry { preset, look: None });
        }
        if let Some((_, looks)) = LOOKS.iter().find(|(style, _)| *style == preset.style) {
            alternate_looks.extend(
                looks
                    .iter()
                    .filter(|look| family_matches || look.name.to_lowercase().contains(&query))
                    .map(|look| Entry {
                        preset,
                        look: Some(look),
                    }),
            );
        }
    }
    entries.extend(alternate_looks);
    entries
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geo::View;
    use crate::project::{Camera, Project};
    use egui::{Pos2, Rect, vec2};
    use std::collections::HashSet;

    #[test]
    fn catalogue_looks_render_and_save_as_independent_editable_layers() {
        let all = entries("", None);
        assert_eq!(all.len(), 102);
        assert_eq!(
            all.iter()
                .map(|entry| entry.name())
                .collect::<HashSet<_>>()
                .len(),
            all.len()
        );
        for base in &TEXT_FX {
            let family = entries("", Some(base.style));
            assert_eq!(family.len(), 6, "{}", base.name);
            assert_eq!(family[0].layer(), Layer::new_text_fx(base, [0.5, 0.5]));
        }
        assert_eq!(entries("  WARM BRASS ", None).len(), 1);
        assert!(entries("warm brass", Some(TextFxStyle::Glitch)).is_empty());
        assert_eq!(entries("chrome", Some(TextFxStyle::BrushedMetal)).len(), 6);

        let project = Project {
            layers: all.iter().map(|entry| entry.layer()).collect(),
            ..Default::default()
        };
        let unique = project
            .layers
            .iter()
            .map(|layer| serde_json::to_string(layer).unwrap())
            .collect::<HashSet<_>>();
        assert_eq!(unique.len(), all.len());
        let directory = tempfile::tempdir().unwrap();
        let file = directory.path().join("textfx-catalogue.omv");
        crate::project::save(&project, &file).unwrap();
        let reopened = crate::project::load(&file).unwrap();
        assert_eq!(reopened.layers, project.layers);

        let ctx = egui::Context::default();
        ctx.set_fonts(crate::theme::fonts());
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(252., 118.));
        let height = (rect.height() * 1.6).min(rect.width() * 0.84);
        let frame = Rect::from_center_size(rect.center(), vec2(height * 16. / 9., height));
        let camera = Camera {
            center: [96.2, 16.8],
            zoom: 10.,
            bearing: 0.,
            pitch: 0.,
        };
        let view = View::new(&camera, frame.size().into(), false);
        for (entry, layer) in all.iter().zip(&reopened.layers) {
            let mut bounds = None;
            let mut output = ctx.run_pass(
                egui::RawInput {
                    screen_rect: Some(rect),
                    ..Default::default()
                },
                |ctx| {
                    let painter = ctx
                        .layer_painter(egui::LayerId::background())
                        .with_clip_rect(rect);
                    bounds = crate::textfx::paint(&painter, &view, frame, 1.5, layer);
                },
            );
            let primitives = ctx.tessellate(output.shapes, 1.);
            output.textures_delta.clear();
            assert!(
                bounds.is_some_and(|bounds| bounds.is_finite() && bounds.intersects(rect)),
                "{}",
                entry.name()
            );
            assert!(primitives.iter().any(|primitive| matches!(&primitive.primitive,
                egui::epaint::Primitive::Mesh(mesh) if mesh.vertices.iter().any(|vertex| vertex.color.a() > 16)
                    && !mesh.indices.is_empty())), "{} drew nothing", entry.name());
        }
    }
}
