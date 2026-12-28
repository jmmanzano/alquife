//! Audio playback module

pub mod ffmpeg;
pub mod tap;
pub mod pipewire;
pub mod sinks;

pub use sinks::{AudioSink, list_sinks};
#[cfg(target_os = "linux")]
pub use sinks::set_stream_target;
