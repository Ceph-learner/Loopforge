use std::path::Path;
use std::time::Instant;

use loopforge_audio::{AudioBuffer, resample_mono};
use loopforge_inference::{
    InferenceError, ManagedSession, ProviderPreference, format_tensor_shape,
};
use ndarray::{Array2, Array3};
use serde::{Deserialize, Serialize};

use crate::cqt::{DRONE_N_CORE, DRONE_SR, DroneCqtExtractor};
use crate::error::DspError;

const MIN_DRONE_FRAMES: usize = 8;

/// Pitch classes in chromatic order starting at C (`tonic-times-two-plus-minor-v1`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Tonic {
    C = 0,
    CSharp = 1,
    D = 2,
    DSharp = 3,
    E = 4,
    F = 5,
    FSharp = 6,
    G = 7,
    GSharp = 8,
    A = 9,
    ASharp = 10,
    B = 11,
}

impl Tonic {
    pub const ALL: [Tonic; 12] = [
        Tonic::C,
        Tonic::CSharp,
        Tonic::D,
        Tonic::DSharp,
        Tonic::E,
        Tonic::F,
        Tonic::FSharp,
        Tonic::G,
        Tonic::GSharp,
        Tonic::A,
        Tonic::ASharp,
        Tonic::B,
    ];

    pub fn from_index(index: usize) -> Option<Self> {
        Self::ALL.get(index).copied()
    }

    pub fn name(self) -> &'static str {
        match self {
            Tonic::C => "C",
            Tonic::CSharp => "C#",
            Tonic::D => "D",
            Tonic::DSharp => "D#",
            Tonic::E => "E",
            Tonic::F => "F",
            Tonic::FSharp => "F#",
            Tonic::G => "G",
            Tonic::GSharp => "G#",
            Tonic::A => "A",
            Tonic::ASharp => "A#",
            Tonic::B => "B",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Mode {
    Major,
    Minor,
}

impl Mode {
    pub fn name(self) -> &'static str {
        match self {
            Mode::Major => "Major",
            Mode::Minor => "Minor",
        }
    }
}

/// Musical key (`tonic-times-two-plus-minor-v1` schema: `class_id = tonic * 2 + is_minor`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct MusicalKey {
    pub tonic: Tonic,
    pub mode: Mode,
}

impl MusicalKey {
    pub fn to_drone_class_id(self) -> usize {
        self.tonic as usize * 2 + usize::from(self.mode == Mode::Minor)
    }

    pub fn from_drone_class_id(class_id: usize) -> Option<Self> {
        if class_id >= 24 {
            return None;
        }
        let tonic = Tonic::from_index(class_id / 2)?;
        let mode = if class_id % 2 == 1 {
            Mode::Minor
        } else {
            Mode::Major
        };
        Some(Self { tonic, mode })
    }

    /// Relative major/minor key (e.g. C Major <-> A Minor) useful for ear training.
    pub fn relative(self) -> Self {
        let shift = match self.mode {
            Mode::Major => 9, // -3 semitones mod 12
            Mode::Minor => 3, // +3 semitones mod 12
        };
        let next_tonic = Tonic::from_index((self.tonic as usize + shift) % 12).unwrap_or(Tonic::C);
        let next_mode = match self.mode {
            Mode::Major => Mode::Minor,
            Mode::Minor => Mode::Major,
        };
        Self {
            tonic: next_tonic,
            mode: next_mode,
        }
    }

    pub fn display_name(self) -> String {
        format!("{} {}", self.tonic.name(), self.mode.name())
    }

    pub fn camelot_code(self) -> &'static str {
        match (self.tonic, self.mode) {
            (Tonic::C, Mode::Major) => "8B",
            (Tonic::CSharp, Mode::Major) => "3B",
            (Tonic::D, Mode::Major) => "10B",
            (Tonic::DSharp, Mode::Major) => "5B",
            (Tonic::E, Mode::Major) => "12B",
            (Tonic::F, Mode::Major) => "7B",
            (Tonic::FSharp, Mode::Major) => "2B",
            (Tonic::G, Mode::Major) => "9B",
            (Tonic::GSharp, Mode::Major) => "4B",
            (Tonic::A, Mode::Major) => "11B",
            (Tonic::ASharp, Mode::Major) => "6B",
            (Tonic::B, Mode::Major) => "1B",
            (Tonic::C, Mode::Minor) => "5A",
            (Tonic::CSharp, Mode::Minor) => "12A",
            (Tonic::D, Mode::Minor) => "7A",
            (Tonic::DSharp, Mode::Minor) => "2A",
            (Tonic::E, Mode::Minor) => "9A",
            (Tonic::F, Mode::Minor) => "4A",
            (Tonic::FSharp, Mode::Minor) => "11A",
            (Tonic::G, Mode::Minor) => "6A",
            (Tonic::GSharp, Mode::Minor) => "1A",
            (Tonic::A, Mode::Minor) => "8A",
            (Tonic::ASharp, Mode::Minor) => "3A",
            (Tonic::B, Mode::Minor) => "10A",
        }
    }
}

/// Output produced by any `KeyDetector` backend.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KeyDetectionResult {
    pub primary: MusicalKey,
    pub confidence: f32,
    pub top_candidates: Vec<(MusicalKey, f32)>,
    pub model_id: String,
    pub elapsed_ms: f32,
}

/// Selectable key-detection backend identifier.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum KeyDetectorKind {
    #[default]
    DroneV2,
    SheetSage2Refined,
}

impl KeyDetectorKind {
    pub fn display_name(self) -> &'static str {
        match self {
            Self::DroneV2 => "drone-v2 (Built-in, MIT)",
            Self::SheetSage2Refined => "SheetSage2-Refined (Optional Upgrade, CC BY-NC 4.0)",
        }
    }
}

/// Pluggable key/tonic detection interface decoupling upper layers from `drone-v2`.
/// Implementations may hold single-thread-affine ONNX sessions and are intentionally not `Send`.
pub trait KeyDetector {
    fn id(&self) -> &'static str;
    fn display_name(&self) -> &'static str;
    fn detect(&mut self, audio: &AudioBuffer) -> Result<KeyDetectionResult, DspError>;
}

/// Default lightweight `drone-v2.onnx` key detector (single-owner session + reusable CQT extractor).
pub struct DroneV2KeyDetector {
    session: ManagedSession,
    cqt: DroneCqtExtractor,
}

impl DroneV2KeyDetector {
    pub fn load(
        model_path: &Path,
        preference: ProviderPreference,
        intra_threads: usize,
    ) -> Result<Self, DspError> {
        let session = ManagedSession::load(model_path, preference, intra_threads)?;
        Ok(Self {
            session,
            cqt: DroneCqtExtractor::new(),
        })
    }

    pub fn detect_from_cqt_core(
        &mut self,
        core_192: &Array2<f32>,
    ) -> Result<KeyDetectionResult, DspError> {
        let start = Instant::now();
        let rows = core_192.nrows();
        let cols = core_192.ncols();
        if rows != DRONE_N_CORE {
            return Err(DspError::InvalidInput(format!(
                "drone-v2 expects {DRONE_N_CORE} CQT bands, got {rows}"
            )));
        }
        let target_frames = cols.max(MIN_DRONE_FRAMES);
        let mut input = Array3::<f32>::zeros((1, DRONE_N_CORE, target_frames));
        for r in 0..DRONE_N_CORE {
            for c in 0..cols {
                input[[0, r, c]] = core_192[[r, c]];
            }
        }

        let probs = {
            let mut retried_cpu = false;
            loop {
                let run_res = (|| -> Result<[f32; 24], InferenceError> {
                    let tensor = ort::value::TensorRef::from_array_view(&input).map_err(|err| {
                        InferenceError::execution_failed("drone-v2 input tensor creation", err)
                    })?;
                    let outputs = self
                        .session
                        .session_mut()
                        .run(ort::inputs!["features" => tensor])
                        .map_err(|err| {
                            InferenceError::execution_failed("drone-v2 key detection", err)
                        })?;
                    let (shape, logits) =
                        outputs["logits"]
                            .try_extract_tensor::<f32>()
                            .map_err(|err| {
                                InferenceError::execution_failed("drone-v2 output extraction", err)
                            })?;
                    if shape.as_ref() != [1, 24] || logits.len() != 24 {
                        return Err(InferenceError::invalid_shape(
                            "drone-v2 key logits",
                            "1 × 24",
                            format_tensor_shape(shape.as_ref()),
                        ));
                    }
                    Ok(softmax_24(logits))
                })();
                match run_res {
                    Ok(p) => break p,
                    Err(err)
                        if !retried_cpu
                            && matches!(err, InferenceError::ExecutionFailed { .. })
                            && self.session.fallback_to_cpu().unwrap_or(false) =>
                    {
                        retried_cpu = true;
                    }
                    Err(err) => return Err(err.into()),
                }
            }
        };
        let mut ranked: Vec<(MusicalKey, f32)> = probs
            .iter()
            .enumerate()
            .filter_map(|(idx, &p)| MusicalKey::from_drone_class_id(idx).map(|k| (k, p)))
            .collect();
        ranked.sort_by(|a, b| b.1.total_cmp(&a.1));

        let (primary, confidence) = ranked.first().copied().ok_or_else(|| {
            DspError::ProcessingFailed("no valid key predictions returned".to_string())
        })?;
        ranked.truncate(3);

        Ok(KeyDetectionResult {
            primary,
            confidence,
            top_candidates: ranked,
            model_id: "drone-v2".to_string(),
            elapsed_ms: start.elapsed().as_secs_f32() * 1000.0,
        })
    }
}

impl KeyDetector for DroneV2KeyDetector {
    fn id(&self) -> &'static str {
        "drone-v2"
    }

    fn display_name(&self) -> &'static str {
        "drone-v2 (Built-in, MIT)"
    }

    fn detect(&mut self, audio: &AudioBuffer) -> Result<KeyDetectionResult, DspError> {
        if audio.is_empty() {
            return Err(DspError::EmptyAudio {
                task: "key detection".to_string(),
            });
        }
        let mono = audio.to_mono();
        let mono_22k = resample_mono(&mono, audio.sample_rate, DRONE_SR)?;
        if mono_22k.is_empty() {
            return Err(DspError::AudioTooShort {
                task: "key detection".to_string(),
                actual_ms: 0.0,
                min_ms: 1.0,
            });
        }
        let core = self.cqt.extract_core_192(&mono_22k);
        self.detect_from_cqt_core(&core)
    }
}

/// Placeholder descriptor proving the pluggable `KeyDetector` boundary for the optional
/// `SheetSage2-Refined` + `MERT-v2-FullSong` (~2.77 GB, CC BY-NC 4.0) upgrade path.
pub struct SheetSage2UpgradeDescriptor;

impl KeyDetector for SheetSage2UpgradeDescriptor {
    fn id(&self) -> &'static str {
        "sheetsage2-refined-key"
    }

    fn display_name(&self) -> &'static str {
        "SheetSage2-Refined Key (Optional Upgrade)"
    }

    fn detect(&mut self, _audio: &AudioBuffer) -> Result<KeyDetectionResult, DspError> {
        Err(DspError::ModelNotInstalled {
            model: "sheetsage2-refined-key".to_string(),
            guidance: "This optional ~2.77 GB J-Pop/anime-tuned key detector (CC BY-NC 4.0, non-commercial only) is not installed yet. Switch back to drone-v2 or import verified weights once converted to ONNX.".to_string(),
        })
    }
}

pub fn softmax_24(logits: &[f32]) -> [f32; 24] {
    let max_v = logits.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    let mut out = [0.0_f32; 24];
    let mut sum = 0.0_f32;
    for (dst, &v) in out.iter_mut().zip(logits.iter()) {
        let e = (v - max_v).exp();
        *dst = e;
        sum += e;
    }
    if sum > 0.0 {
        for dst in &mut out {
            *dst /= sum;
        }
    }
    out
}
