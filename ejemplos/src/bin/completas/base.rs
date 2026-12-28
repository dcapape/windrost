//! The last of `kernel32`, `ntdll` and the C library, and the encryption of `bcrypt`, with results
//! known in advance: the examples from the standards and those from the documentation.

use crate::own::check;
use crate::{done, hex, read, wide};
use std::ffi::c_void;
use std::ptr::{null, null_mut};

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn ReadDirectoryChangesW(
        folder: u64,
        target: *mut u8,
        size: u32,
        inside: i32,
        filter: u32,
        count: *mut u32,
        overlapped: *mut [u64; 4],
        routine: u64,
    ) -> i32;
    fn FindFirstChangeNotificationW(path: *const u16, inside: i32, filter: u32) -> u64;
    fn FindNextChangeNotification(handle: u64) -> i32;
    fn FindCloseChangeNotification(handle: u64) -> i32;
    fn CreateFileW(
        path: *const u16,
        access: u32,
        share: u32,
        security: u64,
        how: u32,
        flags: u32,
        template: u64,
    ) -> u64;
    fn CloseHandle(handle: u64) -> i32;
    fn CancelIo(handle: u64) -> i32;
    fn WaitForSingleObject(handle: u64, ms: u32) -> u32;
    fn GetOverlappedResult(
        handle: u64,
        overlapped: *mut [u64; 4],
        count: *mut u32,
        wait: i32,
    ) -> i32;
    fn GetCurrentProcess() -> u64;
    fn WriteProcessMemory(
        process: u64,
        address: *mut u8,
        data: *const u8,
        size: usize,
        count: *mut usize,
    ) -> i32;
    fn VirtualAllocEx(process: u64, address: u64, size: usize, kind: u32, protection: u32) -> u64;
    fn IdnToAscii(flags: u32, text: *const u16, size: i32, target: *mut u16, room: i32) -> i32;
    fn IdnToUnicode(flags: u32, text: *const u16, size: i32, target: *mut u16, room: i32) -> i32;
    fn FindStringOrdinal(
        flags: u32,
        text: *const u16,
        size: i32,
        part: *const u16,
        part_size: i32,
        any_case: i32,
    ) -> i32;
    fn SetThreadDescription(thread: u64, text: *const u16) -> i32;
    fn GetThreadDescription(thread: u64, text: *mut *const u16) -> i32;
    fn GetCurrentThread() -> u64;
    fn AddDllDirectory(path: *const u16) -> u64;
    fn RemoveDllDirectory(cookie: u64) -> i32;
    fn LoadLibraryA(name: *const u8) -> u64;
    fn GetProcAddress(module: u64, name: *const u8) -> u64;
    fn RtlCaptureStackBackTrace(skip: u32, count: u32, target: *mut u64, hash: *mut u32) -> u16;
    fn AddVectoredExceptionHandler(first: u32, handler: extern "system" fn(u64) -> i32) -> u64;
    fn AddVectoredContinueHandler(first: u32, handler: extern "system" fn(u64) -> i32) -> u64;
    fn RemoveVectoredExceptionHandler(id: u64) -> u32;
    fn RemoveVectoredContinueHandler(id: u64) -> u32;
    fn RaiseException(code: u32, flags: u32, count: u32, values: *const u64);
}

#[link(name = "api-ms-win-core-path-l1-1-0", kind = "raw-dylib")]
unsafe extern "system" {
    fn PathCchCombine(target: *mut u16, room: usize, path: *const u16, more: *const u16) -> i32;
    fn PathCchRemoveFileSpec(path: *mut u16, size: usize) -> i32;
}

#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    fn RtlInitUnicodeString(target: *mut Text, text: *const u16);
    fn RtlCompareUnicodeString(a: *const Text, b: *const Text, any_case: u8) -> i32;
    fn RtlUnicodeStringToInteger(text: *const Text, base: u32, value: *mut u32) -> u32;
    fn RtlUnicodeToUTF8N(
        target: *mut u8,
        room: u32,
        size: *mut u32,
        text: *const u16,
        bytes: u32,
    ) -> u32;
    fn RtlIsNameInExpression(
        expression: *const Text,
        name: *const Text,
        any_case: u8,
        table: u64,
    ) -> u8;
}

#[repr(C)]
#[derive(Default)]
struct Text {
    size: u16,
    room: u16,
    address: u64,
}

#[link(name = "bcrypt", kind = "raw-dylib")]
unsafe extern "system" {
    fn BCryptOpenAlgorithmProvider(
        target: *mut u64,
        name: *const u16,
        by: *const u16,
        flags: u32,
    ) -> u32;
    fn BCryptCloseAlgorithmProvider(algorithm: u64, flags: u32) -> u32;
    fn BCryptSetProperty(
        object: u64,
        name: *const u16,
        value: *const u8,
        size: u32,
        flags: u32,
    ) -> u32;
    fn BCryptGetProperty(
        object: u64,
        name: *const u16,
        target: *mut u8,
        room: u32,
        size: *mut u32,
        flags: u32,
    ) -> u32;
    fn BCryptHash(
        algorithm: u64,
        secret: *const u8,
        secret_size: u32,
        data: *const u8,
        size: u32,
        target: *mut u8,
        room: u32,
    ) -> u32;
    fn BCryptDeriveKeyPBKDF2(
        algorithm: u64,
        password: *const u8,
        password_size: u32,
        salt: *const u8,
        salt_size: u32,
        count: u64,
        target: *mut u8,
        size: u32,
        flags: u32,
    ) -> u32;
    fn BCryptGenerateSymmetricKey(
        algorithm: u64,
        key: *mut u64,
        place: *mut u8,
        place_size: u32,
        secret: *const u8,
        size: u32,
        flags: u32,
    ) -> u32;
    fn BCryptEncrypt(
        key: u64,
        data: *const u8,
        size: u32,
        padding: *mut c_void,
        start: *mut u8,
        start_size: u32,
        target: *mut u8,
        room: u32,
        count: *mut u32,
        flags: u32,
    ) -> u32;
    fn BCryptDecrypt(
        key: u64,
        data: *const u8,
        size: u32,
        padding: *mut c_void,
        start: *mut u8,
        start_size: u32,
        target: *mut u8,
        room: u32,
        count: *mut u32,
        flags: u32,
    ) -> u32;
    fn BCryptDestroyKey(key: u64) -> u32;
    fn BCryptImportKeyPair(
        algorithm: u64,
        import: u64,
        kind: *const u16,
        key: *mut u64,
        data: *const u8,
        size: u32,
        flags: u32,
    ) -> u32;
    fn BCryptVerifySignature(
        key: u64,
        padding: *const c_void,
        hash: *const u8,
        hash_size: u32,
        signature: *const u8,
        size: u32,
        flags: u32,
    ) -> u32;
    fn BCryptSignHash(
        key: u64,
        padding: *const c_void,
        hash: *const u8,
        hash_size: u32,
        target: *mut u8,
        room: u32,
        size: *mut u32,
        flags: u32,
    ) -> u32;
}

#[link(name = "ucrtbase", kind = "raw-dylib")]
unsafe extern "C" {
    fn erf(x: f64) -> f64;
    fn erfc(x: f64) -> f64;
    fn nextafterf(x: f32, to: f32) -> f32;
    fn _byteswap_ulong(x: u32) -> u32;
    fn __sys_nerr() -> *const i32;
}

fn bytes(text: &str) -> Vec<u8> {
    let digits = text.as_bytes().chunks(2);
    let digits = digits.map(|pair| std::str::from_utf8(pair).unwrap());
    digits
        .map(|pair| u8::from_str_radix(pair, 16).unwrap())
        .collect()
}

/// What the notifications tell: what has happened and to which file.
fn changes(data: &[u8]) -> Vec<(u32, String)> {
    let mut found = Vec::new();
    let mut at = 0;
    while data.len() >= at + 12 {
        let number =
            |place: usize| u32::from_le_bytes(data[at + place..][..4].try_into().unwrap()) as usize;
        let name = data[at + 12..][..number(8)].chunks(2);
        let name: Vec<u16> = name.map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        found.push((number(4) as u32, String::from_utf16_lossy(&name)));
        match number(0) {
            0 => break,
            next => at += next,
        }
    }
    found
}

unsafe fn watches() {
    const LIST: u32 = 1;
    const ANY: u32 = 7;
    const OPEN: u32 = 3;
    const FOLDER: u32 = 0x0200_0000;
    const OVERLAPPED: u32 = 0x4000_0000;
    const NAMES_AND_WRITES: u32 = 0x13;
    const TIMEOUT: u32 = 258;
    let folder = r"C:\Pruebas\vigilada";
    let _ = std::fs::remove_dir_all(folder);
    std::fs::create_dir_all(format!(r"{folder}\dentro")).unwrap();
    unsafe {
        let path = wide(folder);
        let notice = FindFirstChangeNotificationW(path.as_ptr(), 0, 1);
        check("aún sin cambios", WaitForSingleObject(notice, 0), TIMEOUT);
        std::fs::write(format!(r"{folder}\dentro\otro"), "x").unwrap();
        check(
            "lo de dentro no cuenta",
            WaitForSingleObject(notice, 0),
            TIMEOUT,
        );
        std::fs::write(format!(r"{folder}\uno"), "x").unwrap();
        check("un archivo nuevo", WaitForSingleObject(notice, 1000), 0);
        check("otra vez", done(FindNextChangeNotification(notice)), Ok(()));
        check("sin nada más", WaitForSingleObject(notice, 0), TIMEOUT);
        check("cerrar", done(FindCloseChangeNotification(notice)), Ok(()));

        let flags = FOLDER | OVERLAPPED;
        let handle = CreateFileW(path.as_ptr(), LIST, ANY, 0, OPEN, flags, 0);
        let (mut data, mut state, mut count) = ([0u8; 1024], [0u64; 4], 0);
        let ask = |state: &mut [u64; 4], data: &mut [u8; 1024]| {
            let filter = NAMES_AND_WRITES;
            let size = data.len() as u32;
            let nothing = null_mut();
            done(ReadDirectoryChangesW(
                handle,
                data.as_mut_ptr(),
                size,
                1,
                filter,
                nothing,
                state,
                0,
            ))
        };
        check("mirar una carpeta", ask(&mut state, &mut data), Ok(()));
        check(
            "aún no",
            done(GetOverlappedResult(handle, &mut state, &mut count, 0)),
            Err(996),
        );
        std::fs::write(format!(r"{folder}\dentro\dos"), "x").unwrap();
        check(
            "avisa",
            done(GetOverlappedResult(handle, &mut state, &mut count, 1)),
            Ok(()),
        );
        check(
            "de qué",
            changes(&data[..count as usize]),
            vec![(1, r"dentro\dos".to_string())],
        );
        // What happens while nobody is looking is kept.
        std::fs::rename(format!(r"{folder}\uno"), format!(r"{folder}\tres")).unwrap();
        std::fs::remove_file(format!(r"{folder}\tres")).unwrap();
        check("la siguiente", ask(&mut state, &mut data), Ok(()));
        GetOverlappedResult(handle, &mut state, &mut count, 1);
        check(
            "todo lo de antes",
            changes(&data[..count as usize]),
            [(3, r"dentro\dos"), (4, "uno"), (5, "tres"), (2, "tres")]
                .map(|(action, name)| (action, name.to_string()))
                .to_vec(),
        );
        ask(&mut state, &mut data).unwrap();
        check("dejarlo", done(CancelIo(handle)), Ok(()));
        check(
            "queda anulada",
            done(GetOverlappedResult(handle, &mut state, &mut count, 1)),
            Err(995),
        );
        CloseHandle(handle);
    }
    let _ = std::fs::remove_dir_all(folder);
}

extern "system" fn go_on(pointers: u64) -> i32 {
    const CONTINUE_EXECUTION: i32 = -1;
    let code = unsafe { **(pointers as *const *const u32) };
    if code == 0x1234 {
        CONTINUE_EXECUTION
    } else {
        0
    }
}

static CONTINUED: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

extern "system" fn continued(_pointers: u64) -> i32 {
    CONTINUED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    0
}

unsafe fn system() {
    unsafe {
        let (mut value, mut count) = (0u32, 0);
        let new = 7u32.to_le_bytes();
        let place = (&raw mut value).cast();
        let written = WriteProcessMemory(GetCurrentProcess(), place, new.as_ptr(), 4, &mut count);
        check(
            "escribir en un proceso",
            (done(written), value, count),
            (Ok(()), 7, 4),
        );
        let block = VirtualAllocEx(GetCurrentProcess(), 0, 4096, 0x3000, 4);
        check("y reservar", block != 0, true);

        let mut target = [0; 64];
        let name = wide("españa.example");
        let size = IdnToAscii(0, name.as_ptr(), -1, target.as_mut_ptr(), 64);
        let ascii = read(target.as_ptr());
        check(
            "dominio",
            (size, ascii.as_str()),
            (22, "xn--espaa-rta.example"),
        );
        let name = wide(&ascii);
        IdnToUnicode(0, name.as_ptr(), -1, target.as_mut_ptr(), 64);
        check("y al revés", read(target.as_ptr()), "españa.example".into());

        let (text, part) = (wide("Uno dos DOS"), wide("dos"));
        let find = |flags, any| FindStringOrdinal(flags, text.as_ptr(), -1, part.as_ptr(), -1, any);
        check(
            "buscar",
            [find(0x40_0000, 0), find(0x80_0000, 1), find(0x20_0000, 0)],
            [4, 8, -1],
        );

        let mut found = null();
        SetThreadDescription(GetCurrentThread(), wide("principal").as_ptr());
        GetThreadDescription(GetCurrentThread(), &mut found);
        check("nombre del hilo", read(found), "principal".into());

        let (base, more) = (wide(r"C:\uno\dos"), wide(r"..\tres.txt"));
        PathCchCombine(target.as_mut_ptr(), 64, base.as_ptr(), more.as_ptr());
        check(
            "unir rutas",
            read(target.as_ptr()),
            r"C:\uno\tres.txt".into(),
        );
        PathCchRemoveFileSpec(target.as_mut_ptr(), 64);
        check("la carpeta", read(target.as_ptr()), r"C:\uno".into());

        // A DLL that is only found if its folder is added.
        let folder = r"C:\Pruebas\biblioteca";
        std::fs::create_dir_all(folder).unwrap();
        let from = r"C:\Windows\System32\version.dll";
        std::fs::copy(from, format!(r"{folder}\apartada.dll")).unwrap();
        let name = c"apartada.dll".as_ptr().cast();
        check("DLL apartada", LoadLibraryA(name), 0);
        let cookie = AddDllDirectory(wide(folder).as_ptr());
        check("con su carpeta", LoadLibraryA(name) != 0, true);
        check("quitarla", done(RemoveDllDirectory(cookie)), Ok(()));
        check("y otra vez", RemoveDllDirectory(cookie), 0);

        let mut frames = [0; 16];
        let count = RtlCaptureStackBackTrace(0, 16, frames.as_mut_ptr(), null_mut());
        check("quién llama", count > 2 && frames[2] != 0, true);

        let handlers = (
            AddVectoredExceptionHandler(1, go_on),
            AddVectoredContinueHandler(1, continued),
        );
        RaiseException(0x1234, 0, 0, null());
        let times = CONTINUED.load(std::sync::atomic::Ordering::Relaxed);
        check("seguir tras una excepción", times, 1);
        RemoveVectoredExceptionHandler(handlers.0);
        RemoveVectoredContinueHandler(handlers.1);

        let library = LoadLibraryA(c"vcruntime140.dll".as_ptr().cast());
        for name in [c"__RTDynamicCast", c"__std_type_info_compare", c"_purecall"] {
            let found = GetProcAddress(library, name.as_ptr().cast());
            check(name.to_str().unwrap(), found != 0, true);
        }
    }
}

unsafe fn native() {
    unsafe {
        let texts = ["Hola", "HOLA", "0x1F", "*.t?t", "NOTAS.TXT"].map(wide);
        let make = |text: &Vec<u16>| {
            let mut target = Text::default();
            RtlInitUnicodeString(&mut target, text.as_ptr());
            target
        };
        let [a, b, number, pattern, name] = [0, 1, 2, 3, 4].map(|index| make(&texts[index]));
        check("iguales", RtlCompareUnicodeString(&a, &b, 1), 0);
        check("distintos", RtlCompareUnicodeString(&a, &b, 0) > 0, true);
        let mut value = 0;
        let status = RtlUnicodeStringToInteger(&number, 0, &mut value);
        check("un número", (status, value), (0, 31));
        // With that mode, the pattern has to be in uppercase.
        let upper = wide("*.T?T");
        let upper = make(&upper);
        check("patrón", RtlIsNameInExpression(&upper, &name, 1, 0), 1);
        check(
            "sin igualar",
            RtlIsNameInExpression(&pattern, &name, 0, 0),
            0,
        );
        let (mut target, mut size) = ([0; 16], 0);
        let text = wide("año");
        RtlUnicodeToUTF8N(target.as_mut_ptr(), 16, &mut size, text.as_ptr(), 6);
        check("en UTF-8", &target[..size as usize], "año".as_bytes());

        check("erf", format!("{:.12}", erf(0.5)), "0.520499877813".into());
        check("erfc", format!("{:.6e}", erfc(3.0)), "2.209050e-5".into());
        check("siguiente", nextafterf(1.0, 2.0).to_bits(), 0x3F80_0001);
        check("al revés", _byteswap_ulong(0x1234_5678), 0x7856_3412);
        check("errores", *__sys_nerr(), 43);
    }
}

/// `BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO`.
#[repr(C)]
struct Authenticated {
    size: u32,
    version: u32,
    nonce: *const u8,
    nonce_size: u32,
    extra: *const u8,
    extra_size: u32,
    tag: *mut u8,
    tag_size: u32,
    context: *mut u8,
    context_size: u32,
    extra_done: u32,
    data_done: u64,
    flags: u32,
}

unsafe fn open(name: &str, flags: u32) -> u64 {
    let mut algorithm = 0;
    let status =
        unsafe { BCryptOpenAlgorithmProvider(&mut algorithm, wide(name).as_ptr(), null(), flags) };
    check(name, status, 0);
    algorithm
}

unsafe fn key(algorithm: u64, secret: &[u8]) -> u64 {
    let mut key = 0;
    let size = secret.len() as u32;
    let nothing = null_mut();
    unsafe {
        BCryptGenerateSymmetricKey(algorithm, &mut key, nothing, 0, secret.as_ptr(), size, 0)
    };
    key
}

unsafe fn cipher() {
    unsafe {
        let none = null_mut();
        let sha = open("SHA256", 0);
        let mut hash = [0; 32];
        BCryptHash(sha, null(), 0, b"abc".as_ptr(), 3, hash.as_mut_ptr(), 32);
        check(
            "SHA-256",
            hex(&hash),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad".into(),
        );
        let (mut size, mut count) = ([0; 4], 0);
        let name = wide("HashDigestLength");
        BCryptGetProperty(sha, name.as_ptr(), size.as_mut_ptr(), 4, &mut count, 0);
        check("lo que mide", u32::from_le_bytes(size), 32);
        BCryptCloseAlgorithmProvider(sha, 0);

        let keyed = open("SHA256", 8);
        let (secret, data) = (b"Jefe", b"what do ya want for nothing?");
        BCryptHash(
            keyed,
            secret.as_ptr(),
            4,
            data.as_ptr(),
            data.len() as u32,
            hash.as_mut_ptr(),
            32,
        );
        check(
            "HMAC",
            hex(&hash),
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843".into(),
        );
        BCryptDeriveKeyPBKDF2(
            keyed,
            b"password".as_ptr(),
            8,
            b"salt".as_ptr(),
            4,
            4096,
            hash.as_mut_ptr(),
            32,
            0,
        );
        check(
            "PBKDF2",
            hex(&hash),
            "c5e478d59288c841aa530db6845c4c8d962893a001ce4e11a4963873aa98134a".into(),
        );
        BCryptCloseAlgorithmProvider(keyed, 0);
        let mut nothing = 0;
        let unknown = wide("NADA");
        let status = BCryptOpenAlgorithmProvider(&mut nothing, unknown.as_ptr(), null(), 0);
        check("uno que no hay", status, 0xC000_0225);

        // Those of the SP 800-38A standard.
        let aes = open("AES", 0);
        let secret = bytes("2b7e151628aed2a6abf7158809cf4f3c");
        let cbc = key(aes, &secret);
        let data = bytes("6bc1bee22e409f96e93d7e117393172a");
        let mut start: Vec<u8> = (0..16).collect();
        let mut target = [0; 64];
        let status = BCryptEncrypt(
            cbc,
            data.as_ptr(),
            16,
            none,
            start.as_mut_ptr(),
            16,
            target.as_mut_ptr(),
            64,
            &mut count,
            1,
        );
        check("AES-CBC", (status, count), (0, 32));
        let expected = "7649abac8119b246cee98e9b12e9197d";
        check("el primer bloque", hex(&target[..16]), expected.into());
        let mut start: Vec<u8> = (0..16).collect();
        let ciphered = target;
        let status = BCryptDecrypt(
            cbc,
            ciphered.as_ptr(),
            32,
            none,
            start.as_mut_ptr(),
            16,
            target.as_mut_ptr(),
            64,
            &mut count,
            1,
        );
        check(
            "y de vuelta",
            (status, &target[..count as usize]),
            (0, &data[..]),
        );
        BCryptDestroyKey(cbc);

        // The fourth example of the GCM specification.
        let mode = wide("ChainingModeGCM");
        let name = wide("ChainingMode");
        BCryptSetProperty(aes, name.as_ptr(), mode.as_ptr().cast(), 32, 0);
        let gcm = key(aes, &bytes("feffe9928665731c6d6a8f9467308308"));
        let data = bytes(concat!(
            "d9313225f88406e5a55909c5aff5269a86a7a9531534f7da2e4c303d8a318a72",
            "1c3c0c95956809532fcf0e2449a6b525b16aedf5aa0de657ba637b39"
        ));
        let nonce = bytes("cafebabefacedbaddecaf888");
        let extra = bytes("feedfacedeadbeeffeedfacedeadbeefabaddad2");
        let mut tag = [0; 16];
        let mut info = Authenticated {
            size: size_of::<Authenticated>() as u32,
            version: 1,
            nonce: nonce.as_ptr(),
            nonce_size: 12,
            extra: extra.as_ptr(),
            extra_size: 20,
            tag: tag.as_mut_ptr(),
            tag_size: 16,
            context: null_mut(),
            context_size: 0,
            extra_done: 0,
            data_done: 0,
            flags: 0,
        };
        let length = data.len() as u32;
        let status = BCryptEncrypt(
            gcm,
            data.as_ptr(),
            length,
            (&raw mut info).cast(),
            none.cast(),
            0,
            target.as_mut_ptr(),
            64,
            &mut count,
            0,
        );
        check("AES-GCM", (status, count), (0, length));
        check(
            "su firma",
            hex(&tag),
            "5bc94fbc3221a5db94fae95ae7121a47".into(),
        );
        let ciphered = target;
        let mut open = |info: &mut Authenticated, target: &mut [u8; 64]| {
            BCryptDecrypt(
                gcm,
                ciphered.as_ptr(),
                length,
                (&raw mut *info).cast(),
                none.cast(),
                0,
                target.as_mut_ptr(),
                64,
                &mut count,
                0,
            )
        };
        check("abrirlo", open(&mut info, &mut target), 0);
        check("queda igual", &target[..data.len()], &data[..]);
        *info.tag ^= 1;
        check("con otra firma", open(&mut info, &mut target), 0xC000_A002);
        BCryptDestroyKey(gcm);
        BCryptCloseAlgorithmProvider(aes, 0);
    }
}

unsafe fn signatures() {
    unsafe {
        // The example of P-256 with SHA-256 and "sample" from RFC 6979.
        let point = concat!(
            "60fed4ba255a9d31c961eb74c6356d68c049b8923b61fa6ce669622e60f29fb6",
            "7903fe1008b8bc99a41ae9e95628bc64f2f1b20c2d7e9f5177a3c294d4462299"
        );
        let secret = "c9afa9d845ba75166b5c215767b1d6934e50c3db36e89b127b8a622b120f6721";
        let expected = concat!(
            "efd48b2aacb6a8fd1140dd9cd45e81d69d2c877b56aaf991c34d0ea84eaf3716",
            "f7cb1c942d657c41d436c7a1b6e29f65f3e900dbb9aff4064dc4ab2f843acda8"
        );
        let mut hash = [0; 32];
        const SHA256: u64 = 0x41;
        BCryptHash(
            SHA256,
            null(),
            0,
            b"sample".as_ptr(),
            6,
            hash.as_mut_ptr(),
            32,
        );
        let ecdsa = open("ECDSA_P256", 0);
        let blob = bytes(&format!("4543533220000000{point}{secret}"));
        let mut key = 0;
        let kind = wide("ECCPRIVATEBLOB");
        let size = blob.len() as u32;
        let status = BCryptImportKeyPair(ecdsa, 0, kind.as_ptr(), &mut key, blob.as_ptr(), size, 0);
        check("clave de P-256", status, 0);
        let (mut signature, mut count) = ([0; 64], 0);
        let target = signature.as_mut_ptr();
        BCryptSignHash(key, null(), hash.as_ptr(), 32, target, 64, &mut count, 0);
        check("firma", hex(&signature), expected.into());
        let verify = |signature: &[u8]| {
            BCryptVerifySignature(key, null(), hash.as_ptr(), 32, signature.as_ptr(), 64, 0)
        };
        check("comprobarla", verify(&signature), 0);
        signature[5] ^= 1;
        check("cambiada", verify(&signature), 0xC000_A000);
        BCryptDestroyKey(key);
        BCryptCloseAlgorithmProvider(ecdsa, 0);
    }
}

pub fn run() {
    unsafe {
        watches();
        system();
        native();
        cipher();
        signatures();
    }
}
