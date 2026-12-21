use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::error::ModelError;

/// Pinned SHA-256 digest of `drone-v2.onnx` from `lvndry/drone` (MIT license).
pub const DRONE_V2_SHA256: &str =
    "d0f0f1dff52150b8c3fe1b7d70958a6fe17cdb862ba921421fecefeb4d302d0f";

/// Stable identifiers for Loopforge models.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ModelId {
    DroneV2Key,
    MdxNet2Stem,
    AdtofDrums,
    SheetSage2RefinedKey,
}

impl ModelId {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::DroneV2Key => "drone-v2",
            Self::MdxNet2Stem => "mdx-net-2stem",
            Self::AdtofDrums => "adtof-drums",
            Self::SheetSage2RefinedKey => "sheetsage2-refined-key",
        }
    }
}

impl FromStr for ModelId {
    type Err = ModelError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "drone-v2" | "drone" => Ok(Self::DroneV2Key),
            "mdx-net-2stem" | "mdx-net" | "mdx" => Ok(Self::MdxNet2Stem),
            "adtof-drums" | "adtof" => Ok(Self::AdtofDrums),
            "sheetsage2-refined-key" | "sheetsage2" => Ok(Self::SheetSage2RefinedKey),
            other => Err(ModelError::InvalidModelId(other.to_string())),
        }
    }
}

/// Distribution tier based on file size.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PackagingTier {
    /// Small model embedded directly inside the app/repository.
    Bundled,
    /// Medium model distributed via GitHub Release asset (<= 2 GiB) or manual import.
    ReleaseAsset,
    /// Large model (> 2 GiB) distributed via external host / chunked download or manual import.
    ExternalOrChunked,
}

/// License metadata displayed in the UI and recorded in `THIRD_PARTY_NOTICES.md`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct LicenseNotice {
    pub name: &'static str,
    pub commercial_use_allowed: bool,
    pub source_url: &'static str,
}

/// SHA-256 pinning policy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum HashPolicy {
    VerifiedSha256(&'static str),
    PendingVerification,
}

/// Static specification of a registered model slot.
#[derive(Debug, Clone, Copy, Serialize)]
pub struct ModelSpec {
    pub id: ModelId,
    pub display_name: &'static str,
    pub role: &'static str,
    pub filename: &'static str,
    pub tier: PackagingTier,
    pub hash_policy: HashPolicy,
    pub expected_bytes: Option<u64>,
    pub default_urls: &'static [&'static str],
    pub license: LicenseNotice,
}

const ALL_MODELS: [ModelSpec; 4] = [
    ModelSpec {
        id: ModelId::DroneV2Key,
        display_name: "drone-v2 (Key Detection)",
        role: "Default fast CPU/ONNX key & tonic classifier (24 classes)",
        filename: "drone-v2.onnx",
        tier: PackagingTier::Bundled,
        hash_policy: HashPolicy::VerifiedSha256(DRONE_V2_SHA256),
        expected_bytes: Some(462_056),
        default_urls: &[
            "https://raw.githubusercontent.com/lvndry/drone/main/weights/drone-v2.onnx",
        ],
        license: LicenseNotice {
            name: "MIT",
            commercial_use_allowed: true,
            source_url: "https://github.com/lvndry/drone",
        },
    },
    ModelSpec {
        id: ModelId::MdxNet2Stem,
        display_name: "MDX-Net 2-Stem (Vocals / Instrumental)",
        role: "6-second chunked ONNX 2-stem source separation",
        filename: "mdx-net-2stem.onnx",
        tier: PackagingTier::ReleaseAsset,
        hash_policy: HashPolicy::PendingVerification,
        expected_bytes: None,
        default_urls: &[],
        license: LicenseNotice {
            name: "MIT (verify checkpoint)",
            commercial_use_allowed: true,
            source_url: "https://github.com/Anjok07/ultimatevocalremovergui",
        },
    },
    ModelSpec {
        id: ModelId::AdtofDrums,
        display_name: "ADTOF Drums (5-Class MIDI)",
        role: "Kick / Snare / Tom / Hi-Hat / Cymbal transcription",
        filename: "adtof-drums.onnx",
        tier: PackagingTier::ReleaseAsset,
        hash_policy: HashPolicy::PendingVerification,
        expected_bytes: None,
        default_urls: &[],
        license: LicenseNotice {
            name: "CC BY-NC-SA 4.0",
            commercial_use_allowed: false,
            source_url: "https://github.com/xavriley/ADTOF-pytorch",
        },
    },
    ModelSpec {
        id: ModelId::SheetSage2RefinedKey,
        display_name: "SheetSage2-Refined Key (Optional Upgrade)",
        role: "Large J-Pop/anime-tuned key detector upgrade path (requires MERT-v2-FullSong)",
        filename: "sheetsage2-refined-key.onnx",
        tier: PackagingTier::ExternalOrChunked,
        hash_policy: HashPolicy::PendingVerification,
        expected_bytes: Some(2_770_000_000),
        default_urls: &[],
        license: LicenseNotice {
            name: "CC BY-NC 4.0",
            commercial_use_allowed: false,
            source_url: "https://huggingface.co/anime-song",
        },
    },
];

pub fn all_model_specs() -> &'static [ModelSpec] {
    &ALL_MODELS
}

pub fn model_spec(id: ModelId) -> &'static ModelSpec {
    ALL_MODELS
        .iter()
        .find(|s| s.id == id)
        .expect("every ModelId variant must have a ModelSpec entry")
}
