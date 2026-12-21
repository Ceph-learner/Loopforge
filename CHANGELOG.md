# 更新日志 (Changelog)

所有重要变更均记录于此。版本号遵循语义化版本规范。

## [0.1.1] - 2026-12-21

### 修复
- 将 `loopforge-cli` 日志输出重定向至 `stderr` 并默认设为 `warn` 级别，确保 `--probe-runtime`、`--list-models`、`--detect-key` 等子命令的 `stdout` 为纯净可解析 JSON。

## [0.1.0] - 2026-12-21

### 新增
- **独立 Rust 工作区**（6 个 crate）：`loopforge-audio`、`loopforge-models`、`loopforge-inference`、`loopforge-dsp`、`loopforge-ui`、`loopforge-app`，零 Python / PyTorch / WebView 运行时依赖。
- **音频基础链路**：
  - `symphonia 0.6` 解码（WAV / MP3 / FLAC / OGG-Vorbis / AAC/M4A / ALAC / AIFF / MKV；显式拒绝 WMA 并给出说明）
  - `hound 3.5` 原子 WAV 读写（16-bit PCM / 32-bit float）
  - `rubato 5.1` FFT 高质量重采样
  - `wasapi 0.28` Windows 系统默认环回与指定进程环回采集（`CaptureHandle` 单线程拥有 COM/音频句柄）
- **模型管理与完整性校验**：
  - `directories 6.0` 固定本地模型目录（不随工作目录或盘符漂移）
  - HTTP `HEAD` + `Range` `.part` 断点续传与原子 rename
  - 离线模式开关与手动导入本地文件入口（以 SHA-256 为唯一可信标准）
  - 内置已校验 `drone-v2.onnx`（MIT），固定 `UVR-MDX-NET-Inst_HQ_3.onnx`（MIT）与 `adtof_frame_rnn.onnx`（CC BY-NC-SA 4.0）哈希及下载地址
- **推理与核心算法**：
  - `ort 2.0.0-rc.15`（`load-dynamic` + `api-23`），Windows 发行包随附官方 `Microsoft.ML.OnnxRuntime.DirectML 1.24.4`，支持 DirectML 优先并自动回退 CPU
  - 纯 Rust 208→192 bin Constant-Q 变换与可插拔 `KeyDetector`（默认 `drone-v2`，预留 `SheetSage2-Refined` 升级槽位）
  - UVR 居中 Hann STFT/ISTFT 与 ~6 秒分块重叠相加 MDX-Net 2 轨分轨管线（人声 / 伴奏）
  - ADTOF `Frame_RNN` 5 分类鼓组 ONNX 推理、校准峰值拾取与 GM Channel 9 MIDI 导出
  - 纯 Rust `pYIN + Viterbi` 贝斯基频追踪、谱通量 onset / 置信度梯度切分与 MIDI 导出
- **原生界面与双二进制交付**：
  - 定制 `egui 0.38` 设计系统、明暗双主题、内嵌 Lucide SVG 图标、系统中文字体自动回退与中英实时切换
  - 桌面端 GUI `Loopforge.exe`（Release 隐藏控制台窗口，内嵌品牌图标）与独立命令行工具 `loopforge-cli.exe`
  - Windows x64 便携 ZIP、Inno Setup 6 安装包及 `SHA256SUMS.txt`
