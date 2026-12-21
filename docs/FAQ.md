# 常见问题 (FAQ)

### Q1：运行提示找不到 `onnxruntime.dll` 怎么办？
从 GitHub Releases 下载便携版或安装版时，`onnxruntime.dll` 与 `onnxruntime_providers_shared.dll` 已随 `Loopforge.exe` 放在同一目录，无需手动配置。如果是自行编译源码，请将官方 ONNX Runtime DLL 放在可执行文件同级目录，或设置环境变量 `ORT_DYLIB_PATH`。

### Q2：为什么不支持导入 `.wma` 或导出 `.mp3`？
Loopforge 使用纯 Rust 的 `symphonia` 解码与 `hound` WAV 读写，避免 FFmpeg 依赖故障。`symphonia` 不支持 WMA 解码，且仅负责解码不负责编码。如需处理 WMA 或输出 MP3，请先用其他音频工具转换为 WAV。

### Q3：没有独立显卡能用吗？
可以。`ort` 在 DirectML 不可用时会自动回退到 CPU 执行。`drone-v2` 调性检测与 pYIN+Viterbi 贝斯转写在纯 CPU 上即可快速运行；2 轨分轨在 CPU 上也能执行，但速度会慢于 DirectML GPU。

### Q4：Windows 弹出 SmartScreen 蓝色警告怎么办？
当前版本未购买商业代码签名证书。请先对照 Release 中的 `SHA256SUMS.txt` 校验文件哈希一致，然后点击「更多信息 → 仍要运行」。

### Q5：模型下载中断了需要从头重下吗？
不需要。下载会保留 `.part` 临时文件，下次点击「下载」会自动通过 HTTP `Range` 从断点处继续，完成后统一校验 SHA-256 再写入正式文件名。

### Q6：ADTOF 鼓组模型和 SheetSage2 模型可以商用吗？
不可以。`adtof_frame_rnn.onnx` 为 **CC BY-NC-SA 4.0**，`SheetSage2-Refined` 为 **CC BY-NC 4.0**，均禁止商业使用，仅限个人学习与非商业练习。
