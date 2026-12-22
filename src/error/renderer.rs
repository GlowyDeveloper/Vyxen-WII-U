use crate::error::{Error, ErrorCategory, ErrorTrait};
use alloc::string::String;

/// An error type for exclusively rendering.
#[derive(Debug, PartialEq, PartialOrd, Clone, thiserror::Error)]
pub enum RendererError {
    #[error("Device lost, cannot continue")]
    DeviceLost,
    #[error(
        "Sprite vertex buffer overflow while rendering {0}: required {1} bytes, capacity {2} bytes"
    )]
    VertexOverflow(u64, u64, u64),
    #[error(
        "Sprite index buffer overflow while rendering {0}: required {1} bytes, capacity {2} bytes"
    )]
    IndexOverflow(u64, u64, u64),
    #[error("Failed requesting adapter: {0}")]
    RequestingAdapter(String),
    #[error("Failed requesting device: {0}")]
    RequestingDevice(String),
    #[error("Failed creating surface: {0}")]
    SurfaceCreation(String),
}

impl ErrorTrait for RendererError {
    fn category(&self) -> ErrorCategory {
        ErrorCategory::Renderer
    }
    fn into_error(self) -> Error
    where
        Self: Sized,
    {
        Error::Renderer(self)
    }
}
