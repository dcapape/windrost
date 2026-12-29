//! The AVX registers: each thread keeps its own, an exception gives them back, and the functions of
//! Windows to look at them. It says the same on Windows.

use std::arch::asm;
use std::ffi::c_void;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

const FULL: u32 = 0x10_000F;
const EXTENDED: u32 = 0x10_0040;
const AVX: u64 = 4;
const FLAGS_AT: usize = 0x30;
const RIP_AT: usize = 0xF8;

#[repr(C)]
struct Pointers {
    record: *const u32,
    context: *mut u8,
}

type Handler = unsafe extern "system" fn(*const Pointers) -> i32;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn IsProcessorFeaturePresent(feature: u32) -> i32;
    fn GetEnabledXStateFeatures() -> u64;
    fn InitializeContext(
        buffer: *mut u8,
        flags: u32,
        context: *mut *mut u8,
        length: *mut u32,
    ) -> i32;
    fn CopyContext(target: *mut u8, flags: u32, source: *mut u8) -> i32;
    fn LocateXStateFeature(context: *mut u8, feature: u32, length: *mut u32) -> *mut u8;
    fn GetXStateFeaturesMask(context: *mut u8, mask: *mut u64) -> i32;
    fn SetXStateFeaturesMask(context: *mut u8, mask: u64) -> i32;
    fn AddVectoredExceptionHandler(first: u32, handler: Handler) -> *mut c_void;
    fn GetThreadContext(thread: *mut c_void, context: *mut u8) -> i32;
    fn SuspendThread(thread: *mut c_void) -> u32;
    fn ResumeThread(thread: *mut c_void) -> u32;
}

/// A register full of a value, which is looked at after spending a while without calling anybody.
fn spin(value: u64, turns: u64) -> bool {
    let mut found = [0u64; 4];
    // SAFETY: it only writes in `found`.
    unsafe {
        asm!(
            "vmovq xmm7, {value}",
            "vpermilpd xmm7, xmm7, 0",
            "vinsertf128 ymm7, ymm7, xmm7, 1",
            "2:",
            "dec {turns}",
            "jnz 2b",
            "vmovupd [{found}], ymm7",
            "vzeroupper",
            value = in(reg) value,
            turns = inout(reg) turns => _,
            found = in(reg) found.as_mut_ptr(),
            out("xmm7") _,
        );
    }
    found == [value; 4]
}

/// Goes over an instruction that fails, and says what is then in the register.
fn fault(value: u64) -> [u64; 4] {
    let mut found = [0u64; 4];
    // SAFETY: `on_fault` skips the instruction, which has two bytes.
    unsafe {
        asm!(
            "vmovq xmm7, {value}",
            "vpermilpd xmm7, xmm7, 0",
            "vinsertf128 ymm7, ymm7, xmm7, 1",
            "ud2",
            "vmovupd [{found}], ymm7",
            "vzeroupper",
            value = in(reg) value,
            found = in(reg) found.as_mut_ptr(),
            out("xmm7") _,
        );
    }
    found
}

static CHANGES: AtomicBool = AtomicBool::new(false);
static SEEN: AtomicU64 = AtomicU64::new(0);

unsafe extern "system" fn on_fault(pointers: *const Pointers) -> i32 {
    const ILLEGAL_INSTRUCTION: u32 = 0xC000_001D;
    const CONTINUE_EXECUTION: i32 = -1;
    // SAFETY: Windows gives them, and `ud2` has two bytes.
    unsafe {
        if *(*pointers).record != ILLEGAL_INSTRUCTION {
            return 0;
        }
        // Nothing here has to take care of the registers.
        asm!("vxorps ymm7, ymm7, ymm7", "vzeroall", out("xmm0") _, out("xmm1") _, out("xmm2") _,
            out("xmm3") _, out("xmm4") _, out("xmm5") _, out("xmm6") _, out("xmm7") _,
            out("xmm8") _, out("xmm9") _, out("xmm10") _, out("xmm11") _, out("xmm12") _,
            out("xmm13") _, out("xmm14") _, out("xmm15") _);
        let context = (*pointers).context;
        *context.add(RIP_AT).cast::<u64>() += 2;
        let high = LocateXStateFeature(context, 2, null_mut()).cast::<u64>();
        if !high.is_null() {
            SEEN.store(*high.add(7 * 2), Ordering::Relaxed);
            if CHANGES.load(Ordering::Relaxed) {
                *high.add(7 * 2 + 1) = 99;
            }
        }
    }
    CONTINUE_EXECUTION
}

fn functions() {
    // SAFETY: the buffers have the size that the function asks for.
    unsafe {
        let present = [17, 39].map(|feature| IsProcessorFeaturePresent(feature) != 0);
        println!("xsave y avx: {present:?}");
        println!("registros activos: {:#x}", GetEnabledXStateFeatures() & 7);
        let place = |context, feature| {
            let mut length = 0;
            let found = LocateXStateFeature(context, feature, &mut length);
            match found.is_null() {
                true => (0, 0),
                false => (found.offset_from(context) * (feature < 2) as isize, length),
            }
        };
        let mask = |context| {
            let mut mask = 0;
            let done = GetXStateFeaturesMask(context, &mut mask);
            (done, mask)
        };
        let prepare = |flags| {
            let (mut context, mut length) = (null_mut(), 0);
            let first = InitializeContext(null_mut(), flags, &mut context, &mut length);
            let mut buffer = vec![0u8; length as usize];
            let second = InitializeContext(buffer.as_mut_ptr(), flags, &mut context, &mut length);
            println!("preparar {flags:#x}: {first} {second}");
            (buffer, context)
        };
        let (_plain, plain) = prepare(FULL);
        println!("sin AVX: {:?} {:?}", place(plain, 2), mask(plain));
        println!("ponerlos: {}", SetXStateFeaturesMask(plain, AVX));
        let (_wide, wide) = prepare(FULL | EXTENDED);
        println!(
            "sitios: {:?}",
            [0, 1, 2].map(|feature| place(wide, feature))
        );
        println!("máscara: {:?}", mask(wide));
        println!(
            "ponerla: {} {:?}",
            SetXStateFeaturesMask(wide, AVX),
            mask(wide)
        );
        let high = LocateXStateFeature(wide, 2, null_mut()).cast::<u64>();
        *high.add(5) = 1234;
        let (_copy, copy) = prepare(FULL | EXTENDED);
        println!("copiar: {}", CopyContext(copy, FULL | EXTENDED, wide));
        let copied = LocateXStateFeature(copy, 2, null_mut()).cast::<u64>();
        println!("copiado: {} {:?}", *copied.add(5), mask(copy));
        println!(
            "copiar sin sitio: {}",
            CopyContext(plain, FULL | EXTENDED, wide)
        );
    }
}

/// The registers of another thread, stopped while it goes round.
fn another_thread() {
    use std::os::windows::io::AsRawHandle;
    static STOP: AtomicU64 = AtomicU64::new(0);
    let thread = std::thread::spawn(|| {
        // SAFETY: it only reads `STOP`.
        unsafe {
            asm!(
                "vmovq xmm7, {value}",
                "vinsertf128 ymm7, ymm7, xmm7, 1",
                "2:",
                "pause",
                "cmp qword ptr [{stop}], 0",
                "je 2b",
                "vzeroupper",
                value = in(reg) 4321_u64,
                stop = in(reg) STOP.as_ptr(),
                out("xmm7") _,
            );
        }
    });
    std::thread::sleep(Duration::from_millis(200));
    let handle = thread.as_raw_handle();
    // SAFETY: the buffer has the size that the function asks for, and the thread is still there.
    unsafe {
        let (mut context, mut length) = (null_mut(), 0);
        let flags = FULL | EXTENDED;
        InitializeContext(null_mut(), flags, &mut context, &mut length);
        let mut buffer = vec![0u8; length as usize];
        InitializeContext(buffer.as_mut_ptr(), flags, &mut context, &mut length);
        SetXStateFeaturesMask(context, AVX);
        SuspendThread(handle);
        let done = GetThreadContext(handle, context);
        ResumeThread(handle);
        let high = LocateXStateFeature(context, 2, null_mut()).cast::<u64>();
        let kept = *context.add(FLAGS_AT).cast::<u32>() & EXTENDED == EXTENDED;
        println!("otro hilo: {done} {} {kept}", *high.add(7 * 2));
    }
    STOP.store(1, Ordering::Relaxed);
    thread.join().unwrap();
}

fn main() {
    let detected = is_x86_feature_detected!("avx");
    println!("avx: {detected}");
    if !detected {
        return;
    }
    functions();

    // More threads than processors, so that they take turns.
    let count = 3 * std::thread::available_parallelism().map_or(1, |count| count.get()) as u64;
    let threads: Vec<_> = (1..=count)
        .map(|value| std::thread::spawn(move || spin(value * 1_000_003, 300_000_000)))
        .collect();
    let right = threads.into_iter().all(|thread| thread.join().unwrap());
    println!("cada hilo con los suyos: {right}");

    // SAFETY: the function has the form that is expected.
    unsafe { AddVectoredExceptionHandler(1, on_fault) };
    println!("tras una excepción: {:?}", fault(77));
    println!("los ha visto: {}", SEEN.load(Ordering::Relaxed));
    CHANGES.store(true, Ordering::Relaxed);
    println!("cambiados: {:?}", fault(78));
    another_thread();

    if is_x86_feature_detected!("f16c") {
        let half: u32;
        // SAFETY: the processor has the instruction.
        unsafe {
            asm!("vmovd {x}, {one:e}", "vcvtps2ph {x}, {x}, 0", "vmovd {half:e}, {x}",
                x = out(xmm_reg) _, one = in(reg) 1.5_f32.to_bits(), half = out(reg) half);
        }
        println!("medio: {:#x}", half & 0xFFFF);
    }
    println!("AVX: todo bien");
}
