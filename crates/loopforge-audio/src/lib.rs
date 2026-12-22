//! Audio primitives, decoding (`symphonia`), WAV I/O (`hound`), resampling (`rubato`),
//! and Windows WASAPI loopback capture (`wasapi`).

pub mod buffer;
pub mod capture;
pub mod decode;
pub mod error;
pub mod resample;
pub mod wav;

pub use buffer::AudioBuffer;
pub use capture::{
    AudioProcessInfo, CaptureHandle, CaptureTarget, filter_processes, list_capturable_processes,
    rank_and_group_processes,
};
pub use decode::decode_file;
pub use error::AudioError;
pub use resample::{resample_buffer, resample_mono};
pub use wav::{read_wav, write_wav_f32, write_wav_i16};
