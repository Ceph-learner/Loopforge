use std::collections::HashSet;
use std::f32::consts::TAU;
use std::fs;
use std::thread;
use std::time::Duration;

use loopforge_audio::{
    AudioBuffer, AudioError, CaptureHandle, CaptureTarget, decode_file, filter_processes,
    rank_and_group_processes, read_wav, resample_buffer, write_wav_f32, write_wav_i16,
};

fn sine_stereo(freq_hz: f32, sample_rate: u32, secs: f32) -> AudioBuffer {
    let frames = (sample_rate as f32 * secs) as usize;
    let mut samples = Vec::with_capacity(frames * 2);
    for n in 0..frames {
        let s = (TAU * freq_hz * n as f32 / sample_rate as f32).sin() * 0.5;
        samples.push(s);
        samples.push(s);
    }
    AudioBuffer::new(samples, sample_rate, 2)
}

fn dominant_freq_zero_crossings(mono: &[f32], sample_rate: u32) -> f32 {
    let mut crossings = 0_usize;
    for pair in mono.windows(2) {
        if pair[0] <= 0.0 && pair[1] > 0.0 {
            crossings += 1;
        }
    }
    let dur = mono.len() as f32 / sample_rate as f32;
    crossings as f32 / dur
}

#[test]
fn wav_roundtrip_f32_and_i16_atomic() {
    let dir = tempfile::tempdir().unwrap();
    let original = sine_stereo(440.0, 48_000, 0.25);

    let f32_path = dir.path().join("roundtrip_f32.wav");
    write_wav_f32(&f32_path, &original).unwrap();
    let read_f32 = read_wav(&f32_path).unwrap();
    assert_eq!(read_f32.sample_rate, 48_000);
    assert_eq!(read_f32.channels, 2);
    assert_eq!(read_f32.frame_count(), original.frame_count());
    let max_err = original
        .samples
        .iter()
        .zip(&read_f32.samples)
        .map(|(a, b)| (a - b).abs())
        .fold(0.0_f32, f32::max);
    assert!(max_err < 1e-6, "f32 roundtrip error too high: {max_err}");

    let i16_path = dir.path().join("roundtrip_i16.wav");
    write_wav_i16(&i16_path, &original).unwrap();
    let read_i16 = read_wav(&i16_path).unwrap();
    assert_eq!(read_i16.frame_count(), original.frame_count());
    let max_err_i16 = original
        .samples
        .iter()
        .zip(&read_i16.samples)
        .map(|(a, b)| (a - b).abs())
        .fold(0.0_f32, f32::max);
    assert!(
        max_err_i16 < 1e-3,
        "i16 roundtrip error too high: {max_err_i16}"
    );
}

#[test]
fn symphonia_decodes_real_wav_and_rejects_wma_and_corrupt_files() {
    let dir = tempfile::tempdir().unwrap();
    let wav_path = dir.path().join("fixture.wav");
    let original = sine_stereo(330.0, 44_100, 0.2);
    write_wav_f32(&wav_path, &original).unwrap();

    let decoded = decode_file(&wav_path).unwrap();
    assert_eq!(decoded.sample_rate, 44_100);
    assert_eq!(decoded.channels, 2);
    assert_eq!(decoded.frame_count(), original.frame_count());

    let wma_path = dir.path().join("unsupported.wma");
    fs::write(&wma_path, b"not-a-real-wma").unwrap();
    let err = decode_file(&wma_path).unwrap_err();
    match err {
        AudioError::UnsupportedFormat { format, .. } => assert_eq!(format, "WMA"),
        other => panic!("expected UnsupportedFormat for WMA, got {other:?}"),
    }

    let corrupt_path = dir.path().join("corrupt.mp3");
    fs::write(&corrupt_path, b"definitely-not-mp3-data").unwrap();
    assert!(matches!(
        decode_file(&corrupt_path),
        Err(AudioError::DecodeFailed { .. })
    ));
}

#[test]
fn rubato_resamples_48k_to_22050_and_44100_preserving_pitch_and_duration() {
    let src = sine_stereo(440.0, 48_000, 0.5);

    let r22 = resample_buffer(&src, 22_050).unwrap();
    assert_eq!(r22.sample_rate, 22_050);
    assert_eq!(r22.channels, 2);
    assert!((r22.duration_secs() - src.duration_secs()).abs() < 0.05);
    let freq22 = dominant_freq_zero_crossings(&r22.to_mono(), 22_050);
    assert!((freq22 - 440.0).abs() < 5.0, "got {freq22} Hz");

    let r44 = resample_buffer(&src, 44_100).unwrap();
    assert_eq!(r44.sample_rate, 44_100);
    assert!((r44.duration_secs() - src.duration_secs()).abs() < 0.05);
    let freq44 = dominant_freq_zero_crossings(&r44.to_mono(), 44_100);
    assert!((freq44 - 440.0).abs() < 5.0, "got {freq44} Hz");
}

#[test]
fn simulated_capture_stop_join_and_export_wav() {
    let dir = tempfile::tempdir().unwrap();
    let handle = CaptureHandle::start(CaptureTarget::SimulatedSine {
        freq_hz: 261.63,
        sample_rate: 48_000,
    })
    .unwrap();
    thread::sleep(Duration::from_millis(120));
    assert!(handle.live_peak() > 0.1);
    assert_eq!(handle.sample_rate(), 48_000);
    assert!(handle.wall_elapsed_secs() >= 0.08);
    assert!(handle.captured_secs() > 0.02);
    let audio = handle.stop().unwrap();
    assert!(audio.frame_count() > 1000);

    let out = dir.path().join("captured.wav");
    write_wav_i16(&out, &audio).unwrap();
    let reloaded = read_wav(&out).unwrap();
    assert_eq!(reloaded.sample_rate, 48_000);
    assert_eq!(reloaded.frame_count(), audio.frame_count());
}

#[test]
fn process_ranking_prioritizes_active_audio_collapses_trees_and_filters_system_noise() {
    let raw = vec![
        (100, Some(4), "svchost.exe".to_string()),
        (101, Some(4), "svchost.exe".to_string()),
        (200, Some(4), "chrome.exe".to_string()),
        (201, Some(200), "chrome.exe".to_string()),
        (202, Some(201), "chrome.exe".to_string()),
        (800, Some(4), "QQMusic.exe".to_string()),
        (8042, Some(800), "QQMusic.exe".to_string()),
        (900, Some(4), "notepad.exe".to_string()),
        (1200, Some(4), "audiodg.exe".to_string()),
    ];
    let active: HashSet<u32> = [8042].into_iter().collect();
    let inactive: HashSet<u32> = [200].into_iter().collect();

    let ranked = rank_and_group_processes(&raw, &active, &inactive);
    assert_eq!(ranked[0].pid, 8042);
    assert!(ranked[0].is_active_audio && ranked[0].has_audio_session);
    assert_eq!(ranked[1].pid, 200);
    assert!(ranked[1].has_audio_session && !ranked[1].is_active_audio);
    assert_eq!(ranked[1].child_count, 2);

    // Without query or include_system, silent system daemons are hidden while audio sessions stay.
    let default_filtered = filter_processes(&ranked, "", false);
    assert!(!default_filtered.iter().any(|p| p.name == "svchost.exe"));
    assert!(default_filtered.iter().any(|p| p.pid == 8042));
    assert!(default_filtered.iter().any(|p| p.name == "notepad.exe"));

    // Search matches case-insensitively by name or PID even for hidden system daemons.
    let qq_only = filter_processes(&ranked, "qq", false);
    assert!(qq_only.iter().all(|p| p.name == "QQMusic.exe"));
    assert_eq!(qq_only[0].pid, 8042);

    let pid_match = filter_processes(&ranked, "1200", false);
    assert_eq!(pid_match.len(), 1);
    assert_eq!(pid_match[0].name, "audiodg.exe");
}
