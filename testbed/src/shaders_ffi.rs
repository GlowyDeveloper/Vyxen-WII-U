use core::ffi::{c_char, c_void};

pub type WutBool = i32;
pub type GX2AttribFormat = u32;
pub type GX2PrimitiveMode = u32;
pub type GX2RResourceFlags = u32;
pub const GX2_INVALIDATE_MODE_CPU_SHADER: u32 = 0x48;
pub const GX2_ATTRIB_FORMAT_FLOAT_32_32_32_32: u32 = 0x00000813;
pub const GX2_PRIMITIVE_MODE_TRIANGLES: u32 = 0x04;

pub const GX2R_RESOURCE_BIND_TEXTURE: u32 = 1 << 0;
pub const GX2R_RESOURCE_BIND_COLOR_BUFFER: u32 = 1 << 1;
pub const GX2R_RESOURCE_BIND_DEPTH_BUFFER: u32 = 1 << 2;
pub const GX2R_RESOURCE_BIND_SCAN_BUFFER: u32 = 1 << 3;
pub const GX2R_RESOURCE_BIND_VERTEX_BUFFER: u32 = 1 << 4;
pub const GX2R_RESOURCE_BIND_INDEX_BUFFER: u32 = 1 << 5;
pub const GX2R_RESOURCE_BIND_UNIFORM_BLOCK: u32 = 1 << 6;
pub const GX2R_RESOURCE_BIND_SHADER_PROGRAM: u32 = 1 << 7;
pub const GX2R_RESOURCE_BIND_STREAM_OUTPUT: u32 = 1 << 8;
pub const GX2R_RESOURCE_BIND_DISPLAY_LIST: u32 = 1 << 9;
pub const GX2R_RESOURCE_BIND_GS_RING_BUFFER: u32 = 1 << 10;

pub const GX2R_RESOURCE_USAGE_CPU_READ: u32 = 1 << 11;
pub const GX2R_RESOURCE_USAGE_CPU_WRITE: u32 = 1 << 12;
pub const GX2R_RESOURCE_USAGE_GPU_READ: u32 = 1 << 13;
pub const GX2R_RESOURCE_USAGE_GPU_WRITE: u32 = 1 << 14;
pub const GX2R_RESOURCE_USAGE_DMA_READ: u32 = 1 << 15;
pub const GX2R_RESOURCE_USAGE_DMA_WRITE: u32 = 1 << 16;
pub const GX2R_RESOURCE_USAGE_FORCE_MEM1: u32 = 1 << 17;
pub const GX2R_RESOURCE_USAGE_FORCE_MEM2: u32 = 1 << 18;

#[repr(C)]
pub struct GX2VertexShader {
    pub regs: [u32; 52],
    pub size: u32,
    pub program: *mut c_void,
    _rest: [u32; 23],
}

#[repr(C)]
pub struct GX2PixelShader {
    pub regs: [u32; 41],
    pub size: u32,
    pub program: *mut c_void,
    _rest: [u32; 16],
}

#[repr(C)]
#[derive(Copy, Clone)]
pub struct GX2FetchShader {
    _data: [u32; 8],
}

#[repr(C)]
#[derive(Copy, Clone)]
pub struct GX2AttribStream {
    _data: [u32; 8],
}

#[repr(C)]
pub struct WHBGfxShaderGroup {
    pub fetch_shader: GX2FetchShader,
    pub fetch_shader_program: *mut c_void,
    pub pixel_shader: *mut GX2PixelShader,
    pub vertex_shader: *mut GX2VertexShader,
    pub num_attributes: u32,
    pub attributes: [GX2AttribStream; 16],
}

#[repr(C)]
pub struct GX2RBuffer {
    pub flags: GX2RResourceFlags,
    pub elem_size: u32,
    pub elem_count: u32,
    pub buffer: *mut c_void,
}

unsafe extern "C" {
    pub fn WHBGfxLoadGFDShaderGroup(
        group: *mut WHBGfxShaderGroup,
        index: u32,
        file: *const c_void,
    ) -> WutBool;

    pub fn WHBGfxLoadGFDVertexShader(index: u32, file: *const c_void) -> *mut GX2VertexShader;

    pub fn WHBGfxLoadGFDPixelShader(index: u32, file: *const c_void) -> *mut GX2PixelShader;

    pub fn GX2SetVertexShader(shader: *const GX2VertexShader);
    pub fn GX2SetPixelShader(shader: *const GX2PixelShader);
    pub fn GX2SetFetchShader(shader: *const GX2FetchShader);
    pub fn GX2Invalidate(mode: u32, buffer: *mut c_void, size: u32);

    pub fn WHBGfxInitShaderAttribute(
        group: *mut WHBGfxShaderGroup,
        name: *const c_char,
        buffer: u32,
        offset: u32,
        format: GX2AttribFormat,
    ) -> WutBool;

    pub fn WHBGfxInitFetchShader(group: *mut WHBGfxShaderGroup) -> WutBool;

    pub fn GX2RCreateBuffer(buffer: *mut GX2RBuffer) -> WutBool;
    pub fn GX2RDestroyBufferEx(buffer: *mut GX2RBuffer, flags: GX2RResourceFlags);
    pub fn GX2RLockBufferEx(buffer: *mut GX2RBuffer, flags: GX2RResourceFlags) -> *mut c_void;
    pub fn GX2RUnlockBufferEx(buffer: *mut GX2RBuffer, flags: GX2RResourceFlags);
    pub fn GX2RSetAttributeBuffer(buffer: *const GX2RBuffer, index: u32, stride: u32, offset: u32);

    pub fn WHBGfxInit() -> WutBool;
    pub fn WHBGfxShutdown();
    pub fn WHBGfxBeginRender();
    pub fn WHBGfxBeginRenderTV();
    pub fn WHBGfxFinishRenderTV();
    pub fn WHBGfxBeginRenderDRC();
    pub fn WHBGfxFinishRenderDRC();
    pub fn WHBGfxFinishRender();
    pub fn WHBGfxClearColor(r: f32, g: f32, b: f32, a: f32);
    pub fn GX2DrawEx(mode: GX2PrimitiveMode, count: u32, offset: u32, num_instances: u32);

    pub fn WHBLogUdpInit() -> WutBool;
    pub fn WHBLogUdpDeinit() -> WutBool;
    pub fn WHBLogPrint(msg: *const c_char) -> WutBool;

    pub fn WHBProcInit();
    pub fn WHBProcShutdown();
    pub fn WHBProcIsRunning() -> WutBool;
}
