use std::f32::consts::TAU;
use std::fs;
use std::path::PathBuf;

use loopforge_audio::AudioBuffer;
use loopforge_dsp::{
    AdtofPeakConfig, BassTranscriber, DRONE_BINS_PER_OCT, DRONE_FMIN_HZ, DRONE_N_CORE,
    DRONE_N_TOTAL, DRONE_SR, DroneCqtExtractor, DroneV2KeyDetector, DrumClass, DspError,
    KeyDetector, MdxConfig, Mode, MusicalKey, SheetSage2UpgradeDescriptor, Tonic,
    chunked_overlap_add, derive_residual_stems, istft_stereo, mdx_istft_chunk, mdx_stft_chunk,
    pick_drum_peaks, stft_stereo, write_bass_midi, write_drums_midi,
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
        .zip(stems.vocals.samples.iter().zip(&stems.instrumental.samples))
        .map(|(m, (v, i))| (m - (v + i)).abs())
        .fold(0.0_f32, f32::max);
    assert!(
        max_sum_err < 1e-6,
        "vocals + instrumental != mix: {max_sum_err}"
    );
}
