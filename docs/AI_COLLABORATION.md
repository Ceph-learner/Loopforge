# Internal Collaboration Log

This file tracks internal engineering sessions, verification scope, and observed test results. Raw prompts, session identifiers, and credentials remain local.

## Session 01 — Initial Repository Scaffold & Core Pipeline
- **Date**: 2026-12-21
- **Commits**: `ff8342f` (initial workspace scaffold), `e27db39` (strict explicit `ORT_DYLIB_PATH` override & Linux `.so` symlink fix in CI)
- **Repository**: `https://github.com/Ceph-learner/Loopforge` (`PUBLIC`, no tags, no releases)
- **Scope**: Created standalone `Loopforge` workspace (`loopforge-audio`, `loopforge-models`, `loopforge-inference`, `loopforge-dsp`, `loopforge-ui`, `loopforge-app`), bundled verified `drone-v2.onnx` (`d0f0f1dff52150b8c3fe1b7d70958a6fe17cdb862ba921421fecefeb4d302d0f`), Lucide SVG icons, governance docs, and dual-platform CI workflow.
- **SteamOS Local Verification** (using `zig-cc` / `zig-ar` wrappers, `-j 1`, no system `libonnxruntime.so`):
  - `cargo fmt --all -- --check`: passed
  - `cargo clippy -j 1 --workspace --all-targets -- -D warnings`: passed
  - `cargo deny check licenses`: `licenses ok` (after allowing `OFL-1.1` and `Ubuntu-font-1.0` for `epaint_default_fonts`)
  - `cargo check -j 1 --target x86_64-pc-windows-msvc -p loopforge-audio -p loopforge-inference`: passed (`wasapi 0.28.0`, `sysinfo 0.37.2`, `ort/directml`)
  - `cargo test -j 1 --workspace`: `loopforge-audio` 4/4, `loopforge-models` 4/4, `loopforge-inference` 2/2 (1 ORT test skipped locally), `loopforge-dsp` 6/6 (1 ORT test skipped locally), `loopforge-ui` 1/1
  - CLI smoke: `--probe-runtime` and `--list-models` passed; `drone-v2.onnx` extracted to `~/.local/share/loopforge/models/drone-v2.onnx` and verified by SHA-256
  - `ORT_DYLIB_PATH=/bin/sh cargo test -j 1 -p loopforge-inference --test ort_contract missing_runtime_library_returns_actionable_error_without_panic`: passed
- **GitHub Actions CI Run `50834847732`** (for `e27db39`, 5/5 passed):
  - `check-fmt-clippy (ubuntu-24.04)`: passed (`1m8s`)
  - `check-fmt-clippy (windows-latest)`: passed (`59s`)
  - `cargo-deny`: passed (`51s`)
  - `test-linux`: passed (`2m36s`) — 17/17 tests including real `onnxruntime-linux-x64-1.32.0` + `drone-v2.onnx` (`C Minor`, conf `0.138`, `5.8ms`, top-3: C Minor / F Minor / C Major) and CLI `--detect-key` (`6.6ms`)
  - `test-windows`: passed (`4m45s`) — 17/17 tests including real `onnxruntime-win-x64-1.32.0` + `drone-v2.onnx` (`C Minor`, conf `0.138`, `6.2ms`, top-3: C Minor / F Minor / C Major) and CLI `--probe-runtime` (`compiled_directml: true`)
- **Pending Manual Verification (Windows 11 + RTX 5060 Ti 8 GB VRAM / 16 GB RAM)**:
  - Real Windows WASAPI system default loopback and Process Loopback audio capture
  - DirectML / CUDA GPU execution provider runtime execution
  - Interactive Windows desktop GUI rendering, theme toggle, offline mode toggle, and clean exit
  - Follow [WINDOWS_VERIFICATION.md](WINDOWS_VERIFICATION.md)
- **Next Steps**:
  - Execute Windows 11 manual checklist
  - Pin verified SHA-256 and tensor layout specs for MDX-Net 2-stem ONNX and ADTOF drum ONNX checkpoints before enabling live inference

## Session 02 — Full Pipeline Wiring, Chinese-First Polish, Brand Assets & Windows Release v0.1.0
- **Date**: 2026-12-21
- **Scope**:
  - Pinned verified SHA-256 & URLs for `UVR-MDX-NET-Inst_HQ_3.onnx` (MIT) and `adtof_frame_rnn.onnx` (CC BY-NC-SA 4.0)
  - Implemented UVR centered stereo STFT/ISTFT MDX-Net 2-stem separation (`mdx_stft_chunk` / `mdx_istft_chunk` / `derive_residual_stems`) and ADTOF `Frame_RNN` inference in `loopforge-dsp`
  - Added brand SVGs, `loopforge_256.png`, multi-size `loopforge.ico`, system CJK font loader, bilingual `ZhCn`/`En` UI copy (`i18n.rs`), and dark/light Chinese preview PNGs
  - Split binaries into `Loopforge` (Windows GUI subsystem + embedded icon via `winresource`) and `loopforge-cli`
  - Rewrote `README.md` in Simplified Chinese with English `README.en.md`, added `CHANGELOG.md`, `CONTRIBUTING.md`, `SECURITY.md`, `docs/USER_GUIDE.md`, `docs/FAQ.md`, issue templates
  - Added `packaging/installer.iss` (Inno Setup 6) and `.github/workflows/release-windows.yml` bundling `Microsoft.ML.OnnxRuntime.DirectML 1.24.4` with relocated portable smoke test
- **SteamOS Local Verification**: `fmt`, `clippy -D warnings`, `cargo test` (18/18 passed; 2 ORT tests skipped locally), `cargo deny check licenses` (`licenses ok`)
- **CI & Release Status**: Pending push of `main` and authorized tag `v0.1.0`.
