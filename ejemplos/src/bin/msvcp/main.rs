//! The C++ library: `msvcp140.dll`, the four smaller ones that go with it and the exceptions with
//! compact tables. It calls them with the names that the compiler gives them, and it writes the same
//! on Windows, where `xtask/src/msvcp.txt` comes from. It does not use the registry.

mod compact;

use compact::{Ended, catch};
use std::ffi::{CStr, c_void};
use std::sync::atomic::{AtomicU32, Ordering};

type Object = *mut c_void;

/// Room for an object of the library, whose constructor is the one that knows what goes inside.
#[repr(align(16))]
struct Room<const SIZE: usize>([u8; SIZE]);

impl<const SIZE: usize> Room<SIZE> {
    fn new() -> Self {
        Self([0; SIZE])
    }

    fn at(&mut self) -> Object {
        self.0.as_mut_ptr().cast()
    }
}

/// `xtime`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Time {
    seconds: i64,
    nanoseconds: i32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Thread {
    handle: u64,
    id: u32,
}

#[link(name = "msvcp140", kind = "raw-dylib")]
// Those that can throw, and in case any other one does.
unsafe extern "C-unwind" {
    #[link_name = "?cout@std@@3V?$basic_ostream@DU?$char_traits@D@std@@@1@A"]
    static mut COUT: [u64; 14];

    #[link_name = "??6?$basic_ostream@DU?$char_traits@D@std@@@std@@QEAAAEAV01@H@Z"]
    fn put_int(stream: Object, value: i32) -> Object;
    #[link_name = "??6?$basic_ostream@DU?$char_traits@D@std@@@std@@QEAAAEAV01@N@Z"]
    fn put_double(stream: Object, value: f64) -> Object;
    #[link_name = "?write@?$basic_ostream@DU?$char_traits@D@std@@@std@@QEAAAEAV12@PEBD_J@Z"]
    fn write(stream: Object, text: *const u8, count: i64) -> Object;
    #[link_name = "?flush@?$basic_ostream@DU?$char_traits@D@std@@@std@@QEAAAEAV12@XZ"]
    fn flush(stream: Object) -> Object;
    #[link_name = "?width@ios_base@std@@QEAA_J_J@Z"]
    fn width(stream: Object, width: i64) -> i64;
    #[link_name = "?fill@?$basic_ios@DU?$char_traits@D@std@@@std@@QEAADD@Z"]
    fn fill(stream: Object, fill: u8) -> u8;
    #[link_name = "?setf@ios_base@std@@QEAAHHH@Z"]
    fn set_flags(stream: Object, flags: i32, mask: i32) -> i32;
    #[link_name = "?imbue@?$basic_ios@DU?$char_traits@D@std@@@std@@QEAA?AVlocale@2@AEBV32@@Z"]
    fn imbue(stream: Object, old: Object, new: Object) -> Object;

    #[link_name = "??0_Locinfo@std@@QEAA@PEBD@Z"]
    fn information(room: Object, name: *const i8) -> Object;
    #[link_name = "??1_Locinfo@std@@QEAA@XZ"]
    fn drop_information(room: Object);
    #[link_name = "?_New_Locimp@_Locimp@locale@std@@CAPEAV123@_N@Z"]
    fn new_locale(transparent: bool) -> Object;
    #[link_name = "?_Makeloc@_Locimp@locale@std@@CAPEAV123@AEBV_Locinfo@3@HPEAV123@PEBV23@@Z"]
    fn make_locale(info: Object, categories: i32, new: Object, from: Object) -> Object;

    #[link_name = "?_Xruntime_error@std@@YAXPEBD@Z"]
    fn runtime_error(text: *const i8);
    #[link_name = "?_Xout_of_range@std@@YAXPEBD@Z"]
    fn out_of_range(text: *const i8);
    #[link_name = "?_Throw_Cpp_error@std@@YAXH@Z"]
    fn cpp_error(code: i32);
    #[link_name = "?__ExceptionPtrCreate@@YAXPEAX@Z"]
    fn pointer_create(pointer: Object);
    #[link_name = "?__ExceptionPtrCurrentException@@YAXPEAX@Z"]
    fn pointer_current(pointer: Object);
    #[link_name = "?__ExceptionPtrToBool@@YA_NPEBX@Z"]
    fn pointer_is_some(pointer: Object) -> bool;
    #[link_name = "?__ExceptionPtrRethrow@@YAXPEBX@Z"]
    fn pointer_rethrow(pointer: Object);
    #[link_name = "?__ExceptionPtrDestroy@@YAXPEAX@Z"]
    fn pointer_destroy(pointer: Object);

    fn _Thrd_create(
        thread: *mut Thread,
        function: extern "C" fn(*mut c_void) -> i32,
        data: *mut c_void,
    ) -> i32;
    fn _Thrd_join(thread: Thread, code: *mut i32) -> i32;
    fn _Mtx_init_in_situ(mutex: Object, kind: i32);
    fn _Mtx_lock(mutex: Object) -> i32;
    fn _Mtx_trylock(mutex: Object) -> i32;
    fn _Mtx_unlock(mutex: Object) -> i32;
    fn _Cnd_init_in_situ(condition: Object);
    fn _Cnd_wait(condition: Object, mutex: Object) -> i32;
    fn _Cnd_timedwait(condition: Object, mutex: Object, until: *const Time) -> i32;
    fn _Cnd_broadcast(condition: Object) -> i32;
    fn xtime_get(time: *mut Time, base: i32) -> i32;

    fn _Stat(name: *const u16, permissions: *mut i32) -> i32;
    fn _File_size(name: *const u16) -> u64;
    fn _Make_dir(folder: *const u16, like: *const u16) -> i32;
    fn _Remove_dir(folder: *const u16) -> bool;
    fn _Copy_file(from: *const u16, to: *const u16) -> i32;
    fn _Rename(from: *const u16, to: *const u16) -> i32;
    fn _Unlink(name: *const u16) -> i32;
    fn _Resize(name: *const u16, size: u64) -> i32;
    fn _Equivalent(first: *const u16, second: *const u16) -> i32;
    fn _Open_dir(to: *mut u16, folder: *const u16, error: *mut i32, kind: *mut i32) -> u64;
    fn _Read_dir(to: *mut u16, search: u64, kind: *mut i32) -> *mut u16;
    fn _Close_dir(search: u64);
    #[link_name = "?_Fiopen@std@@YAPEAU_iobuf@@PEB_WHH@Z"]
    fn open(name: *const u16, mode: i32, share: i32) -> u64;
}

#[link(name = "msvcp140_1", kind = "raw-dylib")]
unsafe extern "C" {
    fn _Aligned_get_default_resource() -> Object;
    fn _Aligned_set_default_resource(new: Object) -> Object;
    fn null_memory_resource() -> Object;
}

#[link(name = "msvcp140_2", kind = "raw-dylib")]
unsafe extern "C" {
    fn __std_smf_cyl_bessel_j(order: f64, x: f64) -> f64;
    fn __std_smf_riemann_zeta(x: f64) -> f64;
    fn __std_smf_legendre(order: u32, x: f64) -> f64;
    fn __std_smf_comp_ellint_1(k: f64) -> f64;
    fn __std_smf_expint(x: f64) -> f64;
}

#[link(name = "msvcp140_atomic_wait", kind = "raw-dylib")]
unsafe extern "C" {
    fn __std_atomic_wait_direct(
        place: *const AtomicU32,
        undesired: *const u32,
        size: usize,
        time: u32,
    ) -> i32;
    fn __std_atomic_notify_all_direct(place: *const AtomicU32);
}

#[link(name = "ucrtbase", kind = "raw-dylib")]
unsafe extern "C" {
    fn fputs(text: *const i8, file: u64) -> i32;
    fn fclose(file: u64) -> i32;
    fn fgetc(file: u64) -> i32;
    fn ungetc(c: i32, file: u64) -> i32;
    fn _get_stream_buffer_pointers(
        file: u64,
        base: *mut *mut *mut u8,
        next: *mut *mut *mut u8,
        count: *mut *mut i32,
    ) -> i32;
    fn tgamma(x: f64) -> f64;
    fn lgamma(x: f64) -> f64;
}

#[link(name = "vcruntime140", kind = "raw-dylib")]
unsafe extern "C-unwind" {
    fn _CxxThrowException(object: *const c_void, info: *const c_void) -> !;
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// `what()` of a standard exception: the second one in its table.
fn what(object: u64) -> String {
    // SAFETY: only the objects of a `catch` with their type get here.
    unsafe {
        let table = *(object as *const *const usize);
        let what: extern "C" fn(u64) -> *const i8 = std::mem::transmute(*table.add(1));
        CStr::from_ptr(what(object).cast())
            .to_string_lossy()
            .into_owned()
    }
}

fn say(text: &str) {
    // SAFETY: it copies the text.
    unsafe { write(&raw mut COUT as Object, text.as_ptr(), text.len() as i64) };
}

fn streams() {
    println!("--- flujos");
    // SAFETY: the calls are those the compiler would make.
    unsafe {
        let cout = &raw mut COUT as Object;
        // Its table of bases says where the common part is.
        let bases = *(cout as *const *const i32);
        let ios = cout.byte_offset(*bases.add(1) as isize);
        say("entero ");
        put_int(cout, -42);
        say(", decimal ");
        put_double(cout, 1234567.891);
        say("\n");
        const FIXED: i32 = 0x2000;
        const FLOATING: i32 = 0x3000;
        const HEXADECIMAL: i32 = 0x800;
        const BASES: i32 = 0xE00;
        set_flags(ios, FIXED, FLOATING);
        width(ios, 20);
        fill(ios, b'*');
        put_double(cout, 1234567.891);
        say("\n");
        set_flags(ios, HEXADECIMAL, BASES);
        put_int(cout, 48879);
        set_flags(ios, 0x200, BASES);
        say("\n");

        let mut info = Room::<256>::new();
        // The only one the C library of windrost knows.
        information(info.at(), c"C".as_ptr().cast());
        let new = make_locale(info.at(), 0x3F, new_locale(false), std::ptr::null_mut());
        drop_information(info.at());
        let (mut locale, mut old) = ([0, new as u64], [0_u64; 2]);
        imbue(ios, old.as_mut_ptr().cast(), locale.as_mut_ptr().cast());
        put_double(cout, 1234567.891);
        say(" ");
        put_int(cout, 1_000_000);
        say("\n");
        let mut new = [0_u64; 2];
        imbue(ios, new.as_mut_ptr().cast(), old.as_mut_ptr().cast());
        put_int(cout, 1_000_000);
        say("\n");
        flush(cout);
    }
}

fn exceptions() {
    println!("--- excepciones");
    // SAFETY: everything they throw is caught here.
    unsafe {
        println!("  nada: {:?}", catch(|| {}, |_| println!("no")));
        let end = catch(
            || runtime_error(c"uno".as_ptr().cast()),
            |object| println!("  dentro: {}", what(object)),
        );
        println!("  runtime_error: {end:?}");
        let end = catch(
            || out_of_range(c"dos".as_ptr().cast()),
            |object| println!("  dentro: {object}"),
        );
        println!("  out_of_range: {end:?}");
        // `system_error` is also a `runtime_error`.
        let end = catch(
            || cpp_error(3),
            |object| println!("  dentro: {}", what(object)),
        );
        println!("  system_error: {end:?}");

        println!("  otra vez");
        let end = catch(
            || {
                let end = catch(
                    || runtime_error(c"tres".as_ptr().cast()),
                    |object| {
                        println!("  primero: {}", what(object));
                        _CxxThrowException(std::ptr::null(), std::ptr::null())
                    },
                );
                println!("no: {end:?}");
            },
            |object| println!("  después: {}", what(object)),
        );
        println!("  relanzada: {end:?}");

        println!("  otra dentro");
        let end = catch(
            || {
                catch(
                    || runtime_error(c"cuatro".as_ptr().cast()),
                    |object| {
                        let end = catch(|| out_of_range(c"cinco".as_ptr().cast()), |_| {});
                        println!("  la de dentro: {end:?}, {}", what(object));
                        runtime_error(c"seis".as_ptr().cast());
                    },
                );
            },
            |object| println!("  sale: {}", what(object)),
        );
        println!("  anidada: {end:?}");

        println!("  guardada");
        let mut kept = [0_u64; 2];
        let kept = kept.as_mut_ptr().cast();
        pointer_create(kept);
        pointer_current(kept);
        println!("  fuera hay: {}", pointer_is_some(kept));
        catch(
            || runtime_error(c"siete".as_ptr().cast()),
            |_| pointer_current(kept),
        );
        println!("  dentro hay: {}", pointer_is_some(kept));
        for _ in 0..2 {
            let end = catch(
                || pointer_rethrow(kept),
                |object| println!("  lanzada: {}", what(object)),
            );
            assert_eq!(end, Ended::Typed);
        }
        pointer_destroy(kept);
    }
}

fn threads() {
    println!("--- hilos");
    struct Shared {
        mutex: Room<80>,
        condition: Room<72>,
        count: i32,
    }
    extern "C" fn body(data: *mut c_void) -> i32 {
        // SAFETY: it lives until they all end, and the lock protects it.
        unsafe {
            let shared = data.cast::<Shared>();
            let mutex = (&raw mut (*shared).mutex).cast();
            let condition = (&raw mut (*shared).condition).cast();
            for _ in 0..1000 {
                _Mtx_lock(mutex);
                (*shared).count += 1;
                _Mtx_unlock(mutex);
            }
            _Mtx_lock(mutex);
            (*shared).count += 1_000_000;
            _Cnd_broadcast(condition);
            while (*shared).count < 4_000_000 {
                _Cnd_wait(condition, mutex);
            }
            _Mtx_unlock(mutex);
        }
        7
    }
    let mut shared = Shared {
        mutex: Room::new(),
        condition: Room::new(),
        count: 0,
    };
    // SAFETY: as above.
    unsafe {
        let mutex = shared.mutex.at();
        let condition = shared.condition.at();
        const TIMED: i32 = 4;
        const TRY: i32 = 2;
        _Mtx_init_in_situ(mutex, TRY | TIMED);
        _Cnd_init_in_situ(condition);
        let data = (&raw mut shared).cast();
        let threads: Vec<Thread> = (0..4)
            .map(|_| {
                let mut thread = Thread { handle: 0, id: 0 };
                assert_eq!(_Thrd_create(&mut thread, body, data), 0);
                thread
            })
            .collect();
        let mut codes = 0;
        for thread in threads {
            let mut code = 0;
            assert_eq!(_Thrd_join(thread, &mut code), 0);
            codes += code;
        }
        println!(
            "  cuenta: {}, códigos: {codes}",
            (*data.cast::<Shared>()).count
        );
        println!("  libre: {}", _Mtx_trylock(mutex));
        println!("  otra vez: {}", _Mtx_trylock(mutex));
        let mut until = Time::default();
        println!("  reloj: {}", xtime_get(&mut until, 1));
        until.nanoseconds += 20_000_000;
        if until.nanoseconds >= 1_000_000_000 {
            until.seconds += 1;
            until.nanoseconds -= 1_000_000_000;
        }
        // It may wake up a little earlier: then whoever calls waits again.
        let end = loop {
            match _Cnd_timedwait(condition, mutex, &until) {
                0 => {}
                end => break end,
            }
        };
        println!("  a su hora: {end}");
        _Mtx_unlock(mutex);

        let word = AtomicU32::new(5);
        println!(
            "  distinto: {}",
            __std_atomic_wait_direct(&word, &4, 4, u32::MAX)
        );
        println!("  se acaba: {}", __std_atomic_wait_direct(&word, &5, 4, 10));
        std::thread::scope(|scope| {
            let waiting = scope.spawn(|| __std_atomic_wait_direct(&word, &5, 4, u32::MAX));
            word.store(6, Ordering::SeqCst);
            __std_atomic_notify_all_direct(&word);
            println!("  avisado: {}", waiting.join().unwrap());
        });
    }
}

/// The streams of C++ read by themselves what the C library has read ahead, and go back over it.
unsafe fn shared_buffer(file: u64) {
    unsafe {
        let (mut base, mut next, mut count) = (
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        );
        _get_stream_buffer_pointers(file, &mut base, &mut next, &mut count);
        let first = fgetc(file) as u8 as char;
        println!("  búfer: {first} {} {}", *count, (*next).offset_from(*base));
        // Up to the second line, whose ending has two bytes in the file, and back.
        *next = (*next).add(8);
        *count -= 8;
        let second = fgetc(file) as u8 as char;
        *next = (*next).sub(3);
        *count += 3;
        let line_feed = fgetc(file);
        println!("  atrás: {second} {line_feed} {}", *count);
        println!("  devuelta: {} {}", ungetc(b'Q' as i32, file), fgetc(file));
        fclose(file);
    }
}

fn files() {
    println!("--- archivos");
    let folder = std::env::temp_dir().join(format!("msvcp-{}", std::process::id()));
    let path = |name: &str| wide(folder.join(name).to_str().unwrap());
    // SAFETY: all the names end in zero.
    unsafe {
        let whole = wide(folder.to_str().unwrap());
        println!("  carpeta: {}", _Make_dir(whole.as_ptr(), std::ptr::null()));
        println!(
            "  otra vez: {}",
            _Make_dir(whole.as_ptr(), std::ptr::null())
        );
        const OUT: i32 = 2;
        const APPEND: i32 = 8;
        for (mode, text) in [(OUT, c"uno dos\n"), (OUT | APPEND, c"tres\n")] {
            let file = open(path("a.txt").as_ptr(), mode, 0x40);
            fputs(text.as_ptr().cast(), file);
            fclose(file);
        }
        println!(
            "  escrito: {:?}",
            std::fs::read_to_string(folder.join("a.txt"))
        );
        println!("  no está: {}", open(path("b.txt").as_ptr(), 1, 0x40));
        shared_buffer(open(path("a.txt").as_ptr(), 1, 0x40));
        println!(
            "  copia: {}",
            _Copy_file(path("a.txt").as_ptr(), path("ñ.txt").as_ptr())
        );
        println!("  tamaño: {}", _Resize(path("ñ.txt").as_ptr(), 1000));
        println!(
            "  sin copia: {}",
            _Copy_file(path("b.txt").as_ptr(), path("c.txt").as_ptr())
        );
        let same =
            |first: &str, second: &str| _Equivalent(path(first).as_ptr(), path(second).as_ptr());
        println!(
            "  iguales: {} {}",
            same("a.txt", "a.txt"),
            same("a.txt", "ñ.txt")
        );
        for name in ["a.txt", "ñ.txt", "", "b.txt"] {
            let mut permissions = 0;
            let kind = _Stat(path(name).as_ptr(), &mut permissions);
            println!(
                "  {name:?}: {kind} {permissions:o} {}",
                _File_size(path(name).as_ptr()) as i64
            );
        }
        let mut name = [0_u16; 260];
        let (mut error, mut kind) = (0, 0);
        let search = _Open_dir(name.as_mut_ptr(), whole.as_ptr(), &mut error, &mut kind);
        let mut found = Vec::new();
        while name[0] != 0 {
            let length = name.iter().position(|&unit| unit == 0).unwrap();
            found.push((String::from_utf16_lossy(&name[..length]), kind));
            _Read_dir(name.as_mut_ptr(), search, &mut kind);
        }
        _Close_dir(search);
        found.sort();
        println!("  dentro: {found:?}, {error}");
        println!(
            "  nombre: {}",
            _Rename(path("a.txt").as_ptr(), path("d.txt").as_ptr())
        );
        println!("  llena: {}", _Remove_dir(whole.as_ptr()));
        for name in ["d.txt", "ñ.txt", "a.txt"] {
            println!("  borrar: {}", _Unlink(path(name).as_ptr()));
        }
        println!("  vacía: {}", _Remove_dir(whole.as_ptr()));
    }
}

fn companions() {
    println!("--- las otras");
    // SAFETY: the resource is a table with, in this order, its destructor, take, give and compare.
    unsafe {
        let resource = _Aligned_get_default_resource();
        type Take = extern "C-unwind" fn(Object, usize, usize) -> Object;
        type Give = extern "C" fn(Object, Object, usize, usize);
        let method =
            |resource: Object, index: usize| *(*(resource as *const *const usize)).add(index);
        let take: Take = std::mem::transmute(method(resource, 1));
        let give: Give = std::mem::transmute(method(resource, 2));
        for alignment in [8, 4096] {
            let block = take(resource, 100, alignment);
            println!("  alineado a {alignment}: {}", block as usize % alignment);
            give(resource, block, 100, alignment);
        }
        println!(
            "  el de antes: {}",
            _Aligned_set_default_resource(null_memory_resource()) == resource
        );
        let empty = _Aligned_get_default_resource();
        let take: Take = std::mem::transmute(method(empty, 1));
        println!(
            "  sin memoria: {:?}",
            catch(|| _ = take(empty, 1, 1), |_| {})
        );

        println!("  J(0,5; 3): {:.12}", __std_smf_cyl_bessel_j(0.5, 3.0));
        println!("  zeta(3): {:.12}", __std_smf_riemann_zeta(3.0));
        println!("  P5(0,3): {:.12}", __std_smf_legendre(5, 0.3));
        println!("  K(0,5): {:.12}", __std_smf_comp_ellint_1(0.5));
        println!("  Ei(1): {:.12}", __std_smf_expint(1.0));
        println!("  gamma: {:.10} {:.12}", tgamma(5.5), lgamma(100.5));
    }
}

fn main() {
    exceptions();
    streams();
    threads();
    files();
    companions();
}
