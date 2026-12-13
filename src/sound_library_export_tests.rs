#[test]
#[ignore = "requires GPU and FFmpeg"]
fn built_in_sound_library_clip_reopens_moves_splits_and_exports() {
    let dir = tempfile::tempdir().unwrap();
    let dry_cache = dir.path().join("source-cache");
    let sound = crate::sound_library::SOUNDS
        .iter()
        .find(|s| s.id == "pattala-mallets")
        .unwrap();

    let mut source = sound.clip(&dry_cache, 0.63, 0).unwrap();
    source.trim = 0.035;
    source.volume = 0.72;
    source.fade_in = 0.02;
    source.fade_out = 0.08;
    let (left, right) = crate::timeline::split_audio(&source, 0.85).unwrap();
    let motor = crate::sound_library::SOUNDS
        .iter()
        .find(|s| s.id == "long-tail-motor")
        .unwrap();
    let mut ambience = motor.clip(&dry_cache, 1.56, 0).unwrap();
    ambience.volume = 0.48;
    ambience.fade_in = 0.065;
    ambience.fade_out = 0.12;
    let audio_end = ambience.end();
    let original_motor_pcm = std::fs::read(&ambience.path).unwrap();
    let mut p = Project {
        duration: 4.0,
        audio: vec![left, right, ambience],
        export: ExportSettings {
            format: Format::WebM,
            ..es_mp4(240, 20)
        },
        ..Default::default()
    };
    p.background.map = false;
    let file = dir.path().join("project.omv");
    crate::project::save(&p, &file).unwrap();
    let serialized = std::fs::read_to_string(&file).unwrap();
    assert!(serialized.contains("omv-sfx:v1/pattala-mallets"));
    assert!(serialized.contains("omv-sfx:v1/long-tail-motor"));
    assert!(!serialized.contains("source-cache"));
    std::fs::remove_dir_all(dry_cache).unwrap();
    let moved = dir.path().join("移動後");
    std::fs::create_dir(&moved).unwrap();
    let new_file = moved.join("အသံ.omv");
    std::fs::rename(&file, &new_file).unwrap();
    let mut loaded = crate::project::load(&new_file).unwrap();
    assert_eq!(loaded.audio.len(), 3);
    assert_eq!(loaded.audio[2].label(), motor.name);
    assert_eq!(
        std::fs::read(&loaded.audio[2].path).unwrap(),
        original_motor_pcm
    );
    assert_eq!(loaded.audio[0].label(), sound.name);
    assert_eq!(loaded.audio[1].start, 0.85);
    assert!(loaded.audio[1].trim > source.trim);
    assert!(
        loaded
            .audio
            .iter()
            .all(|clip| clip.path.is_absolute() && clip.path.is_file())
    );

    let portable = moved.join("portable.omv");
    crate::assets::bundle(&loaded, &portable).unwrap();
    let portable_project = crate::project::load(&portable).unwrap();
    for (bundled, original) in portable_project.audio.iter().zip(&loaded.audio) {
        assert!(bundled.path.starts_with(moved.join("portable.omv.assets")));
        assert_eq!(
            std::fs::read(&bundled.path).unwrap(),
            std::fs::read(&original.path).unwrap()
        );
    }

    loaded.export = p.export;
    let out = moved.join("sfx.webm");
    let tiles = TileCache::without_workers(dir.path().join("tiles"));
    run(
        &loaded,
        &out,
        &test_rs(),
        &tiles,
        &AtomicU32::new(0),
        &AtomicBool::new(false),
    )
    .unwrap();
    let decoded = Command::new(ffmpeg_path())
        .args(["-v", "error", "-protocol_whitelist", "file,pipe,fd", "-i"])
        .arg(&out)
        .args(["-vn", "-ac", "1", "-ar", "48000", "-f", "f32le", "-"])
        .output()
        .unwrap();
    assert!(decoded.status.success());
    let samples: Vec<_> = decoded
        .stdout
        .as_chunks::<4>()
        .0
        .iter()
        .map(|v| f32::from_le_bytes(*v))
        .collect();
    let max = |start, end| {
        samples[crate::audio::sample_index(start)..crate::audio::sample_index(end)]
            .iter()
            .fold(0.0f32, |peak, v| peak.max(v.abs()))
    };
    assert!(max(0.1, 0.55) < 0.002);
    assert!(max(0.66, 0.80) > 0.035);
    assert!(max(0.88, 1.0) > 0.007);
    assert!(max(1.30, 1.34) < 0.006);
    assert!(max(1.40, 1.49) < 0.002);
    assert!(max(1.72, 2.1) > 0.04);
    assert!(max(2.8, 3.2) > 0.04);
    assert!((samples.len() as f32 / 48_000. - audio_end).abs() < 0.025);
    assert_eq!(count_frames(&out), 80);
}
