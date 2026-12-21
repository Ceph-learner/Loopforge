# Loopforge Architecture

## Crate Layout

```text
loopforge-app          Desktop entry point (eframe GUI + headless CLI + single bounded worker thread)
  ├── loopforge-ui     Pure egui design system, Lucide icons, widgets, views, and command boundary
  ├── loopforge-dsp    CQT, KeyDetector (drone-v2 + pluggable upgrade), MDX-Net 6s STFT/ISTFT, ADTOF drums, pYIN+Viterbi bass MIDI
  │     ├── loopforge-inference   Dynamic ONNX Runtime loader (DirectML / CUDA / CPU fallback)
  │     ├── loopforge-models      Fixed storage (directories), SHA-256 verification, Range resume download, manual import
  │     └── loopforge-audio       AudioBuffer, symphonia decode, hound WAV, rubato resample, WASAPI loopback capture
  └── loopforge-models / loopforge-audio / loopforge-inference
```

## Core Architectural Invariants

1. **Single-owner native resources**:
   - On Windows, WASAPI `AudioClient`, `AudioCaptureClient`, COM apartment initialization (`initialize_mta`), and event handles are created, polled, stopped, and dropped strictly inside the capture thread owned by `CaptureHandle`.
   - `ort::session::Session` instances are wrapped in `ManagedSession` and owned exclusively by the single worker thread that executes inference.
   - Both `CaptureHandle` and `AppWorker` signal stop flags and `join()` on explicit shutdown and `Drop`.

2. **Bounded memory footprint (8 GB VRAM / 16 GB RAM target)**:
   - Separation defaults to **6-second stereo chunks** with overlap-add crossfading.
   - Background worker queues are bounded (`mpsc::sync_channel`).
   - Theme styles are applied to `egui::Context` only when the theme mode changes.

3. **Hash-as-source-of-truth model management**:
   - Models live under `ProjectDirs::from("", "", "Loopforge").data_local_dir()/models`, independent of CWD or drive letter.
   - Packaging tiers:
     - `Bundled` (< few MB, e.g. `drone-v2.onnx`, 462 KB): embedded directly and verified on extraction.
     - `ReleaseAsset` (tens to hundreds of MB, <= 2 GiB): distributed as GitHub Release assets or manual import.
     - `ExternalOrChunked` (> 2 GiB, e.g. optional `SheetSage2-Refined` + `MERT-v2-FullSong`): chunked download or manual import.
   - Automatic downloads use HTTP `HEAD` + `Range` resume onto `.part` files, verify SHA-256, then atomically rename into place.
   - Manual local file import uses the exact same SHA-256 validation and atomic rename pipeline.

4. **Pluggable model traits**:
   - `KeyDetector` decouples the UI and ear-training workflow from `drone-v2.onnx`, allowing future optional models (such as `SheetSage2-Refined`) to slot in without refactoring upper layers.
   - `StemSeparator` decouples 2-stem separation from specific MDX-Net checkpoints.
   - `DrumTranscriber` decouples drum MIDI export from ADTOF checkpoints.
