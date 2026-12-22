# 更新日志 (Changelog)

所有重要变更均记录于此。版本号遵循语义化版本规范。

## [0.1.2] - 2026-12-22

### 新增
- **6 轨分离（`htdemucs_6s_fp16weights.onnx`）**：泛化 `SeparatedStems` / `StemSeparator` / `StemKind`，新增 `chunked_overlap_add_multi` 与 `HtDemucs6sSeparator`（固定 `[drums, bass, other, vocals, guitar, piano]` 顺序，内嵌 STFT/ISTFT），支持模型切换、分段进度条、动态轨道勾选、单轨 WAV 导出以及合并导出无吉他伴奏 WAV；Worker 侧对 2 轨/6 轨重会话互斥加载并在空闲 120 秒后懒释放 6 轨会话。
- **命令行支持**：`loopforge-cli --separate-stems` 新增 `--model mdx-net-2stem|htdemucs-6s` 参数；模型注册表新增 `htdemucs-6s`（SHA-256 `7ce55792e2231c93fbf92de95f5fd5b3a5e6c89f7db690dfd693e8f1dce56869`，136,428,532 字节）。
- **轻量偏好持久化**：原子保存并恢复主题、语言、离线模式、调性模型、分轨模型与 BPM（`preferences.json`）。

### 修复与改进
- **会话线程安全**：为 `ManagedSession` 移除 `Send`/`Sync` 自动实现（`PhantomData<*const ()>`）并增加运行时 `ThreadId` 校验；同步移除 `KeyDetector`/`DrumTranscriber`/`StemSeparator` 的 `Send` 约束。
- **深色模式图标与控件对比度**：将 11 个 Lucide SVG 描边统一改为 `#FFFFFF` 以修复 `egui` 乘法着色变黑问题；新增统一带框 `icon_button()` 替换所有裸 `.frame(false)` 图标按钮；增强 `primary_button`/`secondary_button` 禁用态区分度；为 BPM `DragValue` 增加边框容器与悬停提示。
- **错误本地化与边界防护**：重构 `InferenceError` 与 `DspError`，移除 Rust Debug 张量维度字符串，新增 `LocalizedError` 统一格式化中英文可操作提示；补充 ADTOF 重采样后最小长度校验（`ADTOF_MIN_SAMPLES_44K = 2048`）并统一鼓/贝斯/调性/分轨对空音频和极短音频的报错策略；修复 `ModelUpdated` 在非就绪状态下误弹绿色成功横幅的问题。
- **下载续传优化**：当 `HEAD` 响应缺少 `Content-Length` 且本地存在 `.part` 文件时，先进行非破坏性 SHA-256 校验，完整则直接原子落盘（零冗余 `GET`），不完整则保留 `.part` 继续 `Range` 续传。
- **视觉体系打磨**：收敛至 2 级全局圆角（4/8）与 3 级间距（4/8/16）、超暗底色+单一强调色、主分轨卡片强调描边、空波形虚线框与柱状剪影占位，并将品牌标识与版本号纳入状态栏布局流。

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
