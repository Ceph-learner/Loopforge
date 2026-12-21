# 参与贡献 / Contributing

感谢关注 Loopforge！提交 PR 前请留意以下工程约定：

## 本地检查
```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace -- --nocapture
cargo deny check licenses
```

如需运行包含真实 ONNX Runtime 的推理测试，请先设置 `ORT_DYLIB_PATH` 并指定 `LOOPFORGE_REQUIRE_ORT_TEST=1`。

## 代码与审查原则
1. **先复现再修复**：修复 Bug 前先编写会失败的复现 `#[test]`，修复根因后确保通过，不放宽旧断言。
2. **原生资源单线程拥有**：涉及 `wasapi` / COM / `ort::Session` 的句柄必须在所属线程创建、执行并释放，并在 `Drop` / 退出时 `join()`。
3. **可读错误信息**：禁止把裸系统错误码（如 `WinError 2` / `E_NOTIMPL`）直接抛给用户，需说明原因与下一步操作建议。
4. **真实依赖契约测试**：包装第三方 crate（`symphonia`、`rubato`、`reqwest`、`ort`、`midly`）时，需覆盖真实调用路径。
5. **许可证合规**：Rust 依赖需通过 `deny.toml` 检查；新增模型权重须在 `THIRD_PARTY_NOTICES.md` 中明确标注来源与商用限制。

---

Contributions are welcome. Please keep Linux and Windows CI green (`cargo fmt --check`, `cargo clippy -- -D warnings`, `cargo test`, `cargo deny check licenses`), preserve existing test assertions, document third-party model licenses in `THIRD_PARTY_NOTICES.md`, and label environment-specific verification accurately.
