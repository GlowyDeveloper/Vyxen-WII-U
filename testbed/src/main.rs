#![no_std]
#![no_main]

extern crate alloc;

pub mod init;

use alloc::{ffi::CString, format, vec, vec::Vec};
use core::{cell::RefCell, ffi::c_char, mem::MaybeUninit};

use cafe_sys::{
    coreinit::{
        cache, debug,
        foreground::ready_to_release,
        screen::{self, Screen},
        time::{DateTime, get_time, ticks_to_calendar_time, wait_microseconds},
    },
    proc_ui::{self, Status},
};
use log::{LevelFilter, Log, Metadata, Record};

unsafe extern "C" fn save_callback() {
    unsafe {
        ready_to_release();
    }
}

pub fn init_proc_ui() {
    unsafe {
        proc_ui::init(Some(save_callback));
    }
}

unsafe fn proc_ui_running() -> bool {
    unsafe {
        match proc_ui::process_messages(1) {
            Status::EXITING => false,
            Status::RELEASE_FOREGROUND => {
                proc_ui::draw_done_release();
                true
            }
            _ => true,
        }
    }
}

pub struct ScreenConsole {
    tv_buf: Vec<ScreenBlock>,
    drc_buf: Vec<ScreenBlock>,
    tv_size: u32,
    drc_size: u32,
    lines: Vec<CString>,
}

impl ScreenConsole {
    const MAX_LINES: usize = 16;

    pub unsafe fn init() -> Self {
        unsafe {
            screen::init();

            let tv_size = screen::get_buffer_size(Screen::Tv);
            let drc_size = screen::get_buffer_size(Screen::Drc);

            let block = ScreenBlock([0; 256]);
            let mut tv_buf = vec![block; tv_size.div_ceil(256) as usize];
            let mut drc_buf = vec![block; drc_size.div_ceil(256) as usize];

            screen::set_buffer(Screen::Tv, tv_buf.as_mut_ptr().cast());
            screen::set_buffer(Screen::Drc, drc_buf.as_mut_ptr().cast());

            screen::enable(Screen::Tv, 1);
            screen::enable(Screen::Drc, 1);

            let mut console = Self {
                tv_buf,
                drc_buf,
                tv_size,
                drc_size,
                lines: Vec::with_capacity(Self::MAX_LINES),
            };

            for _ in 0..2 {
                screen::clear_buffer(Screen::Tv, 0);
                screen::clear_buffer(Screen::Drc, 0);
                console.flip();
            }

            console
        }
    }

    pub fn println(&mut self, msg: &str) {
        if self.lines.len() >= Self::MAX_LINES {
            self.lines.remove(0);
        }
        if let Ok(c_str) = CString::new(msg) {
            self.lines.push(c_str);
        }
    }

    pub unsafe fn draw(&mut self) {
        unsafe {
            screen::clear_buffer(Screen::Tv, 0);
            screen::clear_buffer(Screen::Drc, 0);

            for (row, line) in self.lines.iter().enumerate() {
                let ptr = line.as_ptr() as *const c_char;
                screen::put_font(Screen::Tv, 0, row as u32, ptr);
                screen::put_font(Screen::Drc, 0, row as u32, ptr);
            }

            self.flip();
        }
    }

    unsafe fn flip(&mut self) {
        unsafe {
            cache::dc_flush_range(self.tv_buf.as_mut_ptr().cast(), self.tv_size);
            cache::dc_flush_range(self.drc_buf.as_mut_ptr().cast(), self.drc_size);
            screen::flip_buffers(Screen::Tv);
            screen::flip_buffers(Screen::Drc);
        }
    }
}

impl Drop for ScreenConsole {
    fn drop(&mut self) {
        unsafe {
            screen::shutdown();
        }
    }
}

struct CafeLogger {
    console: RefCell<Option<ScreenConsole>>,
}

unsafe impl Send for CafeLogger {}
unsafe impl Sync for CafeLogger {}

static LOGGER: CafeLogger = CafeLogger {
    console: RefCell::new(None),
};

impl Log for CafeLogger {
    fn enabled(&self, _metadata: &Metadata) -> bool {
        true
    }

    fn log(&self, record: &Record) {
        if !self.enabled(record.metadata()) {
            return;
        }

        let line = format!("[{}] {}", record.level(), record.args());

        if let Ok(c_line) = CString::new(line.as_str()) {
            unsafe {
                debug::report(c"%s\n".as_ptr(), c_line.as_ptr());
            }
        }

        if let Ok(mut guard) = self.console.try_borrow_mut() {
            if let Some(console) = guard.as_mut() {
                console.println(&line);
            }
        }
    }

    fn flush(&self) {
        if let Ok(mut guard) = self.console.try_borrow_mut() {
            if let Some(console) = guard.as_mut() {
                unsafe {
                    console.draw();
                }
            }
        }
    }
}

pub unsafe fn init_logger(max_level: LevelFilter) {
    unsafe {
        *LOGGER.console.borrow_mut() = Some(ScreenConsole::init());
    }
    let _ = log::set_logger(&LOGGER);
    log::set_max_level(max_level);
}

pub unsafe fn free_logger() {
    *LOGGER.console.borrow_mut() = None;
}

unsafe extern "C" fn main() -> i32 {
    unsafe {
        init_proc_ui();
        init_logger(log::LevelFilter::Info);

        log::info!("Hello World!");
        log::logger().flush();

        let mut last_tm_sec = -1;
        while proc_ui_running() {
            let mut tm = MaybeUninit::<DateTime>::uninit();
            ticks_to_calendar_time(get_time(), tm.as_mut_ptr());
            let tm = tm.assume_init();

            if tm.sec != last_tm_sec {
                log::info!(
                    "{}/{}/{} {}:{}:{} I'm still here",
                    tm.mday,
                    tm.mon + 1,
                    tm.year,
                    tm.hour,
                    tm.min,
                    tm.sec
                );
                last_tm_sec = tm.sec;
            }

            log::logger().flush();
            wait_microseconds(16_000);
        }

        log::info!("Exiting... good bye.");
        log::logger().flush();
        wait_microseconds(500_000);

        free_logger();
        proc_ui::shutdown();
    }

    0
}

#[derive(Clone, Copy)]
#[repr(C, align(256))]
struct ScreenBlock([u8; 256]);

#[cfg(false)]
fn main() {
    use vyxen::{AudioBus, prelude::*};

    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("debug")).init();

    let speed = 200.0;

    let mut game = Game::new();
    let mut scene = Scene::new();

    let mut sprite1 = Sprite::with_texture(load_data(include_bytes!("test-img.png")).unwrap());
    sprite1.set_shape(Box::new(200.0, 200.0));

    let mut node1 = Node::new("Foo".to_string());
    node1.add_component(sprite1);
    node1.set_is_static(true);
    scene.add_node(node1);

    let mut texture2 = load_data::<Texture>(include_bytes!("test-img.png")).unwrap();
    texture2.set_tint(Color::from_rgb(1.0, 0.0, 0.0));

    let mut sprite2 = Sprite::with_texture(texture2);
    sprite2.set_shape(Box::new(100.0, 100.0));

    let mut node2 = Node::new("Foo2".to_string());
    node2.add_component(sprite2);
    node2.set_is_static(true);
    node2.set_physics_process(move |node, _, dt, ctx| {
        let speed = speed * dt;
        if ctx.is_held(KeyCode::ArrowUp) {
            node.move_by(Vector2 { x: 0.0, y: speed });
        }
        if ctx.is_held(KeyCode::ArrowLeft) {
            node.move_by(Vector2 { x: -speed, y: 0.0 });
        }
        if ctx.is_held(KeyCode::ArrowDown) {
            node.move_by(Vector2 { x: 0.0, y: -speed });
        }
        if ctx.is_held(KeyCode::ArrowRight) {
            node.move_by(Vector2 { x: speed, y: 0.0 });
        }
    });
    scene.add_node(node2);

    let mut ui3 =
        UiElement::with_texture(load_data(include_bytes!("../../docs/Example-2.png")).unwrap());
    ui3.set_shape(Box::new(100.0, 100.0));

    let mut node3 = Node::new("Bar".to_string());
    node3.add_component(ui3);
    node3.move_to(Vector2 { x: 100.0, y: 100.0 });
    node3.set_is_static(true);
    scene.add_node(node3);

    let mut texture4 = load_data::<Texture>(include_bytes!("../../docs/Example-2.png")).unwrap();
    texture4.set_tint(Color::from_rgb(0.0, 1.0, 0.0));

    let mut ui4 = UiElement::with_texture(texture4);
    ui4.set_shape(Box::new(100.0, 100.0));

    let mut node4 = Node::new("FooBar".to_string());
    node4.add_component(ui4);
    node4.move_to(Vector2 { x: 250.0, y: 100.0 });
    node4.set_is_static(true);
    scene.add_node(node4);

    let mut text5 = Text::new(
        "Hello World!".to_string(),
        load_data(include_bytes!("Roboto-Bold.ttf")).unwrap(),
        64.0,
    );
    text5.set_tint(Color::from_rgb(0.0, 0.0, 1.0));

    let mut ui5 = Sprite::new();
    ui5.set_element_type(ElementType::Text(text5));
    let mut node5 = Node::new("Bar2".to_string());
    node5.add_component(ui5);
    node5.move_to(Vector2 { x: 200.0, y: 200.0 });
    node5.set_is_static(true);
    scene.add_node(node5);

    let mut sprite6 = Sprite::with_color(CYAN);
    sprite6.set_shape(Circle::new(10.0));
    let mut node6 = Node::new("Bar3".to_string());
    node6.move_to(Vector2 { x: 300.0, y: 100.0 });
    node6.add_component(sprite6);
    node6.set_is_static(true);
    scene.add_node(node6);

    let mut ui7 = UiElement::with_color(GRAY);
    ui7.set_shape(Circle::new(50.0));

    let mut node7 = Node::new("Bar".to_string());
    node7.add_component(ui7);
    node7.move_to(Vector2 { x: 100.0, y: 300.0 });
    node7.set_is_static(true);
    scene.add_node(node7);

    let mut texture8 = load_data::<Texture>(include_bytes!("test-img.png")).unwrap();
    texture8.set_grayscale(true);

    let mut ui8 = UiElement::with_texture(texture8);
    ui8.set_shape(Box::new(100.0, 100.0));

    let mut node8 = Node::new("Foo8".to_string());
    node8.add_component(ui8);
    node8.move_to(Vector2 { x: 100.0, y: 200.0 });
    node8.set_is_static(true);
    scene.add_node(node8);

    let mut texture9 = load_data::<Texture>(include_bytes!("test-img.png")).unwrap();
    texture9.set_invert(true);

    let mut ui9 = UiElement::with_texture(texture9);
    ui9.set_shape(Box::new(100.0, 100.0));

    let mut node9 = Node::new("Foo9".to_string());
    node9.add_component(ui9);
    node9.move_to(Vector2 { x: 250.0, y: 200.0 });
    node9.set_is_static(true);
    scene.add_node(node9);

    let video10 = load_data::<Video>(include_bytes!("video.mp4")).unwrap();
    video10.play();
    video10.set_audio_bus(Arc::new(AudioBus::new()));
    //video10.set_looping(true);

    let mut ui10 = UiElement::with_video(video10);
    ui10.set_shape(Box::new(100.0, 100.0));

    let mut node10 = Node::new("Foo10".to_string());
    node10.add_component(ui10);
    node10.move_to(Vector2 { x: 100.0, y: 400.0 });
    node10.set_is_static(true);
    node10.set_id(11);
    scene.add_node(node10);

    let ui_fps = UiElement::with_text(
        format!("FPS: {}", game.get_fps().unwrap_or_default().round()),
        load_data(include_bytes!("Roboto-Bold.ttf")).unwrap(),
        32.0,
    );
    let mut fps = Node::new("FPS".to_string());
    fps.add_component(ui_fps);
    fps.move_to(Vector2 { x: 100.0, y: 560.0 });
    fps.set_is_static(true);
    fps.set_id(50);
    scene.add_node(fps);

    game.load_scene(scene);

    let mut window_config = WindowConfig::new();
    window_config.set_debug(false);
    window_config.set_frame_cap(FrameCap::Uncapped);

    game.set_config(window_config);

    game.on_error(|_, err| {
        eprintln!("{:?}", err);
    });

    let _ = game.run(move |game, _, _, dt| {
        let speed = speed * dt;
        if game.is_held(KeyCode::KeyW) {
            let cam_pos = game.get_camera().unwrap().get_position();
            game.get_camera_mut()
                .unwrap()
                .set_position(cam_pos + Vector2 { x: 0.0, y: speed });
        }
        if game.is_held(KeyCode::KeyA) {
            let cam_pos = game.get_camera().unwrap().get_position();
            game.get_camera_mut()
                .unwrap()
                .set_position(cam_pos + Vector2 { x: -speed, y: 0.0 });
        }
        if game.is_held(KeyCode::KeyS) {
            let cam_pos = game.get_camera().unwrap().get_position();
            game.get_camera_mut()
                .unwrap()
                .set_position(cam_pos + Vector2 { x: 0.0, y: -speed });
        }
        if game.is_held(KeyCode::KeyD) {
            let cam_pos = game.get_camera().unwrap().get_position();
            game.get_camera_mut()
                .unwrap()
                .set_position(cam_pos + Vector2 { x: speed, y: 0.0 });
        }

        if game.is_held(KeyCode::KeyL) {
            for i in 0..10_000_u64 {
                for j in 0..10_000_u64 {
                    std::hint::black_box(i.wrapping_mul(j));
                }
            }
        }

        if game.is_just_pressed(KeyCode::KeyI) {
            game.stop_all_sounds();
        }

        if game.is_just_pressed(KeyCode::KeyO) {
            game.play_sound(&load_data(include_bytes!("sound.ogg")).unwrap());
        }

        if game.is_just_pressed(KeyCode::KeyU) {
            game.play_sound_with(&load_data(include_bytes!("sound.ogg")).unwrap(), 1.0, true);
        }

        if game.is_just_pressed(KeyCode::KeyZ) {
            if let Some(element) = game
                .get_scene_mut()
                .unwrap()
                .get_node_mut(11)
                .unwrap()
                .get_component_mut::<UiElement>()
            {
                if let ElementType::Video(video) = element.get_element_type_mut() {
                    let bus = video.get_audio_bus().unwrap();
                    bus.set_volume(bus.get_volume() + 0.1);
                }
            }
        }

        if game.is_just_pressed(KeyCode::KeyX) {
            if let Some(element) = game
                .get_scene_mut()
                .unwrap()
                .get_node_mut(11)
                .unwrap()
                .get_component_mut::<UiElement>()
            {
                if let ElementType::Video(video) = element.get_element_type_mut() {
                    let bus = video.get_audio_bus().unwrap();
                    bus.set_volume(bus.get_volume() - 0.1);
                }
            }
        }

        let fps = game.get_fps().unwrap_or_default().round();
        if let Some(element) = game
            .get_scene_mut()
            .unwrap()
            .get_node_mut(50)
            .unwrap()
            .get_component_mut::<UiElement>()
        {
            if let ElementType::Text(mut text) = element.get_element_type().clone() {
                text.set_text(format!("FPS: {}", fps));
                element.set_element_type(ElementType::Text(text));
            }
        }
    });
}
