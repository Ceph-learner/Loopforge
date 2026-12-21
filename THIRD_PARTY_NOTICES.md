# Third-Party Notices

Loopforge **source code** is licensed under the **MIT License** (see [LICENSE](LICENSE)).
Pre-trained **model weights**, **icons**, and external **runtime binaries** carry their own licenses listed separately below.

## Machine Learning Models

| Component | Upstream Source | License | Commercial Use | Packaging | Notes |
|---|---|---|---|---|---|
| `drone-v2.onnx` (Key Detection) | [`lvndry/drone`](https://github.com/lvndry/drone) | MIT | Allowed | Bundled (`assets/models/drone-v2.onnx`) | SHA-256: `d0f0f1dff52150b8c3fe1b7d70958a6fe17cdb862ba921421fecefeb4d302d0f`. Mathematical feature/label contract (`cqt24-8oct-c1-pad4-hop4096-v2`, `tonic-times-two-plus-minor-v1`) implemented cleanly in Rust without copying GPL code. |
| MDX-Net 2-Stem ONNX (Separation) | UVR community ONNX checkpoints | MIT (verify per checkpoint) | Verify per checkpoint | GitHub Release asset or manual import | Model hash must be pinned in the model registry before default auto-download is enabled. |
| ADTOF / ADTOF-pytorch (`adtof-drums.onnx`, Drum Transcription) | [`MZehren/ADTOF`](https://github.com/MZehren/ADTOF), [`xavriley/ADTOF-pytorch`](https://github.com/xavriley/ADTOF-pytorch), [`thebluescreen/adtof-drums-onnx`](https://huggingface.co/thebluescreen/adtof-drums-onnx) | **CC BY-NC-SA 4.0** | **Prohibited (Non-Commercial Only)** | GitHub Release asset or manual import | Re-evaluate or replace before any commercial distribution. |
| `SheetSage2-Refined` + `MERT-v2-FullSong` (Optional Key Upgrade) | [`anime-song/SheetSage2-Refined`](https://huggingface.co/anime-song) | **CC BY-NC 4.0** | **Prohibited (Non-Commercial Only)** | External / chunked or manual import (~2.77 GB) | Optional future upgrade path; not bundled or enabled in the default pipeline. |

## Bass Transcription

- Bass fundamental frequency tracking uses a clean-room Rust **pYIN + Viterbi** implementation paired with spectral-flux onset and confidence-gradient note segmentation. No `madmom` code or weights are used.

## UI Icons & Design System Inspiration

| Asset | Source | License | Notes |
|---|---|---|---|
| Vector UI Icons (`assets/icons/*.svg`) | Lucide (`lucide-static` v1.78.0) | ISC | Embedded statically in the application binary. |
| Design token structure | `ui-vault` (`kiro-dark` token layout, `shadcn-tokens` derived radius scale) | Apache-2.0 / MIT | Rewritten natively in Rust/`egui`; no CSS or web assets are bundled. |

## External Runtime Binaries

- **ONNX Runtime** (`onnxruntime.dll` / `libonnxruntime.so`): MIT License, Microsoft Corporation. Loaded dynamically at runtime via `ort` (`load-dynamic`). Place the official binary beside the executable or set `ORT_DYLIB_PATH`.
