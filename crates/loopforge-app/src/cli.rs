use std::path::PathBuf;
use std::str::FromStr;

use crate::prefs::UserPreferences;
use loopforge_audio::{decode_file, list_capturable_processes, resample_buffer, write_wav_f32};
use loopforge_dsp::{
    AdtofDrumTranscriber, AdtofPeakConfig, BassTranscriber, DroneV2KeyDetector, DrumTranscriber,
    HtDemucs6sSeparator, KeyDetector, MdxConfig, MdxNet2StemSeparator, SeparationModelKind,
    StemSeparator, write_bass_midi, write_drums_midi,
};
use loopforge_inference::{ProviderPreference, ensure_ort_initialized, probe_runtime};
use loopforge_models::{
    ModelId, ModelStatus, ModelStore, all_model_specs, resolve_default_data_dir,
};

/// Embedded `drone-v2.onnx` (MIT, 462,056 bytes), verified via SHA-256 on extraction.
pub const BUNDLED_DRONE_V2_BYTES: &[u8] = include_bytes!("../../../assets/models/drone-v2.onnx");

/// Ensure the bundled `drone-v2.onnx` is materialized in the fixed per-user model store.
pub fn ensure_bundled_models(store: &ModelStore) {
    if let Err(err) = store.ensure_bundled_bytes(ModelId::DroneV2Key, BUNDLED_DRONE_V2_BYTES) {
        tracing::warn!("Could not materialize bundled drone-v2 model: {err}");
    }
}

/// Entry point for the dedicated `loopforge-cli` console binary.
pub fn run_cli(args: &[String]) -> i32 {
    if args.is_empty() {
        print_help();
        return 0;
    }
    try_run_cli(args).unwrap_or(0)
}

/// Dispatch CLI flags. Returns `Some(exit_code)` when a CLI subcommand ran.
pub fn try_run_cli(args: &[String]) -> Option<i32> {
    if args.is_empty() {
        return None;
    }
    let res = match args[0].as_str() {
        "--version" | "-V" => {
            println!("loopforge {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        "--probe-runtime" => cmd_probe_runtime(),
        "--list-models" => cmd_list_models(),
        "--list-processes" => cmd_list_processes(),
        "--import-model" => cmd_import_model(&args[1..]),
        "--export-wav" => cmd_export_wav(&args[1..]),
        "--detect-key" => cmd_detect_key(&args[1..]),
        "--separate-stems" => cmd_separate_stems(&args[1..]),
        "--transcribe-drums" => cmd_transcribe_drums(&args[1..]),
        "--transcribe-bass" => cmd_transcribe_bass(&args[1..]),
        "--help" | "-h" => {
            print_help();
            Ok(())
        }
        other => Err(format!(
            "unknown argument '{other}'. Run with --help for usage."
        )),
    };

    match res {
        Ok(()) => Some(0),
        Err(msg) => {
            eprintln!("error: {msg}");
            Some(1)
        }
    }
}

fn print_help() {
    println!(
        "Loopforge CLI v{}\n  \
         --version                                        Print version\n  \
         --probe-runtime                                  Print ONNX Runtime & model store status (JSON)\n  \
         --list-models                                    List models and SHA-256 status (JSON)\n  \
         --list-processes                                 List capturable Windows processes (JSON)\n  \
         --import-model <id> <file>                       Verify SHA-256 and import local model file\n  \
         --export-wav <input> <output.wav> [--rate <hz>]  Decode, optionally resample, export WAV\n  \
         --detect-key <input>                             Run drone-v2 key detection (JSON)\n  \
         --separate-stems <input> <out_dir> [--model mdx-net-2stem|htdemucs-6s]  Separate stems to WAV\n  \
         --transcribe-drums <input> <out.mid> [--bpm <f>] Run ADTOF drum MIDI transcription\n  \
         --transcribe-bass <input> <out.mid> [--bpm <f>]  Run pure-Rust pYIN+Viterbi bass MIDI",
        env!("CARGO_PKG_VERSION")
    );
}

fn open_default_store() -> Result<ModelStore, String> {
    let data_dir = resolve_default_data_dir().map_err(|e| e.to_string())?;
    let prefs = UserPreferences::load_or_default(&UserPreferences::path_for_data_dir(&data_dir));
    if let Some(custom) = prefs.custom_models_dir
        && let Ok(store) = ModelStore::with_root(custom)
    {
        return Ok(store);
    }
    ModelStore::with_root(data_dir.join("models")).map_err(|e| e.to_string())
}

fn cmd_probe_runtime() -> Result<(), String> {
    let store = open_default_store()?;
    ensure_bundled_models(&store);
    let probe = probe_runtime(None, Some(store.root()));
    let payload = serde_json::json!({
        "version": env!("CARGO_PKG_VERSION"),
        "models_dir": store.root(),
        "runtime": probe,
    });
    println!("{}", serde_json::to_string_pretty(&payload).unwrap());
    Ok(())
}

fn cmd_list_models() -> Result<(), String> {
    let store = open_default_store()?;
    ensure_bundled_models(&store);
    let entries: Vec<_> = all_model_specs()
        .iter()
        .map(|spec| {
            serde_json::json!({
                "id": spec.id.as_str(),
                "display_name": spec.display_name,
                "tier": spec.tier,
                "license": spec.license.name,
                "commercial_use_allowed": spec.license.commercial_use_allowed,
                "expected_sha256": store.expected_sha256(spec.id),
                "status": store.status(spec.id),
            })
        })
        .collect();
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "models_dir": store.root(),
            "models": entries,
        }))
        .unwrap()
    );
    Ok(())
}

fn cmd_list_processes() -> Result<(), String> {
    let procs = list_capturable_processes();
    println!("{}", serde_json::to_string_pretty(&procs).unwrap());
    Ok(())
}

fn cmd_import_model(args: &[String]) -> Result<(), String> {
    if args.len() != 2 {
        return Err("usage: --import-model <id> <file>".to_string());
    }
    let id = ModelId::from_str(&args[0]).map_err(|e| e.to_string())?;
    let store = open_default_store()?;
    let installed = store
        .import_local_file(id, &PathBuf::from(&args[1]))
        .map_err(|e| e.to_string())?;
    println!(
        "Imported and verified {} -> {}",
        id.as_str(),
        installed.display()
    );
    Ok(())
}

fn cmd_export_wav(args: &[String]) -> Result<(), String> {
    if args.len() < 2 {
        return Err("usage: --export-wav <input> <output.wav> [--rate <hz>]".to_string());
    }
    let input = PathBuf::from(&args[0]);
    let output = PathBuf::from(&args[1]);
    let mut target_rate: Option<u32> = None;
    let mut i = 2;
    while i < args.len() {
        if args[i] == "--rate" && i + 1 < args.len() {
            target_rate = Some(
                args[i + 1]
                    .parse::<u32>()
                    .map_err(|_| "invalid --rate value".to_string())?,
            );
            i += 2;
        } else {
            return Err(format!("unexpected argument '{}'", args[i]));
        }
    }

    let mut audio = decode_file(&input).map_err(|e| e.to_string())?;
    if let Some(rate) = target_rate {
        audio = resample_buffer(&audio, rate).map_err(|e| e.to_string())?;
    }
    write_wav_f32(&output, &audio).map_err(|e| e.to_string())?;
    println!(
        "Exported WAV: {} ({:.2} s, {} Hz, {} ch)",
        output.display(),
        audio.duration_secs(),
        audio.sample_rate,
        audio.channels
    );
    Ok(())
}

fn cmd_detect_key(args: &[String]) -> Result<(), String> {
    if args.len() != 1 {
        return Err("usage: --detect-key <input>".to_string());
    }
    let store = open_default_store()?;
    ensure_bundled_models(&store);
    ensure_ort_initialized(None, Some(store.root())).map_err(|e| e.to_string())?;

    let audio = decode_file(&PathBuf::from(&args[0])).map_err(|e| e.to_string())?;
    let model_path = store.model_path(ModelId::DroneV2Key);
    // Run the 0.44 MB drone-v2 model on CPU to avoid DirectML dynamic-Reshape incompatibilities.
    let mut detector = DroneV2KeyDetector::load(&model_path, ProviderPreference::CpuOnly, 1)
        .map_err(|e| e.to_string())?;
    let result = detector.detect(&audio).map_err(|e| e.to_string())?;
    println!("{}", serde_json::to_string_pretty(&result).unwrap());
    Ok(())
}

fn cmd_separate_stems(args: &[String]) -> Result<(), String> {
    if args.len() < 2 {
        return Err(
            "usage: --separate-stems <input> <out_dir> [--model mdx-net-2stem|htdemucs-6s]"
                .to_string(),
        );
    }
    let input = PathBuf::from(&args[0]);
    let out_dir = PathBuf::from(&args[1]);
    let mut model = SeparationModelKind::MdxNet2Stem;
    let mut i = 2;
    while i < args.len() {
        if args[i] == "--model" && i + 1 < args.len() {
            model = match args[i + 1].trim().to_ascii_lowercase().as_str() {
                "mdx-net-2stem" | "mdx-net" | "mdx" | "2stem" | "2-stem" => {
                    SeparationModelKind::MdxNet2Stem
                }
                "htdemucs-6s" | "htdemucs_6s" | "6stem" | "6-stem" => {
                    SeparationModelKind::HtDemucs6s
                }
                other => {
                    return Err(format!(
                        "unknown separation model '{other}'. Use mdx-net-2stem or htdemucs-6s."
                    ));
                }
            };
            i += 2;
        } else {
            return Err(format!("unexpected argument '{}'", args[i]));
        }
    }

    let store = open_default_store()?;
    let audio = decode_file(&input).map_err(|e| e.to_string())?;
    let stems = match model {
        SeparationModelKind::MdxNet2Stem => {
            let ModelStatus::Ready { path, .. } = store.status(ModelId::MdxNet2Stem) else {
                return Err(
                    "UVR-MDX-NET-Inst_HQ_3.onnx is not installed or failed verification. Import or download it first via the Model Manager or --import-model mdx-net-2stem <file>."
                        .to_string(),
                );
            };
            ensure_ort_initialized(None, Some(store.root())).map_err(|e| e.to_string())?;
            let mut sep = MdxNet2StemSeparator::load(
                &path,
                MdxConfig::default(),
                ProviderPreference::Auto,
                2,
            )
            .map_err(|e| e.to_string())?;
            sep.separate(&audio).map_err(|e| e.to_string())?
        }
        SeparationModelKind::HtDemucs6s => {
            let ModelStatus::Ready { path, .. } = store.status(ModelId::HtDemucs6s) else {
                return Err(
                    "htdemucs_6s_fp16weights.onnx is not installed or failed verification. Import or download it first via the Model Manager or --import-model htdemucs-6s <file>."
                        .to_string(),
                );
            };
            ensure_ort_initialized(None, Some(store.root())).map_err(|e| e.to_string())?;
            let mut sep = HtDemucs6sSeparator::load(&path, ProviderPreference::Auto, 2)
                .map_err(|e| e.to_string())?;
            sep.separate(&audio).map_err(|e| e.to_string())?
        }
    };

    std::fs::create_dir_all(&out_dir).map_err(|e| e.to_string())?;
    let stem_base = input
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("loopforge");
    let mut written = Vec::new();
    for (kind, buf) in stems.iter() {
        let out_path = out_dir.join(format!("{stem_base}_{}.wav", kind.file_suffix()));
        write_wav_f32(&out_path, buf).map_err(|e| e.to_string())?;
        written.push(format!("  {}", out_path.display()));
    }
    println!("Exported stems:\n{}", written.join("\n"));
    Ok(())
}

fn cmd_transcribe_drums(args: &[String]) -> Result<(), String> {
    if args.len() < 2 {
        return Err("usage: --transcribe-drums <input> <output.mid> [--bpm <f32>]".to_string());
    }
    let input = PathBuf::from(&args[0]);
    let output = PathBuf::from(&args[1]);
    let bpm = parse_bpm(&args[2..])?;

    let store = open_default_store()?;
    let ModelStatus::Ready { path, .. } = store.status(ModelId::AdtofDrums) else {
        return Err(
            "adtof_frame_rnn.onnx (CC BY-NC-SA 4.0) is not installed or failed verification. Import or download it first via the Model Manager or --import-model adtof-drums <file>."
                .to_string(),
        );
    };
    ensure_ort_initialized(None, Some(store.root())).map_err(|e| e.to_string())?;

    let audio = decode_file(&input).map_err(|e| e.to_string())?;
    let mut transcriber = AdtofDrumTranscriber::load(
        &path,
        AdtofPeakConfig::default(),
        ProviderPreference::Auto,
        2,
    )
    .map_err(|e| e.to_string())?;
    let hits = transcriber.transcribe(&audio).map_err(|e| e.to_string())?;
    write_drums_midi(&hits, bpm, &output).map_err(|e| e.to_string())?;
    println!(
        "Exported drums MIDI: {} ({} hits at {} BPM)",
        output.display(),
        hits.len(),
        bpm
    );
    Ok(())
}

fn cmd_transcribe_bass(args: &[String]) -> Result<(), String> {
    if args.len() < 2 {
        return Err("usage: --transcribe-bass <input> <output.mid> [--bpm <f32>]".to_string());
    }
    let input = PathBuf::from(&args[0]);
    let output = PathBuf::from(&args[1]);
    let bpm = parse_bpm(&args[2..])?;

    let audio = decode_file(&input).map_err(|e| e.to_string())?;
    let notes = BassTranscriber::default()
        .transcribe(&audio)
        .map_err(|e| e.to_string())?;
    write_bass_midi(&notes, bpm, &output).map_err(|e| e.to_string())?;
    println!(
        "Exported bass MIDI: {} ({} notes at {} BPM)",
        output.display(),
        notes.len(),
        bpm
    );
    Ok(())
}

fn parse_bpm(args: &[String]) -> Result<f32, String> {
    let mut bpm = 120.0_f32;
    let mut i = 0;
    while i < args.len() {
        if args[i] == "--bpm" && i + 1 < args.len() {
            bpm = args[i + 1]
                .parse::<f32>()
                .map_err(|_| "invalid --bpm value".to_string())?;
            i += 2;
        } else {
            return Err(format!("unexpected argument '{}'", args[i]));
        }
    }
    Ok(bpm)
}
