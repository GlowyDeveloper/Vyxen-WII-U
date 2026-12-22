use crate::{AudioHandle, Video, error::VideoError, resource::video::RawFrame};
use gstreamer::prelude::*;
use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering::Relaxed},
    },
    time::Duration,
};

struct PipelineState {
    pipeline: gstreamer::Pipeline,
    bus: gstreamer::Bus,
    cursor: Arc<AtomicUsize>,
    pending_seek: Option<gstreamer::ClockTime>,
    audio_volume: gstreamer::Element,
    last_effective_volume: f32,
}

impl Drop for PipelineState {
    fn drop(&mut self) {
        let _ = self.pipeline.set_state(gstreamer::State::Null);
    }
}

/// The processer of the video resources
///
/// Generally, you shouldn't create your own video engine.
/// This is managed by `Game`
pub struct VideoEngine {
    pipelines: Arc<Mutex<HashMap<usize, PipelineState>>>,
    audio: Option<AudioHandle>,
}

impl VideoEngine {
    /// Creates a new video engine.
    pub fn new(audio: Option<AudioHandle>) -> Result<Self, VideoError> {
        gstreamer::init().map_err(|e| VideoError::FailedToInitVideoDecoder(e.to_string()))?;
        Ok(Self {
            pipelines: Arc::new(Mutex::new(HashMap::new())),
            audio,
        })
    }

    /// Returns with a handle for this engine.
    pub fn handle(&self) -> VideoEngineHandle {
        VideoEngineHandle {
            pipelines: self.pipelines.clone(),
            audio: self.audio.clone(),
        }
    }
}

/// A handle pointing towards a video engine, generally the one created by `Game`
#[derive(Clone)]
pub struct VideoEngineHandle {
    pipelines: Arc<Mutex<HashMap<usize, PipelineState>>>,
    audio: Option<AudioHandle>,
}

impl VideoEngineHandle {
    fn effective_volume(&self, playback: &crate::resource::video::VideoPlayback) -> f32 {
        let bus_volume = playback
            .bus
            .lock()
            .unwrap()
            .as_ref()
            .map(|b| b.get_volume())
            .unwrap_or(1.0);
        let master_volume = self
            .audio
            .as_ref()
            .map(|a| a.master_volume())
            .unwrap_or(1.0);
        f32::from_bits(playback.volume.load(Relaxed)) * bus_volume * master_volume
    }

    pub(crate) fn sync_video(&self, video: &Video, _max_texture_dim: u32) {
        let key = Arc::as_ptr(&video.playback) as usize;
        let playback = video.playback.clone();
        let mut pipelines = self.pipelines.lock().unwrap();

        if playback.stop_requested.swap(false, Relaxed) {
            if let Some(state) = pipelines.get(&key) {
                if let Some(pos) = state.pipeline.query_position::<gstreamer::ClockTime>() {
                    *playback.resume_position.lock().unwrap() =
                        Some(Duration::from_nanos(pos.nseconds()));
                }
            }
            playback.stopped.store(true, Relaxed);
        }

        if playback.play_requested.swap(false, Relaxed) {
            if let Some(old) = pipelines.remove(&key) {
                let _ = old.pipeline.set_state(gstreamer::State::Null);
            }

            playback.stopped.store(false, Relaxed);
            *playback.current_frame.lock().unwrap() = None;

            let resume_at = playback.resume_position.lock().unwrap().take();

            let pipeline = gstreamer::Pipeline::with_name("video-stream-pipeline");
            let src = gstreamer::ElementFactory::make("appsrc").build().unwrap();
            let decoder = gstreamer::ElementFactory::make("decodebin")
                .build()
                .unwrap();
            let convert = gstreamer::ElementFactory::make("videoconvert")
                .build()
                .unwrap();
            let sink = gstreamer::ElementFactory::make("appsink").build().unwrap();

            let audio_convert = gstreamer::ElementFactory::make("audioconvert")
                .build()
                .unwrap();
            let audio_resample = gstreamer::ElementFactory::make("audioresample")
                .build()
                .unwrap();
            let audio_volume = gstreamer::ElementFactory::make("volume").build().unwrap();
            let audio_sink = gstreamer::ElementFactory::make("autoaudiosink")
                .build()
                .unwrap();

            let initial_effective_volume = self.effective_volume(&playback);
            audio_volume.set_property("volume", initial_effective_volume as f64);

            pipeline
                .add_many([
                    &src,
                    &decoder,
                    &convert,
                    &sink,
                    &audio_convert,
                    &audio_volume,
                    &audio_resample,
                    &audio_sink,
                ])
                .unwrap();
            src.link(&decoder).unwrap();
            convert.link(&sink).unwrap();
            gstreamer::Element::link_many([
                &audio_convert,
                &audio_volume,
                &audio_resample,
                &audio_sink,
            ])
            .unwrap();

            let convert_clone = convert.clone();
            let audio_convert_clone = audio_convert.clone();
            decoder.connect_pad_added(move |_, src_pad| {
                let is_audio = src_pad
                    .current_caps()
                    .and_then(|caps| caps.structure(0).map(|s| s.name().starts_with("audio/")))
                    .unwrap_or(false);

                let sink_pad = if is_audio {
                    audio_convert_clone.static_pad("sink").unwrap()
                } else {
                    convert_clone.static_pad("sink").unwrap()
                };

                if !sink_pad.is_linked() {
                    if let Err(e) = src_pad.link(&sink_pad) {
                        log::error!(
                            "video: failed to link decoded {} pad: {:?}",
                            if is_audio { "audio" } else { "video" },
                            e
                        );
                    }
                }
            });

            let appsink = sink.dynamic_cast::<gstreamer_app::AppSink>().unwrap();
            let caps = gstreamer::Caps::builder("video/x-raw")
                .field("format", "RGBA")
                .build();
            appsink.set_caps(Some(&caps));

            let inner_shared = playback.clone();
            appsink.set_callbacks(
                gstreamer_app::AppSinkCallbacks::builder()
                    .new_sample(move |appsink| {
                        if inner_shared.stopped.load(Relaxed) {
                            return Ok(gstreamer::FlowSuccess::Ok);
                        }
                        if let Ok(sample) = appsink.pull_sample() {
                            if let Some(buffer) = sample.buffer() {
                                if let Ok(map) = buffer.map_readable() {
                                    if let Some(caps) = sample.caps() {
                                        if let Ok(video_info) =
                                            gstreamer_video::VideoInfo::from_caps(caps)
                                        {
                                            *inner_shared.current_frame.lock().unwrap() =
                                                Some(RawFrame {
                                                    bytes: map.as_slice().to_vec(),
                                                    width: video_info.width(),
                                                    height: video_info.height(),
                                                });
                                            inner_shared.frame_generation.fetch_add(1, Relaxed);
                                        }
                                    }
                                }
                            }
                        }
                        Ok(gstreamer::FlowSuccess::Ok)
                    })
                    .build(),
            );

            let appsrc = src.dynamic_cast::<gstreamer_app::AppSrc>().unwrap();
            appsrc.set_stream_type(gstreamer_app::AppStreamType::RandomAccess);
            appsrc.set_format(gstreamer::Format::Bytes);
            appsrc.set_size(video.raw_file_bytes.len() as i64);

            let cursor = Arc::new(AtomicUsize::new(0));
            let need_bytes = video.raw_file_bytes.clone();
            let need_cursor = cursor.clone();
            let seek_bytes = video.raw_file_bytes.clone();
            let seek_cursor = cursor.clone();

            appsrc.set_callbacks(
                gstreamer_app::AppSrcCallbacks::builder()
                    .need_data(move |appsrc, length| {
                        let pos = need_cursor.load(Relaxed);
                        if pos >= need_bytes.len() {
                            let _ = appsrc.end_of_stream();
                            return;
                        }
                        let want = if length == 0 {
                            64 * 1024
                        } else {
                            length as usize
                        };
                        let end = (pos + want).min(need_bytes.len());
                        let slice = &need_bytes[pos..end];

                        let Ok(mut buffer) = gstreamer::Buffer::with_size(slice.len()) else {
                            return;
                        };

                        {
                            let buffer_mut = buffer.get_mut().unwrap();
                            buffer_mut.set_offset(pos as u64);
                            if let Ok(mut map) = buffer_mut.map_writable() {
                                map.as_mut_slice().copy_from_slice(slice);
                            }
                        }
                        need_cursor.store(end, Relaxed);
                        let _ = appsrc.push_buffer(buffer);
                    })
                    .seek_data(move |_appsrc, offset| {
                        if (offset as usize) <= seek_bytes.len() {
                            seek_cursor.store(offset as usize, Relaxed);
                            true
                        } else {
                            false
                        }
                    })
                    .build(),
            );

            match pipeline.set_state(gstreamer::State::Playing) {
                Ok(_) => {}
                Err(e) => {
                    log::error!("Failed to start video pipeline: {}", e);
                    return;
                }
            }

            let bus = pipeline.bus().unwrap();
            let pending_seek =
                resume_at.map(|dur| gstreamer::ClockTime::from_nseconds(dur.as_nanos() as u64));

            pipelines.insert(
                key,
                PipelineState {
                    pipeline,
                    bus,
                    cursor,
                    pending_seek,
                    audio_volume,
                    last_effective_volume: initial_effective_volume,
                },
            );
        }

        let mut should_remove = false;

        if let Some(state) = pipelines.get_mut(&key) {
            let effective_volume = self.effective_volume(&playback);
            if effective_volume != state.last_effective_volume {
                state
                    .audio_volume
                    .set_property("volume", effective_volume as f64);
                state.last_effective_volume = effective_volume;
            }

            if playback.stopped.load(Relaxed) {
                should_remove = true;
            } else {
                while let Some(msg) = state.bus.pop() {
                    match msg.view() {
                        gstreamer::MessageView::AsyncDone(_) => {
                            if let Some(target) = state.pending_seek.take() {
                                if state
                                    .pipeline
                                    .seek_simple(gstreamer::SeekFlags::FLUSH, target)
                                    .is_err()
                                {
                                    log::error!("video: failed to seek to resume position");
                                }
                            }
                        }

                        gstreamer::MessageView::Eos(_) => {
                            if playback.looping.load(Relaxed) {
                                state.cursor.store(0, Relaxed);

                                if state
                                    .pipeline
                                    .seek_simple(
                                        gstreamer::SeekFlags::FLUSH,
                                        gstreamer::ClockTime::ZERO,
                                    )
                                    .is_err()
                                {
                                    log::error!("video: failed to seek back to start for looping");
                                    playback.stopped.store(true, Relaxed);
                                    should_remove = true;
                                }
                            } else {
                                playback.stopped.store(true, Relaxed);
                                should_remove = true;
                                *playback.resume_position.lock().unwrap() = None;
                            }
                        }

                        gstreamer::MessageView::Error(err) => {
                            log::error!(
                                "Video pipeline error from {:?}: {} ({:?})",
                                err.src().map(|s| s.path_string()),
                                err.error(),
                                err.debug()
                            );

                            playback.stopped.store(true, Relaxed);
                            should_remove = true;
                            *playback.resume_position.lock().unwrap() = None;
                        }

                        _ => {}
                    }
                }
            }
        }

        if should_remove {
            if let Some(state) = pipelines.remove(&key) {
                let _ = state.pipeline.set_state(gstreamer::State::Null);
            }
        }
    }
}
