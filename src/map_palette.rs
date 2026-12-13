use egui::{Color32, ColorImage};

pub(crate) type Palette = [[u8; 3]; 3];

pub(crate) fn apply(image: &mut ColorImage, palette: Palette) {
    // Put the middle anchor in the highlight range of the light canvas tiles.
    let colors: [[u8; 3]; 256] = std::array::from_fn(|index| {
        let (from, to, step, span) = if index <= 200 {
            (palette[0], palette[1], index, 200)
        } else {
            (palette[1], palette[2], index - 200, 55)
        };
        std::array::from_fn(|channel| {
            ((usize::from(from[channel]) * (span - step)
                + usize::from(to[channel]) * step
                + span / 2)
                / span) as u8
        })
    });
    for pixel in &mut image.pixels {
        let [red, green, blue, alpha] = pixel.to_srgba_unmultiplied();
        let gray =
            (77 * usize::from(red) + 150 * usize::from(green) + 29 * usize::from(blue) + 128) / 256;
        let [red, green, blue] = colors[gray];
        *pixel = Color32::from_rgba_unmultiplied(red, green, blue, alpha);
    }
}
