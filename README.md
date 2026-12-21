# Loopforge

**Loopforge** is a native Rust desktop utility for building practice-ready audio stems and reference MIDI from music tracks or live desktop playback:

**Capture / Import → 2-Stem Separation (Vocals / Instrumental) → WAV Export → Drums & Bass MIDI → Key / Tonic Detection**

Built with native `egui` and ONNX Runtime (`ort` dynamic loading), Loopforge keeps everything in a single Rust binary without embedded Python interpreters, PyTorch environments, or WebView runtimes.

> [!NOTE]
> Loopforge is under active early development. Linux builds and automated CI verify core DSP, model verification, audio I/O, and `drone-v2` ONNX CPU inference. Real Windows 11 WASAPI process-loopback audio capture, DirectML/CUDA acceleration, and interactive desktop UI verification require manual execution on Windows 11 hardware (see [docs/WINDOWS_VERIFICATION.md](docs/WINDOWS_VERIFICATION.md)).

## Scope & Feature Boundaries

### Included
- **Offline audio import** and **Windows WASAPI loopback capture** (default render device and process-specific loopback via `wasapi`, targeting Windows 11 / Win10 Build 20348+).
- **2-Stem separation** pipeline (Vocals / Instrumental) structured around MDX-Net ONNX models with 6-second overlap-add chunking.
- **WAV export** for raw audio and separated stems via `hound`.
- **Drum transcription to MIDI** (5-class GM drum map via ADTOF ONNX interface + calibrated peak picking).
- **Bass transcription to MIDI** (pure-Rust **pYIN + Viterbi** F0 tracker paired with spectral-flux onset and confidence-gradient segmentation).
- **Key & tonic detection** for ear training (bundled `drone-v2.onnx`, MIT license, pluggable `KeyDetector` interface for optional larger future models).

### Explicitly Out of Scope
- **Guitar / chord recognition** (omitted to focus on reliable practice outputs).
- **Compressed audio encoding** (no MP3/AAC/OGG encoding or audio/video muxing).
- **Cloud APIs or user accounts** (all inference runs strictly locally).

## Audio Codec & Format Boundaries

Loopforge uses pure-Rust **`symphonia` (decode) + `hound` (WAV read/write) + `rubato` (resampling)**. This avoids runtime FFmpeg detection failures for common audio formats, with the following explicit boundaries:

| Capability | Library | Supported | Not Supported |
|---|---|---|---|
| Decoding | `symphonia` 0.6 | WAV, MP3, FLAC, OGG-Vorbis, AAC/M4A, ALAC, AIFF, MKV audio | **WMA**, proprietary codecs, video/audio muxing |
| Resampling | `rubato` 5.1 | High-quality FFT / synchronous & asynchronous sample-rate conversion | — |
| Export / Encoding | `hound` 3.5 | **WAV** (16-bit PCM, 32-bit float) | **MP3, AAC, OGG, FLAC encoding** (future compressed export would require an external encoder or separate library) |

## Network Behavior & Offline Mode

Loopforge performs zero background telemetry or automatic network checks.

| Action | Network Activity | Controlled By |
|---|---|---|
| Application startup | **None** | Always offline |
| Loading bundled `drone-v2.onnx` | **None** (extracted from embedded binary bytes and verified by SHA-256) | Always local |
| Detecting key, separating stems, transcribing drums/bass | **None** (pure local inference) | Always local |
| Downloading an optional model from the Model Manager | **HTTPS `HEAD` / `GET` with `Range` resume** to the model's configured release URL | Explicit user click; **blocked when Offline Mode is enabled** |
| Importing a local model file | **None** (SHA-256 verified before atomic installation) | Works 100% offline |

All downloaded or manually imported model files are validated strictly by **SHA-256 checksum**—the source channel (official release, mirror, or local file transfer) does not matter as long as the SHA-256 matches the pinned digest.

Models are stored in a fixed per-user local data directory resolved via `directories::ProjectDirs` (independent of current working directory or drive letter):
- Windows: `%LOCALAPPDATA%\Loopforge\models\`
- Linux: `~/.local/share/loopforge/models/` (or `$XDG_DATA_HOME/loopforge/models/`)

## ONNX Runtime Setup

Loopforge loads ONNX Runtime dynamically (`ort` with `load-dynamic`) so a missing runtime library produces a clear actionable error rather than preventing startup.

- **Windows**: Place `onnxruntime.dll` (DirectML-enabled or CPU build) beside `loopforge-app.exe`, or set `ORT_DYLIB_PATH` to the full DLL path. Execution provider priority defaults to **DirectML → CUDA (if built with `--features cuda`) → CPU** with automatic CPU fallback.
- **Linux**: Set `ORT_DYLIB_PATH` to `libonnxruntime.so`, or place it beside the executable.

## Building & Testing

```bash
# Check formatting and lints
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings

# Run tests (set ORT_DYLIB_PATH to run real ONNX Runtime inference tests)
cargo test --workspace

# License check (requires cargo-deny)
cargo deny check licenses
```

### Headless CLI Utilities

```bash
# Inspect runtime discovery and fixed model storage path
cargo run -p loopforge-app -- --probe-runtime

# List registered models and SHA-256 status
cargo run -p loopforge-app -- --list-models

# Verify and import a local model file into the fixed model directory
cargo run -p loopforge-app -- --import-model drone-v2 /path/to/drone-v2.onnx

# Decode, optionally resample, and export WAV
cargo run -p loopforge-app -- --export-wav input.mp3 output.wav --rate 44100

# Run key detection (requires ORT_DYLIB_PATH or bundled runtime DLL/SO)
cargo run -p loopforge-app -- --detect-key song.wav

# Run pure-Rust pYIN + Viterbi bass MIDI transcription
cargo run -p loopforge-app -- --transcribe-bass bass.wav bass.mid --bpm 120
```

## Licensing

- Source code: **MIT** ([LICENSE](LICENSE))
- Pre-trained model weights, icons, and third-party notices: see [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md). Note that ADTOF drum weights (`CC BY-NC-SA 4.0`) and optional `SheetSage2-Refined` key weights (`CC BY-NC 4.0`) are **non-commercial only**.
