<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/brand/loopforge_dark.svg" />
  <img src="assets/brand/loopforge_light.svg" alt="Loopforge" width="96" />
</picture>

# Loopforge

**Local-only, native Rust** desktop utility for 2-stem practice separation, drum/bass MIDI transcription, and key/tonic detection.

[简体中文](README.md) · English

<a href="https://github.com/Ceph-learner/Loopforge/releases"><img src="https://github.com/Ceph-learner/Loopforge/actions/workflows/ci.yml/badge.svg" alt="CI" /></a>
<a href="https://github.com/Ceph-learner/Loopforge/releases"><img src="https://img.shields.io/github/v/release/Ceph-learner/Loopforge?style=flat-square&color=8E48FF&label=Release" alt="Release" /></a>
<img src="https://img.shields.io/badge/Platform-Windows%2011%20(x64)-0078D4?style=flat-square" alt="Windows 11" />
<a href="LICENSE"><img src="https://img.shields.io/badge/License-MIT-blue?style=flat-square" alt="License" /></a>

</div>

<br />

Loopforge is built with pure Rust, native `egui`, and dynamically loaded ONNX Runtime (`ort`) — no embedded Python, PyTorch, TensorFlow, or WebView runtimes. It focuses on a single, reliable practice pipeline:

**Live Loopback / Local Import → AI 2-Stem or 6-Stem Separation (Guitar / Piano) → Individual or Combined Backing WAV Export → Drums & Bass MIDI → Key / Tonic Detection**

---

## Quick Start

1. **Download** from [Releases](https://github.com/Ceph-learner/Loopforge/releases): choose the installer `Loopforge-v0.1.3-Setup-Windows-x64.exe` or the portable archive `Loopforge-v0.1.3-Windows-x64-Portable.zip`.
2. **Launch** `Loopforge.exe`:
   - Official Microsoft **`onnxruntime.dll` (DirectML 1.24.4)** is bundled for DirectX 12 GPU acceleration with automatic CPU fallback.
   - **`drone-v2.onnx` (0.44 MB, MIT)** is bundled inside the binary for instant offline key detection.
   - Bass MIDI transcription runs pure-Rust **pYIN + Viterbi** with zero external models.
3. **Optional Models (2-Stem / 6-Stem Separation & Drum Transcription)**: open **Models** in the top bar (opens as an independent resizable native window) to download concurrently with pause/resume and automatic mirror failover, or manually import a local copy verified strictly by **SHA-256** regardless of source.

Models and preferences default to a **co-located `data/` folder next to `Loopforge.exe`** (`data/models/` for models; exports default to the loaded audio file's folder or `output/` beside `Loopforge.exe`), avoiding unnecessary C: drive usage. Legacy `%LOCALAPPDATA%\Loopforge\data` model files are migrated automatically on startup when co-located mode is active. If the app directory is read-only, storage falls back to the OS per-user directory, and you can choose a custom folder inside **Models**.

---

## Interface Previews

<p align="center">
  <img src="docs/images/preview_dark.png" alt="Loopforge dark theme preview (synthetic mockup)" width="880" />
</p>

<p align="center">
  <img src="docs/images/preview_light.png" alt="Loopforge light theme preview (synthetic mockup)" width="880" />
</p>

> [!NOTE]
> These are **synthetic vector-rendered interface previews** reflecting the design system and layout; live Windows 11 rendering remains subject to on-device confirmation.

---

## Feature Scope & Codec Boundaries

- **Included**: Local file import, Windows default & per-process WASAPI loopback capture (`wasapi`), 2-stem MDX-Net separation (`UVR-MDX-NET-Inst_HQ_3.onnx`, ~5.92 s overlap-add chunks), optional 6-stem `htdemucs_6s` separation (`htdemucs_6s_fp16weights.onnx`: Drums / Bass / Other / Vocals / Guitar / Piano, ~7.8 s segments, individual stem or combined backing-mix WAV export), WAV export (`hound`), 5-class ADTOF drum MIDI transcription, pure-Rust pYIN + Viterbi bass MIDI transcription, pluggable `KeyDetector` (`drone-v2` default + `SheetSage2-Refined` placeholder slot), Dark/Light themes, and live **Chinese / English** switching.
- **Explicitly Out of Scope**: Guitar/chord recognition, compressed audio encoding (MP3/AAC/OGG/FLAC), A/V muxing, and cloud APIs/accounts.
- **Audio Codec Boundaries**: `symphonia 0.6` decodes WAV/MP3/FLAC/OGG-Vorbis/AAC/M4A/ALAC/AIFF/MKV audio, does **not** decode WMA, and `hound` exports **WAV only**.

---

## Network Behavior & Offline Mode

| Action | Network Activity | Control |
| :--- | :--- | :--- |
| Application startup | **None** | Always offline |
| Bundled `drone-v2` key detection | **None** | Always local |
| Capture, import, separation, MIDI transcription | **None** | Always local |
| Clicking **Download** in Model Manager | HTTPS `HEAD` / `GET` with `Range` resume and mirror failover | Explicit click; pause or switch source anytime; blocked when Offline Mode is ON |
| Clicking **Import Local File...** | **None** (SHA-256 verified) | Works 100% offline |

---

## Models & Licenses

| Model | Role | Size | License | Commercial Use |
| :--- | :--- | ---: | :--- | :--- |
| `drone-v2.onnx` | Default key/tonic detection | 0.44 MB | MIT | Allowed |
| `UVR-MDX-NET-Inst_HQ_3.onnx` | 2-stem separation | 63.7 MB | MIT | Allowed |
| `htdemucs_6s_fp16weights.onnx` | 6-stem separation (guitar & piano) | 130.1 MB | **MIT (export) / Meta Research (weights caveat)** | **Flagged Non-Commercial** |
| `adtof_frame_rnn.onnx` | 5-class drum MIDI | 2.07 MB | **CC BY-NC-SA 4.0** | **Prohibited** |
| `SheetSage2-Refined` (optional slot) | Future J-Pop/anime key upgrade | ~2.77 GB | **CC BY-NC 4.0** | **Prohibited** |

Full provenance and SHA-256 digests are listed in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md). Code is licensed under [MIT](LICENSE).

---

## Build, Test & CLI

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace -- --nocapture
cargo deny check licenses
cargo build --release -p loopforge-app
```

See [docs/WINDOWS_VERIFICATION.md](docs/WINDOWS_VERIFICATION.md) for the Windows 11 hardware verification checklist and CLI usage. Unsigned Windows builds may trigger SmartScreen; verify downloads against `SHA256SUMS.txt` attached to each Release.
