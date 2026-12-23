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
- `models_dir` resolves to co-located `<exe_dir>\data\models` when the executable directory is writable (and not inside Cargo `target\`), falling back to `%LOCALAPPDATA%\Loopforge\data\models` only when read-only.
- `drone-v2` verifies SHA-256 `d0f0f1dff52150b8c3fe1b7d70958a6fe17cdb862ba921421fecefeb4d302d0f`.

## 4. Manual Model Import Verification (Offline)
```powershell
cargo run -p loopforge-app -- --import-model drone-v2 .\assets\models\drone-v2.onnx
```
Also test importing a modified copy of `drone-v2.onnx` and confirm it fails cleanly with a checksum mismatch message without overwriting the valid file.

## 5. Audio Decode / Resample / WAV Export & Key Detection
```powershell
loopforge-cli --export-wav "C:\path\to\song.mp3" ".\out_44k.wav" --rate 44100
loopforge-cli --detect-key "C:\path\to\song.mp3"
loopforge-cli --transcribe-bass "C:\path\to\bass.wav" ".\bass.mid" --bpm 120
```
Confirm:
- WMA input (if tested) returns a clear unsupported-format explanation rather than a raw error code.
- Edge cases: empty WAV, ultra-short clip (< 46 ms, e.g. 5–20 ms), and 1-second silence:
  - Empty / ultra-short clips produce clear localized errors for drums/bass/key/separation instead of panicking or silently returning empty results.
  - Valid 1-second silence completes cleanly with 0 bass notes.

## 6. 2-Stem & 6-Stem Separation Verification
```powershell
loopforge-cli --import-model mdx-net-2stem "C:\path\to\UVR-MDX-NET-Inst_HQ_3.onnx"
loopforge-cli --separate-stems "C:\path\to\song.mp3" ".\out_2stem" --model mdx-net-2stem

loopforge-cli --import-model htdemucs-6s "C:\path\to\htdemucs_6s_fp16weights.onnx"
loopforge-cli --separate-stems "C:\path\to\song.mp3" ".\out_6stem" --model htdemucs-6s
```
Verify:
- `htdemucs_6s_fp16weights.onnx` passes SHA-256 `7ce55792e2231c93fbf92de95f5fd5b3a5e6c89f7db690dfd693e8f1dce56869`.
- Output directory receives 6 WAV files (`drums`, `bass`, `other`, `vocals`, `guitar`, `piano`) with matching duration and audible guitar isolation.
- Observe peak RAM usage (~1.1 GB + ORT overhead) and note DirectML vs CPU execution provider speed.

## 7. Desktop GUI & Live Loopback Check
```powershell
cargo run --release -p loopforge-app
```
Verify manually:
1. **Dark / Light theme toggle & icon contrast**: Sun/Moon, Refresh, and Banner Close icons are framed, sharp, and clearly legible in dark mode (not black-on-dark).
2. **Disabled button contrast & BPM container**: Disabled buttons are visibly muted compared to enabled buttons; the BPM `DragValue` sits inside a clear bordered container with hover tooltip.
3. **Visual hierarchy & layout flow**: Only the Stem Separation card has the accent border; empty waveform shows dashed inset border and muted bar silhouette; brand mark + version sit inline in the status bar (not floating).
4. **Preferences persistence**: Toggle theme, language, offline mode, key model, separation model, and BPM; restart and verify settings persist.
5. **6-stem GUI workflow**: Switch to `htdemucs-6s` (verifying old results clear with a notice banner), run separation, verify chunk progress bar updates, uncheck **Guitar**, and test both **Export Selected WAV** and **Export Combined Mix WAV**.
6. Offline Mode toggle blocks downloads while local file import still succeeds.
7. System Default Loopback and Process Loopback (e.g., browser or music player PID) record cleanly, show live peak level movement, stop without crashing, and export valid WAV audio.
8. Closing the window while idle or right after stopping capture exits cleanly with zero hanging processes.
9. **Independent Model Manager OS window**: Open **Models**, drag it outside the main Loopforge window (or onto a second monitor), resize from every edge/corner, and close it with its OS titlebar button.
10. **Co-located storage, legacy migration, and export folders**: Confirm **Models** displays `<exe_dir>\data\models` (and **Open Folder** / **Change Folder...** work). When upgrading from `v0.1.3`, confirm previously downloaded models or `.part` files under `%LOCALAPPDATA%\Loopforge\data\models` migrate out of C: drive. Confirm WAV/MIDI save dialogs default to the opened audio file's folder, or `<exe_dir>\output\` after live capture.
11. **Pause/resume, concurrent downloads & mirror switching**: Start downloading two models at once, observe live speed (`KB/s` or `MB/s`) and active host rendered cleanly above each bar, click **Pause** and **Resume**, click **Switch Source**, and test the source-policy dropdown (`Auto failover` / `China mirrors first` / `Official upstream first`).
