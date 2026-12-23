<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/brand/loopforge_dark.svg" />
  <img src="assets/brand/loopforge_light.svg" alt="Loopforge" width="96" />
</picture>

# Loopforge

**纯本地 · 轻量原生**的练习伴奏分轨、鼓/贝斯 MIDI 转写与听调练耳工具

简体中文 · [English](README.en.md)

<a href="https://github.com/Ceph-learner/Loopforge/releases"><img src="https://github.com/Ceph-learner/Loopforge/actions/workflows/ci.yml/badge.svg" alt="CI" /></a>
<a href="https://github.com/Ceph-learner/Loopforge/releases"><img src="https://img.shields.io/github/v/release/Ceph-learner/Loopforge?style=flat-square&color=8E48FF&label=Release" alt="Release" /></a>
<img src="https://img.shields.io/badge/Platform-Windows%2011%20(x64)-0078D4?style=flat-square" alt="Windows 11" />
<a href="LICENSE"><img src="https://img.shields.io/badge/License-MIT-blue?style=flat-square" alt="License" /></a>

</div>

<br />

Loopforge 使用纯 Rust + 原生 `egui` + ONNX Runtime（动态加载）构建，无需 Python、PyTorch、TensorFlow 或 WebView 环境，聚焦一条清晰、可控的核心链路：

**实时环回 / 本地导入 → AI 2 轨或 6 轨分轨（含独立吉他 / 钢琴）→ 单轨或合并伴奏导出 WAV → 鼓组与贝斯转 MIDI → 调性 / 主音检测**

适合导出伴奏后边播边弹乐器录屏，也适合配合听调练耳识别主音、关系调与 Camelot 编号。

---

## 快速上手

1. **下载**：前往 [Releases](https://github.com/Ceph-learner/Loopforge/releases) 下载安装版 `Loopforge-v0.1.3-Setup-Windows-x64.exe`，或免安装便携版 `Loopforge-v0.1.3-Windows-x64-Portable.zip`。
2. **开箱启动**：双击运行 `Loopforge.exe`。
   - 发行包已随附微软官方 **`onnxruntime.dll`（DirectML 1.24.4，支持核显/独显加速并自动回退 CPU）**。
   - 调性检测模型 **`drone-v2.onnx`（0.44 MB，MIT）已内置**，无需联网即可直接使用。
   - 贝斯转 MIDI 为纯 Rust **pYIN + Viterbi** 实现，零额外下载。
3. **可选模型（2 轨 / 6 轨分轨与鼓组转写）**：点击右上角 **「模型管理」**。
   - 在线环境点击 **「下载」**（支持多源自动换源、暂停/继续、多模型并发下载与 SHA-256 校验）；
   - 离线或有网盘备份时，点击 **「手动导入本地文件...」**，只要 **SHA-256 校验值一致**即可启用，不限制文件来源。

> 所有模型与配置默认优先保存在 **`Loopforge.exe` 同级 `data\` 目录**（模型位于 `data\models\`，导出音频/MIDI 默认位于源音频同级目录或 `Loopforge.exe` 同级 `output\`），避免占用 C 盘系统目录；若启动时发现旧版 `%LOCALAPPDATA%\Loopforge\data\` 中已有已校验模型或断点缓存，会自动迁移过来。程序目录只读时（例如 `Program Files`）才会回退至系统用户目录，也可在「模型管理」中手动更换存储目录。

详细操作流程见 [用户指南](docs/USER_GUIDE.md) 与 [常见问题](docs/FAQ.md)。

---

## 界面预览

<p align="center">
  <img src="docs/images/preview_dark.png" alt="Loopforge 深色主题界面预览（示意图）" width="880" />
</p>

<p align="center">
  <img src="docs/images/preview_light.png" alt="Loopforge 浅色主题界面预览（示意图）" width="880" />
</p>

> [!NOTE]
> 以上为按当前设计系统与布局绘制的**合成数据界面预览图**；Windows 11 实机渲染效果待本地真机确认。

---

## 核心功能与范围边界

### 已保留的核心能力

| 模块 | 实现说明 |
| :--- | :--- |
| **音频捕获与导入** | 本地音频导入；Windows 系统默认输出环回与**指定进程环回**（`wasapi`，支持仅抓指定播放器声音，目标基线 Windows 11 / Win10 Build 20348+） |
| **AI 2 轨 / 6 轨分轨** | 默认 `UVR-MDX-NET-Inst_HQ_3.onnx`（2 轨快速，约 5.92 秒分块重叠相加）；可选 `htdemucs_6s_fp16weights.onnx`（6 轨：鼓组 / 贝斯 / 其他 / 人声 / 吉他 / 钢琴，约 7.8 秒分段，支持单轨导出或取消勾选吉他后合并导出一条无吉他伴奏 WAV） |
| **鼓组转 MIDI** | 集成 `ADTOF Frame_RNN`（5 分类：底鼓 / 军鼓 / 通鼓 / 踩镲 / 吊镲，校准峰值拾取），导出 GM 第 10 通道（0-indexed 9）SMF Type-0 MIDI |
| **贝斯转 MIDI** | 纯 Rust **pYIN + Viterbi** 基频追踪 + 谱通量 onset / 置信度梯度切分（零 `madmom` 依赖），导出 GM Electric Bass（#33）MIDI |
| **调性 / 主音检测** | 内置 `drone-v2.onnx`（208→192 bin CQT），显示主调、Camelot 编号、关系大小调与 Top-3 候选；底层通过 `KeyDetector` 抽象预留可选大模型升级槽位（如 `SheetSage2-Refined`） |
| **原生双主题与双语** | 自定义 `egui` 设计系统、Lucide SVG 图标、系统中文字体自动回退，支持深色/浅色主题与 **简体中文 / English** 实时切换 |

### 明确不做

- **吉他 / 和弦识别**：当前聚焦可练习可用的分轨、鼓贝斯 MIDI 与调性检测，不再包含和弦识别。
- **压缩格式编码导出**：不提供 MP3 / AAC / OGG / FLAC 编码导出，也不做音视频混流。
- **云端 API / 账号体系**：所有推理均在本地执行，不上传用户音频。

---

## 音频编解码范围说明

Loopforge 使用纯 Rust 组合 **`symphonia`（解码）+ `rubato`（重采样）+ `hound`（WAV 读写）**，可避免常见格式的 FFmpeg 检测失败问题，实际支持边界如下：

| 环节 | 依赖库 | 支持 | 不支持 |
| :--- | :--- | :--- | :--- |
| 解码 | `symphonia` 0.6 | WAV、MP3、FLAC、OGG-Vorbis、AAC/M4A、ALAC、AIFF、MKV 音轨 | **WMA**、专有加密格式、音视频混流 |
| 重采样 | `rubato` 5.1 | 高质量 FFT 同步 / 异步采样率转换 | — |
| 导出编码 | `hound` 3.5 | **WAV**（16-bit PCM / 32-bit float） | **MP3 / AAC / OGG / FLAC 编码**（后续若需压缩导出仍需额外编码器） |

---

## 联网行为与离线模式

软件启动时**不会**发起任何网络请求，无更新检查、无遥测上报：

| 操作 | 联网行为 | 控制方式 |
| :--- | :--- | :--- |
| 启动软件 | **无** | 始终离线 |
| 使用内置 `drone-v2.onnx` 检测调性 | **无**（从程序内释放并校验 SHA-256） | 始终本地 |
| 音频导入、环回捕获、2 轨/6 轨分轨、鼓/贝斯转 MIDI | **无**（纯本地推理） | 始终本地 |
| 在「模型管理」点击「下载」 | 向所选下载源（默认优先国内镜像直连，失败或过慢时自动切至官方源并遵循系统代理）发起 **HTTPS `HEAD` / `GET`（含 `Range` 断点续传）** | 仅在用户主动点击且关闭「离线模式」时触发，可随时暂停或手动换源 |
| 在「模型管理」点击「手动导入本地文件」 | **无**（校验 SHA-256 后原子落盘） | 100% 离线可用 |

---

## 模型列表与许可证提醒

| 模型 | 用途 | 体积 | 分发方式 | 许可证 | 商用 |
| :--- | :--- | ---: | :--- | :--- | :--- |
| `drone-v2.onnx` | 默认调性/主音检测 | 0.44 MB | 内置安装包 | MIT | 允许 |
| `UVR-MDX-NET-Inst_HQ_3.onnx` | 2 轨分轨（伴奏 / 人声） | 63.7 MB | 按需下载 / 手动导入 | MIT | 允许 |
| `htdemucs_6s_fp16weights.onnx` | 6 轨分轨（含吉他 / 钢琴） | 130.1 MB | 按需下载 / 手动导入 | **MIT（导出仓库）/ Meta Research（权重提示）** | **按非商用保守标注** |
| `adtof_frame_rnn.onnx` | 5 分类鼓组转 MIDI | 2.07 MB | 按需下载 / 手动导入 | **CC BY-NC-SA 4.0** | **禁止商用** |
| `SheetSage2-Refined`（预留） | 可选日摇/动漫调性升级路径 | ~2.77 GB | 外部 / 分片 / 手动导入（暂未接入主链路） | **CC BY-NC 4.0** | **禁止商用** |

所有模型 SHA-256 摘要与上游来源详见 [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md)。

---

## 运行环境与安全校验

- **目标平台**：Windows 11（64 位）；按进程环回机制官方面向 Windows 11（Win10 Build 20348+ 可用，保守按 Windows 11 标注）。
- **参考配置**：Windows 11 · RTX 5060 Ti 8 GB 显存 · 16 GB 内存（CI 已验证双平台构建、单测、`drone-v2` 真实 ONNX 推理及便携包无环境变量自动加载 `onnxruntime.dll`；真实声卡环回、DirectML GPU 吞吐与桌面交互需按 [WINDOWS_VERIFICATION.md](docs/WINDOWS_VERIFICATION.md) 在真机复测）。
- **SmartScreen 提示**：发行包暂未代码签名，首次运行时 Windows 可能弹出保护提示，点击「更多信息 → 仍要运行」即可。建议在 PowerShell 中校验 Release 附件中的 `SHA256SUMS.txt`：
  ```powershell
  Get-FileHash .\Loopforge-v0.1.3-Setup-Windows-x64.exe -Algorithm SHA256
  ```

---

## 从源码构建与命令行工具

```bash
# 格式与静态检查
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings

# 自动化测试（设置 ORT_DYLIB_PATH 可启用真实 ONNX 推理测试）
cargo test --workspace -- --nocapture

# 依赖许可证审计
cargo deny check licenses

# 编译发布版 GUI 与 CLI（产物为 target/release/Loopforge 和 target/release/loopforge-cli）
cargo build --release -p loopforge-app
```

独立命令行工具 `loopforge-cli` 常用命令：

```bash
loopforge-cli --probe-runtime                                   # 检查 ONNX Runtime 与固定模型目录
loopforge-cli --list-models                                     # 列出模型状态与 SHA-256
loopforge-cli --import-model mdx-net-2stem /path/to/model.onnx  # 离线校验并导入模型
loopforge-cli --export-wav input.mp3 out.wav --rate 44100       # 解码重采样导出 WAV
loopforge-cli --detect-key song.mp3                             # 调性/主音检测（JSON）
loopforge-cli --separate-stems song.mp3 ./stems_out                          # 2 轨分轨导出 WAV
loopforge-cli --separate-stems song.mp3 ./stems_out --model htdemucs-6s      # 6 轨分轨导出 WAV
loopforge-cli --transcribe-drums drums.wav drums.mid --bpm 120  # ADTOF 鼓组 MIDI
loopforge-cli --transcribe-bass bass.wav bass.mid --bpm 120     # pYIN+Viterbi 贝斯 MIDI
```

---

## 文档导航

- [用户指南](docs/USER_GUIDE.md) · [常见问题](docs/FAQ.md) · [更新日志](CHANGELOG.md)
- [架构说明](docs/ARCHITECTURE.md) · [设计规范](docs/DESIGN.md) · [第三方许可说明](THIRD_PARTY_NOTICES.md)
- [Windows 11 真机验证步骤](docs/WINDOWS_VERIFICATION.md) · [参与贡献](CONTRIBUTING.md) · [安全策略](SECURITY.md)

## 许可证

源代码采用 **MIT** 许可证（见 [LICENSE](LICENSE)）；模型权重、图标与外部动态库遵循各自独立许可（见 [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md)）。
