use crate::{AudioBus, error::Error, resource::Resource};
use alloc::{sync::Arc, vec::Vec};
use core::{any::Any, time::Duration};
use portable_atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};
use spin::Mutex;

#[derive(Debug, Clone)]
pub(crate) struct RawFrame {
    pub bytes: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug)]
pub(crate) struct VideoPlayback {
    pub play_requested: AtomicBool,
    pub stop_requested: AtomicBool,
    pub stopped: AtomicBool,
    pub looping: AtomicBool,
    pub volume: AtomicU32,
    pub current_frame: Mutex<Option<RawFrame>>,
    pub resume_position: Mutex<Option<Duration>>,
    pub frame_generation: AtomicU64,
    pub bus: Mutex<Option<Arc<AudioBus>>>,
}

impl Default for VideoPlayback {
    fn default() -> Self {
        Self {
            play_requested: AtomicBool::new(false),
            stop_requested: AtomicBool::new(false),
            stopped: AtomicBool::new(false),
            looping: AtomicBool::new(false),
            volume: AtomicU32::new(1.0f32.to_bits()),
            current_frame: Mutex::new(None),
            resume_position: Mutex::new(None),
            frame_generation: AtomicU64::new(0),
            bus: Mutex::new(None),
        }
    }
}

/// An encoded video resource (.mp4, .mkv, .webm).
///
/// # Example
/// ```rust,ignore
/// use vyxen::{load_path, Video};
///
/// let video = load_data::<Video>("path/to/file.mp4").unwrap();
/// video.play();
/// ```
#[derive(Debug, Clone)]
pub struct Video {
    pub(crate) raw_file_bytes: Arc<Vec<u8>>,
    pub(crate) playback: Arc<VideoPlayback>,
}

impl PartialEq for Video {
    fn eq(&self, other: &Self) -> bool {
        self.raw_file_bytes == other.raw_file_bytes
    }
}

impl Resource for Video {
    fn as_any(&self) -> &dyn Any {
        self
    }

    fn load(data: &[u8]) -> Result<Self, Error> {
        Ok(Self {
            raw_file_bytes: Arc::new(data.to_vec()),
            playback: Arc::new(VideoPlayback::default()),
        })
    }
}

impl Video {
    /// Creates a new video from already encoded bytes.
    pub fn new(bytes: Vec<u8>) -> Self {
        Self {
            raw_file_bytes: Arc::new(bytes),
            playback: Arc::new(VideoPlayback::default()),
        }
    }

    /// Starts playback, or resumes it from the position where it was stopped.
    pub fn play(&self) {
        self.playback.stop_requested.store(false, Relaxed);
        self.playback.play_requested.store(true, Relaxed);
    }

    /// Stops playback.
    pub fn stop(&self) {
        self.playback.play_requested.store(false, Relaxed);
        self.playback.stop_requested.store(true, Relaxed);
    }

    /// Restarts playback from the very beginning.
    pub fn restart(&self) {
        *self.playback.resume_position.lock().unwrap() = None;
        self.playback.stop_requested.store(false, Relaxed);
        self.playback.play_requested.store(true, Relaxed);
    }

    /// Sets if the video should loop
    pub fn set_looping(&self, looping: bool) {
        self.playback.looping.store(looping, Relaxed);
    }

    /// Says if the video is currently playing.
    pub fn is_playing(&self) -> bool {
        !self.playback.stopped.load(Relaxed)
    }

    pub(crate) fn current_frame(&self, last_seen: u64) -> Option<(u64, RawFrame)> {
        let generation = self.playback.frame_generation.load(Relaxed);
        if generation == last_seen {
            return None;
        }

        self.playback
            .current_frame
            .lock()
            .unwrap()
            .clone()
            .map(|frame| (generation, frame))
    }

    /// Returns the width of the video.
    pub fn get_width(&self) -> Option<u32> {
        self.playback
            .current_frame
            .lock()
            .unwrap()
            .as_ref()
            .map(|frame| frame.width)
    }

    /// Returns the height of the video.
    pub fn get_height(&self) -> Option<u32> {
        self.playback
            .current_frame
            .lock()
            .unwrap()
            .as_ref()
            .map(|frame| frame.height)
    }

    /// Sets the volume of the video's audio track(s).
    pub fn set_volume(&self, volume: f32) {
        self.playback.volume.store(volume.to_bits(), Relaxed);
    }

    /// Returns the current volume of the video's audio track(s).
    pub fn get_volume(&self) -> f32 {
        f32::from_bits(self.playback.volume.load(Relaxed))
    }

    /// Sets which audio bus this video should play into.
    ///
    /// # Examples
    /// ```rust,ignore
    /// use std::sync::Arc;
    /// use vyxen::{AudioBus, Video, load_path};
    ///
    /// let video = load_path::<Video>("path/to/video.mp4")?;
    /// let bus = AudioBus::new();
    ///
    /// video.set_audio_bus(Arc::new(bus));
    ///
    /// assert!(video.get_audio_bus.is_some());
    /// ```
    pub fn set_audio_bus(&self, bus: Arc<AudioBus>) {
        *self.playback.bus.lock().unwrap() = Some(bus);
    }

    /// Returns the handle of the bus this video is playing into.
    ///
    /// If this is `None`, this means it's playing directly into master.
    ///
    /// # Examples
    /// ```rust,ignore
    /// use std::sync::Arc;
    /// use vyxen::{AudioBus, Video, load_path};
    ///
    /// let video = load_path::<Video>("path/to/video.mp4")?;
    /// let bus = AudioBus::new();
    ///
    /// video.set_audio_bus(Arc::new(bus));
    ///
    /// assert!(video.get_audio_bus.is_some());
    /// assert_eq!(video.get_audio_bus().unwrap(), Arc::new(bus));
    /// ```
    pub fn get_audio_bus(&self) -> Option<Arc<AudioBus>> {
        self.playback.bus.lock().unwrap().clone()
    }
}
