use crate::{
    AudioBus,
    decoders::{
        AudioFormats, flac::decode_flac, get_audio_format, mp3::decode_mp3, ogg::decode_ogg,
        wav::decode_wav,
    },
    error::{AudioError, Error},
    resource::Resource,
};
use alloc::{sync::Arc, vec::Vec};
use core::any::Any;
use spin::Mutex;

/// Represents an audio resource.
///
/// Contains the audio data, sample rate, and number of channels.
///
/// Supports the following audio formats:
/// - WAV
/// - MP3
/// - OGG
/// - FLAC
/// - ALAC
/// - AAC
/// - PCM
/// - Vorbis
///
/// # Examples
///
/// ```rust,ignore
/// use vyxen::{load_path, Audio};
///
/// let data = load_path::<Audio>("path/to/audio.wav")?;
///
/// let sample_rate = audio.get_sample_rate();
/// let channels = audio.get_channels();
/// let decoded_data = audio.get_data();
/// ```
#[derive(Debug)]
pub struct Audio {
    data: Vec<f32>,
    sample_rate: u32,
    channels: u16,
    bus: Mutex<Option<Arc<AudioBus>>>,
}

impl Clone for Audio {
    fn clone(&self) -> Self {
        let bus_guard = self.bus.lock().unwrap();
        Self {
            data: self.data.clone(),
            sample_rate: self.sample_rate,
            channels: self.channels,
            bus: Mutex::new(bus_guard.clone()),
        }
    }
}

impl Resource for Audio {
    fn as_any(&self) -> &dyn Any {
        self
    }

    fn load(data: &[u8]) -> Result<Self, Error> {
        let result = match get_audio_format(data) {
            AudioFormats::Wav => decode_wav(data)?,
            AudioFormats::Flac => decode_flac(data)?,
            AudioFormats::Mp3 => decode_mp3(data)?,
            AudioFormats::Ogg => decode_ogg(data)?,
            _ => return Err(AudioError::NoAudioCodec.into()),
        };
        Ok(Audio::new(result.data, result.sample_rate, result.channels))
    }
}

impl Audio {
    /// Creates a new `Audio` instance with the given data, sample rate, and channels.
    pub fn new(data: Vec<f32>, sample_rate: u32, channels: u16) -> Self {
        Self {
            data,
            sample_rate,
            channels,
            bus: Mutex::new(None),
        }
    }

    /// Returns a reference to the audio data.
    pub fn get_data(&self) -> &[f32] {
        &self.data
    }

    /// Returns the sample rate of the audio.
    pub fn get_sample_rate(&self) -> u32 {
        self.sample_rate
    }

    /// Returns the number of channels of the audio.
    pub fn get_channels(&self) -> u16 {
        self.channels
    }

    /// Sets which audio bus this audio file should play into.
    ///
    /// # Examples
    /// ```rust,ignore
    /// use std::sync::Arc;
    /// use vyxen::{AudioBus, Audio, load_path};
    ///
    /// let audio = load_path::<Audio>("path/to/audio.wav")?;
    /// let bus = AudioBus::new();
    ///
    /// audio.set_audio_bus(Arc::new(bus));
    ///
    /// assert!(audio.get_audio_bus.is_some());
    /// ```
    pub fn set_audio_bus(&self, bus: Arc<AudioBus>) {
        *self.bus.lock().unwrap() = Some(bus);
    }

    /// Returns the handle of the bus this audio is playing into.
    ///
    /// If this is `None`, this means it's playing directly into master.
    ///
    /// # Examples
    /// ```rust,ignore
    /// use std::sync::Arc;
    /// use vyxen::{AudioBus, Audio, load_path};
    ///
    /// let audio = load_path::<Audio>("path/to/audio.wav")?;
    /// let bus = AudioBus::new();
    ///
    /// audio.set_audio_bus(Arc::new(bus));
    ///
    /// assert!(audio.get_audio_bus.is_some());
    /// assert_eq!(audio.get_audio_bus().unwrap(), Arc::new(bus));
    /// ```
    pub fn get_audio_bus(&self) -> Option<Arc<AudioBus>> {
        self.bus.lock().unwrap().clone()
    }
}
