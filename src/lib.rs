#![doc = include_str!("../README.md")]
#![forbid(unsafe_code)]

/// Collection of example colors for quick use.
pub mod colors;
/// Error types and error handling.
pub mod error;
/// Input system and input types.
pub mod inputs;
/// 2D collision and physics types.
pub mod physics2d;
/// Common types to be quickly used by `vyxen::prelude::*`.
pub mod prelude;
/// Functions and enums for shape types.
pub mod shape_type;

pub(crate) mod decoders;
pub(crate) mod geometry;
pub(crate) mod node;
pub(crate) mod renderer;
pub(crate) mod resource;
pub(crate) mod video_engine;

mod audio_engine;
mod game;
mod math;
mod scene;
mod ui;
mod utils;

pub use audio_engine::{AudioBus, AudioEngine, AudioHandle, AudioSource, SoundHandle};
pub use game::{Context, Event, Game};
pub use geometry::{AABB, Box, Circle, Polygon};
pub use math::{Matrix4, Random, Transform, Vector2, is_nearly_equal};
pub use node::{Collider, Node};
pub use renderer::{Camera, FrameCap, RenderMode, Sprite, WindowConfig};
pub use resource::{
    audio::Audio,
    color::Color,
    font::Font,
    load_data, load_path,
    text::{Text, TextAnchor},
    texture::Texture,
    video::Video,
};
pub use scene::Scene;
pub use ui::{ElementType, UiElement};
pub use utils::{block_on, spawn_future};
pub use video_engine::{VideoEngine, VideoEngineHandle};
