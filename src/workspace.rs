//! Local editor layout preferences, stored separately from projects.

use serde::{Deserialize, Serialize};
use std::{io::Write, path::Path};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Layout {
    Standard,
    #[default]
    FullWidthTimeline,
    MiddleInspector,
    TopToolbar,
}

impl Layout {
    pub const ALL: [Self; 4] = [
        Self::FullWidthTimeline,
        Self::MiddleInspector,
        Self::Standard,
        Self::TopToolbar,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Standard => "Studio",
            Self::FullWidthTimeline => "Default",
            Self::MiddleInspector => "Mirror",
            Self::TopToolbar => "Panorama",
        }
    }

    pub fn flyout_align(self) -> egui::RectAlign {
        if self == Self::TopToolbar {
            egui::RectAlign::BOTTOM_START
        } else {
            egui::RectAlign::RIGHT_START
        }
    }

    pub fn menu_row(self, ui: &mut egui::Ui, selected: bool) -> egui::Response {
        use egui::{Rect, Stroke, StrokeKind, pos2, vec2};
        let label = self.label();
        let response = ui.add(egui::Button::selectable(
            selected,
            (egui::RichText::new("\u{2003}").size(22.0), label),
        ));
        response.widget_info(|| {
            egui::WidgetInfo::selected(egui::Role::Button, response.enabled(), selected, label)
        });
        let ink = ui
            .style()
            .interact_selectable(&response, selected)
            .fg_stroke
            .color;
        // Draw the square symbols directly so they work without Unicode font fallback.
        let square = Rect::from_center_size(
            pos2(
                response.rect.left() + ui.spacing().button_padding.x + 8.0,
                response.rect.center().y,
            ),
            vec2(14.0, 14.0),
        );
        let mut fill = square;
        match self {
            Self::FullWidthTimeline => fill = square.shrink(3.0),
            Self::MiddleInspector => fill.max.x = square.center().x,
            Self::Standard => fill.min.x = square.center().x,
            Self::TopToolbar => fill.max.y = square.center().y,
        }
        ui.painter().rect_filled(fill, 0.0, ink);
        ui.painter()
            .rect_stroke(square, 1.0, Stroke::new(1.0, ink), StrokeKind::Inside);
        response
    }

    pub fn inspector_panel(self) -> &'static str {
        match self {
            Self::Standard => "inspector",
            Self::FullWidthTimeline => "inspector-full-width-timeline",
            Self::MiddleInspector => "inspector-middle",
            Self::TopToolbar => "inspector-top-toolbar",
        }
    }

    pub fn path() -> Option<std::path::PathBuf> {
        dirs::data_local_dir().map(|dir| dir.join("openmapvideo/workspace.json"))
    }

    pub fn load(path: &Path) -> anyhow::Result<Self> {
        match std::fs::read(path) {
            Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(error.into()),
        }
    }

    pub fn save(self, path: &Path) -> anyhow::Result<()> {
        let mut bytes = serde_json::to_vec(&self)?;
        bytes.push(b'\n');
        write_atomic(path, &bytes)
    }
}

/// Writes `bytes` to `path` through a synced temporary file in the same folder, so a crash or a
/// full disk leaves the old file whole instead of a truncated one.
pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> anyhow::Result<()> {
    let dir = path
        .parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    std::fs::create_dir_all(dir)?;
    let mut temp = tempfile::NamedTempFile::new_in(dir)?;
    temp.write_all(bytes)?;
    temp.as_file().sync_all()?;
    temp.persist(path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preferences_round_trip_and_reset_separately_from_projects() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("openmapvideo/workspace.json");
        assert_eq!(Layout::load(&path).unwrap(), Layout::FullWidthTimeline);
        for layout in Layout::ALL {
            layout.save(&path).unwrap();
            assert_eq!(Layout::load(&path).unwrap(), layout);
        }
        Layout::default().save(&path).unwrap();
        assert_eq!(Layout::load(&path).unwrap(), Layout::FullWidthTimeline);
    }
}
