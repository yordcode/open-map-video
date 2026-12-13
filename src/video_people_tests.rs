use super::*;
use crate::project::{Layer, Project};
use image::{Rgba, RgbaImage};

fn overlay(path: PathBuf, people: bool) -> Layer {
    let mut layer = Layer::new_overlay(
        crate::app::START.center,
        String::new(),
        1.0,
        "Footage".into(),
        10.0,
    );
    let Layer::Overlay {
        media,
        end,
        opacity,
        ..
    } = &mut layer
    else {
        unreachable!()
    };
    media.video = Some(VideoClip {
        path,
        duration: 2.0,
        ..Default::default()
    });
    media.video_people_matte = people;
    media.screen = true;
    media.width = 1.0;
    media.height = 1.0;
    *end = 2.0;
    *opacity = 1.0;
    layer
}

#[test]
fn masked_and_unmasked_video_cache_entries_never_substitute_each_other() {
    let path = PathBuf::from("example.mp4");
    let project = Project {
        layers: vec![overlay(path.clone(), false), overlay(path.clone(), true)],
        ..Default::default()
    };
    let wanted = requests(&project, 1.0).unwrap();
    assert_eq!(wanted.len(), 2);
    assert_ne!(wanted[0].source, wanted[1].source);
    assert_ne!(wanted[0].key, wanted[1].key);

    let mut cache = Cache::default();
    cache.insert(
        &wanted[0],
        RgbaImage::from_pixel(1, 1, Rgba([60, 90, 130, 255])),
        &wanted,
    );
    assert!(cache.frame(&path, 1.0, true, None).is_none());
    cache.insert(
        &wanted[1],
        RgbaImage::from_pixel(1, 1, Rgba([60, 90, 130, 0])),
        &wanted,
    );
    assert_eq!(
        cache
            .frame(&path, 0.9, false, None)
            .unwrap()
            .1
            .get_pixel(0, 0)[3],
        255
    );
    assert_eq!(
        cache
            .frame(&path, 0.9, true, None)
            .unwrap()
            .1
            .get_pixel(0, 0)[3],
        0
    );

    let data = serde_json::to_value(&project).unwrap();
    assert!(
        data["layers"][0]["media"]
            .get("video_people_matte")
            .is_none()
    );
    let reopened: Project = serde_json::from_value(data).unwrap();
    assert!(requests(&reopened, 1.0).unwrap()[1].people_matte);
}

#[cfg(not(any(target_os = "macos", windows)))]
#[test]
fn unsupported_host_rejects_a_visible_video_mask_without_opening_the_source() {
    let mut project = Project {
        layers: vec![overlay(PathBuf::from("/unavailable/example.mp4"), true)],
        ..Default::default()
    };
    assert!(check_export_backend(&project).is_err());
    let request = requests(&project, 1.0).unwrap().remove(0);
    assert!(
        request
            .decode(None, &AtomicBool::new(false))
            .unwrap_err()
            .to_string()
            .contains(crate::person_matte::VIDEO_UNAVAILABLE)
    );
    project.meta_mut(0).hidden = true;
    assert!(check_export_backend(&project).is_ok());
}

#[cfg(any(target_os = "macos", windows))]
#[test]
#[ignore = "requires native segmentation, FFmpeg and OMV_PERSON_VIDEO pointing to a portrait clip"]
fn native_people_video_uses_live_and_reopened_prepared_masks() {
    let path = PathBuf::from(std::env::var_os("OMV_PERSON_VIDEO").expect("Set OMV_PERSON_VIDEO"));
    let cancel = AtomicBool::new(false);
    let progress = std::sync::atomic::AtomicU32::new(0);
    let mut project = Project {
        layers: vec![overlay(path.clone(), true)],
        ..Default::default()
    };
    let time = 0.25;
    let plain = decode_frame(&path, time, 2048, &cancel).unwrap();
    assert!(plain.pixels().all(|pixel| pixel[3] == 255));
    assert!(check_export_backend(&project).is_ok());
    let request = requests(&project, time).unwrap().remove(0);
    let (live, _) = request.decode(None, &cancel).unwrap();
    let assert_matte = |image: &RgbaImage| {
        assert_eq!(image.dimensions(), plain.dimensions());
        let samples = (image.width() * image.height()) as usize / 50;
        assert!(image.pixels().filter(|pixel| pixel[3] > 230).count() > samples);
        assert!(image.pixels().filter(|pixel| pixel[3] < 25).count() > samples);
    };
    assert_matte(&live);

    let (sequence, proof) =
        crate::person_matte::sequence::prepare(&path, Some([0.2, 0.75]), &cancel, &progress)
            .unwrap();
    assert_eq!(progress.load(Ordering::Relaxed), 100);
    let Layer::Overlay { media, .. } = &mut project.layers[0] else {
        unreachable!()
    };
    media.prepared_people_matte = Some(sequence);
    let request = requests(&project, time).unwrap().remove(0);
    let (prepared, _) = request.decode(Some(&proof), &cancel).unwrap();
    assert_matte(&prepared);

    let reopened: Project = serde_json::from_slice(&serde_json::to_vec(&project).unwrap()).unwrap();
    let request = requests(&reopened, time).unwrap().remove(0);
    assert!(request.prepared.is_some());
    assert_eq!(request.decode(None, &cancel).unwrap().0, prepared);
    let mut cache = Cache::default();
    cache.ensure(&reopened, time, &cancel).unwrap();
    let sequence = request.prepared.as_deref().unwrap();
    for outside in [0.1, 0.9] {
        let live_request = requests(&reopened, outside).unwrap().remove(0);
        assert!(live_request.prepared.is_none());
        assert_ne!(live_request.source, request.source);
        assert!(cache.frame(&path, outside, true, Some(sequence)).is_none());
    }
}
