# 更新日志 (Changelog)

所有重要变更均记录于此。版本号遵循语义化版本规范。

## [0.1.4] - 2026-12-23

### 修复与改进
- **独立原生「模型管理」窗口**：改用 `egui` 独立原生视口（`show_viewport_immediate`），可自由拉伸四边与四角尺寸，并拖出主窗口外或移动至副屏，不再受主窗口边界与高度上限限制；再次点击顶部「模型管理」可自动唤回并聚焦已打开窗口。
- **默认同级目录存储与旧版自动迁移**：模型与 `preferences.json` 默认优先存储在 `Loopforge.exe` 同级 `data\` 目录（`data\models\`，导出 WAV/MIDI 默认指向源音频文件同级目录，实时捕获则指向 `Loopforge.exe` 同级 `output\`），避免写入 C 盘用户目录；仅在程序目录只读（如 `Program Files`）或开发环境 `target\` 下回退至系统目录；启动时自动将旧版 `%LOCALAPPDATA%\Loopforge\data\` 内已知模型与 `.part` 缓存迁移至同级目录并清理已验证重复项。模型管理窗口新增「打开目录」「更换目录...」「恢复默认」按钮（GUI 与 CLI 共用配置）。
- **下载暂停/续传、多模型并发与自动换源**：支持多个模型同时下载（独立 `.part` 文件与取消控制）；下载中显示「暂停」「换源」按钮，并实时展示当前源域名与下载速度（`KB/s` 或 `MB/s`）；内置国内镜像候选（`gh-proxy.com`、`ghproxy.net`、`hf-mirror.com`）与官方源回退策略（自动换源 / 国内镜像优先 / 官方源优先），连接失败、非国内 `hf-mirror.com` 308 回跳拦截或连续低速时自动保留断点并切换下一个源续传；所有来源统一执行严格 SHA-256 校验。
- **界面对比度与交互细节修复**：进度条文案移至 `6 px` 细条上方以消除低进度时的暗字遮挡与裁剪；低音量捕获波形（如 `-24 dB`）自动应用最高 `8×` 视觉放大并标注倍率（真实峰值 dB 读数不变）；分轨或鼓组模型尚未安装时禁用对应执行按钮并附悬停引导；补全 WAV/MIDI 默认文件名与导出成功提示。

## [0.1.3] - 2026-12-22

### 修复与改进
- **修复 DirectML 调性检测崩溃与运行期回退**：将 0.44 MB 的 `drone-v2` 默认改为 `CpuOnly` 执行，避免 DirectML 在动态 `Reshape` 节点（`node_Reshape_103`）上报错；在 `ManagedSession` 中新增 `fallback_to_cpu()`，当 GPU 推理运行期失败时在调性、鼓组、2 轨与 6 轨分轨路径中自动切回 CPU 重试一次。
- **进程环回筛选与置顶优化**：通过独立短生命周期 MTA 线程调用 `wasapi` `AudioSessionManager` 识别正在发声/有音频会话的真实 PID 并置顶显示，折叠同名多进程树、默认隐藏静默系统进程；新增切换至进程环回自动刷新、按名称/PID 搜索框与「显示系统进程」开关。
- **实时捕获计时与静音提示**：`CaptureHandle` 新增帧数与墙钟时长追踪；录制时「停止捕获」旁显示 `● MM:SS.t` 实时计时，波形视口实时滚动绘制波形；若超过 3 秒仍几乎无声则提示检查播放器或切换系统默认环回；已加载音频补充峰值 dB / 静音读数。
- **模型下载系统代理与交互改进**：启用 `reqwest/system-proxy` 读取 Windows 系统代理；拆分独立 `DownloadWorker` 线程避免下载阻塞音频与推理任务；拆分为 15 秒 `HEAD` 与 1800 秒流式下载超时；点击下载立即显示转圈与连接状态；新增「复制链接」按钮；引入 `has_partial` 字段，0 字节连接失败不再误报“已保留 `.part`”。
- **模型管理窗口与分轨引导**：为「模型管理」窗口设定合理默认高度、最大高度与垂直滚动条以恢复自由上下拖动，并将下载/导入状态横幅直接置于弹窗顶部；将「离线模式」开关移入模型管理弹窗并附带明确说明（仅在开启时于状态栏显示徽章）；分轨卡片在所选模型未安装时新增内联提示与「前往模型管理下载/导入」快捷按钮。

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
