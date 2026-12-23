use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::error::ModelError;

/// Pinned SHA-256 digest of `drone-v2.onnx` from `lvndry/drone` (MIT license).
pub const DRONE_V2_SHA256: &str =
    "d0f0f1dff52150b8c3fe1b7d70958a6fe17cdb862ba921421fecefeb4d302d0f";

/// Pinned SHA-256 digest of `UVR-MDX-NET-Inst_HQ_3.onnx` from `TRvlvr/model_repo` (MIT license).
pub const MDX_NET_INST_HQ_3_SHA256: &str =
    "317554b07fe1ea5279a77f2b1520a41ea4b93432560c4ffd08792c30fddf9adc";

/// Pinned SHA-256 digest of `adtof_frame_rnn.onnx` from `thebluescreen/adtof-drums-onnx`
/// (**CC BY-NC-SA 4.0 — non-commercial use only**).
pub const ADTOF_FRAME_RNN_SHA256: &str =
    "189ca3c2bc7339a5f0fdc0bb11069d4bcc4fafabd142e945228c368c379b6227";

/// Pinned SHA-256 digest of `htdemucs_6s_fp16weights.onnx` from `StemSplitio/htdemucs-6s-onnx`
/// (MIT ONNX export; upstream Meta Demucs pre-trained weights note a research-license caveat).
pub const HTDEMUCS_6S_FP16_SHA256: &str =
    "7ce55792e2231c93fbf92de95f5fd5b3a5e6c89f7db690dfd693e8f1dce56869";

/// Stable identifiers for Loopforge models.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ModelId {
    DroneV2Key,
    MdxNet2Stem,
    HtDemucs6s,
    AdtofDrums,
    SheetSage2RefinedKey,
}

impl ModelId {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::DroneV2Key => "drone-v2",
            Self::MdxNet2Stem => "mdx-net-2stem",
            Self::HtDemucs6s => "htdemucs-6s",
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
            "htdemucs-6s" | "htdemucs_6s" | "6stem" | "6-stem" => Ok(Self::HtDemucs6s),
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

/// Preferred mirror ordering strategy for automatic model downloads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum DownloadSourcePolicy {
    /// Try domestic mirrors directly first, then official upstream (via system proxy), then mirrors via proxy.
    #[default]
    Auto,
    /// Same ordering as `Auto`, preferring China acceleration mirrors before official upstream.
    MirrorFirst,
    /// Try official upstream first (via system proxy), then fall back to mirrors.
    OfficialFirst,
}

/// Concrete download attempt URL and proxy/redirect policy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloadCandidate {
    pub url: String,
    pub bypass_proxy: bool,
    pub reject_hf_origin_redirect: bool,
}

/// Extract a concise host label for progress display without panicking on malformed URLs.
pub fn url_host_label(url: &str) -> String {
    let without_scheme = url.split_once("://").map(|(_, rest)| rest).unwrap_or(url);
    let authority = without_scheme.split('/').next().unwrap_or(without_scheme);
    let host_port = authority
        .rsplit_once('@')
        .map(|(_, rest)| rest)
        .unwrap_or(authority);
    let host = if let Some(inner) = host_port.strip_prefix('[') {
        inner.split(']').next().unwrap_or(host_port)
    } else {
        host_port.split(':').next().unwrap_or(host_port)
    };
    if host.is_empty() {
        url.to_string()
    } else {
        host.to_string()
    }
}

fn is_hf_mirror(url: &str) -> bool {
    url.starts_with("https://hf-mirror.com/") || url.starts_with("http://hf-mirror.com/")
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
    pub mirror_urls: &'static [&'static str],
    pub license: LicenseNotice,
}

impl ModelSpec {
    /// Build ordered failover candidates according to the selected source policy.
    /// Every candidate is strictly verified by the same pinned SHA-256 digest before use.
    pub fn candidate_sources(&self, policy: DownloadSourcePolicy) -> Vec<DownloadCandidate> {
        let mut out = Vec::new();
        let push_mirrors_direct = |out: &mut Vec<DownloadCandidate>| {
            for &url in self.mirror_urls {
                out.push(DownloadCandidate {
                    url: url.to_string(),
                    bypass_proxy: true,
                    reject_hf_origin_redirect: is_hf_mirror(url),
                });
            }
        };
        let push_official = |out: &mut Vec<DownloadCandidate>| {
            for &url in self.default_urls {
                out.push(DownloadCandidate {
                    url: url.to_string(),
                    bypass_proxy: false,
                    reject_hf_origin_redirect: false,
                });
            }
        };
        let push_mirrors_proxied = |out: &mut Vec<DownloadCandidate>| {
            for &url in self.mirror_urls {
                out.push(DownloadCandidate {
                    url: url.to_string(),
                    bypass_proxy: false,
                    reject_hf_origin_redirect: false,
                });
            }
        };

        match policy {
            DownloadSourcePolicy::Auto | DownloadSourcePolicy::MirrorFirst => {
                push_mirrors_direct(&mut out);
                push_official(&mut out);
                push_mirrors_proxied(&mut out);
            }
            DownloadSourcePolicy::OfficialFirst => {
                push_official(&mut out);
                push_mirrors_direct(&mut out);
                push_mirrors_proxied(&mut out);
            }
        }
        out
    }

    /// True when more than one distinct URL or mirror route is available for failover.
    pub fn has_multiple_sources(&self) -> bool {
        self.default_urls.len() + self.mirror_urls.len() > 1
    }
}

const ALL_MODELS: [ModelSpec; 5] = [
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
        mirror_urls: &[
            "https://gh-proxy.com/https://raw.githubusercontent.com/lvndry/drone/main/weights/drone-v2.onnx",
        ],
        license: LicenseNotice {
            name: "MIT",
            commercial_use_allowed: true,
            source_url: "https://github.com/lvndry/drone",
        },
    },
    ModelSpec {
        id: ModelId::MdxNet2Stem,
        display_name: "UVR-MDX-NET-Inst_HQ_3 (2-Stem)",
        role: "6-second chunked ONNX 2-stem source separation (Vocals / Instrumental)",
        filename: "UVR-MDX-NET-Inst_HQ_3.onnx",
        tier: PackagingTier::ReleaseAsset,
        hash_policy: HashPolicy::VerifiedSha256(MDX_NET_INST_HQ_3_SHA256),
        expected_bytes: Some(66_759_214),
        default_urls: &[
            "https://github.com/TRvlvr/model_repo/releases/download/all_public_uvr_models/UVR-MDX-NET-Inst_HQ_3.onnx",
        ],
        mirror_urls: &[
            "https://gh-proxy.com/https://github.com/TRvlvr/model_repo/releases/download/all_public_uvr_models/UVR-MDX-NET-Inst_HQ_3.onnx",
            "https://ghproxy.net/https://github.com/TRvlvr/model_repo/releases/download/all_public_uvr_models/UVR-MDX-NET-Inst_HQ_3.onnx",
        ],
        license: LicenseNotice {
            name: "MIT",
            commercial_use_allowed: true,
            source_url: "https://github.com/Anjok07/ultimatevocalremovergui",
        },
    },
    ModelSpec {
        id: ModelId::HtDemucs6s,
        display_name: "htdemucs_6s (6-Stem, fp16 weights)",
        role: "6-stem separation: Drums / Bass / Other / Vocals / Guitar / Piano (~7.8 s segments)",
        filename: "htdemucs_6s_fp16weights.onnx",
        tier: PackagingTier::ReleaseAsset,
        hash_policy: HashPolicy::VerifiedSha256(HTDEMUCS_6S_FP16_SHA256),
        expected_bytes: Some(136_428_532),
        default_urls: &[
            "https://huggingface.co/StemSplitio/htdemucs-6s-onnx/resolve/main/htdemucs_6s_fp16weights.onnx",
        ],
        mirror_urls: &[
            "https://hf-mirror.com/StemSplitio/htdemucs-6s-onnx/resolve/main/htdemucs_6s_fp16weights.onnx",
        ],
        license: LicenseNotice {
            name: "MIT (ONNX export) / Meta Research (weights caveat)",
            commercial_use_allowed: false,
            source_url: "https://huggingface.co/StemSplitio/htdemucs-6s-onnx",
        },
    },
    ModelSpec {
        id: ModelId::AdtofDrums,
        display_name: "ADTOF Frame_RNN (Drums MIDI)",
        role: "Kick / Snare / Tom / Hi-Hat / Cymbal transcription (44.1 kHz mono)",
        filename: "adtof_frame_rnn.onnx",
        tier: PackagingTier::ReleaseAsset,
        hash_policy: HashPolicy::VerifiedSha256(ADTOF_FRAME_RNN_SHA256),
        expected_bytes: Some(2_171_762),
        default_urls: &[
            "https://huggingface.co/thebluescreen/adtof-drums-onnx/resolve/main/adtof_frame_rnn.onnx",
        ],
        mirror_urls: &[
            "https://hf-mirror.com/thebluescreen/adtof-drums-onnx/resolve/main/adtof_frame_rnn.onnx",
        ],
        license: LicenseNotice {
            name: "CC BY-NC-SA 4.0",
            commercial_use_allowed: false,
            source_url: "https://huggingface.co/thebluescreen/adtof-drums-onnx",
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
        mirror_urls: &[],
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
