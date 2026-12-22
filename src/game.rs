use crate::{
    Audio, AudioEngine, AudioHandle, AudioSource, Camera, FrameCap, Scene, SoundHandle, Vector2,
    WindowConfig,
    error::{CoreError, Error},
    inputs::{Inputs, KeyCode, KeyState, MouseInput, TouchPhase},
    renderer::state::State,
    video_engine::VideoEngine,
};
use crate::{ElementType, Sprite, UiElement};
use std::{path::PathBuf, sync::Arc, time::Duration};

use winit::{
    application::ApplicationHandler,
    dpi::{LogicalPosition, LogicalSize, Position, Size},
    event::{ElementState, MouseScrollDelta, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop},
    keyboard::PhysicalKey,
    window::{Fullscreen, WindowId},
};

#[cfg(target_arch = "wasm32")]
use winit::platform::web::EventLoopExtWebSys;

#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;
#[cfg(target_arch = "wasm32")]
use web_time::Instant;

#[cfg(target_arch = "wasm32")]
enum GameEvent {
    State(Box<State>),
    Error(Error),
}

type Callback = Box<dyn FnMut(&mut Game, &Context, Event, f32)>;
type OnError = Box<dyn FnMut(&mut Game, Error)>;

/// Game struct to hold everything
///
/// # Examples
/// ```rust
/// use vyxen::{Scene, Game};
///
/// let scene = Scene::new();
///
/// let mut game = Game::new();
///
/// game.load_scene(scene);
/// ```
pub struct Game {
    loaded_scene: Option<Scene>,
    state: Option<State>,
    callback: Option<Callback>,
    on_error: Option<OnError>,
    ctx: Context,
    last_redraw: Instant,
    dt: f32,
    next_frame_time: Instant,
    audio: Option<AudioEngine>,
    video: Option<VideoEngine>,

    #[cfg(target_arch = "wasm32")]
    audio_resumed: bool,
    #[cfg(target_arch = "wasm32")]
    proxy: Option<winit::event_loop::EventLoopProxy<GameEvent>>,
}

impl Default for Game {
    fn default() -> Self {
        Self::new()
    }
}

impl Game {
    /// Game struct to hold everything
    ///
    /// # Examples
    /// ```rust
    /// use vyxen::{Scene, Game};
    ///
    /// let scene = Scene::new();
    ///
    /// let mut game = Game::new();
    ///
    /// game.load_scene(scene);
    /// ```
    pub fn new() -> Self {
        let (audio, audio_handle) = match AudioEngine::new() {
            Ok(engine) => {
                let handle = engine.handle();
                (Some(engine), Some(handle))
            }
            Err(e) => {
                log::warn!("Audio initialization failed: {e}");
                (None, None)
            }
        };

        // Pass the audio handle (if any) so the video engine can apply the
        // audio engine's master volume to video playback, which otherwise
        // bypasses the audio engine's mixer entirely.
        let video = match VideoEngine::new(audio_handle.clone()) {
            Ok(engine) => Some(engine),
            Err(e) => {
                log::warn!("Video initialization failed: {e}");
                None
            }
        };

        Self {
            loaded_scene: None,
            state: None,
            callback: None,
            on_error: None,
            ctx: Context {
                inputs: Inputs::new(),
                cursor_pos: Vector2::zero(),
                config: WindowConfig::new(),
                audio: audio_handle,
            },
            last_redraw: Instant::now(),
            dt: 0.0,
            next_frame_time: Instant::now(),
            audio,
            video,

            #[cfg(target_arch = "wasm32")]
            audio_resumed: false,
            #[cfg(target_arch = "wasm32")]
            proxy: None,
        }
    }

    /// Steps the scene.
    ///
    /// Ran automatically in `run()`
    ///
    /// # Examples
    /// ```rust
    /// use vyxen::{Scene, Game};
    ///
    /// let scene = Scene::new();
    ///
    /// let mut game = Game::new();
    ///
    /// game.load_scene(scene);
    ///
    /// game.step(0.1);
    /// ```
    pub fn step(&mut self, dt: f32) {
        if let Some(scene) = &mut self.loaded_scene {
            scene.step(dt, self.ctx.clone());
        }
    }

    /// Gets the loaded scene.
    ///
    /// If you want the mutable version, refer to `get_scene_mut()`
    ///
    /// # Examples
    /// ```rust
    /// use vyxen::{Scene, Game};
    ///
    /// let scene = Scene::new();
    ///
    /// let mut game = Game::new();
    ///
    /// game.load_scene(scene);
    ///
    /// let loaded = game.get_scene().unwrap();
    /// ```
    pub fn get_scene(&self) -> Option<&Scene> {
        self.loaded_scene.as_ref()
    }

    /// Gets the loaded scene mutably.
    ///
    /// # Examples
    /// ```rust
    /// use vyxen::{Scene, Game};
    ///
    /// let mut scene = Scene::new();
    ///
    /// let mut game = Game::new();
    ///
    /// game.load_scene(scene);
    ///
    /// let mut loaded = game.get_scene_mut().unwrap();
    /// ```
    pub fn get_scene_mut(&mut self) -> Option<&mut Scene> {
        self.loaded_scene.as_mut()
    }

    /// Loads a new scene.
    ///
    /// # Examples
    /// ```rust
    /// use vyxen::{Scene, Game};
    ///
    /// let scene = Scene::new();
    ///
    /// let mut game = Game::new();
    ///
    /// game.load_scene(scene);
    /// ```
    pub fn load_scene(&mut self, scene: Scene) {
        self.loaded_scene = Some(scene);
    }

    /// Returns the camera of the game.
    ///
    /// If you want the mutable version, refer to `get_camera_mut()`
    ///
    /// # Examples
    /// ```rust
    /// use vyxen::{Scene, Game};
    ///
    /// let mut game = Game::new();
    ///
    /// let camera = game.get_camera();
    /// assert!(camera.is_none());
    /// ```
    pub fn get_camera(&self) -> Option<&Camera> {
        self.state.as_ref().map(|s| s.get_camera())
    }

    /// Returns the camera of the game mutably.
    ///
    /// # Examples
    /// ```rust
    /// use vyxen::{Scene, Game, Vector2};
    ///
    /// let mut game = Game::new();
    ///
    /// let camera = game.get_camera_mut();
    /// assert!(camera.is_none());
    /// ```
    pub fn get_camera_mut(&mut self) -> Option<&mut Camera> {
        self.state.as_mut().map(|s| s.get_camera_mut())
    }

    /// Sets a new config
    ///
    /// # Examples
    /// ```rust
    /// use vyxen::{Scene, Game, WindowConfig};
    ///
    /// let mut game = Game::new();
    ///
    /// let mut conf = WindowConfig::new();
    /// conf.set_title("Foobar".to_string());
    ///
    /// game.set_config(conf);
    /// ```
    pub fn set_config(&mut self, config: WindowConfig) {
        self.ctx.config = config.clone();

        if let Some(state) = self.state.take() {
            let window = state.get_window().clone();

            let min_size = Size::Logical(LogicalSize::new(
                config.min_size.x.into(),
                config.min_size.y.into(),
            ));
            let max_size = Size::Logical(LogicalSize::new(
                config.max_size.x.into(),
                config.max_size.y.into(),
            ));
            let fullscreen = if config.fullscreen {
                Some(Fullscreen::Borderless(None))
            } else {
                None
            };

            window.set_min_inner_size(Some(min_size));
            window.set_title(&config.title);
            window.set_resizable(config.resizable);
            window.set_maximized(config.maximized);
            window.set_visible(config.visible);
            window.set_decorations(config.decorations);
            window.set_window_icon(Some(config.icon.clone()));
            window.set_fullscreen(fullscreen);

            #[cfg(target_os = "windows")]
            {
                use winit::platform::windows::WindowExtWindows;

                window.set_taskbar_icon(Some(config.icon.clone()));
            }

            if config.max_size.x.is_finite() && config.max_size.y.is_finite() {
                window.set_max_inner_size(Some(max_size));
            }

            if let Some(vector) = config.position {
                let position =
                    Position::Logical(LogicalPosition::new(vector.x.into(), vector.y.into()));
                window.set_outer_position(position);
            }

            #[cfg(not(target_arch = "wasm32"))]
            match crate::block_on(state.set_window_config(window, config)).unwrap() {
                Ok(s) => self.state = Some(s),
                Err(e) => {
                    if let Some(mut err) = self.on_error.take() {
                        err(self, e);
                        self.on_error = Some(err);
                    } else {
                        log::error!("{}", e);
                    }
                }
            }

            #[cfg(target_arch = "wasm32")]
            {
                if let Some(state) = self.state.take() {
                    let proxy = self.proxy.clone().unwrap();

                    wasm_bindgen_futures::spawn_local(async move {
                        match state.set_window_config(window, config).await {
                            Ok(s) => {
                                if proxy.send_event(GameEvent::State(Box::new(s))).is_err() {
                                    log::error!("Failed to send state event");
                                }
                            }
                            Err(e) => {
                                if proxy.send_event(GameEvent::Error(e)).is_err() {
                                    log::error!("Failed to send state event");
                                }
                            }
                        }
                    });
                }
            }
        }
    }

    /// Runs the game.
    ///
    /// Fields are:
    ///  - `Game` (the current game)
    ///  - `Context` (the current context)
    ///  - `Event` (the event that triggered the callback)
    ///  - `f32` (the delta time since the last frame redraw)
    ///
    /// # Examples
    /// ```rust, no_run
    /// use vyxen::{Scene, Game};
    ///
    /// let scene = Scene::new();
    ///
    /// let mut game = Game::new();
    ///
    /// game.load_scene(scene);
    ///
    /// game.run(|_, _, _, _| {
    ///     println!("callback"); // Called every frame
    /// });
    /// ```
    pub fn run<F>(mut self, callback: F) -> Result<(), CoreError>
    where
        F: FnMut(&mut Game, &Context, Event, f32) + 'static,
    {
        #[cfg(target_arch = "wasm32")]
        let event_loop: EventLoop<GameEvent> = EventLoop::with_user_event()
            .build()
            .map_err(|_| CoreError::EventLoopRecreation)?;

        #[cfg(not(target_arch = "wasm32"))]
        let event_loop: EventLoop<State> = EventLoop::with_user_event()
            .build()
            .map_err(|_| CoreError::EventLoopRecreation)?;

        #[cfg(target_arch = "wasm32")]
        {
            let proxy = Some(event_loop.create_proxy());
            self.proxy = proxy;
        }

        self.callback = Some(Box::new(callback));

        #[cfg(not(target_arch = "wasm32"))]
        {
            event_loop
                .run_app(&mut self)
                .map_err(|_| CoreError::EventLoopExecution)?;
        }
        #[cfg(target_arch = "wasm32")]
        {
            event_loop.spawn_app(self);
        }

        Ok(())
    }

    /// Runs the game without a callback.
    ///
    /// # Examples
    /// ```rust, no_run
    /// use vyxen::{Scene, Game};
    ///
    /// let scene = Scene::new();
    ///
    /// let mut game = Game::new();
    ///
    /// game.load_scene(scene);
    ///
    /// game.run_without_callback();
    /// ```
    #[allow(unused_mut)]
    pub fn run_without_callback(mut self) -> Result<(), CoreError> {
        #[cfg(target_arch = "wasm32")]
        let event_loop: EventLoop<GameEvent> = EventLoop::with_user_event()
            .build()
            .map_err(|_| CoreError::EventLoopRecreation)?;

        #[cfg(not(target_arch = "wasm32"))]
        let event_loop: EventLoop<State> = EventLoop::with_user_event()
            .build()
            .map_err(|_| CoreError::EventLoopRecreation)?;

        #[cfg(target_arch = "wasm32")]
        {
            let proxy = Some(event_loop.create_proxy());
            self.proxy = proxy;
        }

        #[cfg(not(target_arch = "wasm32"))]
        {
            event_loop
                .run_app(&mut self)
                .map_err(|_| CoreError::EventLoopExecution)?;
        }
        #[cfg(target_arch = "wasm32")]
        {
            event_loop.spawn_app(self);
        }

        Ok(())
    }

    /// Adds an error handler for when something errors during the event loop.
    ///
    /// # Examples
    /// ```rust
    /// use vyxen::{Game, inputs::KeyCode, error::Error};
    ///
    /// let mut game = Game::new();
    ///
    /// game.on_error(|game, error| {
    ///     println!("An error occurred: {}", error);
    /// });
    /// ```
    ///
    /// # Note
    ///
    /// For `on_error` to be processed correctly, the game must be first ran from `run` or `run_without_callback`.
    pub fn on_error<E>(&mut self, on_error: E)
    where
        E: FnMut(&mut Game, Error) + 'static,
    {
        self.on_error = Some(Box::new(on_error));
    }

    /// If a key has been pressed between the current frame and the last.
    ///
    /// # Examples
    /// ```rust
    /// use vyxen::{Game, inputs::KeyCode};
    ///
    /// let mut game = Game::new();
    ///
    /// assert!(!game.is_just_pressed(KeyCode::KeyH));
    /// ```
    ///
    /// # Note
    ///
    /// For `is_just_pressed` to be processed correctly, the game must be first ran from `run` or `run_without_callback`.
    pub fn is_just_pressed(&self, keycode: KeyCode) -> bool {
        self.ctx.inputs.just_pressed(keycode)
    }

    /// If a key has been released between the current frame and the last.
    ///
    /// # Examples
    /// ```rust
    /// use vyxen::{Game, inputs::KeyCode};
    ///
    /// let mut game = Game::new();
    ///
    /// assert!(!game.is_just_released(KeyCode::KeyH));
    /// ```
    ///
    /// # Note
    ///
    /// For `is_just_released` to be processed correctly, the game must be first ran from `run` or `run_without_callback`.
    pub fn is_just_released(&self, keycode: KeyCode) -> bool {
        self.ctx.inputs.just_released(keycode)
    }

    /// If a key is currently held.
    ///
    /// # Examples
    /// ```rust
    /// use vyxen::{Game, inputs::KeyCode};
    ///
    /// let mut game = Game::new();
    ///
    /// assert!(!game.is_held(KeyCode::KeyH));
    /// ```
    ///
    /// # Note
    ///
    /// For `is_held` to be processed correctly, the game must be first ran from `run` or `run_without_callback`.
    pub fn is_held(&self, keycode: KeyCode) -> bool {
        self.ctx.inputs.held(keycode)
    }

    /// The current mouse position.
    ///
    /// # Examples
    /// ```rust
    /// use vyxen::{Game, Vector2};
    ///
    /// let mut game = Game::new();
    ///
    /// assert_eq!(game.get_mouse_position(), Vector2::zero());
    /// ```
    ///
    /// # Note
    ///
    /// For `get_mouse_position` to be processed correctly,
    ///  - the game must be first ran from `run` or `run_without_callback`. If not, `Vector2::zero()` will be returned.
    ///  - the cursor position will only be updated when the cursor is in the window. If not, the most recent reported mouse position will be returned.
    pub fn get_mouse_position(&self) -> Vector2 {
        self.ctx.cursor_pos
    }

    /// Returns the delta time.
    ///
    /// # Examples
    /// ```rust
    /// use vyxen::Game;
    ///
    /// let mut game = Game::new();
    ///
    /// assert_eq!(game.get_last_dt(), 0.0); // initial value is 0.0
    /// ```
    pub fn get_last_dt(&self) -> f32 {
        self.dt
    }

    /// Returns the frames per second.
    ///
    /// # Examples
    /// ```rust
    /// use vyxen::Game;
    ///
    /// let mut game = Game::new();
    ///
    /// assert_eq!(game.get_fps(), None); // initial value is None
    /// ```
    ///
    /// # Note
    ///
    /// Returns `None` if the state is not initialized.
    pub fn get_fps(&self) -> Option<f32> {
        self.state.as_ref().map(|s| s.get_fps())
    }

    /// Converts screen coordinates to world coordinates
    ///
    /// # Examples
    /// ```rust
    /// use vyxen::{Game, Vector2};
    ///
    /// let mut game = Game::new();
    ///
    /// assert_eq!(game.screen_to_world(Vector2 { x: 500.0, y: 200.0 }), None);
    /// ```
    ///
    /// # Note
    ///
    /// Returns `None` if the state is not initialized.
    pub fn screen_to_world(&self, vector2: Vector2) -> Option<Vector2> {
        if let Some(camera) = self.get_camera() {
            let screen_center = Vector2 {
                x: camera.get_width(),
                y: camera.get_height(),
            } / 2.0;

            let res = camera.get_position() + (vector2 - screen_center) / camera.get_zoom();

            Some(Vector2 {
                x: res.x,
                y: -res.y,
            })
        } else {
            None
        }
    }

    /// Converts world coordinates to screen coordinates
    ///
    /// # Examples
    /// ```rust
    /// use vyxen::{Game, Vector2};
    ///
    /// let mut game = Game::new();
    ///
    /// assert_eq!(game.world_to_screen(Vector2 { x: 500.0, y: 200.0 }), None);
    /// ```
    ///
    /// # Note
    ///
    /// Returns `None` if the state is not initialized.
    pub fn world_to_screen(&self, vector2: Vector2) -> Option<Vector2> {
        if let Some(camera) = self.get_camera() {
            let screen_center = Vector2 {
                x: camera.get_width(),
                y: camera.get_height(),
            } / 2.0;

            let res = (vector2 - screen_center) * camera.get_zoom() + camera.get_position();

            Some(Vector2 {
                x: res.x,
                y: -res.y,
            })
        } else {
            None
        }
    }

    /// Lists all available audio devices.
    pub fn list_audio_devices() -> Vec<String> {
        AudioEngine::list_output_devices()
    }

    /// Sets the audio device to use.
    ///
    /// If `name` is `None`, the default device is used.
    ///
    /// # Errors
    ///
    /// Returns an error if the device cannot be set.
    ///
    /// # Examples
    ///
    /// ```rust
    /// use vyxen::Game;
    ///
    /// let mut game = Game::new(); // Using default device
    ///
    /// game.set_audio_device(Some("My Device")); // Plays audio on "My Device"
    ///
    /// game.set_audio_device(None); // Plays audio on default device
    /// ```
    pub fn set_audio_device(&mut self, name: Option<&str>) -> Result<(), Error> {
        match &mut self.audio {
            Some(engine) => engine.set_device(name),
            None => Ok(()),
        }
    }

    /// Plays a sound using default settings.
    ///
    /// This is equivalent to calling `play_sound_with` with `volume = 1.0` and `looping = false`.
    pub fn play_sound(&self, audio: &Audio) {
        if let Some(engine) = &self.audio {
            engine.handle().play(audio);
        }
    }

    /// Plays a sound with custom volume and looping settings.
    pub fn play_sound_with(
        &self,
        audio: &Audio,
        volume: f32,
        looping: bool,
    ) -> Option<SoundHandle> {
        self.audio
            .as_ref()
            .map(|e| e.handle().start_sound(audio, volume, looping))
    }

    /// Sets the master volume of the audio engine.
    pub fn set_master_volume(&self, v: f32) {
        if let Some(engine) = &self.audio {
            engine.set_master_volume(v);
        }
    }

    /// Stops all currently playing sounds.
    pub fn stop_all_sounds(&self) {
        if let Some(engine) = &self.audio {
            engine.stop_all();
        }
    }
}

#[cfg(target_arch = "wasm32")]
impl ApplicationHandler<GameEvent> for Game {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        let window = Arc::new(
            event_loop
                .create_window(self.ctx.config.clone().into())
                .unwrap(),
        );

        let config = self.ctx.config.clone();
        let proxy = self.proxy.clone().unwrap();

        wasm_bindgen_futures::spawn_local(async move {
            match State::new(window, config).await {
                Ok(state) => {
                    if proxy.send_event(GameEvent::State(Box::new(state))).is_err() {
                        log::error!("Failed to send state event");
                    }
                }
                Err(e) => {
                    if proxy.send_event(GameEvent::Error(e.into())).is_err() {
                        log::error!("Failed to send error event");
                    }
                }
            }
        });
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        _window_id: WindowId,
        event: WindowEvent,
    ) {
        if !self.audio_resumed {
            let is_gesture = matches!(
                event,
                WindowEvent::MouseInput {
                    state: ElementState::Pressed,
                    ..
                } | WindowEvent::KeyboardInput {
                    event: winit::event::KeyEvent {
                        state: ElementState::Pressed,
                        ..
                    },
                    ..
                } | WindowEvent::Touch(winit::event::Touch {
                    phase: winit::event::TouchPhase::Ended,
                    ..
                })
            );

            if is_gesture {
                if let Some(engine) = &self.audio {
                    match engine.resume() {
                        Ok(()) => self.audio_resumed = true,
                        Err(e) => log::error!("failed to resume audio: {e:?}"),
                    }
                }
            }
        }

        if let Some(mut callback) = self.callback.take() {
            let into: Event = match event {
                WindowEvent::MouseInput { state, button, .. } => {
                    Event::MouseInput(button.into(), state.into(), self.ctx.cursor_pos)
                }
                _ => event.clone().into(),
            };
            if into != Event::Unknown {
                let ctx = self.ctx.clone();
                callback(self, &ctx, into, self.dt);
            }

            self.callback = Some(callback);
        }

        match event {
            WindowEvent::Resized(physical_size) => {
                if physical_size.width == 0 || physical_size.height == 0 {
                    return;
                }

                if let Some(state) = &mut self.state {
                    state.resize(physical_size.width, physical_size.height);
                }
            }
            WindowEvent::RedrawRequested => {
                let now = Instant::now();
                let dt = (now - self.last_redraw).as_secs_f32();
                self.last_redraw = now;
                self.dt = dt;

                self.step(dt);

                self.ctx.inputs.begin_frame();

                if let (Some(engine), Some(scene)) = (&self.audio, &mut self.loaded_scene) {
                    let handle = engine.handle();
                    for node in scene.get_nodes_mut().values_mut() {
                        if let Some(src) = node.get_component_mut::<AudioSource>() {
                            src.sync(&handle);
                        }
                    }
                }

                if let (Some(engine), Some(scene)) = (&self.video, &self.loaded_scene) {
                    let handle = engine.handle();
                    let max_video_dim = self
                        .state
                        .as_ref()
                        .map(|s| s.max_video_texture_dim())
                        .unwrap_or(2048);

                    for node in scene.get_nodes().values() {
                        if let Some(sprite) = node.get_component::<Sprite>() {
                            if let ElementType::Video(video) = sprite.get_element_type() {
                                handle.sync_video(video, max_video_dim);
                            }
                        }
                        if let Some(ui) = node.get_component::<UiElement>() {
                            if let ElementType::Video(video) = ui.get_element_type() {
                                handle.sync_video(video, max_video_dim);
                            }
                        }
                    }
                }

                if let Some(state) = &mut self.state {
                    if let Some(scene) = &self.loaded_scene {
                        match state.update(scene.get_nodes()) {
                            Ok(_) => {}
                            Err(e) => {
                                if let Some(mut err) = self.on_error.take() {
                                    err(self, e);
                                    self.on_error = Some(err);
                                } else {
                                    log::error!("{}", e);
                                }
                                return;
                            }
                        }
                    }

                    match state.render() {
                        Ok(_) => {}
                        Err(e) => {
                            if let Some(mut err) = self.on_error.take() {
                                err(self, e.into());
                                self.on_error = Some(err);
                            } else {
                                log::error!("{}", e);
                            }
                        }
                    }
                }
            }
            WindowEvent::KeyboardInput { event, .. } => {
                if let PhysicalKey::Code(code) = event.physical_key {
                    match event.state {
                        ElementState::Pressed => self.ctx.inputs.key_pressed(code.into()),
                        ElementState::Released => self.ctx.inputs.key_released(code.into()),
                    }
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.ctx.cursor_pos = Vector2 {
                    x: position.x as f32,
                    y: position.y as f32,
                }
            }
            WindowEvent::CloseRequested => {
                event_loop.exit();
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let Some(state) = &self.state else { return };

        match self.ctx.config.frame_cap {
            FrameCap::Capped(target_fps) if target_fps > 0 => {
                let frame_duration = Duration::from_secs_f32(1.0 / target_fps as f32);
                let now = Instant::now();

                if now >= self.next_frame_time {
                    self.next_frame_time = now + frame_duration;
                    state.get_window().request_redraw();
                }

                event_loop.set_control_flow(ControlFlow::WaitUntil(self.next_frame_time));
            }
            _ => {
                event_loop.set_control_flow(ControlFlow::Wait);
                state.get_window().request_redraw();
            }
        }
    }

    fn user_event(&mut self, _event_loop: &ActiveEventLoop, event: GameEvent) {
        match event {
            GameEvent::State(mut state) => {
                state.get_window().request_redraw();
                state.resize(
                    state.get_window().inner_size().width,
                    state.get_window().inner_size().height,
                );
                self.state = Some(*state);
            }
            GameEvent::Error(error) => {
                if let Some(mut err) = self.on_error.take() {
                    err(self, error);
                    self.on_error = Some(err);
                } else {
                    log::error!("{}", error);
                }
            }
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl ApplicationHandler<State> for Game {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        let window = Arc::new(
            event_loop
                .create_window(self.ctx.config.clone().into())
                .unwrap(),
        );

        let mut state = match crate::block_on(State::new(window, self.ctx.config.clone())).unwrap()
        {
            Ok(state) => state,
            Err(e) => {
                if let Some(mut err) = self.on_error.take() {
                    err(self, e.into());
                    self.on_error = Some(err);
                } else {
                    log::error!("{}", e);
                }
                return;
            }
        };
        state.resize(
            state.get_window().inner_size().width,
            state.get_window().inner_size().height,
        );
        self.state = Some(state);
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        _window_id: WindowId,
        event: WindowEvent,
    ) {
        if let Some(mut callback) = self.callback.take() {
            let into: Event = match event {
                WindowEvent::MouseInput { state, button, .. } => {
                    Event::MouseInput(button.into(), state.into(), self.ctx.cursor_pos)
                }
                _ => event.clone().into(),
            };
            if into != Event::Unknown {
                let ctx = self.ctx.clone();
                callback(self, &ctx, into, self.dt);
            }

            self.callback = Some(callback);
        }

        match event {
            WindowEvent::Resized(physical_size) => {
                if physical_size.width == 0 || physical_size.height == 0 {
                    return;
                }

                if let Some(state) = &mut self.state {
                    state.resize(physical_size.width, physical_size.height);
                }
            }
            WindowEvent::RedrawRequested => {
                let now = Instant::now();
                let dt = (now - self.last_redraw).as_secs_f32();
                self.last_redraw = now;
                self.dt = dt;

                self.step(dt);

                self.ctx.inputs.begin_frame();

                if let (Some(engine), Some(scene)) = (&self.audio, &mut self.loaded_scene) {
                    let handle = engine.handle();
                    for node in scene.get_nodes_mut().values_mut() {
                        if let Some(src) = node.get_component_mut::<AudioSource>() {
                            src.sync(&handle);
                        }
                    }
                }

                if let (Some(engine), Some(scene)) = (&self.video, &self.loaded_scene) {
                    let handle = engine.handle();
                    let max_video_dim = self
                        .state
                        .as_ref()
                        .map(|s| s.max_video_texture_dim())
                        .unwrap_or(2048);

                    for node in scene.get_nodes().values() {
                        if let Some(sprite) = node.get_component::<Sprite>() {
                            if let ElementType::Video(video) = sprite.get_element_type() {
                                handle.sync_video(video, max_video_dim);
                            }
                        }
                        if let Some(ui) = node.get_component::<UiElement>() {
                            if let ElementType::Video(video) = ui.get_element_type() {
                                handle.sync_video(video, max_video_dim);
                            }
                        }
                    }
                }

                if let Some(state) = &mut self.state {
                    if let Some(scene) = &self.loaded_scene {
                        match state.update(scene.get_nodes()) {
                            Ok(_) => {}
                            Err(e) => {
                                if let Some(mut err) = self.on_error.take() {
                                    err(self, e);
                                    self.on_error = Some(err);
                                } else {
                                    log::error!("{}", e);
                                }
                                return;
                            }
                        }
                    }

                    match state.render() {
                        Ok(_) => {}
                        Err(e) => {
                            if let Some(mut err) = self.on_error.take() {
                                err(self, e.into());
                                self.on_error = Some(err);
                            } else {
                                log::error!("{}", e);
                            }
                        }
                    }
                }
            }
            WindowEvent::KeyboardInput { event, .. } => {
                if let PhysicalKey::Code(code) = event.physical_key {
                    match event.state {
                        ElementState::Pressed => self.ctx.inputs.key_pressed(code.into()),
                        ElementState::Released => self.ctx.inputs.key_released(code.into()),
                    }
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.ctx.cursor_pos = Vector2 {
                    x: position.x as f32,
                    y: position.y as f32,
                }
            }
            WindowEvent::CloseRequested => {
                event_loop.exit();
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let Some(state) = &self.state else { return };

        match self.ctx.config.frame_cap {
            FrameCap::Capped(target_fps) if target_fps > 0 => {
                let frame_duration = Duration::from_secs_f32(1.0 / target_fps as f32);
                let now = Instant::now();

                if now >= self.next_frame_time {
                    self.next_frame_time = now + frame_duration;
                    state.get_window().request_redraw();
                }

                event_loop.set_control_flow(ControlFlow::WaitUntil(self.next_frame_time));
            }
            _ => {
                event_loop.set_control_flow(ControlFlow::Poll);
                state.get_window().request_redraw();
            }
        }
    }
}

/// The context of the game.
#[derive(Clone)]
pub struct Context {
    pub inputs: Inputs,
    pub cursor_pos: Vector2,
    pub config: WindowConfig,
    pub audio: Option<AudioHandle>,
}

impl Context {
    /// If a key is currently held.
    pub fn is_held(&self, keycode: KeyCode) -> bool {
        self.inputs.held(keycode)
    }

    /// If a key has been pressed between the current frame and the last.
    pub fn is_just_pressed(&self, keycode: KeyCode) -> bool {
        self.inputs.just_pressed(keycode)
    }

    /// If a key has been released between the current frame and the last.
    pub fn is_just_released(&self, keycode: KeyCode) -> bool {
        self.inputs.just_released(keycode)
    }

    /// Plays a sound using default settings.
    ///
    /// This is equivalent to calling `play_sound_with` with `volume = 1.0` and `looping = false`.
    pub fn play_sound(&self, audio: &Arc<Audio>) {
        if let Some(a) = &self.audio {
            a.play(audio);
        }
    }

    /// Plays a sound with custom volume and looping settings.
    pub fn play_sound_with(
        &self,
        audio: &Arc<Audio>,
        volume: f32,
        looping: bool,
    ) -> Option<SoundHandle> {
        self.audio
            .as_ref()
            .map(|a| a.start_sound(audio, volume, looping))
    }
}

/// Window Events.
/// Retuned from a callback in `Game`.
#[derive(Debug, Clone, PartialEq, PartialOrd)]
pub enum Event {
    /// Change of window size
    Resized(Vector2),
    /// Window movement
    Moved(Vector2),
    /// Close Request
    CloseRequested,
    /// Window closing
    Destroyed,
    /// A file dropped on the window
    DroppedFile(PathBuf),
    /// A file hovered on the window
    HoveredFile(PathBuf),
    /// A file was hovered, and moved from the window
    HoveredFileCancelled,
    /// Window gained focus
    Focused,
    /// Window lost focus
    Unfocused,
    /// Keyboard input
    KeyboardInput(KeyCode, KeyState),
    /// Cursor movement
    CursorMoved(Vector2),
    /// Cursor entered the window
    CursorEntered,
    /// Cursor exited the window
    CursorExited,
    /// Cursor mouse wheel movement
    MouseWheel(Vector2, TouchPhase),
    /// Cursor input
    MouseInput(MouseInput, KeyState, Vector2),
    /// Two-finger pinch gesture
    /// MacOS and iOS only.
    PinchGesture(f64),
    /// Pan gesture
    /// MacOS and iOS only.
    PanGesture(Vector2),
    /// Double tap gesture
    /// MacOS and iOS only.
    DoubleTapGesture,
    /// Two-finger rotation gesture
    /// MacOS and iOS only.
    RotationGesture(f32),
    /// Touchpad pressure, including stage.
    /// MacOS only.
    TouchpadPressure(f32, i64),
    /// Touch input
    Touch(Vector2, TouchPhase),
    /// Window moved across screens with different DPIs.
    ScaleChanged(f64),
    /// Window hidden behind another.
    Occluded,
    /// Window became visible
    Visible,
    /// Window should be redrawn
    RedrawRequested,

    Unknown,
}

impl From<WindowEvent> for Event {
    fn from(value: WindowEvent) -> Self {
        match value {
            WindowEvent::Resized(physical) => Self::Resized(Vector2 {
                x: physical.width as f32,
                y: physical.height as f32,
            }),
            WindowEvent::Moved(physical) => Self::Moved(Vector2 {
                x: physical.x as f32,
                y: physical.y as f32,
            }),
            WindowEvent::CloseRequested => Self::CloseRequested,
            WindowEvent::Destroyed => Self::Destroyed,
            WindowEvent::DroppedFile(path) => Self::DroppedFile(path),
            WindowEvent::HoveredFile(path) => Self::HoveredFile(path),
            WindowEvent::HoveredFileCancelled => Self::HoveredFileCancelled,
            WindowEvent::Focused(true) => Self::Focused,
            WindowEvent::Focused(false) => Self::Unfocused,
            WindowEvent::CursorEntered { .. } => Self::CursorEntered,
            WindowEvent::CursorLeft { .. } => Self::CursorExited,
            WindowEvent::PinchGesture { delta, .. } => Self::PinchGesture(delta),
            WindowEvent::PanGesture { delta, .. } => Self::PanGesture(Vector2 {
                x: delta.x,
                y: delta.y,
            }),
            WindowEvent::DoubleTapGesture { .. } => Self::DoubleTapGesture,
            WindowEvent::RotationGesture { delta, .. } => Self::RotationGesture(delta),
            WindowEvent::TouchpadPressure {
                pressure, stage, ..
            } => Self::TouchpadPressure(pressure, stage),
            WindowEvent::Touch(touch) => Self::Touch(
                Vector2 {
                    x: touch.location.x as f32,
                    y: touch.location.y as f32,
                },
                touch.phase.into(),
            ),
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                Self::ScaleChanged(scale_factor)
            }
            WindowEvent::Occluded(true) => Self::Occluded,
            WindowEvent::Occluded(false) => Self::Visible,
            WindowEvent::RedrawRequested => Self::RedrawRequested,
            WindowEvent::KeyboardInput { event, .. } => match event.physical_key {
                PhysicalKey::Code(code) => Self::KeyboardInput(code.into(), event.state.into()),
                PhysicalKey::Unidentified(_) => Self::Unknown,
            },
            WindowEvent::CursorMoved { position, .. } => Self::CursorMoved(Vector2 {
                x: position.x as f32,
                y: position.y as f32,
            }),
            WindowEvent::MouseWheel { delta, phase, .. } => Self::MouseWheel(
                match delta {
                    MouseScrollDelta::LineDelta(x, y) => Vector2 { x, y },
                    MouseScrollDelta::PixelDelta(pos) => Vector2 {
                        x: pos.x as f32,
                        y: pos.y as f32,
                    },
                },
                phase.into(),
            ),
            _ => Self::Unknown,
        }
    }
}
