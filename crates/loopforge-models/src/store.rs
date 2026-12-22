use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use directories::ProjectDirs;
use reqwest::StatusCode;
use reqwest::blocking::Client;
use reqwest::header::{CONTENT_LENGTH, RANGE};
use serde::{Deserialize, Serialize};

use crate::error::ModelError;
use crate::hash::{sha256_bytes, sha256_file};
use crate::registry::{HashPolicy, ModelId, model_spec};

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
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DownloadProgress {
    pub downloaded_bytes: u64,
    pub total_bytes: Option<u64>,
}

/// Fixed-root model store validating all artifacts strictly by SHA-256 digest.
#[derive(Debug, Clone)]
pub struct ModelStore {
    root: PathBuf,
    offline_mode: bool,
    hash_overrides: HashMap<ModelId, String>,
}

impl ModelStore {
    /// Resolve the fixed per-user local model directory (`%LOCALAPPDATA%\Loopforge\models`
    /// on Windows, `$XDG_DATA_HOME/loopforge/models` on Linux).
    pub fn default_store() -> Result<Self, ModelError> {
        let proj = ProjectDirs::from("", "", "Loopforge").ok_or(ModelError::NoDataDirectory)?;
        Self::with_root(proj.data_local_dir().join("models"))
    }

    /// Create a store rooted at an explicit directory (useful for isolated tests).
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

    /// Extract embedded model bytes into the fixed store if absent or corrupted,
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

    /// Download a model using real `reqwest` HTTP `HEAD` + `Range` resume onto `.part`,
    /// verify SHA-256, and atomically rename into place.
    ///
    /// Preserves `.part` on interrupted transfers so the next attempt resumes from where it stopped.
    pub fn download_with_resume<F>(
        &self,
        id: ModelId,
        url: &str,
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

        let part_path = self.part_path(id);
        let final_path = self.model_path(id);
        let existing_len = fs::metadata(&part_path).map(|m| m.len()).unwrap_or(0);
        let has_partial = |p: &Path| fs::metadata(p).map(|m| m.len() > 0).unwrap_or(false);

        // Emit immediate feedback before any HEAD/GET network probe so the UI reacts instantly.
        on_progress(DownloadProgress {
            downloaded_bytes: existing_len,
            total_bytes: spec.expected_bytes,
        });

        let head_client = Client::builder()
            .connect_timeout(Duration::from_secs(15))
            .timeout(Duration::from_secs(15))
            .build()
            .map_err(|err| ModelError::DownloadFailed {
                model: spec.id.as_str().to_string(),
                url: url.to_string(),
                detail: err.to_string(),
                has_partial: has_partial(&part_path),
            })?;

        let client = Client::builder()
            .connect_timeout(Duration::from_secs(20))
            .timeout(Duration::from_secs(1800))
            .build()
            .map_err(|err| ModelError::DownloadFailed {
                model: spec.id.as_str().to_string(),
                url: url.to_string(),
                detail: err.to_string(),
                has_partial: has_partial(&part_path),
            })?;

        // Probe Content-Length via HEAD when available; track it separately from registry estimate.
        let mut head_content_length: Option<u64> = None;
        if let Ok(head_resp) = head_client.head(url).send()
            && head_resp.status().is_success()
            && let Some(cl) = head_resp
                .headers()
                .get(CONTENT_LENGTH)
                .and_then(|v| v.to_str().ok())
                .and_then(|s| s.parse::<u64>().ok())
        {
            head_content_length = Some(cl);
        }
        let mut total_bytes = head_content_length.or(spec.expected_bytes);

        let mut existing_len = existing_len;
        if existing_len > 0 {
            if total_bytes == Some(existing_len) {
                on_progress(DownloadProgress {
                    downloaded_bytes: existing_len,
                    total_bytes: Some(existing_len),
                });
                return self.finalize_part_file(id, &part_path, &final_path, &expected);
            }
            if head_content_length.is_none()
                && let Ok(actual) = sha256_file(&part_path)
                && actual == expected
            {
                // Avoid a redundant Range GET when HEAD omitted Content-Length and `.part` is
                // already the complete verified artifact. Mismatch is non-destructive so resume
                // continues seamlessly for genuinely partial files.
                fs::rename(&part_path, &final_path).map_err(|err| ModelError::Io {
                    path: final_path.display().to_string(),
                    detail: err.to_string(),
                })?;
                on_progress(DownloadProgress {
                    downloaded_bytes: existing_len,
                    total_bytes: Some(existing_len),
                });
                return Ok(final_path);
            }
        }

        let mut req = client.get(url);
        if existing_len > 0 {
            req = req.header(RANGE, format!("bytes={existing_len}-"));
        }

        let mut resp = req.send().map_err(|err| ModelError::DownloadFailed {
            model: spec.id.as_str().to_string(),
            url: url.to_string(),
            detail: err.to_string(),
            has_partial: has_partial(&part_path),
        })?;

        let mut file: File;
        let status = resp.status();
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
            return self.finalize_part_file(id, &part_path, &final_path, &expected);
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
            return Err(ModelError::DownloadFailed {
                model: spec.id.as_str().to_string(),
                url: url.to_string(),
                detail: format!("server returned HTTP {status}"),
                has_partial: has_partial(&part_path),
            });
        }

        let mut downloaded = existing_len;
        on_progress(DownloadProgress {
            downloaded_bytes: downloaded,
            total_bytes,
        });

        let mut buf = vec![0_u8; 64 * 1024];
        loop {
            match resp.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    file.write_all(&buf[..n]).map_err(|err| ModelError::Io {
                        path: part_path.display().to_string(),
                        detail: err.to_string(),
                    })?;
                    downloaded += n as u64;
                    on_progress(DownloadProgress {
                        downloaded_bytes: downloaded,
                        total_bytes,
                    });
                }
                Err(err) => {
                    let _ = file.flush();
                    return Err(ModelError::DownloadFailed {
                        model: spec.id.as_str().to_string(),
                        url: url.to_string(),
                        detail: format!("transfer interrupted at {downloaded} bytes: {err}"),
                        has_partial: downloaded > 0 || has_partial(&part_path),
                    });
                }
            }
        }
        file.flush().map_err(|err| ModelError::Io {
            path: part_path.display().to_string(),
            detail: err.to_string(),
        })?;
        drop(file);

        self.finalize_part_file(id, &part_path, &final_path, &expected)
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
