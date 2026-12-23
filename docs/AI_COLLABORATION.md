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
- **CI & Release Status**: Released `v0.1.0` (`8372d05`), followed by `v0.1.1` (`68a9fea`, CLI stderr logging fix, CI run `50843988384` passed).

## Session 03 — Round 2 Review Fixes (P0/P1/P2) & 6-Stem `htdemucs_6s` Separation
- **Date**: 2026-12-22
- **Branch**: `feat/round2-p0-p1-p2-6stem` (from `main` `68a9fea`; no tag/release authorized)
- **Scope**:
  - **P0-1**: Removed `Send` + `Sync` auto-traits from `ManagedSession` via `PhantomData<*const ()>` (zero `unsafe`), added runtime `owner_thread: ThreadId` `assert_eq!` in `session_mut()`, removed `: Send` supertrait from `KeyDetector` / `DrumTranscriber` / `StemSeparator`, and added compile-time `AmbiguousIfSend` / `AmbiguousIfSync` tests for `ManagedSession`, `DroneV2KeyDetector`, `AdtofDrumTranscriber`, `MdxNet2StemSeparator`, and `HtDemucs6sSeparator`. Fixed `missing_runtime_error` Windows filename (`loopforge-app.exe` -> `Loopforge.exe`).
  - **P0-2**: Converted all 11 Lucide SVGs in `assets/icons/*.svg` from `stroke="currentColor"` (rasterized to black by `resvg`, turning dark-mode multiplicative tint black) to `stroke="#FFFFFF"`. Added framed `icon_button()` with `ButtonStyle` helpers and replaced all `.frame(false)` icon buttons (theme toggle, refresh processes, banner close).
  - **P1-1..P1-7**: Added `format_tensor_shape` and structured actionable `InferenceError` variants (zero Rust `{:?}` tensor shape dumps); added `DspError::EmptyAudio` / `AudioTooShort`; extracted `prepare_adtof_waveform` with `ADTOF_MIN_SAMPLES_44K = 2_048`; unified empty/short error handling across drums, bass, key detection, and separation (valid silence still succeeds with 0 bass notes); implemented non-destructive `.part` SHA-256 verification when `HEAD` omits `Content-Length` (0 redundant `GET` requests); added muted disabled button styles (`primary_button_style` / `secondary_button_style` / `disabled_button_style`); wrapped BPM `DragValue` inside `numeric_input_frame()` with tooltip; added `loopforge-app/src/error_display.rs` (`LocalizedError` + `sanitize_technical_detail`); fixed `WorkerEvent::ModelUpdated` so the green verified banner only triggers on `ModelStatus::Ready`.
  - **P2 Visual Polish & Preferences**: Converged `DesignTokens` to 2 radii (`radius_sm=4`, `radius_lg=8`) and 3 spacing steps (`4/8/16`) with ultra-dark palette and single accent; added `emphasized_card_frame()` strictly on the stem separation card; added dashed inset rect and 24-bar silhouette to empty `waveform_view`; moved brand mark and version tag inline into top bar and status bar layout flow (no `egui::Area`); documented intentional `toggle_lang_tip` target-language naming and `s`/`Hz`/`ch` unit abbreviations; added atomic `UserPreferences` persistence (`preferences.json`).
  - **6-Stem Separation (`htdemucs_6s_fp16weights.onnx`)**: Generalized `StemKind`, `SeparationModelKind`, `SeparatedStems` (+ `mix_selected`), and `StemSeparator` (`stem_kinds`, `separate_with_progress`). Implemented `chunked_overlap_add_multi`, `pack_htdemucs_chunk`, `unpack_htdemucs_output`, and `HtDemucs6sSeparator` (exact order `[drums, bass, other, vocals, guitar, piano]`). Registered `ModelId::HtDemucs6s` (`136,428,532` B, SHA-256 `7ce55792e2231c93fbf92de95f5fd5b3a5e6c89f7db690dfd693e8f1dce56869`, conservatively flagged non-commercial in `THIRD_PARTY_NOTICES.md` with both MIT export and Meta research-weights caveat). Wired mutually exclusive heavy-session caching + 120 s idle release in `worker.rs`, `--model` flag in `loopforge-cli`, dynamic stem checkboxes, chunk progress bar, and combined mix WAV export in UI/app.
  - **Note on `headless_ui.rs`**: Confirmed `crates/loopforge-ui/tests/headless_ui.rs` DOES exist on `main` and runs in CI (prior review note claiming removal was stale).
  - **Explicitly Deferred**: Section 7 (bass live-mixer `+12 dB` solo monitor boost) remains shelved until a live multi-stem mixer is approved. Windows 11 on-device verification was deferred by user for this round.
- **Self-Audit Findings Caught & Fixed**:
  - Caught accidental replacement of `card_frame` with `emphasized_card_frame` on 5 non-stem cards in `views.rs` via `unused_imports` compiler warning and restored `card_frame` on all 5.
  - Replaced remaining `got {shape:?}` in `mdx_istft_chunk` with `×`-formatted dimensions.
  - Switched initial separation progress state from `(0, 1)` to `(0, 0)` showing `...` until chunk 1 completes.
  - Surfaced worker queue-busy errors on `DownloadModel` and `ImportModelFile` instead of discarding `Result`.
- **SteamOS Local Verification** (`zig-cc` / `zig-ar`, `-j 1`, glibc `2.41`):
  - `cargo fmt --all -- --check`: passed
  - `cargo clippy -j 1 --workspace --all-targets -- -D warnings`: passed (0 warnings)
  - `cargo test -j 1 --workspace`: 33/33 tests passed (`loopforge-app` 3/3, `loopforge-audio` 4/4, `loopforge-dsp` 14/14, `loopforge-inference` 3/3, `loopforge-models` 6/6, `loopforge-ui` 3/3)
  - `cargo deny check licenses`: `licenses ok`
  - **Live ONNX Runtime `1.32.0` CPU EP verification (scratch dir)**:
    - `htdemucs_6s_fp16weights.onnx` downloaded and verified: `136428532` B, SHA-256 `7ce55792e2231c93fbf92de95f5fd5b3a5e6c89f7db690dfd693e8f1dce56869`
    - `real_htdemucs_6s_end_to_end_when_model_present`: **passed** (~92 s debug CPU EP with 2 intra threads, all 6 stems finite with exact frame counts)
    - `real_drone_v2_end_to_end_key_detection_on_harmonic_progression`: **passed** (`24.2 ms`, `C Minor`)
    - `real_ort_loads_and_runs_drone_v2_when_runtime_available`: **passed** (including `owner_thread()` assertion)
- **GitHub Actions CI Run `50956324272`** (branch `feat/round2-p0-p1-p2-6stem`, commit `4801243`, 5/5 passed):
  - `check-fmt-clippy (ubuntu-24.04)`: passed (`35s`)
  - `check-fmt-clippy (windows-latest)`: passed (`1m32s`)
  - `test-linux`: passed (`53s`)
  - `test-windows`: passed (`2m5s`)
  - `cargo-deny`: passed (`53s`)
- **Pending Manual Verification (Windows 11 + RTX 5060 Ti 8 GB VRAM / 16 GB RAM)**:
  - Real Windows WASAPI capture, DirectML GPU execution speed for `htdemucs_6s` & `UVR-MDX-NET-Inst_HQ_3`, interactive dark/light visual check, and clean exit per [WINDOWS_VERIFICATION.md](WINDOWS_VERIFICATION.md).

## Session 04 — Windows 11 v0.1.2 Real-Device Bug Fixes (8 Issues)
- **Date**: 2026-12-22
- **Branch**: `fix/win11-real-device-bugs` (from `main` `c88b0e8`, tag `v0.1.2`; no `v0.1.3` tag/release created yet)
- **Issues Addressed (from user's Windows 11 + RTX 5060 Ti test & 4 screenshots)**:
  1. **Key detection crash (`node_Reshape_103` under `DmlExecutionProvider`)**: Defaulted `DroneV2KeyDetector` to `ProviderPreference::CpuOnly` in `worker.rs` and `cli.rs` (0.44 MB model runs ~6–24 ms on CPU without DirectML dynamic-`Reshape` failure). Added `ManagedSession::fallback_to_cpu()` + automatic single-retry CPU fallback on `ExecutionFailed` in `DroneV2KeyDetector`, `AdtofDrumTranscriber`, `MdxNet2StemSeparator`, and `HtDemucs6sSeparator`.
  2. **Process picker flooding (`QQMusic` hard to find + silent child PID)**: Enriched `AudioProcessInfo` (`has_audio_session`, `is_active_audio`, `child_count`, `is_system`), added `rank_and_group_processes()` & `filter_processes()`, queried Windows WASAPI `AudioSessionManager` safely on a dedicated short-lived MTA thread, collapsed same-name process trees, prioritized active/inactive audio sessions & known media apps, added auto-refresh on switching to Process Loopback, search input (name/PID), and `"显示系统进程"` toggle.
  3. **Live capture duration & silent-capture warning**: Added `captured_frames`/`sample_rate`/`started_at` tracking on `CaptureHandle`, live `MM:SS.t` timer pill beside Stop Capture, scrolling 140-bar live waveform during capture, amber silence hint after 3 s if `capture_max_peak < 0.001`, and peak dBFS readout on loaded clips.
  4. **Model download ignoring system proxy / slow feedback / misleading `.part` message**: Enabled `reqwest` `"system-proxy"` feature; separated `HEAD` timeout (15 s) from streaming `GET` timeout (20 s connect / 1800 s total); added `has_partial: bool` to `ModelError::DownloadFailed` so 0-byte failures tell users to check proxy / copy URL instead of falsely claiming `.part` was saved; split `DownloadWorker` out of `AppWorker` with `WorkerJob::InvalidateModel`; added immediate `is_downloading` spinner + live MB progress + `"复制链接"` button.
  5. **Model Manager modal vertical dragging**: Added `.default_size([720.0, 480.0]).min_size([520.0, 300.0]).max_height(560.0).collapsible(false).movable(true).resizable(true)` and `ScrollArea::vertical().auto_shrink([false, false])`; moved download/import status banner inside the modal (`model_modal_banner`).
  6. **Stems card missing-model guidance**: Displayed inline amber `"当前分轨模型未安装"` pill + clickable `"前往模型管理下载/导入"` button whenever the selected separation model is not `Ready`.
  7. **Offline Mode clarity**: Moved Offline Mode toggle from top bar into Model Manager with explicit explanation; show compact amber `"离线模式"` status-bar pill only when enabled.
- **SteamOS Local Verification** (`zig-cc` / `zig-ar`, `-j 1`):
  - `cargo fmt --all -- --check`: passed
  - `cargo clippy -j 1 --workspace --all-targets -- -D warnings`: passed (0 warnings)
  - `cargo test -j 1 --workspace`: 35/35 tests passed
  - `cargo deny check licenses`: `licenses ok` (with `reqwest/system-proxy` transitive crates)
  - `cargo check -j 1 --target x86_64-pc-windows-msvc -p loopforge-audio -p loopforge-inference`: passed (`1.14s`)
  - Live ORT `1.32.0` CPU EP tests: `ort_contract` 3/3 passed (including `is_using_cpu_fallback()` / `fallback_to_cpu()`), `real_drone_v2_end_to_end_key_detection_on_harmonic_progression` passed (`14.7 ms`, `C Minor`)
- **Static Self-Audit**: `frame(false)`, `currentColor`, `unsafe`, and public-doc internal wording all `CLEAN`.
- **Pending Manual Verification (Windows 11 + RTX 5060 Ti)**:
  - Verify `drone-v2` key detection succeeds on Windows 11, WASAPI `AudioSessionManager` highlights active `QQMusic` PID, live capture timer & waveform scroll during playback, model download works through Windows system proxy (or reports accurate non-`.part` error + Copy URL), and Model Manager drags freely in both X and Y.

## Session 05 — Native Model Manager Viewport, Co-Located Storage, Mirror/Pause Downloader & UI Polish
- **Date**: 2026-12-23
- **Branch**: `feat/portable-storage-mirrors-viewport` (from `main` `cd04eb9`, tag `v0.1.3`; no `v0.1.4` tag/release created yet)
- **Scope**:
  1. **Independent native OS Model Manager window**: Migrated `render_model_manager_modal` to `ctx.show_viewport_immediate` (`egui 0.38.1`, `model_manager_viewport_id()`), with `820×600` default / `560×380` min size, full edge/corner resizing, dragging outside the main window / onto secondary monitors, `ViewportCommand::Focus` when re-clicked, and automatic `ViewportClass::EmbeddedWindow` fallback in headless tests.
  2. **Co-located storage & automatic legacy migration**: Added `resolve_default_data_dir()` (`LOOPFORGE_DATA_DIR` > writable `<exe_dir>/data` outside Cargo `target/` > `ProjectDirs::data_local_dir()` fallback), `resolve_default_export_dir()` (loaded audio file's parent dir > `<exe_dir>/output` > `<app_data_dir>/output`), `migrate_legacy_appdata_data()` (moves known `.onnx`/`.part`/`preferences.json` from `%LOCALAPPDATA%\Loopforge\data` and cleans verified duplicates without touching unrelated files), plus Open/Change/Reset Folder controls shared between GUI and CLI (`open_default_store()`). Updated `.github/workflows/release-windows.yml` smoke test to assert co-located `models_dir` on Windows.
  3. **Pause/resume, concurrent downloads & mirror failover**: Added `ModelError::DownloadPaused`, `DownloadControl`, `DownloadSourcePolicy` (`Auto`, `MirrorFirst`, `OfficialFirst`), `SlowSourcePolicy`, `mirror_urls` (`gh-proxy.com`, `ghproxy.net`, `hf-mirror.com` with `no_proxy()` direct routes and `hf-mirror` origin-redirect rejection), `download_with_candidates()`, and live speed (`bytes_per_sec`) + `active_host` tracking. Rebuilt `DownloadWorker` for concurrent per-model threads, pause, manual source switch, and runtime store switching. Extended `UserPreferences` with backwards-compatible `#[serde(default)]` fields.
  4. **UI/UX polish from v0.1.3 screenshots**: Added `labeled_progress_bar()` (text above `6 px` bar to eliminate dark-on-purple clipping), `waveform_visual_gain()` (up to `8×` display zoom on quiet captures with corner badge, keeping real dBFS readout), disabled Run buttons with hover tips when separation/drum models are not `Ready`, and default `{base}.wav` / `{base}_drums.mid` / `{base}_bass.mid` export names with MIDI success banners.
- **SteamOS Local Verification** (`zig-cc` / `zig-ar`, `-j 1`):
  - `cargo fmt --all -- --check`: passed
  - `cargo clippy -j 1 --workspace --all-targets -- -D warnings`: passed (0 warnings)
  - `cargo test -j 1 --workspace`: 43/43 passed (`loopforge-app` 3/3, `loopforge-audio` 5/5, `loopforge-dsp` 14/14, `loopforge-inference` 3/3, `loopforge-models` 14/14, `loopforge-ui` 4/4)
  - `cargo check -j 1 --target x86_64-pc-windows-msvc -p loopforge-audio -p loopforge-inference`: passed (`1.38s`)
  - `cargo deny check licenses`: `licenses ok`
  - Live ONNX Runtime `1.32.0` CPU EP tests: `ort_contract` 3/3 passed (`0.16s`), `real_drone_v2_end_to_end_key_detection_on_harmonic_progression` passed (`C Minor`, `conf=0.138`, `14.2ms`)
- **Static Self-Audit**: Zero `unsafe`, zero `frame(false)`, zero `currentColor`, zero AI-collaboration wording in public docs.
- **Pending Manual Verification (Windows 11 + RTX 5060 Ti)**:
  - Verify native Model Manager window resizes and drags across monitors on Windows 11, co-located `<exe_dir>\data\models` and legacy `%LOCALAPPDATA%` migration, sibling export folders, concurrent download pause/resume & China mirror failover speed, and visual polish per [WINDOWS_VERIFICATION.md](WINDOWS_VERIFICATION.md).
