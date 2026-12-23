//! Adapted from [crate_rt](https://github.com)

use cafe_sys::coreinit;

core::arch::global_asm!(
    ".section .crt0, \"ax\", @progbits",
    ".global __rpx_start",
    "__rpx_start:",
    "stwu 1, -0x10(1)",
    "mflr 0",
    "stw 0, 0x14(1)",
    "stw 3, 0x8(1)",
    "stw 4, 0xC(1)",
    "bl {debugger}",
    "cmpwi 3,0x0",
    "beq init_wut",
    "li 3, 2",
    "lis 4, {main}@h",
    "ori 4,4, {main}@l",
    "lis 5, {init}@h",
    "ori 5,5, {init}@l",
    "tw 0x1f, 30, 0",
    "init_wut:",
    "bl {init}",
    "lwz 3, 0x8(1)",
    "lwz 4, 0xC(1)",
    "bl {main}",
    "addi 1, 1, 0x10",
    "b {exit}",
    debugger = sym debugger,
    init = sym __init,
    main = sym crate::main,
    exit = sym exit,
);

#[inline(never)]
unsafe extern "C" fn debugger() -> i32 {
    unsafe { coreinit::debug::is_debugger_initialized() }
}

#[inline(never)]
unsafe extern "C" fn exit(code: i32) -> ! {
    unsafe { coreinit::exit::exit(code) }
}

#[inline(never)]
unsafe extern "C" fn __init() {}

use core::alloc::{GlobalAlloc, Layout};

struct CafeAllocator;
unsafe impl GlobalAlloc for CafeAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let size = layout.size() as u32;
        let align = layout.align().max(4) as i32;

        let alloc = unsafe { coreinit::mem::default_heap::ALLOC_FROM_DEFAULT_HEAP_EX }
            .expect("Default Heap not initialized!");

        unsafe { alloc(size, align) }.cast()
    }

    unsafe fn dealloc(&self, ptr: *mut u8, _layout: Layout) {
        let free = unsafe { coreinit::mem::default_heap::FREE_TO_DEFAULT_HEAP }
            .expect("Default Heap not initialized!");

        unsafe { free(ptr.cast()) };
    }
}

#[global_allocator]
static GLOBAL_ALLOCATOR: CafeAllocator = CafeAllocator;

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    let (file, line) = info
        .location()
        .map_or((c"<unknown>", 0), |x| (x.file_as_c_str(), x.line() as i32));

    let mut msg = heapless::String::<256>::new();

    use core::fmt::Write;
    let _ = write!(msg, "{}\0", info.message());

    unsafe { coreinit::debug::panic(file.as_ptr(), line, msg.as_ptr().cast()) }
}
