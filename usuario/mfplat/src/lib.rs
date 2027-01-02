#![allow(
    non_snake_case,
    non_upper_case_globals,
    clippy::missing_safety_doc,
    clippy::undocumented_unsafe_blocks
)]

mod attributes;
mod audio;
mod buffers;
mod camera;
mod chain;
mod classes;
mod clock;
mod codecs;
mod common;
mod device;
mod engine;
mod events;
mod movie;
mod numbers;
mod pixels;
mod play;
mod player;
mod reader;
mod screen;
mod session;
// Part of it is only used on the other side.
#[allow(dead_code)]
#[path = "../../mfcodecs/src/shared.rs"]
mod shared;
mod sinks;
mod sound;
mod source;
mod stream;
mod topology;
mod transforms;
mod types;
mod work;
