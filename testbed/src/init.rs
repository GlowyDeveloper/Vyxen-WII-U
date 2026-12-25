//! Adapted from [cafe_rt](https://github.com/rust-wiiu/cafe-rt)

use cafe_sys::coreinit;

core::arch::global_asm!(
    ".section .text.main_entry, \"ax\", @progbits",
    ".global main",
    "main:",
    "b {main}",
    ".section .text.wut_stubs, \"ax\", @progbits",
    ".global __init_wut",
    ".global __fini_wut",
    "__init_wut:",
    "__fini_wut:",
    "blr",
    main = sym crate::main,
);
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
