# Third-Party Notices

Loopforge **source code** is licensed under the **MIT License** (see [LICENSE](LICENSE)).
Pre-trained **model weights**, **icons**, and external **runtime binaries** carry their own licenses listed separately below.

## Machine Learning Models

| Component | Upstream Source | License | Commercial Use | Size | SHA-256 | Notes |
|---|---|---|---|---:|---|---|
| `drone-v2.onnx` (Key Detection) | [`lvndry/drone`](https://github.com/lvndry/drone) | MIT | Allowed | 462,056 B | `d0f0f1dff52150b8c3fe1b7d70958a6fe17cdb862ba921421fecefeb4d302d0f` | Bundled inside binary. Feature/label contract implemented cleanly in Rust without copying GPL code. |
| `UVR-MDX-NET-Inst_HQ_3.onnx` (2-Stem Separation) | [`TRvlvr/model_repo`](https://github.com/TRvlvr/model_repo/releases/tag/all_public_uvr_models) | MIT | Allowed | 66,759,214 B | `317554b07fe1ea5279a77f2b1520a41ea4b93432560c4ffd08792c30fddf9adc` | Downloaded on demand or imported manually; verified by SHA-256. |
| `htdemucs_6s_fp16weights.onnx` (6-Stem Separation) | [`StemSplitio/htdemucs-6s-onnx`](https://huggingface.co/StemSplitio/htdemucs-6s-onnx) (from [`facebookresearch/demucs`](https://github.com/facebookresearch/demucs)) | **MIT (ONNX export) / Meta Research (weights caveat)** | **Non-commercial / re-evaluate before commercial use** | 136,428,532 B | `7ce55792e2231c93fbf92de95f5fd5b3a5e6c89f7db690dfd693e8f1dce56869` | Two upstream license descriptions coexist: the `StemSplitio` ONNX export repository states MIT (matching the `demucs` repo code license), while one upstream source note warns Meta's pre-trained Demucs weights may carry research/non-commercial terms. Loopforge is strictly non-commercial and conservatively flags this entry as non-commercial. |
| `adtof_frame_rnn.onnx` (Drum Transcription) | [`thebluescreen/adtof-drums-onnx`](https://huggingface.co/thebluescreen/adtof-drums-onnx) (from [`MZehren/ADTOF`](https://github.com/MZehren/ADTOF)) | **CC BY-NC-SA 4.0** | **Prohibited (Non-Commercial Only)** | 2,171,762 B | `189ca3c2bc7339a5f0fdc0bb11069d4bcc4fafabd142e945228c368c379b6227` | Downloaded on demand or imported manually. Re-evaluate before any commercial distribution. |
| `SheetSage2-Refined` + `MERT-v2-FullSong` (Optional Key Upgrade) | [`anime-song/SheetSage2-Refined`](https://huggingface.co/anime-song) | **CC BY-NC 4.0** | **Prohibited (Non-Commercial Only)** | ~2.77 GB | Pending pin | Optional future upgrade path; not bundled or enabled in the default pipeline. |

## Bass Transcription

- Bass fundamental frequency tracking uses a clean-room Rust **pYIN + Viterbi** implementation paired with spectral-flux onset and confidence-gradient note segmentation. No `madmom` code or weights are used.

## UI Icons, Fonts & Design Inspiration

| Asset | Source | License | Notes |
|---|---|---|---|
| Vector UI Icons (`assets/icons/*.svg`) | Lucide (`lucide-static` v1.78.0) | ISC | Embedded statically in the application binary. |
| Default `egui` fallback fonts (`epaint_default_fonts`) | `emilk/egui` | MIT / Apache-2.0 / OFL-1.1 / Ubuntu-font-1.0 | CJK glyphs loaded dynamically from OS fonts at runtime. |
| Design token structure | `ui-vault` (`kiro-dark` token layout, `shadcn-tokens` derived radius scale) | Apache-2.0 / MIT | Rewritten natively in Rust/`egui`; no CSS or web assets bundled. |

## External Runtime Binaries

- **Microsoft ONNX Runtime DirectML (`Microsoft.ML.OnnxRuntime.DirectML` `1.24.4`)**: MIT License, Microsoft Corporation (`onnxruntime.dll`, `onnxruntime_providers_shared.dll`). Bundled in Windows Release packages and loaded dynamically via `ort` (`load-dynamic`).
