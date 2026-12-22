//! Signal processing, key detection (`drone-v2` + pluggable upgrade trait),
//! MDX-Net 2-stem 6-second chunked STFT/ISTFT driver, ADTOF drum peak picking & MIDI export,
//! and clean-room pYIN + Viterbi bass transcription & MIDI export.

pub mod bass;
pub mod cqt;
pub mod drums;
pub mod error;
pub mod key_detect;
pub mod separation;

pub use bass::{
    BassNote, BassSegmentConfig, BassTranscriber, PitchFrame, PyinConfig, segment_bass_notes,
    track_bass_f0, write_bass_midi,
};
pub use cqt::{
    DRONE_BINS_PER_OCT, DRONE_FMIN_HZ, DRONE_HOP, DRONE_N_CORE, DRONE_N_OCT, DRONE_N_TOTAL,
    DRONE_PAD_SEMI, DRONE_SR, DroneCqtExtractor,
};
pub use drums::{
    ADTOF_MIN_SAMPLES_44K, AdtofDrumTranscriber, AdtofPeakConfig, DrumClass, DrumHit,
    DrumTranscriber, pick_drum_peaks, prepare_adtof_waveform, write_drums_midi,
};
pub use error::DspError;
pub use key_detect::{
    DroneV2KeyDetector, KeyDetectionResult, KeyDetector, KeyDetectorKind, Mode, MusicalKey,
    SheetSage2UpgradeDescriptor, Tonic,
};
pub use separation::{
    HTDEMUCS_6S_OVERLAP_RATIO, HTDEMUCS_6S_SAMPLE_RATE, HTDEMUCS_6S_SEGMENT_SAMPLES,
    HTDEMUCS_6S_STEMS, HtDemucs6sSeparator, MDX_2STEM_KINDS, MdxConfig, MdxNet2StemSeparator,
    SeparatedStems, SeparationModelKind, StemKind, StemSeparator, chunked_overlap_add,
    chunked_overlap_add_multi, derive_residual_stems, istft_stereo, mdx_istft_chunk,
    mdx_stft_chunk, pack_htdemucs_chunk, stft_stereo, unpack_htdemucs_output,
};
