use crate::error::{Error, ErrorCategory, ErrorTrait};
use alloc::{string::String, vec::Vec};

/// A mixed error type.
///
/// This includes errors for `Game`, `Scene`, etc.
///
/// But also includes select errors that may later get moved into their own type.
#[derive(Debug, PartialEq, PartialOrd, Clone, thiserror::Error)]
pub enum CoreError {
    #[error("Root node cannot be removed")]
    RootNodeRemoval,

    #[error("Event loop cannot be recreated")]
    EventLoopRecreation,
    #[error("Event loop cannot be executed")]
    EventLoopExecution,
    #[error("Failed to fire event loop proxy")]
    FailedToSendProxy,

    #[error("Font reference cannot be created")]
    FontRefCreation,

    #[error("Invalid data length, minimium length is 8 bytes")]
    InvalidDataSize,
    #[error("Unsupported file format. Supported formats: {0:#?}")]
    UnsupportedFileFormat(Vec<&'static str>),
    #[error("PNG failed to run EXPAND on file")]
    FailedToExpand,
    #[error("Failed to get dimensions of image")]
    CannotGetDimensions,
    #[error("Invalid PNG file")]
    InvalidPNG,
    #[error("Invalid JPEG file")]
    InvalidJPEG,

    #[error("This is not supported on WASM32")]
    NotWASMCompatabile,

    #[error(
        "Unexpected end of data: tried to read {0} byte(s), but only {1} byte(s) are available"
    )]
    UnexpectedEof(usize, usize),
    #[error(
        "The byte alignment has drifted. This either means there's an issue in the file or the backend"
    )]
    AlignmentDrifted,
    #[error("Chunk is not on byte boundry")]
    NotOnByteBoundry,

    #[error("Failed to decode huffman table")]
    HuffmanDecodeError,
    #[error("Huffman data is invalid: {0}")]
    InvalidHuffmanTable(String),
}

impl ErrorTrait for CoreError {
    fn category(&self) -> ErrorCategory {
        ErrorCategory::Core
    }
    fn into_error(self) -> Error
    where
        Self: Sized,
    {
        Error::Core(self)
    }
}
