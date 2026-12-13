#[test]
#[ignore = "requires GPU and FFmpeg"]
fn tornado_modes_paths_cuts_and_encoded_frames() {
    use crate::{
        motion_path::Path,
        project::{Aspect, Camera, CameraStop, Ease, Layer, Region},
        tornado::{Mode, Tornado},
    };
    let mut p = Project {
        duration: 1.,
        ..Default::default()
    };
    p.background.map = false;
    p.background.color = [48, 73, 88, 255];
    p.export = ExportSettings {
        aspect: Aspect::Square,
        format: Format::WebM,
        ..es_mp4(320, 24)
    };
    p.stops.push(CameraStop {
        t: 0.,
        hold: 0.,
        ease: Ease::Linear,
        cam: Camera {
            center: [0., 0.],
            zoom: 17.,
            bearing: 0.,
            pitch: 50.,
        },
        style: None,
        labels: None,
        dim: 0.,
        transition: Default::default(),
        zoom_delay: 0.,
        zoom_dur: None, camera_phase: None,
    });
    let mut region = Region::new(
        "Vortex".into(),
        vec![
            [-0.006, -0.006],
            [0.006, -0.006],
            [0.006, 0.006],
            [-0.006, 0.006],
        ],
    );
    region.start = 0.;
    region.end = 1.;
    let path = Path::new(vec![[-0.002, 0.0008], [0.002, 0.0008]], 0., 1.).unwrap();
    region.tornado = Some(Box::new(Tornado {
        seed: 124,
        radius: 160.,
        height: 380.,
        color: [235, 225, 209],
        dust: [176, 96, 51],
        fade_in: 0.,
        fade_out: 0.,
        path: Some(path),
        ..Default::default()
    }));
    p.insert_layer(0, Layer::Region(region), Default::default());
    let rs = test_rs();
    let tiles = TileCache::without_workers(std::env::temp_dir());
    let cancel = AtomicBool::new(false);
    let render = |gpu: &mut Gpu, p: &Project, t, fps| {
        render_frame(gpu, p, t, fps, 1, &tiles, &cancel).unwrap().0
    };
    let edit = |p: &Project, change: fn(&mut Tornado)| {
        let mut p = p.clone();
        let Layer::Region(r) = &mut p.layers[0] else {
            panic!()
        };
        change(r.tornado.as_mut().unwrap());
        p
    };
    let error = |a: &[u8], b: &[u8]| {
        a.iter()
            .zip(b)
            .map(|(a, b)| a.abs_diff(*b) as u64)
            .sum::<u64>()
    };
    let mut gpu = Gpu::new(&rs, [320, 320], &p);
    let first = render(&mut gpu, &p, 0.25, 24);
    let late = render(&mut gpu, &p, 0.75, 24);
    assert!(first == render(&mut gpu, &p, 0.25, 60));
    let mut empty = p.clone();
    empty.meta_mut(0).hidden = true;
    let bg = render(&mut gpu, &empty, 0.25, 24);
    let centroid = |frame: &[u8]| {
        let mut sum = 0.;
        let mut weight = 0.;
        for (i, (a, b)) in frame
            .as_chunks::<4>()
            .0
            .iter()
            .zip(bg.as_chunks::<4>().0)
            .enumerate()
        {
            let w = a[0].abs_diff(b[0]) as f64;
            sum += (i % 320) as f64 * w;
            weight += w;
        }
        sum / weight
    };
    let view = crate::geo::View::new(&p.stops[0].cam, [320., 320.], false);
    let x = |lon| view.project(crate::geo::to_world([lon, 0.0008])).unwrap()[0] as f64;
    let ground_delta = x(0.001) - x(-0.001);
    let measured = centroid(&late) - centroid(&first);
    assert!(
        ground_delta > 20. && (measured - ground_delta).abs() < ground_delta * 0.3,
        "projected ground motion {ground_delta}, image centroid motion {measured}"
    );
    let no_path = edit(&p, |s| s.path = None);
    assert!(error(&first, &render(&mut gpu, &no_path, 0.25, 24)) > 10000);
    let auto = render(&mut gpu, &no_path, 0.5, 24);
    let funnel = edit(&no_path, |s| s.mode = Mode::Funnel);
    let funnel_pixels = render(&mut gpu, &funnel, 0.5, 24);
    assert!(error(&auto, &funnel_pixels) < 100);
    let eye = edit(&no_path, |s| s.mode = Mode::Eye);
    assert!(error(&funnel_pixels, &render(&mut gpu, &eye, 0.5, 24)) > 10000);
    let mut overhead = no_path.clone();
    overhead.stops[0].cam.pitch = 0.;
    let overhead_eye = edit(&overhead, |s| s.mode = Mode::Eye);
    assert!(render(&mut gpu, &overhead, 0.5, 24) == render(&mut gpu, &overhead_eye, 0.5, 24));
    for (label, changed) in [
        ("spin", edit(&funnel, |s| s.spin = -1.)),
        ("size", edit(&funnel, |s| s.radius *= 0.5)),
        ("height", edit(&funnel, |s| s.height *= 0.35)),
        ("strength", edit(&funnel, |s| s.intensity = 0.1)),
        ("density", edit(&funnel, |s| s.density = 0.1)),
        ("lean", edit(&funnel, |s| s.lean = 40.)),
        ("bearing", edit(&funnel, |s| s.bearing = 180.)),
        ("debris", edit(&funnel, |s| s.debris = 0.)),
        ("sway", edit(&funnel, |s| s.sway = 1.)),
        ("tint", edit(&funnel, |s| s.color = [235, 30, 10])),
        ("dust tint", edit(&funnel, |s| s.dust = [0, 255, 0])),
        ("opacity", edit(&funnel, |s| s.opacity = 0.4)),
        ("fade", edit(&funnel, |s| s.fade_in = 2.)),
        ("seed", edit(&funnel, |s| s.seed += 1)),
    ] {
        assert!(
            error(&funnel_pixels, &render(&mut gpu, &changed, 0.5, 24)) > 500,
            "{label}"
        );
    }
    // Bring the footprint boundary within the radius of the expanding funnel.
    let mut narrow = funnel.clone();
    let Layer::Region(region) = &mut narrow.layers[0] else {
        unreachable!()
    };
    for point in &mut region.points {
        point[0] *= 0.25;
        point[1] *= 0.25;
    }
    let hard = render(&mut gpu, &narrow, 0.5, 24);
    let soft = render(&mut gpu, &edit(&narrow, |s| s.softness = 1.), 0.5, 24);
    assert!(error(&hard, &soft) > 500 && error(&soft, &bg) < error(&hard, &bg));
    let mut split = p.clone();
    assert!(crate::timeline::split_layer(&mut split, 0, 0.5));
    let split: Project = serde_json::from_str(&serde_json::to_string(&split).unwrap()).unwrap();
    assert!(late == render(&mut gpu, &split, 0.75, 60));
    let mut cut = split.clone();
    assert!(crate::timeline::trim_before(&mut cut, 0.5));
    assert!(late == render(&mut gpu, &cut, 0.25, 24));
    let mut hd = Gpu::new(&rs, [640, 640], &p);
    let large = render(&mut hd, &funnel, 0.5, 24);
    let small = image::imageops::resize(
        &image::RgbaImage::from_raw(640, 640, large.clone()).unwrap(),
        320,
        320,
        image::imageops::FilterType::Triangle,
    );
    assert!((error(&funnel_pixels, small.as_raw()) as f64) / (funnel_pixels.len() as f64) < 2.);
    for (name, pixels) in [
        ("funnel", large),
        ("eye", render(&mut hd, &overhead, 0.5, 24)),
    ] {
        image::save_buffer(
            std::env::temp_dir().join(format!("omv-tornado-{name}.png")),
            &pixels,
            640,
            640,
            image::ColorType::Rgba8,
        )
        .unwrap();
    }
    let output = std::env::temp_dir().join(format!("omv-tornado-{}.webm", std::process::id()));
    run(&split, &output, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
    assert_eq!(count_frames(&output), 24);
    for (t, want) in [(0.25, &first), (0.75, &late)] {
        let decoded = crate::video::decode_frame(&output, t + 0.00001, 320, &cancel).unwrap();
        assert!((error(decoded.as_raw(), want) as f64) / (want.len() as f64) < 2.);
        assert!(error(decoded.as_raw(), want) < error(decoded.as_raw(), &bg) / 2);
    }
    let repeat = output.with_extension("repeat.webm");
    run(&split, &repeat, &rs, &tiles, &AtomicU32::new(0), &cancel).unwrap();
    let decoded = decoded_rgba(&output);
    assert_eq!(decoded.len(), 320 * 320 * 4 * 24);
    assert!(
        decoded == decoded_rgba(&repeat),
        "repeated tornado export changed pixels"
    );
    std::fs::remove_file(output).unwrap();
    std::fs::remove_file(repeat).unwrap();

    let mut worst = edit(&p, |s| {
        s.density = 1.;
        s.debris = 1.;
        s.outline = true;
    });
    let Layer::Region(r) = &mut worst.layers[0] else {
        panic!()
    };
    r.points = (0..2048)
        .map(|i| {
            let (a, b) = (std::f64::consts::TAU * i as f64 / 2048.).sin_cos();
            [a * 0.006, b * 0.006]
        })
        .collect();
    let mut big = Gpu::new(&rs, [1920, 1080], &worst);
    let mut samples = Vec::new();
    for tick in 0..13 {
        let start = std::time::Instant::now();
        std::hint::black_box(render(&mut big, &worst, 0.4 + tick as f32 / 60., 60));
        let elapsed = start.elapsed();
        if tick == 0 {
            println!("1080p tornado cold with GPU readback {elapsed:?}");
        } else {
            samples.push(elapsed);
        }
    }
    samples.sort();
    println!(
        "1080p tornado 12 warm frames with readback median {:?}, maximum {:?}",
        (samples[5] + samples[6]) / 2,
        samples[11]
    );
}
