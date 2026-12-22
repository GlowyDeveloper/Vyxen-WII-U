mod audio;
mod core_error;
mod renderer;
mod video;

pub use audio::AudioError;
pub use core_error::CoreError;
pub use renderer::RendererError;
pub use video::VideoError;

/// A universal error type for every error type.
#[derive(Debug, PartialEq, PartialOrd, Clone, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Audio(#[from] AudioError),
    #[error(transparent)]
    Video(#[from] VideoError),
    #[error(transparent)]
    Renderer(#[from] RendererError),
    #[error(transparent)]
    Core(#[from] CoreError),
    #[error("I/O error: {0}")]
    Io(std::io::ErrorKind),
}

impl From<std::io::Error> for Error {
    fn from(err: std::io::Error) -> Self {
        Error::Io(err.kind())
    }
}

impl Error {
    /// Changes an `Error` into `ErrorCategory`.
    ///
    /// # Examples
    ///
    /// ```rust
    /// use vyxen::error::{Error, AudioError, RendererError, ErrorCategory};
    ///
    /// let error1 = Error::Audio(AudioError::NoAudioCodec);
    /// let category1 = error1.category();
    ///
    /// assert_eq!(category1, ErrorCategory::Audio);
    ///
    /// let error2 = Error::Renderer(RendererError::DeviceLost);
    /// let category2 = error2.category();
    ///
    /// assert_eq!(category2, ErrorCategory::Renderer);
    /// assert_ne!(category2, category1);
    /// ```
    pub fn category(&self) -> ErrorCategory {
        match self {
            Error::Audio(_) => ErrorCategory::Audio,
            Error::Video(_) => ErrorCategory::Video,
            Error::Renderer(_) => ErrorCategory::Renderer,
            Error::Core(_) => ErrorCategory::Core,
            Error::Io(_) => ErrorCategory::Io,
        }
    }
}

/// A seperator into each category.
///
/// # Examples
///
/// ```rust
/// use vyxen::error::{Error, AudioError, RendererError, ErrorCategory};
///
/// let error1 = Error::Audio(AudioError::NoAudioCodec);
/// let category1 = error1.category();
///
/// assert_eq!(category1, ErrorCategory::Audio);
///
/// let error2 = Error::Renderer(RendererError::DeviceLost);
/// let category2 = error2.category();
///
/// assert_eq!(category2, ErrorCategory::Renderer);
/// assert_ne!(category2, category1);
/// ```
#[derive(Debug, PartialEq, PartialOrd, Clone)]
pub enum ErrorCategory {
    Audio,
    Video,
    Renderer,
    Core,
    Io,
}

/// A trait that all error types implement (except for `Error`).
pub trait ErrorTrait: std::error::Error + Send + Sync + Sized + 'static {
    fn category(&self) -> ErrorCategory;
    fn into_error(self) -> Error
    where
        Self: Sized;
}
