# Windows 11 Verification Guide

Target hardware baseline: **Windows 11**, **RTX 5060 Ti (8 GB VRAM)**, **16 GB RAM**.
Linux/CI runs do **not** validate Windows WASAPI audio capture, DirectML/CUDA execution providers, or native Windows GUI rendering. Execute the steps below on Windows 11 after pulling `main`.

## 1. Prerequisites
- Rust stable toolchain (`x86_64-pc-windows-msvc`).
- Download official Microsoft ONNX Runtime (`onnxruntime-win-x64-1.32.0.zip` or a DirectML-enabled build) and extract `onnxruntime.dll`.

```powershell
$env:ORT_DYLIB_PATH = "C:\path\to\onnxruntime.dll"
```

## 2. Build & Automated Tests
```powershell
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
$env:LOOPFORGE_REQUIRE_ORT_TEST = "1"
cargo test --workspace -- --nocapture
```

## 3. Runtime & Model Store Checks
```powershell
cargo run -p loopforge-app -- --probe-runtime
cargo run -p loopforge-app -- --list-models
cargo run -p loopforge-app -- --list-processes
```
Verify:
- `models_dir` resolves under `%LOCALAPPDATA%\Loopforge\models` regardless of current drive/directory.
- `drone-v2` verifies SHA-256 `d0f0f1dff52150b8c3fe1b7d70958a6fe17cdb862ba921421fecefeb4d302d0f`.

## 4. Manual Model Import Verification (Offline)
```powershell
cargo run -p loopforge-app -- --import-model drone-v2 .\assets\models\drone-v2.onnx
```
Also test importing a modified copy of `drone-v2.onnx` and confirm it fails cleanly with a checksum mismatch message without overwriting the valid file.

## 5. Audio Decode / Resample / WAV Export & Key Detection
```powershell
cargo run -p loopforge-app -- --export-wav "C:\path\to\song.mp3" ".\out_44k.wav" --rate 44100
cargo run -p loopforge-app -- --detect-key "C:\path\to\song.mp3"
cargo run -p loopforge-app -- --transcribe-bass "C:\path\to\bass.wav" ".\bass.mid" --bpm 120
```
Confirm WMA input (if tested) returns a clear unsupported-format explanation rather than a raw error code.

## 6. Desktop GUI & Live Loopback Check
```powershell
cargo run --release -p loopforge-app
```
Verify manually:
1. Dark/Light theme toggle renders cleanly with Lucide icons and legible contrast.
2. Offline Mode toggle blocks downloads while local file import still succeeds.
3. System Default Loopback and Process Loopback (e.g., browser or music player PID) record cleanly, show live peak level movement, stop without crashing, and export valid WAV audio.
4. Closing the window while idle or right after stopping capture exits cleanly with zero hanging processes.
5. Note DirectML vs CPU execution provider status and latency on `drone-v2` key detection.
