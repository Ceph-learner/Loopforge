# Engineering Review Checklist

Review every non-trivial change against these items before merging:

1. **Cross-thread / cross-process native handle ownership**:
   - Audio capture objects (`wasapi::AudioClient`, `AudioCaptureClient`, COM apartment init, event handles) are created, polled, stopped, and dropped strictly inside one dedicated thread.
   - `ort::session::Session` instances are never accessed concurrently from UI threads; keep ownership inside the single worker thread.
   - Every background thread has a deterministic shutdown path invoked on both `on_exit` and `Drop`.

2. **Global singletons and long-lived state**:
   - Avoid accumulating listeners, filters, textures, or style mutations per frame or per window open.
   - Document creation, lifetime, and cleanup of any `OnceLock` (currently only ONNX Runtime dylib initialization).

3. **Actionable dependency errors**:
   - Never surface raw OS error codes (`WinError 2`, `E_NOTIMPL`, bare `HRESULT`) as the sole user-facing message.
   - State what failed, why it likely failed, and the concrete next action (e.g., where to place `onnxruntime.dll`, unsupported WMA note, SHA-256 mismatch explanation).

4. **Real-crate contract tests**:
   - Wrappers around third-party crates (`symphonia`, `rubato`, `hound`, `reqwest`, `ort`, `midly`) must have tests exercising the real crate API and call path rather than relying solely on hand-written mocks.

5. **License hygiene**:
   - Keep `deny.toml` passing for all Rust code crates.
   - Record every model weight's source, license, and commercial-use status in `THIRD_PARTY_NOTICES.md`.
