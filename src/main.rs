#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod alignment;
mod amenities;
mod amenity_animation;
mod anim;
mod app;
mod assets;
mod audio;
mod background;
mod boundary_countries;
mod boundary_pick;
mod callout;
mod canvas_text;
mod chart_diagram;
mod chart_table;
mod clouds;
mod color_picker;
mod disk_cache;
mod export;
mod fire;
mod fonts;
mod footage_keys;
mod footage_region;
mod frame_route;
mod gallery;
mod geo;
mod globe_region;
mod import;
mod inspector;
mod keyframes;
mod lightning;
#[cfg(target_os = "macos")]
mod mac_open;
mod map_depth;
mod map_ink;
mod map_object_path;
mod map_objects;
mod map_palette;
mod map_services;
mod map_text;
mod map_tools;
mod marker_badge;
mod media;
mod media_motion;
mod media_source;
mod model3d;
mod model_attachment;
mod model_fireworks;
mod model_follow;
mod model_motion;
mod model_path_edit;
mod model_playback;
mod model_shadows;
mod model_surface_fx;
mod motion;
mod motion_analysis;
mod motion_estimator;
mod motion_path;
mod person_matte;
mod project;
mod rain;
mod recovery;
mod region;
mod region_aura;
mod region_block;
mod region_burning;
mod region_card;
mod region_controls;
mod region_extrude;
mod region_feather;
mod region_fill;
mod region_hatch;
mod region_label;
mod region_media;
mod region_motes;
mod region_neon;
mod region_particles;
mod region_photo;
mod region_ripple;
mod region_sparks;
mod region_sweep;
mod regional_atlas;
mod regional_boundaries;
mod regional_flags;
mod noto_icons;
mod head_facing;
mod line_kinds;
mod regional_places;
mod scene;
mod shape_transform;
mod shortcuts;
mod sound_library;
mod surface_clip;
mod templates;
mod terrain;
mod text_fill;
mod text_lighting;
mod textfx;
mod textfx_catalog;
mod textfx_warp;
mod theme;
mod tiles;
mod timeline;
mod timing;
mod tornado;
mod tracking;
mod tracking_plane;
mod video;
mod warp;
mod water;
mod weather;
mod weather_gpu;
mod workspace;

use eframe::egui;

const APP_ICON: &[u8] = include_bytes!("../assets/icons/app.png");

#[cfg(target_os = "macos")]
fn set_dock_icon() {
    use objc2::{AnyThread, MainThreadMarker};
    use objc2_app_kit::{NSApplication, NSImage};
    use objc2_foundation::NSData;

    let main = MainThreadMarker::new().expect("Dock icon requires the main thread");
    let data = NSData::with_bytes(APP_ICON);
    if let Some(image) = NSImage::initWithData(NSImage::alloc(), &data) {
        // SAFETY: This runs on the main thread and AppKit retains the image.
        unsafe { NSApplication::sharedApplication(main).setApplicationIconImage(Some(&image)) };
    }
}

fn main() -> eframe::Result {
    #[cfg(target_os = "macos")]
    let _document_handler = mac_open::install();
    let compact = cfg!(any(windows, target_os = "linux"));
    let viewport = egui::ViewportBuilder::default();
    #[cfg(target_os = "linux")]
    let viewport = viewport.with_app_id("openmapvideo");
    let opts = eframe::NativeOptions {
        renderer: eframe::Renderer::Wgpu,
        viewport: viewport
            // Keep the timeline visible on small desktops and virtual displays.
            .with_inner_size(if compact { [1120.0, 640.0] } else { [1400.0, 900.0] })
            .with_maximized(compact)
            .with_icon(eframe::icon_data::from_png_bytes(APP_ICON).expect("valid application icon"))
            .with_title("Open Map Video"),
        ..Default::default()
    };
    let project = std::env::args_os()
        .skip(1)
        .map(std::path::PathBuf::from)
        .find(|arg| {
            arg.extension()
                .and_then(std::ffi::OsStr::to_str)
                .is_some_and(|extension| {
                    extension.eq_ignore_ascii_case("omv") || extension.eq_ignore_ascii_case("json")
                })
        });
    eframe::run_native(
        "Open Map Video",
        opts,
        Box::new(move |cc| {
            #[cfg(target_os = "macos")]
            {
                mac_open::set_context(&cc.egui_ctx);
                set_dock_icon();
            }
            let mut app = app::App::new(cc);
            if let Some(path) = project {
                app.open_project(path);
            }
            Ok(Box::new(app))
        }),
    )
}
