use std::path::PathBuf;
use std::str::FromStr;

use loopforge_audio::{decode_file, list_capturable_processes, resample_buffer, write_wav_f32};
use loopforge_dsp::{BassTranscriber, DroneV2KeyDetector, KeyDetector, write_bass_midi};
use loopforge_inference::{ProviderPreference, ensure_ort_initialized, probe_runtime};
use loopforge_models::{ModelId, ModelStore, all_model_specs};

/// Embedded `drone-v2.onnx` (MIT, 462,056 bytes), verified via SHA-256 on extraction.
pub const BUNDLED_DRONE_V2_BYTES: &[u8] = include_bytes!("../../../assets/models/drone-v2.onnx");

/// Ensure the bundled `drone-v2.onnx` is materialized in the fixed per-user model store.
pub fn ensure_bundled_models(store: &ModelStore) {
    if let Err(err) = store.ensure_bundled_bytes(ModelId::DroneV2Key, BUNDLED_DRONE_V2_BYTES) {
        tracing::warn!("Could not materialize bundled drone-v2 model: {err}");
    }
}

/// Dispatch CLI flags when invoked headlessly. Returns `Some(exit_code)` if a CLI command ran,
/// or `None` to launch the interactive desktop GUI.
pub fn try_run_cli(args: &[String]) -> Option<i32> {
    if args.is_empty() {
        return None;
    }
    let res = match args[0].as_str() {
        "--probe-runtime" => cmd_probe_runtime(),
        "--list-models" => cmd_list_models(),
        "--list-processes" => cmd_list_processes(),
        "--import-model" => cmd_import_model(&args[1..]),
        "--export-wav" => cmd_export_wav(&args[1..]),
        "--detect-key" => cmd_detect_key(&args[1..]),
        "--transcribe-bass" => cmd_transcribe_bass(&args[1..]),
        "--help" | "-h" => {
            println!(
                "Loopforge CLI commands:\n  \
                 (no args)                                 Launch desktop GUI\n  \
                 --probe-runtime                           Print ONNX Runtime & model store status (JSON)\n  \
                 --list-models                             List models and SHA-256 status (JSON)\n  \
                 --list-processes                          List capturable Windows processes (JSON)\n  \
                 --import-model <id> <file>                Verify SHA-256 and import local model file\n  \
                 --export-wav <input> <output.wav> [--rate <hz>]\n  \
                 --detect-key <input>                      Run drone-v2 key detection (JSON)\n  \
                 --transcribe-bass <input> <output.mid> [--bpm <f32>]"
            );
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

fn cmd_probe_runtime() -> Result<(), String> {
    let store = ModelStore::default_store().map_err(|e| e.to_string())?;
    ensure_bundled_models(&store);
    let probe = probe_runtime(None, Some(store.root()));
    let payload = serde_json::json!({
        "models_dir": store.root(),
        "runtime": probe,
    });
    println!("{}", serde_json::to_string_pretty(&payload).unwrap());
    Ok(())
}

fn cmd_list_models() -> Result<(), String> {
    let store = ModelStore::default_store().map_err(|e| e.to_string())?;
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
    let store = ModelStore::default_store().map_err(|e| e.to_string())?;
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
    let store = ModelStore::default_store().map_err(|e| e.to_string())?;
    ensure_bundled_models(&store);
    ensure_ort_initialized(None, Some(store.root())).map_err(|e| e.to_string())?;

    let audio = decode_file(&PathBuf::from(&args[0])).map_err(|e| e.to_string())?;
    let model_path = store.model_path(ModelId::DroneV2Key);
    let mut detector = DroneV2KeyDetector::load(&model_path, ProviderPreference::Auto, 1)
        .map_err(|e| e.to_string())?;
    let result = detector.detect(&audio).map_err(|e| e.to_string())?;
    println!("{}", serde_json::to_string_pretty(&result).unwrap());
    Ok(())
}

fn cmd_transcribe_bass(args: &[String]) -> Result<(), String> {
    if args.len() < 2 {
        return Err("usage: --transcribe-bass <input> <output.mid> [--bpm <f32>]".to_string());
    }
    let input = PathBuf::from(&args[0]);
    let output = PathBuf::from(&args[1]);
    let mut bpm = 120.0_f32;
    let mut i = 2;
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
