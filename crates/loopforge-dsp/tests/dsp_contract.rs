use std::f32::consts::TAU;
use std::fs;
use std::path::PathBuf;

use loopforge_audio::AudioBuffer;
use loopforge_dsp::{
    ADTOF_MIN_SAMPLES_44K, AdtofDrumTranscriber, AdtofPeakConfig, BassTranscriber,
    DRONE_BINS_PER_OCT, DRONE_FMIN_HZ, DRONE_N_CORE, DRONE_N_TOTAL, DRONE_SR, DroneCqtExtractor,
    DroneV2KeyDetector, DrumClass, DspError, HTDEMUCS_6S_SAMPLE_RATE, HTDEMUCS_6S_SEGMENT_SAMPLES,
    HTDEMUCS_6S_STEMS, HtDemucs6sSeparator, KeyDetector, MdxConfig, MdxNet2StemSeparator, Mode,
    MusicalKey, SeparatedStems, SheetSage2UpgradeDescriptor, StemKind, StemSeparator, Tonic,
    chunked_overlap_add, chunked_overlap_add_multi, derive_residual_stems, istft_stereo,
    mdx_istft_chunk, mdx_stft_chunk, pack_htdemucs_chunk, pick_drum_peaks, prepare_adtof_waveform,
    stft_stereo, unpack_htdemucs_output, write_bass_midi, write_drums_midi,
};
use loopforge_inference::{ProviderPreference, ensure_ort_initialized};
use midly::{MidiMessage, Smf, TrackEventKind};

fn synth_mono_sine(freq_hz: f32, sr: u32, secs: f32) -> Vec<f32> {
    let n = (sr as f32 * secs) as usize;
    (0..n)
        .map(|i| (TAU * freq_hz * i as f32 / sr as f32).sin() * 0.5)
        .collect()
}

#[test]
fn cqt_peaks_at_expected_bins_and_core_slice_shape_matches_drone_v2() {
    let extractor = DroneCqtExtractor::new();
    for freq in [65.406_f32, 440.0_f32, 1046.502_f32] {
        let mono = synth_mono_sine(freq, DRONE_SR, 1.0);
        let full = extractor.extract_full_208(&mono);
        assert_eq!(full.nrows(), DRONE_N_TOTAL);
        assert!(full.iter().all(|v| v.is_finite() && *v >= 0.0));

        let core = extractor.extract_core_192(&mono);
        assert_eq!(core.nrows(), DRONE_N_CORE);

        // Average magnitude across interior frames to avoid boundary padding.
        let mid_col = full.ncols() / 2;
        let peak_bin = (0..DRONE_N_TOTAL)
            .max_by(|&a, &b| full[[a, mid_col]].total_cmp(&full[[b, mid_col]]))
            .unwrap();
        let expected_bin =
            (DRONE_BINS_PER_OCT as f64 * (freq as f64 / DRONE_FMIN_HZ).log2()).round() as usize;
        assert!(
            peak_bin.abs_diff(expected_bin) <= 1,
            "freq={freq}: expected bin {expected_bin}, got {peak_bin}"
        );
    }
}

#[test]
fn musical_key_schema_roundtrip_and_pluggable_upgrade_descriptor() {
    for class_id in 0..24 {
        let key = MusicalKey::from_drone_class_id(class_id).unwrap();
        assert_eq!(key.to_drone_class_id(), class_id);
    }
    assert!(MusicalKey::from_drone_class_id(24).is_none());

    let c_maj = MusicalKey {
        tonic: Tonic::C,
        mode: Mode::Major,
    };
    let a_min = MusicalKey {
        tonic: Tonic::A,
        mode: Mode::Minor,
    };
    assert_eq!(c_maj.relative(), a_min);
    assert_eq!(a_min.relative(), c_maj);

    let mut upgrade = SheetSage2UpgradeDescriptor;
    let dummy = AudioBuffer::silence(1024, 22_050, 1);
    assert!(matches!(
        upgrade.detect(&dummy),
        Err(DspError::ModelNotInstalled { .. })
    ));
}

#[test]
fn stft_istft_and_6s_chunk_overlap_add_reconstruct_accurately() {
    let sr = 4_000_u32;
    let frames = sr as usize * 14; // > 2 chunks of 6 s
    let mut samples = Vec::with_capacity(frames * 2);
    for i in 0..frames {
        let l = (TAU * 220.0 * i as f32 / sr as f32).sin() * 0.4;
        let r = (TAU * 330.0 * i as f32 / sr as f32).sin() * 0.3;
        samples.push(l);
        samples.push(r);
    }
    let buf = AudioBuffer::new(samples, sr, 2);

    // STFT -> ISTFT reconstruction check (check interior samples away from unpadded edges).
    let spec = stft_stereo(&buf, 512, 128).unwrap();
    let rec = istft_stereo(&spec, 512, 128, sr, frames).unwrap();
    let max_stft_err = buf.samples[2048..buf.samples.len() - 2048]
        .iter()
        .zip(&rec.samples[2048..rec.samples.len() - 2048])
        .map(|(a, b)| (a - b).abs())
        .fold(0.0_f32, f32::max);
    assert!(
        max_stft_err < 1e-4,
        "STFT/ISTFT error too high: {max_stft_err}"
    );

    // 6s chunked identity overlap-add check.
    let ola = chunked_overlap_add(&buf, 6.0, 0.25, |chunk| Ok(chunk.clone())).unwrap();
    assert_eq!(ola.frame_count(), buf.frame_count());
    let max_ola_err = buf
        .samples
        .iter()
        .zip(&ola.samples)
        .map(|(a, b)| (a - b).abs())
        .fold(0.0_f32, f32::max);
    assert!(
        max_ola_err < 1e-5,
        "overlap-add error too high: {max_ola_err}"
    );
}

#[test]
fn adtof_peak_picker_and_drums_midi_export() {
    let mut probs = vec![[0.0_f32; 5]; 40];
    probs[2][DrumClass::Kick as usize] = 0.85;
    probs[3][DrumClass::Kick as usize] = 0.50; // within min IOI -> ignored
    probs[10][DrumClass::Snare as usize] = 0.90;
    probs[15][DrumClass::Tom as usize] = 0.65;
    probs[20][DrumClass::HiHat as usize] = 0.70;
    probs[30][DrumClass::Cymbal as usize] = 0.80;

    let hits = pick_drum_peaks(&probs, &AdtofPeakConfig::default());
    assert_eq!(hits.len(), 5);
    assert_eq!(hits[0].class, DrumClass::Kick);
    assert_eq!(hits[1].class, DrumClass::Snare);
    assert_eq!(hits[2].class, DrumClass::Tom);
    assert_eq!(hits[3].class, DrumClass::HiHat);
    assert_eq!(hits[4].class, DrumClass::Cymbal);

    let dir = tempfile::tempdir().unwrap();
    let midi_path = dir.path().join("drums.mid");
    write_drums_midi(&hits, 120.0, &midi_path).unwrap();
    let bytes = fs::read(&midi_path).unwrap();
    let smf = Smf::parse(&bytes).unwrap();
    let note_ons = smf.tracks[0]
        .iter()
        .filter(|e| matches!(e.kind, TrackEventKind::Midi { channel, message: MidiMessage::NoteOn { .. } } if channel.as_int() == 9))
        .count();
    assert_eq!(note_ons, 5);
}

#[test]
fn pyin_viterbi_bass_transcriber_recovers_four_notes_and_exports_midi() {
    let sr = 22_050_u32;
    let notes_spec: [(u8, f32); 4] = [
        (40, 82.4069),  // E2
        (45, 110.0),    // A2
        (50, 146.8324), // D3
        (43, 97.9989),  // G2
    ];
    let mut mono = Vec::new();
    for &(_, freq) in &notes_spec {
        let dur_frames = (sr as f32 * 0.45) as usize;
        for i in 0..dur_frames {
            let t = i as f32 / sr as f32;
            let env = (t * 40.0).min(1.0) * (1.0 - t / 0.55).max(0.2);
            let s = ((TAU * freq * t).sin() * 0.65 + (TAU * freq * 2.0 * t).sin() * 0.2) * env;
            mono.push(s);
        }
        mono.extend(std::iter::repeat_n(0.0_f32, (sr as f32 * 0.1) as usize));
    }

    let audio = AudioBuffer::new(mono, sr, 1);
    let transcriber = BassTranscriber::default();
    let notes = transcriber.transcribe(&audio).unwrap();
    let got_midis: Vec<u8> = notes.iter().map(|n| n.midi_note).collect();
    assert_eq!(got_midis, vec![40, 45, 50, 43], "got bass notes: {notes:?}");

    let dir = tempfile::tempdir().unwrap();
    let midi_path = dir.path().join("bass.mid");
    write_bass_midi(&notes, 120.0, &midi_path).unwrap();
    let bytes = fs::read(&midi_path).unwrap();
    let smf = Smf::parse(&bytes).unwrap();
    let note_ons = smf.tracks[0]
        .iter()
        .filter(|e| {
            matches!(
                e.kind,
                TrackEventKind::Midi {
                    channel,
                    message: MidiMessage::NoteOn { .. }
                } if channel.as_int() == 0
            )
        })
        .count();
    assert_eq!(note_ons, 4);
}

#[test]
fn real_drone_v2_end_to_end_key_detection_on_harmonic_progression() {
    let require = std::env::var("LOOPFORGE_REQUIRE_ORT_TEST").as_deref() == Ok("1");
    let has_env =
        std::env::var("ORT_DYLIB_PATH").is_ok() || std::env::var("LOOPFORGE_ORT_DYLIB").is_ok();
    if !has_env {
        assert!(
            !require,
            "LOOPFORGE_REQUIRE_ORT_TEST=1 but ORT_DYLIB_PATH / LOOPFORGE_ORT_DYLIB is unset"
        );
        eprintln!("SKIPPING real_drone_v2_end_to_end_key_detection: ORT_DYLIB_PATH not set");
        return;
    }

    ensure_ort_initialized(None, None).expect("failed to init ORT");
    let model_path =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/models/drone-v2.onnx");
    let mut detector = DroneV2KeyDetector::load(&model_path, ProviderPreference::Auto, 1)
        .expect("failed to load drone-v2");

    // Synthesize a simple C Major progression: C - F - G - C (8 seconds total).
    let sr = 22_050_u32;
    let chords: [&[f32]; 4] = [
        &[130.81, 164.81, 196.00, 261.63], // C major
        &[174.61, 220.00, 261.63, 349.23], // F major
        &[196.00, 246.94, 293.66, 392.00], // G major
        &[130.81, 164.81, 196.00, 261.63], // C major
    ];
    let mut mono = Vec::new();
    for chord in chords {
        let len = sr as usize * 2;
        for i in 0..len {
            let t = i as f32 / sr as f32;
            let mut s = 0.0_f32;
            for &f in chord {
                s += (TAU * f * t).sin() + 0.35 * (TAU * f * 2.0 * t).sin();
            }
            mono.push(s / (chord.len() as f32 * 1.6));
        }
    }

    let result = detector
        .detect(&AudioBuffer::new(mono, sr, 1))
        .expect("key detection failed");
    eprintln!(
        "drone-v2 predicted: {} (conf={:.3}, elapsed={:.1}ms, top={:?})",
        result.primary.display_name(),
        result.confidence,
        result.elapsed_ms,
        result.top_candidates
    );
    assert_eq!(result.top_candidates.len(), 3);
    assert!(result.confidence.is_finite() && result.confidence > 0.0 && result.confidence <= 1.0);
}

#[test]
fn mdx_centered_stft_istft_roundtrip_and_residual_sum_to_mix() {
    let cfg = MdxConfig {
        sample_rate: 44_100,
        n_fft: 512,
        hop_length: 128,
        dim_f: 257,
        dim_t: 32,
        compensate: 1.0,
        overlap_ratio: 0.25,
        primary_is_instrumental: true,
    };
    let n = cfg.chunk_frames();
    let left: Vec<f32> = (0..n)
        .map(|i| (TAU * 440.0 * i as f32 / cfg.sample_rate as f32).sin() * 0.4)
        .collect();
    let right: Vec<f32> = (0..n)
        .map(|i| (TAU * 660.0 * i as f32 / cfg.sample_rate as f32).sin() * 0.3)
        .collect();

    let spec = mdx_stft_chunk(&left, &right, &cfg).unwrap();
    assert_eq!(spec.shape(), &[1, 4, cfg.dim_f, cfg.dim_t]);

    let (rec_l, rec_r) = mdx_istft_chunk(&spec, &cfg).unwrap();
    assert_eq!(rec_l.len(), n);
    assert_eq!(rec_r.len(), n);
    let max_err_l = left
        .iter()
        .zip(&rec_l)
        .map(|(a, b)| (a - b).abs())
        .fold(0.0_f32, f32::max);
    let max_err_r = right
        .iter()
        .zip(&rec_r)
        .map(|(a, b)| (a - b).abs())
        .fold(0.0_f32, f32::max);
    assert!(max_err_l < 1e-4, "left mdx roundtrip error: {max_err_l}");
    assert!(max_err_r < 1e-4, "right mdx roundtrip error: {max_err_r}");

    let mix = AudioBuffer::from_planar(&[left.clone(), right.clone()], cfg.sample_rate);
    let inst = AudioBuffer::new(
        mix.samples.iter().map(|s| s * 0.7).collect(),
        cfg.sample_rate,
        2,
    );
    let stems = derive_residual_stems(&mix, &inst, 1.0, true);
    let max_sum_err = mix
        .samples
        .iter()
        .zip(
            stems
                .vocals()
                .unwrap()
                .samples
                .iter()
                .zip(&stems.instrumental().unwrap().samples),
        )
        .map(|(m, (v, i))| (m - (v + i)).abs())
        .fold(0.0_f32, f32::max);
    assert!(
        max_sum_err < 1e-6,
        "vocals + instrumental != mix: {max_sum_err}"
    );
}

#[test]
fn onnx_holders_are_neither_send_nor_sync() {
    trait AmbiguousIfSend<A> {
        fn check() {}
    }
    impl<T: ?Sized> AmbiguousIfSend<()> for T {}
    impl<T: ?Sized + Send> AmbiguousIfSend<u8> for T {}

    trait AmbiguousIfSync<A> {
        fn check() {}
    }
    impl<T: ?Sized> AmbiguousIfSync<()> for T {}
    impl<T: ?Sized + Sync> AmbiguousIfSync<u8> for T {}

    <DroneV2KeyDetector as AmbiguousIfSend<_>>::check();
    <DroneV2KeyDetector as AmbiguousIfSync<_>>::check();
    <AdtofDrumTranscriber as AmbiguousIfSend<_>>::check();
    <AdtofDrumTranscriber as AmbiguousIfSync<_>>::check();
    <MdxNet2StemSeparator as AmbiguousIfSend<_>>::check();
    <MdxNet2StemSeparator as AmbiguousIfSync<_>>::check();
    <HtDemucs6sSeparator as AmbiguousIfSend<_>>::check();
    <HtDemucs6sSeparator as AmbiguousIfSync<_>>::check();
}

#[test]
fn bass_transcriber_rejects_empty_and_too_short_but_accepts_silence() {
    let transcriber = BassTranscriber::default();
    let empty = AudioBuffer::new(Vec::new(), 22_050, 1);
    let short = AudioBuffer::new(vec![0.1_f32; 50], 22_050, 1);
    let silence = AudioBuffer::silence(22_050, 22_050, 1);

    assert!(
        transcriber.transcribe(&empty).is_err(),
        "empty audio must return an error instead of silently succeeding"
    );
    assert!(matches!(
        transcriber.transcribe(&empty),
        Err(DspError::EmptyAudio { .. })
    ));
    assert!(matches!(
        transcriber.transcribe(&short),
        Err(DspError::AudioTooShort { .. })
    ));
    assert!(transcriber.transcribe(&silence).unwrap().is_empty());
}

#[test]
fn adtof_waveform_prep_rejects_empty_and_ultra_short_audio() {
    let empty = AudioBuffer::new(Vec::new(), 44_100, 1);
    assert!(matches!(
        prepare_adtof_waveform(&empty),
        Err(DspError::EmptyAudio { .. })
    ));

    let ultra_short_192k = AudioBuffer::new(vec![0.5_f32], 192_000, 1);
    assert!(matches!(
        prepare_adtof_waveform(&ultra_short_192k),
        Err(DspError::AudioTooShort { .. })
    ));

    let ultra_short_44k = AudioBuffer::new(vec![0.25_f32; 50], 44_100, 1);
    assert!(matches!(
        prepare_adtof_waveform(&ultra_short_44k),
        Err(DspError::AudioTooShort { .. })
    ));

    let mut valid = vec![0.25_f32; ADTOF_MIN_SAMPLES_44K];
    valid[0] = f32::NAN;
    valid[1] = 2.5;
    let out = prepare_adtof_waveform(&AudioBuffer::new(valid, 44_100, 1)).unwrap();
    assert_eq!(out.len(), ADTOF_MIN_SAMPLES_44K);
    assert_eq!(out[0], 0.0);
    assert_eq!(out[1], 1.0);
}

#[test]
fn chunked_overlap_add_multi_reconstructs_six_stems_accurately_and_reports_progress() {
    let sr = 4_000_u32;
    let chunk_frames = 1_000_usize;
    let total_frames = 2_600_usize; // > 2 chunks
    let mut samples = Vec::with_capacity(total_frames * 2);
    for i in 0..total_frames {
        let l = (TAU * 220.0 * i as f32 / sr as f32).sin() * 0.4;
        let r = (TAU * 330.0 * i as f32 / sr as f32).sin() * 0.3;
        samples.push(l);
        samples.push(r);
    }
    let mix = AudioBuffer::new(samples, sr, 2);

    let gains = [0.1_f32, 0.2, 0.3, 0.4, 0.5, 0.6];
    let mut progress = Vec::new();
    let stems = chunked_overlap_add_multi(
        &mix,
        chunk_frames,
        0.25,
        6,
        |chunk| {
            Ok(gains
                .iter()
                .map(|g| {
                    AudioBuffer::new(
                        chunk.samples.iter().map(|s| s * g).collect(),
                        chunk.sample_rate,
                        2,
                    )
                })
                .collect())
        },
        &mut |done, total| progress.push((done, total)),
    )
    .unwrap();

    assert_eq!(stems.len(), 6);
    assert!(!progress.is_empty());
    assert_eq!(progress.last().unwrap().0, progress.last().unwrap().1);
    for (idx, (stem, &gain)) in stems.iter().zip(&gains).enumerate() {
        assert_eq!(stem.frame_count(), total_frames);
        let max_err = mix
            .samples
            .iter()
            .zip(&stem.samples)
            .map(|(m, s)| (m * gain - s).abs())
            .fold(0.0_f32, f32::max);
        assert!(
            max_err < 1e-5,
            "stem {idx} overlap-add err too high: {max_err}"
        );
    }

    // Short clip (< chunk_frames) pads and trims cleanly with uniform weight 1.0.
    let short_mix = AudioBuffer::new(vec![0.25_f32; 400 * 2], sr, 2);
    let mut short_prog = Vec::new();
    let short_stems = chunked_overlap_add_multi(
        &short_mix,
        chunk_frames,
        0.25,
        6,
        |chunk| {
            assert_eq!(chunk.frame_count(), chunk_frames);
            Ok(gains
                .iter()
                .map(|g| {
                    AudioBuffer::new(
                        chunk.samples.iter().map(|s| s * g).collect(),
                        chunk.sample_rate,
                        2,
                    )
                })
                .collect())
        },
        &mut |done, total| short_prog.push((done, total)),
    )
    .unwrap();
    assert_eq!(short_prog, vec![(1, 1)]);
    assert_eq!(short_stems[0].frame_count(), 400);
    assert!((short_stems[4].samples[0] - 0.125).abs() < 1e-6);
}

#[test]
fn htdemucs_pack_unpack_preserves_exact_stem_order_and_rejects_bad_shape() {
    let mut samples = vec![0.0_f32; HTDEMUCS_6S_SEGMENT_SAMPLES * 2];
    samples[0] = f32::NAN;
    samples[1] = 2.0;
    samples[2] = -0.5;
    samples[3] = 0.25;
    let buf = AudioBuffer::new(samples, HTDEMUCS_6S_SAMPLE_RATE, 2);
    let packed = pack_htdemucs_chunk(&buf).unwrap();
    assert_eq!(packed.shape(), &[1, 2, HTDEMUCS_6S_SEGMENT_SAMPLES]);
    assert_eq!(packed[[0, 0, 0]], 0.0);
    assert_eq!(packed[[0, 1, 0]], 1.0);
    assert_eq!(packed[[0, 0, 1]], -0.5);
    assert_eq!(packed[[0, 1, 1]], 0.25);

    // Fill `[1, 6, 2, 343980]` so stem index `s` has L = s + 0.1, R = s + 0.2.
    let stride = 2 * HTDEMUCS_6S_SEGMENT_SAMPLES;
    let mut raw = vec![0.0_f32; 6 * stride];
    for s in 0..6 {
        let base_l = s * stride;
        let base_r = base_l + HTDEMUCS_6S_SEGMENT_SAMPLES;
        raw[base_l] = s as f32 + 0.1;
        raw[base_r] = s as f32 + 0.2;
    }
    let unpacked = unpack_htdemucs_output(
        &[1, 6, 2, HTDEMUCS_6S_SEGMENT_SAMPLES as i64],
        &raw,
        HTDEMUCS_6S_SAMPLE_RATE,
    )
    .unwrap();
    assert_eq!(unpacked.len(), 6);
    assert_eq!(HTDEMUCS_6S_STEMS[3], StemKind::Vocals);
    assert_eq!(HTDEMUCS_6S_STEMS[4], StemKind::Guitar);
    assert_eq!(HTDEMUCS_6S_STEMS[5], StemKind::Piano);
    for (s, stem) in unpacked.iter().enumerate() {
        assert!((stem.samples[0] - (s as f32 + 0.1)).abs() < 1e-6);
        assert!((stem.samples[1] - (s as f32 + 0.2)).abs() < 1e-6);
    }

    let bad = unpack_htdemucs_output(&[1, 4, 2, 100], &vec![0.0; 800], HTDEMUCS_6S_SAMPLE_RATE);
    assert!(matches!(
        bad,
        Err(DspError::Inference(
            loopforge_inference::InferenceError::InvalidShape { .. }
        ))
    ));
}

#[test]
fn separated_stems_mix_selected_excludes_unchecked_guitar_stem() {
    let mk = |v: f32| AudioBuffer::new(vec![v; 8], 44_100, 2);
    let stems = SeparatedStems::new(vec![
        (StemKind::Drums, mk(0.1)),
        (StemKind::Bass, mk(0.15)),
        (StemKind::Other, mk(0.05)),
        (StemKind::Vocals, mk(0.2)),
        (StemKind::Guitar, mk(0.4)),
        (StemKind::Piano, mk(0.1)),
    ]);

    let without_guitar = stems
        .mix_selected(&[
            StemKind::Drums,
            StemKind::Bass,
            StemKind::Other,
            StemKind::Vocals,
            StemKind::Piano,
        ])
        .unwrap();
    assert!((without_guitar.samples[0] - 0.6).abs() < 1e-6);
    assert!(stems.mix_selected(&[]).is_err());
}

#[test]
fn real_htdemucs_6s_end_to_end_when_model_present() {
    let require = std::env::var("LOOPFORGE_REQUIRE_HTDEMUCS_TEST").as_deref() == Ok("1");
    let has_ort =
        std::env::var("ORT_DYLIB_PATH").is_ok() || std::env::var("LOOPFORGE_ORT_DYLIB").is_ok();
    let Ok(model_path) = std::env::var("LOOPFORGE_HTDEMUCS_MODEL_PATH") else {
        assert!(
            !require,
            "LOOPFORGE_REQUIRE_HTDEMUCS_TEST=1 but LOOPFORGE_HTDEMUCS_MODEL_PATH is unset"
        );
        eprintln!("SKIPPING real_htdemucs_6s_end_to_end_when_model_present: model path not set");
        return;
    };
    if !has_ort {
        assert!(
            !require,
            "LOOPFORGE_REQUIRE_HTDEMUCS_TEST=1 but ORT_DYLIB_PATH is unset"
        );
        eprintln!(
            "SKIPPING real_htdemucs_6s_end_to_end_when_model_present: ORT_DYLIB_PATH not set"
        );
        return;
    }

    ensure_ort_initialized(None, None).expect("failed to init ORT");
    let mut sep = HtDemucs6sSeparator::load(
        std::path::Path::new(&model_path),
        ProviderPreference::CpuOnly,
        2,
    )
    .expect("failed to load htdemucs_6s");

    let sr = HTDEMUCS_6S_SAMPLE_RATE;
    let frames = sr as usize * 2;
    let mut samples = Vec::with_capacity(frames * 2);
    for i in 0..frames {
        let t = i as f32 / sr as f32;
        samples.push((TAU * 220.0 * t).sin() * 0.3);
        samples.push((TAU * 330.0 * t).sin() * 0.3);
    }
    let mix = AudioBuffer::new(samples, sr, 2);
    let mut progress = Vec::new();
    let stems = sep
        .separate_with_progress(&mix, &mut |done, total| progress.push((done, total)))
        .expect("htdemucs_6s separation failed");

    assert_eq!(stems.kinds(), HTDEMUCS_6S_STEMS.to_vec());
    assert_eq!(progress, vec![(1, 1)]);
    for (kind, buf) in stems.iter() {
        assert_eq!(
            buf.frame_count(),
            frames,
            "frame count mismatch for {kind:?}"
        );
        assert!(
            buf.samples.iter().all(|v| v.is_finite()),
            "non-finite output in stem {kind:?}"
        );
    }
}
