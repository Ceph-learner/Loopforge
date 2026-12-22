use std::marker::PhantomData;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::thread::{self, ThreadId};

use ort::environment::Environment;
use ort::session::{Session, builder::GraphOptimizationLevel};
use serde::{Deserialize, Serialize};

use crate::error::InferenceError;

static ORT_STATE: OnceLock<(PathBuf, Environment)> = OnceLock::new();

/// Execution provider selection policy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ProviderPreference {
    /// DirectML -> CUDA (if built with `cuda`) -> CPU on Windows; CUDA -> CPU on Linux.
    #[default]
    Auto,
    /// Prefer DirectML on Windows, automatically falling back to CPU.
    DirectMlThenCpu,
    /// Prefer CUDA (if enabled at build time), automatically falling back to CPU.
    CudaThenCpu,
    /// Force CPU execution provider.
    CpuOnly,
}

/// Diagnostic summary reported by `--probe-runtime` and the UI.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RuntimeProbe {
    pub initialized: bool,
    pub runtime_library_path: Option<PathBuf>,
    pub searched_paths: Vec<PathBuf>,
    pub compiled_directml: bool,
    pub compiled_cuda: bool,
    pub guidance: Option<String>,
}

/// Platform-native dynamic library filename for ONNX Runtime.
pub fn runtime_library_filename() -> &'static str {
    #[cfg(target_os = "windows")]
    {
        "onnxruntime.dll"
    }
    #[cfg(target_os = "macos")]
    {
        "libonnxruntime.dylib"
    }
    #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
    {
        "libonnxruntime.so"
    }
}

/// Build the ordered list of candidate paths inspected when discovering ONNX Runtime.
/// When `explicit_override` is supplied, only that path is checked so invalid overrides fail
/// loudly instead of silently falling back to an unrelated environment library.
pub fn candidate_runtime_paths(
    explicit_override: Option<&Path>,
    models_dir: Option<&Path>,
) -> Vec<PathBuf> {
    if let Some(p) = explicit_override {
        return vec![p.to_path_buf()];
    }

    let mut candidates = Vec::new();
    let lib_name = runtime_library_filename();

    for var in ["LOOPFORGE_ORT_DYLIB", "ORT_DYLIB_PATH"] {
        if let Ok(val) = std::env::var(var)
            && !val.trim().is_empty()
        {
            candidates.push(PathBuf::from(val));
        }
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        candidates.push(dir.join(lib_name));
    }
    if let Some(models) = models_dir {
        candidates.push(models.join("runtime").join(lib_name));
    }
    candidates
}

/// Return the first existing ONNX Runtime shared library path among candidates.
pub fn discover_runtime_library(
    explicit_override: Option<&Path>,
    models_dir: Option<&Path>,
) -> Result<PathBuf, InferenceError> {
    let candidates = candidate_runtime_paths(explicit_override, models_dir);
    for path in &candidates {
        if path.is_file() {
            return Ok(path.clone());
        }
    }
    Err(missing_runtime_error(&candidates))
}

fn missing_runtime_error(searched: &[PathBuf]) -> InferenceError {
    let expected_name = runtime_library_filename().to_string();
    let searched_paths = if searched.is_empty() {
        "<none>".to_string()
    } else {
        searched
            .iter()
            .map(|p| p.display().to_string())
            .collect::<Vec<_>>()
            .join(", ")
    };
    let guidance = if cfg!(target_os = "windows") {
        "Place onnxruntime.dll (DirectML-enabled or CPU build) beside Loopforge.exe or set the ORT_DYLIB_PATH environment variable to its full path.".to_string()
    } else {
        "Set ORT_DYLIB_PATH to libonnxruntime.so or place it beside the executable.".to_string()
    };
    InferenceError::RuntimeLibraryNotFound {
        expected_name,
        searched_paths,
        guidance,
    }
}

/// Probe runtime availability without failing startup or triggering initialization errors.
pub fn probe_runtime(explicit_override: Option<&Path>, models_dir: Option<&Path>) -> RuntimeProbe {
    let searched_paths = candidate_runtime_paths(explicit_override, models_dir);
    let found = ORT_STATE
        .get()
        .map(|(p, _)| p.clone())
        .or_else(|| searched_paths.iter().find(|p| p.is_file()).cloned());
    let guidance = if found.is_none() {
        Some(match missing_runtime_error(&searched_paths) {
            InferenceError::RuntimeLibraryNotFound { guidance, .. } => guidance,
            other => other.to_string(),
        })
    } else {
        None
    };

    RuntimeProbe {
        initialized: ORT_STATE.get().is_some(),
        runtime_library_path: found,
        searched_paths,
        compiled_directml: cfg!(windows),
        compiled_cuda: cfg!(feature = "cuda"),
        guidance,
    }
}

/// Dynamically initialize ONNX Runtime once per process from a discovered or explicit path.
///
/// Lifetime note: `ORT_STATE` stores the single process-wide ONNX Runtime `Environment`
/// permitted by `ort` alongside the resolved library path. Repeated calls are idempotent.
pub fn ensure_ort_initialized(
    explicit_override: Option<&Path>,
    models_dir: Option<&Path>,
) -> Result<PathBuf, InferenceError> {
    if let Some((existing, _)) = ORT_STATE.get() {
        return Ok(existing.clone());
    }
    let path = discover_runtime_library(explicit_override, models_dir)?;
    let env = ort::init_from(&path)
        .map_err(|err| InferenceError::RuntimeInitFailed {
            path: path.display().to_string(),
            detail: err.to_string(),
        })?
        .with_name("loopforge")
        .build()
        .map_err(|err| InferenceError::RuntimeInitFailed {
            path: path.display().to_string(),
            detail: err.to_string(),
        })?;
    let _ = ORT_STATE.set((path.clone(), env));
    Ok(path)
}

fn current_env() -> Result<&'static Environment, InferenceError> {
    ORT_STATE
        .get()
        .map(|(_, env)| env)
        .ok_or_else(|| missing_runtime_error(&candidate_runtime_paths(None, None)))
}

/// Single-owner wrapper around an `ort::session::Session`.
///
/// `ort::session::Session` declares `Send + Sync` upstream, even though concurrent execution on a
/// single session is unsafe in ONNX Runtime. This wrapper removes both auto-traits at compile time
/// via `PhantomData<*const ()>` and additionally verifies the owning `ThreadId` at runtime.
pub struct ManagedSession {
    session: Session,
    model_path: PathBuf,
    provider_preference: ProviderPreference,
    intra_threads: usize,
    using_cpu_fallback: bool,
    owner_thread: ThreadId,
    _not_send_sync: PhantomData<*const ()>,
}

impl ManagedSession {
    /// Load an ONNX model from disk with execution provider fallback to CPU.
    pub fn load(
        model_path: &Path,
        preference: ProviderPreference,
        intra_threads: usize,
    ) -> Result<Self, InferenceError> {
        if !model_path.is_file() {
            return Err(InferenceError::ModelLoadFailed {
                path: model_path.display().to_string(),
                detail: "model file does not exist".to_string(),
            });
        }
        let env = current_env()?;
        let threads = intra_threads.max(1);

        let mut builder = Session::builder(env)
            .map_err(|err| InferenceError::ModelLoadFailed {
                path: model_path.display().to_string(),
                detail: err.to_string(),
            })?
            .with_optimization_level(GraphOptimizationLevel::Level3)
            .map_err(|err| InferenceError::ModelLoadFailed {
                path: model_path.display().to_string(),
                detail: err.to_string(),
            })?
            .with_intra_threads(threads)
            .map_err(|err| InferenceError::ModelLoadFailed {
                path: model_path.display().to_string(),
                detail: err.to_string(),
            })?;

        let providers = build_ep_list(preference);
        if !providers.is_empty() {
            // `ort` automatically falls back to CPU if optional GPU EPs fail to register.
            builder = match builder.with_execution_providers(providers) {
                Ok(updated) => updated,
                Err(err) => {
                    tracing::warn!(
                        "Preferred GPU execution provider unavailable ({err}); falling back to CPU execution"
                    );
                    err.recover()
                }
            };
        }

        let session = builder.commit_from_file(model_path).map_err(|err| {
            InferenceError::ModelLoadFailed {
                path: model_path.display().to_string(),
                detail: err.to_string(),
            }
        })?;

        Ok(Self {
            session,
            model_path: model_path.to_path_buf(),
            provider_preference: preference,
            intra_threads: threads,
            using_cpu_fallback: preference == ProviderPreference::CpuOnly,
            owner_thread: thread::current().id(),
            _not_send_sync: PhantomData,
        })
    }

    pub fn provider_preference(&self) -> ProviderPreference {
        self.provider_preference
    }

    pub fn is_using_cpu_fallback(&self) -> bool {
        self.using_cpu_fallback
    }

    pub fn owner_thread(&self) -> ThreadId {
        self.owner_thread
    }

    /// Reload the underlying ONNX session strictly on CPU when a GPU execution provider fails
    /// at runtime (e.g. DirectML failing on a dynamic `Reshape` node).
    /// Returns `Ok(true)` if the session was switched to CPU, or `Ok(false)` if already on CPU.
    pub fn fallback_to_cpu(&mut self) -> Result<bool, InferenceError> {
        assert_eq!(
            thread::current().id(),
            self.owner_thread,
            "ManagedSession must only be accessed from the thread that created it"
        );
        if self.using_cpu_fallback {
            return Ok(false);
        }
        let reloaded = Self::load(
            &self.model_path,
            ProviderPreference::CpuOnly,
            self.intra_threads,
        )?;
        self.session = reloaded.session;
        self.using_cpu_fallback = true;
        tracing::warn!(
            "Reloaded ONNX session '{}' on CPU execution provider after GPU execution failure",
            self.model_path.display()
        );
        Ok(true)
    }

    pub fn session_mut(&mut self) -> &mut Session {
        assert_eq!(
            thread::current().id(),
            self.owner_thread,
            "ManagedSession must only be accessed from the thread that created it"
        );
        &mut self.session
    }
}

fn build_ep_list(preference: ProviderPreference) -> Vec<ort::ep::ExecutionProviderDispatch> {
    #[cfg(any(windows, feature = "cuda"))]
    let mut eps = Vec::new();
    #[cfg(not(any(windows, feature = "cuda")))]
    let eps = Vec::new();

    match preference {
        ProviderPreference::CpuOnly => {}
        ProviderPreference::DirectMlThenCpu => {
            #[cfg(windows)]
            {
                eps.push(ort::ep::DirectML::default().build());
            }
        }
        ProviderPreference::CudaThenCpu => {
            #[cfg(feature = "cuda")]
            {
                eps.push(ort::ep::CUDA::default().build());
            }
        }
        ProviderPreference::Auto => {
            #[cfg(windows)]
            {
                eps.push(ort::ep::DirectML::default().build());
            }
            #[cfg(feature = "cuda")]
            {
                eps.push(ort::ep::CUDA::default().build());
            }
        }
    }
    eps
}
