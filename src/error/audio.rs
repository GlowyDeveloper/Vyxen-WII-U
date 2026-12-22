use crate::error::{Error, ErrorCategory, ErrorTrait};
use alloc::string::String;

/// An error type for exclusively audio.
#[derive(Debug, PartialEq, PartialOrd, Clone, thiserror::Error)]
pub enum AudioError {
    #[error("No audio codec found")]
    NoAudioCodec,
    #[error("Failed to open audio device: {0}")]
    FailedToOpenAudioDevice(String),

    #[error("Missing required WAV chunk: \"{0}\"")]
    MissingChunk(&'static str),
    #[error("Unsupported WAV format code: 0x{0:04X}")]
    UnsupportedWavFormat(u16),
    #[error("Unsupported bits-per-sample value: {0}")]
    UnsupportedBitDepth(u16),
    #[error("Unsupported WAVE_FORMAT_EXTENSIBLE sub-format GUID: {0:02X?}")]
    UnsupportedSubFormat([u8; 16]),
    #[error("Invalid block align: expected {0} bytes, found {1}")]
    InvalidBlockAlign(u32, u16),
    #[error("Invalid \"fmt \" chunk size: {0} bytes")]
    InvalidFmtChunkSize(u32),
    #[error("Invalid format extension size: {0} bytes")]
    InvalidExtensionSize(u16),
    #[error("Invalid valid bits per sample: {0} exceeds container size of {1} bits")]
    InvalidValidBitsPerSample(u16, u16),
    #[error("Invalid channel mask 0x{0:08X}: set bit count does not match {1} channel(s)")]
    InvalidChannelMask(u32, u16),
    #[error("Arithmetic overflow while computing chunk offsets")]
    ArithmeticOverflow,

    #[error("Metadata block of type 127 (Forbidden)")]
    InvalidMetadataBlockType,
    #[error("Audio missing StreamInfo metadata block")]
    NoStreamInfoMetadata,
    #[error("Block size 0 is not allowed")]
    InvalidBlockSize,
    #[error("Sample Rate chosen is not supported by this format")]
    InvalidFrequency,
    #[error("Channel bits is reserved and cannot be used")]
    InvalidChannelBits,
    #[error("Bit depth is reserved and cannot be used")]
    InvalidBitDepth,
    #[error("The computed crc does not match crc inside the audio file")]
    CrcMismatch,
    #[error("This sub frame type ({0}) is not allowed by FLAC")]
    InvalidSubFrameType(u8),
    #[error("Order ({0}) is not allowed by FLAC and shouldn't occur")]
    InvalidFixedPredictionOrder(u8),
    #[error("LPC order ({0}) is not allowed by FLAC (must be 1..=32)")]
    InvalidLinearPredictionOrder(u8),
    #[error("Coded Residual is invalid: {0}")]
    InvalidCodedResidual(String),

    #[error("Layer 0 is not allowed")]
    InvalidLayer,
    #[error("Emphasis 2 is not allowed/reserved")]
    InvalidEmphasis,
    #[error("Version 1 (0b01, not MPEG-1) is reserved")]
    InvalidVersion,

    #[error("Codebook is not starting where it should")]
    InvalidCodebookSync,
    #[error("Codebook contains an invalid lookup type")]
    InvalidCodebookLookupType,
}

impl ErrorTrait for AudioError {
    fn category(&self) -> ErrorCategory {
        ErrorCategory::Audio
    }
    fn into_error(self) -> Error
    where
        Self: Sized,
    {
        Error::Audio(self)
    }
}
