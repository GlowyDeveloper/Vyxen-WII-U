#![no_std]
#![no_main]

extern crate alloc;

pub mod init;
pub mod shaders_ffi;

use alloc::{collections::VecDeque, ffi::CString, format, string::String};
use cafe_sys::{
    coreinit::{debug},
    padscore::{kpad, wpad},
    proc_ui::{self, Status},
    vpad,
};
use core::{
    cell::RefCell,
    ffi::{c_char, c_void},
    mem::MaybeUninit,
};
use log::{LevelFilter, Log, Metadata, Record};

use crate::shaders_ffi::*;
use font8x8::legacy::BASIC_LEGACY;

struct CafeLogger {
    lines: RefCell<VecDeque<String>>,
}

unsafe impl Send for CafeLogger {}
unsafe impl Sync for CafeLogger {}

static LOGGER: CafeLogger = CafeLogger {
    lines: RefCell::new(VecDeque::new()),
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
                WHBLogPrint(c_line.as_ptr());
            }
        }

        if let Ok(mut lines) = self.lines.try_borrow_mut() {
            if lines.len() >= MAX_LINES {
                lines.pop_front();
            }
            lines.push_back(line);
        }
    }

    fn flush(&self) {}
}

const SHADER: &[u8] = include_bytes!("precompiled_shaders/triangle.gsh");

const POSITION_DATA: [f32; 16] = [
    0.5, -0.5, 0.0, 1.0, 0.0, 0.5, 0.0, 1.0, -0.5, -0.5, 1.0, 1.0, 0.0, 0.0, 0.0, 0.0,
];
const COLOR_DATA: [f32; 16] = [
    1.0, 0.0, 0.0, 1.0, 0.0, 1.0, 0.0, 1.0, 0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 0.0, 0.0,
];

const MAX_LINES: usize = 16;

const WIDTH: f32 = 854.0;
const HEIGHT: f32 = 480.0;
const SCALE: usize = 2;
const COLUMNS: usize = 52;
const MAX_VERTICES: usize = 96_000;

unsafe fn create_text_buffer() -> GX2RBuffer {
    let mut buffer = GX2RBuffer {
        flags: GX2R_RESOURCE_BIND_VERTEX_BUFFER
            | GX2R_RESOURCE_USAGE_CPU_READ
            | GX2R_RESOURCE_USAGE_CPU_WRITE
            | GX2R_RESOURCE_USAGE_GPU_READ,
        elem_size: 16,
        elem_count: MAX_VERTICES as u32,
        buffer: core::ptr::null_mut::<c_void>(),
    };
    let ok = unsafe { GX2RCreateBuffer(&mut buffer) };
    assert!(ok != 0, "failed to create text buffer");
    buffer
}

struct Triangle {
    shader_group: WHBGfxShaderGroup,
    color_buffer: GX2RBuffer,
    position_buffer: GX2RBuffer,
    pub drc_log: bool,
    text_positions: GX2RBuffer,
    text_colors: GX2RBuffer,
}

impl Triangle {
    pub unsafe fn new() -> Self {
        unsafe {
            log::info!("Creating shader groups");
            log::logger().flush();

            let mut shader_group = MaybeUninit::<WHBGfxShaderGroup>::uninit();
            let ok = WHBGfxLoadGFDShaderGroup(
                shader_group.as_mut_ptr(),
                0,
                SHADER.as_ptr() as *const c_void,
            );
            assert!(ok != 0, "failed to load shader group");
            let mut shader_group = shader_group.assume_init();

            let c_str = CString::new("_p2vs_location1").unwrap();
            let ok = WHBGfxInitShaderAttribute(
                &mut shader_group as *mut WHBGfxShaderGroup,
                c_str.as_ptr() as *const c_char,
                0,
                0,
                GX2_ATTRIB_FORMAT_FLOAT_32_32_32_32,
            );
            assert!(ok != 0, "shader attribute not found");
            let c_str = CString::new("_p2vs_location0").unwrap();
            let ok = WHBGfxInitShaderAttribute(
                &mut shader_group as *mut WHBGfxShaderGroup,
                c_str.as_ptr() as *const c_char,
                1,
                0,
                GX2_ATTRIB_FORMAT_FLOAT_32_32_32_32,
            );
            assert!(ok != 0, "shader attribute not found");
            WHBGfxInitFetchShader(&mut shader_group as *mut WHBGfxShaderGroup);

            log::info!("Uploading vertex positions");
            log::logger().flush();

            let mut position_buffer = GX2RBuffer {
                flags: GX2R_RESOURCE_BIND_VERTEX_BUFFER
                    | GX2R_RESOURCE_USAGE_CPU_READ
                    | GX2R_RESOURCE_USAGE_CPU_WRITE
                    | GX2R_RESOURCE_USAGE_GPU_READ,
                elem_size: 16,
                elem_count: 3,
                buffer: core::ptr::null_mut(),
            };

            GX2RCreateBuffer(&mut position_buffer as *mut GX2RBuffer);
            let pos_upload_buffer = GX2RLockBufferEx(&mut position_buffer as *mut GX2RBuffer, 0);
            pos_upload_buffer.copy_from(POSITION_DATA.as_ptr() as *const c_void, 48);
            GX2RUnlockBufferEx(&mut position_buffer as *mut GX2RBuffer, 0);

            log::info!("Uploading vertex colors");
            log::logger().flush();

            let mut color_buffer = GX2RBuffer {
                flags: GX2R_RESOURCE_BIND_VERTEX_BUFFER
                    | GX2R_RESOURCE_USAGE_CPU_READ
                    | GX2R_RESOURCE_USAGE_CPU_WRITE
                    | GX2R_RESOURCE_USAGE_GPU_READ,
                elem_size: 16,
                elem_count: 3,
                buffer: core::ptr::null_mut(),
            };

            GX2RCreateBuffer(&mut color_buffer as *mut GX2RBuffer);
            let col_upload_buffer = GX2RLockBufferEx(&mut color_buffer as *mut GX2RBuffer, 0);
            col_upload_buffer.copy_from(COLOR_DATA.as_ptr() as *const c_void, 48);
            GX2RUnlockBufferEx(&mut color_buffer as *mut GX2RBuffer, 0);

            let text_positions = create_text_buffer();
            let mut text_colors = create_text_buffer();

            let data = GX2RLockBufferEx(&mut text_colors, 0).cast::<[f32; 4]>();
            for i in 0..MAX_VERTICES {
                data.add(i).write([1.0; 4]);
            }
            GX2RUnlockBufferEx(&mut text_colors, 0);

            Self {
                shader_group,
                color_buffer,
                position_buffer,
                drc_log: false,
                text_positions,
                text_colors,
            }
        }
    }

    pub unsafe fn destroy(mut self) {
        log::info!("Destroying buffers");
        log::logger().flush();

        unsafe {
            GX2RDestroyBufferEx(&mut self.position_buffer as *mut GX2RBuffer, 0);
            GX2RDestroyBufferEx(&mut self.color_buffer as *mut GX2RBuffer, 0);
            GX2RDestroyBufferEx(&mut self.text_positions, 0);
            GX2RDestroyBufferEx(&mut self.text_colors, 0);
        }
    }

    pub unsafe fn draw(&mut self) {
        unsafe {
            log::trace!("Updating colors");
            log::logger().flush();

            let colors = GX2RLockBufferEx(&mut self.color_buffer, 0).cast::<f32>();
            colors.write(1.0);
            let current = colors.add(1).read();
            colors
                .add(1)
                .write(if current >= 1.0 { 0.0 } else { current + 0.01 });
            let current = colors.add(2).read();
            colors
                .add(2)
                .write(if current >= 1.0 { 0.0 } else { current + 0.01 });
            colors.add(3).write(1.0);

            let current = colors.add(4).read();
            colors
                .add(4)
                .write(if current >= 1.0 { 0.0 } else { current + 0.01 });
            colors.add(5).write(1.0);
            let current = colors.add(6).read();
            colors
                .add(6)
                .write(if current >= 1.0 { 0.0 } else { current + 0.01 });
            colors.add(7).write(1.0);

            let current = colors.add(8).read();
            colors
                .add(8)
                .write(if current >= 1.0 { 0.0 } else { current + 0.01 });
            let current = colors.add(9).read();
            colors
                .add(9)
                .write(if current >= 1.0 { 0.0 } else { current + 0.01 });
            colors.add(10).write(1.0);
            colors.add(11).write(1.0);

            GX2RUnlockBufferEx(&mut self.color_buffer, 0);

            WHBGfxBeginRender();

            log::trace!("Rendering TV");
            log::logger().flush();

            WHBGfxBeginRenderTV();
            WHBGfxClearColor(0.0, 0.0, 1.0, 1.0);
            GX2SetFetchShader(&mut self.shader_group.fetch_shader as *mut GX2FetchShader);
            GX2SetVertexShader(self.shader_group.vertex_shader);
            GX2SetPixelShader(self.shader_group.pixel_shader);
            GX2RSetAttributeBuffer(&self.position_buffer, 0, 16, 0);
            GX2RSetAttributeBuffer(&self.color_buffer, 1, 16, 0);
            GX2DrawEx(GX2_PRIMITIVE_MODE_TRIANGLES, 3, 0, 1);
            WHBGfxFinishRenderTV();

            log::trace!("Rendering DRC");
            log::logger().flush();

            WHBGfxBeginRenderDRC();
            if self.drc_log {
                WHBGfxClearColor(0.0, 0.0, 0.0, 1.0);
                GX2SetFetchShader(&mut self.shader_group.fetch_shader as *mut GX2FetchShader);
                GX2SetVertexShader(self.shader_group.vertex_shader);
                GX2SetPixelShader(self.shader_group.pixel_shader);
                if let Ok(lines) = LOGGER.lines.try_borrow() {
                    self.draw_log(&lines);
                }
            } else {
                WHBGfxClearColor(1.0, 0.0, 1.0, 1.0);
                GX2SetFetchShader(&mut self.shader_group.fetch_shader as *mut GX2FetchShader);
                GX2SetVertexShader(self.shader_group.vertex_shader);
                GX2SetPixelShader(self.shader_group.pixel_shader);
                GX2RSetAttributeBuffer(&self.position_buffer, 0, 16, 0);
                GX2RSetAttributeBuffer(&self.color_buffer, 1, 16, 0);
                GX2DrawEx(GX2_PRIMITIVE_MODE_TRIANGLES, 3, 0, 1);
            }
            WHBGfxFinishRenderDRC();
            WHBGfxFinishRender();
        }
    }

    unsafe fn draw_log(&mut self, lines: &VecDeque<String>) {
        unsafe {
            let data = GX2RLockBufferEx(&mut self.text_positions, 0).cast::<[f32; 4]>();
            let mut count = 0;

            for (row, line) in lines.iter().enumerate() {
                for (column, ch) in line.chars().take(COLUMNS).enumerate() {
                    let code = if ch.is_ascii() {
                        ch as usize
                    } else {
                        b'?' as usize
                    };

                    for (y, &bits) in BASIC_LEGACY[code].iter().enumerate() {
                        let mut x = 0;
                        while x < 8 {
                            if bits & (1 << x) == 0 {
                                x += 1;
                                continue;
                            }
                            let start = x;
                            while x < 8 && bits & (1 << x) != 0 {
                                x += 1;
                            }
                            if count + 6 > MAX_VERTICES {
                                break;
                            }

                            let left = 8 + (column * 8 + start) * SCALE;
                            let right = 8 + (column * 8 + x) * SCALE;
                            let top = 8 + (row * 10 + y) * SCALE;
                            let bottom = top + SCALE;

                            let x0 = left as f32 / WIDTH * 2.0 - 1.0;
                            let x1 = right as f32 / WIDTH * 2.0 - 1.0;
                            let y0 = 1.0 - bottom as f32 / HEIGHT * 2.0;
                            let y1 = 1.0 - top as f32 / HEIGHT * 2.0;

                            for (px, py) in
                                [(x0, y0), (x1, y0), (x1, y1), (x0, y0), (x1, y1), (x0, y1)]
                            {
                                data.add(count).write([px, py, 0.0, 1.0]);
                                count += 1;
                            }
                        }
                    }
                }
            }

            GX2RUnlockBufferEx(&mut self.text_positions, 0);

            if count > 0 {
                GX2RSetAttributeBuffer(&self.text_positions, 0, 16, 0);
                GX2RSetAttributeBuffer(&self.text_colors, 1, 16, 0);
                GX2DrawEx(GX2_PRIMITIVE_MODE_TRIANGLES, count as u32, 0, 1);
            }
        }
    }

    pub unsafe fn update(&mut self, x: f32, y: f32) {
        unsafe {
            if x.abs() >= 0.15 {
                log::trace!("Updating x positions");
                log::logger().flush();

                let add = x * 0.02;

                let colors = GX2RLockBufferEx(&mut self.position_buffer, 0).cast::<f32>();
                let current = colors.read();
                colors.write(current + add);
                let current = colors.add(4).read();
                colors.add(4).write(current + add);
                let current = colors.add(8).read();
                colors.add(8).write(current + add);

                GX2RUnlockBufferEx(&mut self.position_buffer, 0);
            }
            if y.abs() >= 0.15 {
                log::trace!("Updating y positions");
                log::logger().flush();

                let add = y * 0.02;

                let colors = GX2RLockBufferEx(&mut self.position_buffer, 0).cast::<f32>();
                let current = colors.add(1).read();
                colors.add(1).write(current + add);
                let current = colors.add(5).read();
                colors.add(5).write(current + add);
                let current = colors.add(9).read();
                colors.add(9).write(current + add);

                GX2RUnlockBufferEx(&mut self.position_buffer, 0);
            }
        }
    }
}

pub unsafe extern "C" fn main() -> i32 {
    unsafe {
        WHBProcInit();
        WHBLogUdpInit();
        let _ = log::set_logger(&LOGGER);
        log::set_max_level(log::LevelFilter::Info);

        log::info!("Hello World!");
        log::info!("Initilizing Inputs");
        log::logger().flush();

        vpad::init();
        kpad::init();

        log::info!("Initilizing triangle");
        log::logger().flush();

        log::info!("Starting GX2");
        assert!(WHBGfxInit() != 0, "WHBGfxInit failed");

        log::info!("GX2 started");

        let mut triangle = Triangle::new();
        log::info!("Triangle ready");
        let mut first_frame = true;

        let mut vpad_buffer = vpad::Status::default();
        let mut kpad_controllers = [KPADWrapper::default(); 4];

        log::logger().flush();

        while WHBProcIsRunning() == 1 {
            update_inputs(&mut vpad_buffer, &mut kpad_controllers);
            if button_pressed(vpad::Button::B, &vpad_buffer) {
                cafe_sys::sysapp::launch_menu();
            }
            if vpad_buffer.trigger.contains(vpad::Button::A) {
                triangle.drc_log = !triangle.drc_log;
            }

            triangle.update(vpad_buffer.left_stick.x, vpad_buffer.left_stick.y);

            triangle.draw();
            if first_frame {
                log::info!("First frame done");
                first_frame = false;
            }
        }

        log::info!("Exiting");
        log::info!("Freeing inputs");
        log::logger().flush();

        vpad::shutdown();
        kpad::deinit();

        log::info!("Dropping triangle");
        log::logger().flush();
        triangle.destroy();

        WHBGfxShutdown();
        WHBLogUdpDeinit();
        WHBProcShutdown();
    }

    0
}

#[derive(Copy, Clone)]
struct KPADWrapper {
    connected: bool,
    extension_type: wpad::DeviceType,
    status: Option<kpad::Status>,
}

impl Default for KPADWrapper {
    fn default() -> Self {
        Self {
            connected: false,
            extension_type: wpad::DeviceType::CORE,
            status: None,
        }
    }
}

unsafe fn update_inputs(vpad_buffer: &mut vpad::Status, kpad_controllers: &mut [KPADWrapper; 4]) {
    unsafe {
        let mut error = MaybeUninit::<vpad::Error>::uninit();

        vpad::read(
            vpad::Channel::C0,
            vpad_buffer as *mut vpad::Status,
            1,
            error.as_mut_ptr(),
        );

        let _error = error.assume_init();

        for i in 0..kpad_controllers.len() {
            let channel = match i {
                0 => wpad::Channel::C0,
                1 => wpad::Channel::C1,
                2 => wpad::Channel::C2,
                3 => wpad::Channel::C3,
                _ => continue,
            };

            if wpad::probe(
                channel,
                &mut kpad_controllers[i].extension_type as *mut wpad::DeviceType,
            ) != wpad::Error::NONE
            {
                kpad_controllers[i].connected = false;
                kpad_controllers[i].status = None;
                continue;
            }

            kpad_controllers[i].connected = true;

            let mut status = MaybeUninit::<kpad::Status>::zeroed();

            kpad::read(channel, status.as_mut_ptr(), 1);

            kpad_controllers[i].status = Some(status.assume_init());
        }
    }
}

fn button_pressed(button: vpad::Button, vpad_buffer: &vpad::Status) -> bool {
    vpad_buffer.hold.contains(button)
}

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
