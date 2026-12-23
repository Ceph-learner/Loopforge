use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use directories::ProjectDirs;
use reqwest::StatusCode;
use reqwest::blocking::Client;
use reqwest::header::{CONTENT_LENGTH, RANGE};
use reqwest::redirect::Policy as RedirectPolicy;
use serde::{Deserialize, Serialize};

use crate::error::ModelError;
use crate::hash::{sha256_bytes, sha256_file};
use crate::registry::{
    DownloadCandidate, HashPolicy, ModelId, all_model_specs, model_spec, url_host_label,
};

/// Current on-disk verification status for a model slot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ModelStatus {
    Ready { path: PathBuf, sha256: String },
    PartialDownload { downloaded_bytes: u64 },
    Corrupted { expected: String, actual: String },
    NotInstalled,
    UnconfiguredSlot,
}

/// Progress snapshot emitted during download or verification.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DownloadProgress {
    pub downloaded_bytes: u64,
    pub total_bytes: Option<u64>,
    pub bytes_per_sec: Option<u64>,
    pub active_host: Option<String>,
}

/// Thread-safe cooperative cancellation and mirror-switch signal for one active download.
#[derive(Debug, Default)]
pub struct DownloadControl {
    paused: AtomicBool,
    switch_source: AtomicBool,
}

impl DownloadControl {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn request_pause(&self) {
        self.paused.store(true, Ordering::SeqCst);
    }

    pub fn is_paused(&self) -> bool {
        self.paused.load(Ordering::SeqCst)
    }

    pub fn request_switch_source(&self) {
        self.switch_source.store(true, Ordering::SeqCst);
    }

    pub fn take_switch_source(&self) -> bool {
        self.switch_source.swap(false, Ordering::SeqCst)
    }
}

/// Automatic slow-mirror failover thresholds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SlowSourcePolicy {
    pub grace_period: Duration,
    pub window: Duration,
    pub min_bytes_per_sec: u64,
}

impl Default for SlowSourcePolicy {
    fn default() -> Self {
        Self {
            grace_period: Duration::from_secs(10),
            window: Duration::from_secs(8),
            min_bytes_per_sec: 128 * 1024,
        }
    }
}

/// Summary of best-effort migration from legacy `%LOCALAPPDATA%` storage into co-located storage.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LegacyMigrationReport {
    pub moved_models: usize,
    pub removed_duplicates: usize,
    pub moved_prefs: bool,
}

/// Returns true when `dir` looks like a Cargo build output directory (`target/debug`,
/// `target/<triple>/release/deps`, etc.) so developer test runs do not pollute `target/`.
pub fn is_cargo_target_dir(dir: &Path) -> bool {
    let mut saw_target = false;
    for comp in dir.components() {
        let Component::Normal(os) = comp else {
            continue;
        };
        let Some(name) = os.to_str() else {
            continue;
        };
        if !saw_target {
            if name.eq_ignore_ascii_case("target") {
                saw_target = true;
            }
        } else if matches!(
            name.to_ascii_lowercase().as_str(),
            "debug" | "release" | "deps" | "examples"
        ) {
            return true;
        }
    }
    false
}

fn dir_is_writable(dir: &Path) -> bool {
    let created_dir = !dir.exists();
    if created_dir && fs::create_dir_all(dir).is_err() {
        return false;
    }
    let probe_path = dir.join(format!(".loopforge_write_probe_{}", std::process::id()));
    let ok = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe_path)
        .is_ok();
    let _ = fs::remove_file(&probe_path);
    if !ok && created_dir {
        let _ = fs::remove_dir(dir);
    }
    ok
}

/// Pure testable core for resolving Loopforge's default application data root.
///
/// Priority:
/// 1. Explicit `LOOPFORGE_DATA_DIR` override (when non-empty).
/// 2. Co-located `<exe_dir>/data` when `<exe_dir>` is not a Cargo `target/` dir and is writable.
/// 3. Per-user fallback (`ProjectDirs::data_local_dir()`).
pub fn resolve_default_data_dir_from(
    env_override: Option<&Path>,
    exe_path: Option<&Path>,
    fallback_local_dir: Option<&Path>,
) -> Result<PathBuf, ModelError> {
    if let Some(ov) = env_override
        && !ov.as_os_str().is_empty()
    {
        return Ok(ov.to_path_buf());
    }
    if let Some(exe) = exe_path
        && let Some(exe_dir) = exe.parent()
        && !exe_dir.as_os_str().is_empty()
        && !is_cargo_target_dir(exe_dir)
    {
        let sibling_data = exe_dir.join("data");
        if dir_is_writable(&sibling_data) {
            return Ok(sibling_data);
        }
    }
    if let Some(fb) = fallback_local_dir {
        return Ok(fb.to_path_buf());
    }
    Err(ModelError::NoDataDirectory)
}

/// Resolve Loopforge's default application data directory anchored to the executable location
/// (never `std::env::current_dir()`), falling back to the OS per-user directory if read-only.
pub fn resolve_default_data_dir() -> Result<PathBuf, ModelError> {
    let env_override = std::env::var_os("LOOPFORGE_DATA_DIR")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from);
    let exe_path = std::env::current_exe().ok();
    let fallback = ProjectDirs::from("", "", "Loopforge").map(|p| p.data_local_dir().to_path_buf());
    resolve_default_data_dir_from(
        env_override.as_deref(),
        exe_path.as_deref(),
        fallback.as_deref(),
    )
}

/// Pure testable core for resolving default export / save dialog directories.
///
/// Priority:
/// 1. Sibling directory of the currently loaded local audio file.
/// 2. Co-located `<exe_dir>/output` when `<exe_dir>` is writable and not a Cargo `target/` dir.
/// 3. `<app_data_dir>/output`.
pub fn resolve_default_export_dir_from(
    source_audio_path: Option<&Path>,
    exe_path: Option<&Path>,
    app_data_dir: &Path,
) -> PathBuf {
    if let Some(src) = source_audio_path
        && let Some(parent) = src.parent()
        && !parent.as_os_str().is_empty()
        && parent.is_dir()
    {
        return parent.to_path_buf();
    }
    if let Some(exe) = exe_path
        && let Some(exe_dir) = exe.parent()
        && !exe_dir.as_os_str().is_empty()
        && !is_cargo_target_dir(exe_dir)
        && dir_is_writable(exe_dir)
    {
        return exe_dir.join("output");
    }
    app_data_dir.join("output")
}

/// Resolve the default export directory for WAV/MIDI save dialogs.
pub fn resolve_default_export_dir(
    source_audio_path: Option<&Path>,
    app_data_dir: &Path,
) -> PathBuf {
    let exe_path = std::env::current_exe().ok();
    resolve_default_export_dir_from(source_audio_path, exe_path.as_deref(), app_data_dir)
}

fn paths_refer_to_same_location(a: &Path, b: &Path) -> bool {
    if a == b {
        return true;
    }
    match (fs::canonicalize(a), fs::canonicalize(b)) {
        (Ok(ca), Ok(cb)) => ca == cb,
        _ => false,
    }
}

fn move_file_verified(
    src: &Path,
    dst: &Path,
    expected_sha256: Option<&str>,
) -> std::io::Result<()> {
    if fs::rename(src, dst).is_ok() {
        return Ok(());
    }
    let src_len = fs::metadata(src)?.len();
    let tmp = dst.with_extension(format!(
        "{}migrating",
        dst.extension()
            .and_then(|e| e.to_str())
            .map(|e| format!("{e}."))
            .unwrap_or_default()
    ));
    if let Err(err) = fs::copy(src, &tmp) {
        let _ = fs::remove_file(&tmp);
        return Err(err);
    }
    let copied_len = fs::metadata(&tmp)?.len();
    if copied_len != src_len {
        let _ = fs::remove_file(&tmp);
        return Err(std::io::Error::new(
            std::io::ErrorKind::UnexpectedEof,
            "copied file length mismatch during migration",
        ));
    }
    if let Some(expected) = expected_sha256 {
        let actual = sha256_file(&tmp).map_err(|e| std::io::Error::other(e.to_string()))?;
        if actual != expected {
            let _ = fs::remove_file(&tmp);
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "SHA-256 mismatch during migration",
            ));
        }
    }
    if let Err(err) = fs::rename(&tmp, dst) {
        let _ = fs::remove_file(&tmp);
        return Err(err);
    }
    let _ = fs::remove_file(src);
    Ok(())
}

/// Migrate known Loopforge model files (`.onnx` / `.part`) and `preferences.json` from
/// `legacy_data_dir` into `target_data_dir`. Never touches unrelated files.
pub fn migrate_legacy_data_between(
    legacy_data_dir: &Path,
    target_data_dir: &Path,
) -> LegacyMigrationReport {
    let mut report = LegacyMigrationReport::default();
    if !legacy_data_dir.is_dir() || paths_refer_to_same_location(legacy_data_dir, target_data_dir) {
        return report;
    }

    let legacy_prefs = legacy_data_dir.join("preferences.json");
    let target_prefs = target_data_dir.join("preferences.json");
    if legacy_prefs.is_file() && !target_prefs.exists() {
        if let Err(err) = fs::create_dir_all(target_data_dir) {
            tracing::warn!("Could not create target data dir for prefs migration: {err}");
        } else if let Err(err) = move_file_verified(&legacy_prefs, &target_prefs, None) {
            tracing::warn!("Could not migrate legacy preferences.json: {err}");
        } else {
            report.moved_prefs = true;
        }
    }

    let legacy_models = legacy_data_dir.join("models");
    if !legacy_models.is_dir() {
        return report;
    }
    let target_models = target_data_dir.join("models");
    if let Err(err) = fs::create_dir_all(&target_models) {
        tracing::warn!("Could not create target models dir for migration: {err}");
        return report;
    }

    for spec in all_model_specs() {
        let expected_sha = match spec.hash_policy {
            HashPolicy::VerifiedSha256(hex) => Some(hex),
            HashPolicy::PendingVerification => None,
        };
        let legacy_onnx = legacy_models.join(spec.filename);
        let target_onnx = target_models.join(spec.filename);
        let part_name = format!("{}.part", spec.filename);
        let legacy_part = legacy_models.join(&part_name);
        let target_part = target_models.join(&part_name);

        let target_onnx_ready = target_onnx.is_file()
            && match expected_sha {
                Some(exp) => sha256_file(&target_onnx).is_ok_and(|act| act == exp),
                None => false,
            };

        if target_onnx_ready {
            if legacy_onnx.is_file() && fs::remove_file(&legacy_onnx).is_ok() {
                report.removed_duplicates += 1;
            }
            if legacy_part.is_file() && fs::remove_file(&legacy_part).is_ok() {
                report.removed_duplicates += 1;
            }
            continue;
        }

        if legacy_onnx.is_file() && !target_onnx.exists() {
            match move_file_verified(&legacy_onnx, &target_onnx, expected_sha) {
                Ok(()) => report.moved_models += 1,
                Err(err) => {
                    tracing::warn!("Could not migrate legacy model {}: {err}", spec.filename);
                }
            }
        }

        if legacy_part.is_file() && !target_onnx.exists() && !target_part.exists() {
            match move_file_verified(&legacy_part, &target_part, None) {
                Ok(()) => report.moved_models += 1,
                Err(err) => {
                    tracing::warn!("Could not migrate legacy partial {}: {err}", part_name);
                }
            }
        }
    }

    report
}

/// Best-effort startup migration moving legacy `%LOCALAPPDATA%\Loopforge\data` model files
/// into `target_data_dir` when running in co-located portable mode.
pub fn migrate_legacy_appdata_data(target_data_dir: &Path) -> LegacyMigrationReport {
    let Some(proj) = ProjectDirs::from("", "", "Loopforge") else {
        return LegacyMigrationReport::default();
    };
    migrate_legacy_data_between(proj.data_local_dir(), target_data_dir)
}

/// Model store validating all artifacts strictly by SHA-256 digest.
#[derive(Debug, Clone)]
pub struct ModelStore {
    root: PathBuf,
    offline_mode: bool,
    hash_overrides: HashMap<ModelId, String>,
}

impl ModelStore {
    /// Resolve the default model directory (co-located `<exe_dir>/data/models` when writable,
    /// falling back to the OS per-user directory if read-only or running from Cargo `target/`).
    pub fn default_store() -> Result<Self, ModelError> {
        Self::with_root(resolve_default_data_dir()?.join("models"))
    }

    /// Create a store rooted at an explicit directory (useful for isolated tests or custom folder).
    pub fn with_root(root: PathBuf) -> Result<Self, ModelError> {
        fs::create_dir_all(&root).map_err(|err| ModelError::Io {
            path: root.display().to_string(),
            detail: err.to_string(),
        })?;
        Ok(Self {
            root,
            offline_mode: false,
            hash_overrides: HashMap::new(),
        })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn offline_mode(&self) -> bool {
        self.offline_mode
    }

    pub fn set_offline_mode(&mut self, offline: bool) {
        self.offline_mode = offline;
    }

    /// Register a pinned SHA-256 digest override for a model slot (e.g. from a verified manifest).
    pub fn set_hash_override(&mut self, id: ModelId, sha256_hex: impl Into<String>) {
        self.hash_overrides
            .insert(id, sha256_hex.into().to_ascii_lowercase());
    }

    pub fn expected_sha256(&self, id: ModelId) -> Option<String> {
        if let Some(ov) = self.hash_overrides.get(&id) {
            return Some(ov.clone());
        }
        match model_spec(id).hash_policy {
            HashPolicy::VerifiedSha256(hex) => Some(hex.to_string()),
            HashPolicy::PendingVerification => None,
        }
    }

    pub fn model_path(&self, id: ModelId) -> PathBuf {
        self.root.join(model_spec(id).filename)
    }

    pub fn part_path(&self, id: ModelId) -> PathBuf {
        let filename = model_spec(id).filename;
        self.root.join(format!("{filename}.part"))
    }

    /// Inspect the on-disk state and verify SHA-256 integrity if the final file exists.
    pub fn status(&self, id: ModelId) -> ModelStatus {
        let Some(expected) = self.expected_sha256(id) else {
            return ModelStatus::UnconfiguredSlot;
        };
        let final_path = self.model_path(id);
        if final_path.is_file() {
            return match sha256_file(&final_path) {
                Ok(actual) if actual == expected => ModelStatus::Ready {
                    path: final_path,
                    sha256: actual,
                },
                Ok(actual) => ModelStatus::Corrupted { expected, actual },
                Err(_) => ModelStatus::NotInstalled,
            };
        }
        let part = self.part_path(id);
        if let Ok(meta) = fs::metadata(&part)
            && meta.is_file()
            && meta.len() > 0
        {
            return ModelStatus::PartialDownload {
                downloaded_bytes: meta.len(),
            };
        }
        ModelStatus::NotInstalled
    }

    /// Extract embedded model bytes into the store if absent or corrupted,
    /// verifying SHA-256 before atomic rename.
    pub fn ensure_bundled_bytes(&self, id: ModelId, bytes: &[u8]) -> Result<PathBuf, ModelError> {
        let spec = model_spec(id);
        let expected = self
            .expected_sha256(id)
            .ok_or_else(|| ModelError::HashNotPinned {
                model: spec.id.as_str().to_string(),
            })?;
        let final_path = self.model_path(id);
        if final_path.is_file()
            && let Ok(actual) = sha256_file(&final_path)
            && actual == expected
        {
            return Ok(final_path);
        }

        let actual = sha256_bytes(bytes);
        if actual != expected {
            return Err(ModelError::ChecksumMismatch {
                model: spec.id.as_str().to_string(),
                path: "<embedded>".to_string(),
                expected,
                actual,
            });
        }

        let part_path = self.part_path(id);
        fs::write(&part_path, bytes).map_err(|err| ModelError::Io {
            path: part_path.display().to_string(),
            detail: err.to_string(),
        })?;
        let part_actual = sha256_file(&part_path)?;
        if part_actual != expected {
            let _ = fs::remove_file(&part_path);
            return Err(ModelError::ChecksumMismatch {
                model: spec.id.as_str().to_string(),
                path: part_path.display().to_string(),
                expected,
                actual: part_actual,
            });
        }
        fs::rename(&part_path, &final_path).map_err(|err| ModelError::Io {
            path: final_path.display().to_string(),
            detail: err.to_string(),
        })?;
        Ok(final_path)
    }

    /// Verify a user-supplied local file by SHA-256 and atomically install it into the store.
    /// Works 100% offline regardless of source channel.
    pub fn import_local_file(&self, id: ModelId, src: &Path) -> Result<PathBuf, ModelError> {
        let spec = model_spec(id);
        let expected = self
            .expected_sha256(id)
            .ok_or_else(|| ModelError::HashNotPinned {
                model: spec.id.as_str().to_string(),
            })?;
        if !src.is_file() {
            return Err(ModelError::NotFound {
                model: spec.id.as_str().to_string(),
                path: src.display().to_string(),
            });
        }

        let src_hash = sha256_file(src)?;
        if src_hash != expected {
            return Err(ModelError::ChecksumMismatch {
                model: spec.id.as_str().to_string(),
                path: src.display().to_string(),
                expected,
                actual: src_hash,
            });
        }

        let part_path = self.part_path(id);
        let final_path = self.model_path(id);
        fs::copy(src, &part_path).map_err(|err| ModelError::Io {
            path: part_path.display().to_string(),
            detail: err.to_string(),
        })?;

        let copied_hash = sha256_file(&part_path)?;
        if copied_hash != expected {
            let _ = fs::remove_file(&part_path);
            return Err(ModelError::ChecksumMismatch {
                model: spec.id.as_str().to_string(),
                path: part_path.display().to_string(),
                expected,
                actual: copied_hash,
            });
        }

        fs::rename(&part_path, &final_path).map_err(|err| ModelError::Io {
            path: final_path.display().to_string(),
            detail: err.to_string(),
        })?;
        Ok(final_path)
    }

    /// Download a model from a single URL using real `reqwest` HTTP `HEAD` + `Range` resume.
    /// Thin wrapper around `download_with_candidates`.
    pub fn download_with_resume<F>(
        &self,
        id: ModelId,
        url: &str,
        on_progress: F,
    ) -> Result<PathBuf, ModelError>
    where
        F: FnMut(DownloadProgress),
    {
        let candidates = [DownloadCandidate {
            url: url.to_string(),
            bypass_proxy: false,
            reject_hf_origin_redirect: false,
        }];
        let control = DownloadControl::new();
        self.download_with_candidates(
            id,
            &candidates,
            &control,
            SlowSourcePolicy::default(),
            on_progress,
        )
    }

    /// Download a model with cooperative pause, manual source switching, automatic mirror
    /// failover, slow-mirror watchdog, HTTP `Range` resume, and strict SHA-256 verification.
    pub fn download_with_candidates<F>(
        &self,
        id: ModelId,
        candidates: &[DownloadCandidate],
        control: &DownloadControl,
        slow_policy: SlowSourcePolicy,
        mut on_progress: F,
    ) -> Result<PathBuf, ModelError>
    where
        F: FnMut(DownloadProgress),
    {
        let spec = model_spec(id);
        if self.offline_mode {
            return Err(ModelError::OfflineModeEnabled {
                model: spec.id.as_str().to_string(),
            });
        }
        let expected = self
            .expected_sha256(id)
            .ok_or_else(|| ModelError::HashNotPinned {
                model: spec.id.as_str().to_string(),
            })?;
        if candidates.is_empty() {
            return Err(ModelError::DownloadFailed {
                model: spec.id.as_str().to_string(),
                url: "<none>".to_string(),
                detail: "no download URLs configured".to_string(),
                has_partial: false,
            });
        }

        let part_path = self.part_path(id);
        let final_path = self.model_path(id);
        let has_partial = |p: &Path| fs::metadata(p).map(|m| m.len() > 0).unwrap_or(false);

        let mut idx = 0_usize;
        let mut consecutive_failures = 0_usize;
        let mut last_error: Option<ModelError> = None;

        while consecutive_failures < candidates.len() {
            let current_len = fs::metadata(&part_path).map(|m| m.len()).unwrap_or(0);
            if control.is_paused() {
                return Err(ModelError::DownloadPaused {
                    model: spec.id.as_str().to_string(),
                    downloaded_bytes: current_len,
                });
            }
            // Consume any pending switch request before starting this candidate.
            let _ = control.take_switch_source();

            let cand = &candidates[idx];
            let host = url_host_label(&cand.url);
            let url = cand.url.as_str();
            let has_other_candidate = candidates.len() > 1;
            let has_untested_candidate = consecutive_failures + 1 < candidates.len();

            on_progress(DownloadProgress {
                downloaded_bytes: current_len,
                total_bytes: spec.expected_bytes,
                bytes_per_sec: None,
                active_host: Some(host.clone()),
            });

            let (head_client, dl_client) = match build_download_clients(cand) {
                Ok(pair) => pair,
                Err(err) => {
                    last_error = Some(ModelError::DownloadFailed {
                        model: spec.id.as_str().to_string(),
                        url: url.to_string(),
                        detail: err.to_string(),
                        has_partial: has_partial(&part_path),
                    });
                    consecutive_failures += 1;
                    idx = (idx + 1) % candidates.len();
                    continue;
                }
            };

            // Probe Content-Length via HEAD when available; track it separately from estimate.
            let mut head_content_length: Option<u64> = None;
            match head_client.head(url).send() {
                Ok(head_resp) => {
                    if head_resp.status().is_success()
                        && let Some(cl) = head_resp
                            .headers()
                            .get(CONTENT_LENGTH)
                            .and_then(|v| v.to_str().ok())
                            .and_then(|s| s.parse::<u64>().ok())
                    {
                        head_content_length = Some(cl);
                    }
                }
                Err(err) if cand.reject_hf_origin_redirect && err.is_redirect() => {
                    tracing::info!("Mirror {host} redirected to origin; skipping to next source");
                    last_error = Some(ModelError::DownloadFailed {
                        model: spec.id.as_str().to_string(),
                        url: url.to_string(),
                        detail: err.to_string(),
                        has_partial: has_partial(&part_path),
                    });
                    consecutive_failures += 1;
                    idx = (idx + 1) % candidates.len();
                    continue;
                }
                Err(_) => {}
            }
            let mut total_bytes = head_content_length.or(spec.expected_bytes);

            if control.is_paused() {
                return Err(ModelError::DownloadPaused {
                    model: spec.id.as_str().to_string(),
                    downloaded_bytes: current_len,
                });
            }

            let mut existing_len = fs::metadata(&part_path).map(|m| m.len()).unwrap_or(0);
            if existing_len > 0 {
                if total_bytes == Some(existing_len) {
                    on_progress(DownloadProgress {
                        downloaded_bytes: existing_len,
                        total_bytes: Some(existing_len),
                        bytes_per_sec: None,
                        active_host: Some(host.clone()),
                    });
                    match self.finalize_part_file(id, &part_path, &final_path, &expected) {
                        Ok(p) => return Ok(p),
                        Err(err) => {
                            last_error = Some(err);
                            consecutive_failures += 1;
                            idx = (idx + 1) % candidates.len();
                            continue;
                        }
                    }
                }
                if head_content_length.is_none()
                    && let Ok(actual) = sha256_file(&part_path)
                    && actual == expected
                {
                    // Avoid a redundant Range GET when HEAD omitted Content-Length and `.part` is
                    // already the complete verified artifact.
                    fs::rename(&part_path, &final_path).map_err(|err| ModelError::Io {
                        path: final_path.display().to_string(),
                        detail: err.to_string(),
                    })?;
                    on_progress(DownloadProgress {
                        downloaded_bytes: existing_len,
                        total_bytes: Some(existing_len),
                        bytes_per_sec: None,
                        active_host: Some(host.clone()),
                    });
                    return Ok(final_path);
                }
            }

            let mut req = dl_client.get(url);
            if existing_len > 0 {
                req = req.header(RANGE, format!("bytes={existing_len}-"));
            }

            let mut resp = match req.send() {
                Ok(r) => r,
                Err(err) => {
                    if control.is_paused() {
                        return Err(ModelError::DownloadPaused {
                            model: spec.id.as_str().to_string(),
                            downloaded_bytes: existing_len,
                        });
                    }
                    tracing::info!("Download source {host} failed to connect: {err}");
                    last_error = Some(ModelError::DownloadFailed {
                        model: spec.id.as_str().to_string(),
                        url: url.to_string(),
                        detail: err.to_string(),
                        has_partial: has_partial(&part_path),
                    });
                    consecutive_failures += 1;
                    idx = (idx + 1) % candidates.len();
                    continue;
                }
            };

            let status = resp.status();
            let mut file: File;
            if status == StatusCode::PARTIAL_CONTENT && existing_len > 0 {
                file = OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(&part_path)
                    .map_err(|err| ModelError::Io {
                        path: part_path.display().to_string(),
                        detail: err.to_string(),
                    })?;
            } else if status == StatusCode::RANGE_NOT_SATISFIABLE && existing_len > 0 {
                match self.finalize_part_file(id, &part_path, &final_path, &expected) {
                    Ok(p) => return Ok(p),
                    Err(err) => {
                        last_error = Some(err);
                        consecutive_failures += 1;
                        idx = (idx + 1) % candidates.len();
                        continue;
                    }
                }
            } else if status.is_success() {
                existing_len = 0;
                if let Some(cl) = resp
                    .headers()
                    .get(CONTENT_LENGTH)
                    .and_then(|v| v.to_str().ok())
                    .and_then(|s| s.parse::<u64>().ok())
                {
                    total_bytes = Some(cl);
                }
                file = File::create(&part_path).map_err(|err| ModelError::Io {
                    path: part_path.display().to_string(),
                    detail: err.to_string(),
                })?;
            } else {
                tracing::info!("Download source {host} returned HTTP {status}");
                last_error = Some(ModelError::DownloadFailed {
                    model: spec.id.as_str().to_string(),
                    url: url.to_string(),
                    detail: format!("server returned HTTP {status}"),
                    has_partial: has_partial(&part_path),
                });
                consecutive_failures += 1;
                idx = (idx + 1) % candidates.len();
                continue;
            }

            let mut downloaded = existing_len;
            let attempt_started = Instant::now();
            let mut window_started = Instant::now();
            let mut window_bytes = 0_u64;
            let mut last_speed: Option<u64> = None;
            let mut last_emit = Instant::now();
            let mut manual_switch = false;
            let mut auto_slow_switch = false;
            let mut stream_failed: Option<ModelError> = None;

            on_progress(DownloadProgress {
                downloaded_bytes: downloaded,
                total_bytes,
                bytes_per_sec: None,
                active_host: Some(host.clone()),
            });

            let mut buf = vec![0_u8; 64 * 1024];
            loop {
                if control.is_paused() {
                    let _ = file.flush();
                    return Err(ModelError::DownloadPaused {
                        model: spec.id.as_str().to_string(),
                        downloaded_bytes: downloaded,
                    });
                }
                if control.take_switch_source() && has_other_candidate {
                    let _ = file.flush();
                    manual_switch = true;
                    break;
                }

                match resp.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => {
                        file.write_all(&buf[..n]).map_err(|err| ModelError::Io {
                            path: part_path.display().to_string(),
                            detail: err.to_string(),
                        })?;
                        downloaded += n as u64;
                        window_bytes += n as u64;

                        if control.is_paused() {
                            let _ = file.flush();
                            return Err(ModelError::DownloadPaused {
                                model: spec.id.as_str().to_string(),
                                downloaded_bytes: downloaded,
                            });
                        }
                        if control.take_switch_source() && has_other_candidate {
                            let _ = file.flush();
                            manual_switch = true;
                            break;
                        }

                        let window_elapsed = window_started.elapsed();
                        let mut slow_switch = false;
                        if window_elapsed >= Duration::from_millis(250) {
                            let bps = (window_bytes as f64 / window_elapsed.as_secs_f64()) as u64;
                            last_speed = Some(bps);
                            if has_untested_candidate
                                && attempt_started.elapsed() >= slow_policy.grace_period
                                && window_elapsed >= slow_policy.window
                                && bps < slow_policy.min_bytes_per_sec
                            {
                                tracing::info!(
                                    "Slow download source {host} ({bps} B/s); switching to next mirror"
                                );
                                slow_switch = true;
                            } else if window_elapsed >= slow_policy.window {
                                window_started = Instant::now();
                                window_bytes = 0;
                            }
                        }

                        if last_emit.elapsed() >= Duration::from_millis(120) || slow_switch {
                            last_emit = Instant::now();
                            on_progress(DownloadProgress {
                                downloaded_bytes: downloaded,
                                total_bytes,
                                bytes_per_sec: last_speed,
                                active_host: Some(host.clone()),
                            });
                        }

                        if slow_switch {
                            let _ = file.flush();
                            auto_slow_switch = true;
                            break;
                        }
                    }
                    Err(err) => {
                        let _ = file.flush();
                        if control.is_paused() {
                            return Err(ModelError::DownloadPaused {
                                model: spec.id.as_str().to_string(),
                                downloaded_bytes: downloaded,
                            });
                        }
                        stream_failed = Some(ModelError::DownloadFailed {
                            model: spec.id.as_str().to_string(),
                            url: url.to_string(),
                            detail: format!("transfer interrupted at {downloaded} bytes: {err}"),
                            has_partial: downloaded > 0 || has_partial(&part_path),
                        });
                        break;
                    }
                }
            }

            if manual_switch {
                drop(file);
                consecutive_failures = 0;
                idx = (idx + 1) % candidates.len();
                continue;
            }
            if auto_slow_switch {
                drop(file);
                consecutive_failures += 1;
                idx = (idx + 1) % candidates.len();
                continue;
            }
            if let Some(err) = stream_failed {
                drop(file);
                tracing::info!("Stream interrupted on {host}: {err}");
                last_error = Some(err);
                consecutive_failures += 1;
                idx = (idx + 1) % candidates.len();
                continue;
            }

            file.flush().map_err(|err| ModelError::Io {
                path: part_path.display().to_string(),
                detail: err.to_string(),
            })?;
            drop(file);

            on_progress(DownloadProgress {
                downloaded_bytes: downloaded,
                total_bytes,
                bytes_per_sec: last_speed,
                active_host: Some(host.clone()),
            });

            match self.finalize_part_file(id, &part_path, &final_path, &expected) {
                Ok(path) => return Ok(path),
                Err(err) => {
                    tracing::warn!("Checksum verification failed for download from {host}: {err}");
                    last_error = Some(err);
                    consecutive_failures += 1;
                    idx = (idx + 1) % candidates.len();
                }
            }
        }

        Err(last_error.unwrap_or_else(|| ModelError::DownloadFailed {
            model: spec.id.as_str().to_string(),
            url: candidates[0].url.clone(),
            detail: "all download sources failed".to_string(),
            has_partial: has_partial(&part_path),
        }))
    }

    fn finalize_part_file(
        &self,
        id: ModelId,
        part_path: &Path,
        final_path: &Path,
        expected: &str,
    ) -> Result<PathBuf, ModelError> {
        let actual = sha256_file(part_path)?;
        if actual != expected {
            let _ = fs::remove_file(part_path);
            return Err(ModelError::ChecksumMismatch {
                model: model_spec(id).id.as_str().to_string(),
                path: part_path.display().to_string(),
                expected: expected.to_string(),
                actual,
            });
        }
        fs::rename(part_path, final_path).map_err(|err| ModelError::Io {
            path: final_path.display().to_string(),
            detail: err.to_string(),
        })?;
        Ok(final_path.to_path_buf())
    }
}

fn build_download_clients(cand: &DownloadCandidate) -> Result<(Client, Client), reqwest::Error> {
    let connect_secs = if cand.bypass_proxy { 12 } else { 20 };

    let mut head_builder = Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(12));
    let mut dl_builder = Client::builder()
        .connect_timeout(Duration::from_secs(connect_secs))
        .timeout(Duration::from_secs(3600))
        .tcp_keepalive(Duration::from_secs(15));

    if cand.bypass_proxy {
        head_builder = head_builder.no_proxy();
        dl_builder = dl_builder.no_proxy();
    }
    if cand.reject_hf_origin_redirect {
        let policy = || {
            RedirectPolicy::custom(|attempt| {
                if attempt.previous().len() >= 10 {
                    return attempt.error("too many redirects");
                }
                if let Some(host) = attempt.url().host_str()
                    && (host.eq_ignore_ascii_case("huggingface.co")
                        || host.ends_with(".huggingface.co"))
                {
                    return attempt
                        .error("hf-mirror redirected back to huggingface.co outside CN route");
                }
                attempt.follow()
            })
        };
        head_builder = head_builder.redirect(policy());
        dl_builder = dl_builder.redirect(policy());
    }

    Ok((head_builder.build()?, dl_builder.build()?))
}
