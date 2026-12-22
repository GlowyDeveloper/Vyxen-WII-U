use crate::error::{Error, ErrorCategory, ErrorTrait};
use alloc::string::String;

/// An error type for exclusively video.
#[derive(Debug, PartialEq, PartialOrd, Clone, thiserror::Error)]
pub enum VideoError {
    #[error("Failed to initilize GStreamer (Video Decoder): {0}")]
    FailedToInitVideoDecoder(String),
    #[error("Failed to remove metadata from mp4: {0}")]
    FailedToSanitizeVideo(String),
}

impl ErrorTrait for VideoError {
    fn category(&self) -> ErrorCategory {
        ErrorCategory::Video
    }
    fn into_error(self) -> Error
    where
        Self: Sized,
    {
        Error::Video(self)
    }
}
