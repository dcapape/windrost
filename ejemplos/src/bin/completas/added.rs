//! The odd functions that remained from each DLL. What is expected comes from Microsoft's
//! documentation.

use crate::own::check;
use crate::{method, read, release, wide};
use std::ffi::{CStr, c_void};
use std::io::{Read, Write};
use std::mem::transmute;
use std::net::TcpListener;
use std::ptr::{null, null_mut};

type Id = [u8; 16];
type Value = [u64; 3];

const TITLE_SET: Id = id(0xF29F85E0_4FF9_1068_AB91_08002B27B3D9);
const SPECIAL_SET: Id = id(0xD725EBB0_C9B8_11D1_89BC_0000F804B057);
const PROPERTY_BAG: Id = id(0x55272A00_42CB_11CE_8135_00AA004BB851);

/// As it is written, with the first numbers reversed.
const fn id(whole: u128) -> Id {
    let b = whole.to_be_bytes();
    [
        b[3], b[2], b[1], b[0], b[5], b[4], b[7], b[6], b[8], b[9], b[10], b[11], b[12], b[13],
        b[14], b[15],
    ]
}

/// `PROPERTYKEY`.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
struct Key {
    set: Id,
    number: u32,
}

const TITLE: Key = Key {
    set: TITLE_SET,
    number: 2,
};

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetLastError() -> u32;
    fn GetModuleHandleW(name: *const u16) -> u64;
    fn InitializeSynchronizationBarrier(barrier: *mut [u64; 4], threads: i32, spins: i32) -> i32;
    fn EnterSynchronizationBarrier(barrier: *mut [u64; 4], flags: u32) -> i32;
    fn DeleteSynchronizationBarrier(barrier: *mut [u64; 4]) -> i32;
    fn LZOpenFileW(name: *const u16, opened: *mut [u8; 136], style: u16) -> i32;
    fn LZCopy(source: i32, target: i32) -> i32;
    fn LZClose(file: i32);
    fn GetEnvironmentStringsW() -> *const u16;
    fn FreeEnvironmentStringsW(block: *const u16) -> i32;
    fn SetEnvironmentStringsW(block: *const u16) -> i32;
    fn GlobalAddAtomExW(name: *const u16, flags: u32) -> u16;
    fn GlobalFindAtomW(name: *const u16) -> u16;
    fn GlobalDeleteAtom(atom: u16) -> u16;
    fn GetCurrentProcess() -> u64;
    fn GetCurrentProcessId() -> u32;
}

#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    fn RtlIpv4StringToAddressW(
        text: *const u16,
        strict: u8,
        end: *mut *const u16,
        address: *mut [u8; 4],
    ) -> i32;
    fn RtlIpv6AddressToStringW(address: *const [u8; 16], target: *mut u16) -> *mut u16;
}

#[link(name = "iphlpapi", kind = "raw-dylib")]
unsafe extern "system" {
    fn ParseNetworkString(
        text: *const u16,
        kinds: u32,
        found: *mut [u32; 132],
        port: *mut u16,
        prefix: *mut u8,
    ) -> u32;
    fn GetTcpStatistics(target: *mut [u32; 15]) -> u32;
}

#[link(name = "bcrypt", kind = "raw-dylib")]
unsafe extern "system" {
    fn BCryptOpenAlgorithmProvider(
        target: *mut u64,
        name: *const u16,
        provider: *const u16,
        flags: u32,
    ) -> u32;
    fn BCryptGenerateKeyPair(algorithm: u64, key: *mut u64, bits: u32, flags: u32) -> i32;
    fn BCryptFinalizeKeyPair(key: u64, flags: u32) -> i32;
    fn BCryptSecretAgreement(private: u64, public: u64, secret: *mut u64, flags: u32) -> i32;
    fn BCryptDeriveKey(
        secret: u64,
        how: *const u16,
        list: u64,
        target: *mut u8,
        size: u32,
        done: *mut u32,
        flags: u32,
    ) -> i32;
}

#[link(name = "crypt32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CryptHashMessage(
        with: *const [u64; 7],
        detached: i32,
        count: u32,
        data: *const *const u8,
        sizes: *const u32,
        target: *mut u8,
        target_size: *mut u32,
        digest: *mut u8,
        digest_size: *mut u32,
    ) -> i32;
    fn CryptVerifyMessageHash(
        with: *const [u64; 7],
        data: *const u8,
        size: u32,
        target: *mut u8,
        target_size: *mut u32,
        digest: *mut u8,
        digest_size: *mut u32,
    ) -> i32;
    fn CertEnumSystemStore(flags: u32, place: u64, argument: *mut u32, each: u64) -> i32;
    fn CryptFindLocalizedName(name: *const u16) -> *const u16;
}

#[link(name = "wininet", kind = "raw-dylib")]
unsafe extern "system" {
    fn InternetCreateUrlA(
        parts: *const [u64; 13],
        flags: u32,
        target: *mut u8,
        size: *mut u32,
    ) -> i32;
}

#[link(name = "urlmon", kind = "raw-dylib")]
unsafe extern "system" {
    fn CreateUri(url: *const u16, flags: u32, reserved: u64, target: *mut u64) -> i32;
    fn CoInternetCombineUrl(
        base: *const u16,
        url: *const u16,
        flags: u32,
        target: *mut u16,
        room: u32,
        size: *mut u32,
        reserved: u32,
    ) -> i32;
    fn FindMimeFromData(
        context: u64,
        url: *const u16,
        data: *const u8,
        size: u32,
        proposed: *const u16,
        flags: u32,
        target: *mut *mut u16,
        reserved: u32,
    ) -> i32;
    fn URLDownloadToFileW(
        caller: u64,
        url: *const u16,
        path: *const u16,
        reserved: u32,
        callback: u64,
    ) -> i32;
    // These are in `combase.dll`, and not in the DLL that takes the place of this one.
    fn CreateFormatEnumerator(count: u32, formats: *const [u64; 4], target: *mut u64) -> i32;
    fn CoInstall(
        context: u64,
        flags: u32,
        what: *const c_void,
        query: *const c_void,
        place: *const u16,
    ) -> i32;
}

#[link(name = "shlwapi", kind = "raw-dylib")]
unsafe extern "system" {
    fn AssocQueryStringW(
        flags: u32,
        what: u32,
        of: *const u16,
        extra: *const u16,
        target: *mut u16,
        size: *mut u32,
    ) -> i32;
    fn SHAllocShared(data: *const u8, size: u32, process: u32) -> u64;
    fn SHLockShared(block: u64, process: u32) -> *const u8;
    fn SHUnlockShared(data: *const u8) -> i32;
    fn SHFreeShared(block: u64, process: u32) -> i32;
}

#[link(name = "propsys", kind = "raw-dylib")]
unsafe extern "system" {
    fn PSPropertyKeyFromString(text: *const u16, key: *mut Key) -> i32;
    fn PSStringFromPropertyKey(key: *const Key, target: *mut u16, size: u32) -> i32;
    fn PSGetPropertyKeyFromName(name: *const u16, key: *mut Key) -> i32;
    fn PSGetNameFromPropertyKey(key: *const Key, name: *mut *mut u16) -> i32;
    fn PSCreateMemoryPropertyStore(id: *const Id, target: *mut u64) -> i32;
    fn PSPropertyBag_WriteStr(bag: u64, name: *const u16, value: *const u16) -> i32;
    fn PSPropertyBag_ReadStr(bag: u64, name: *const u16, target: *mut u16, size: i32) -> i32;
    fn PSPropertyBag_WriteInt(bag: u64, name: *const u16, value: i32) -> i32;
    fn PSPropertyBag_ReadInt(bag: u64, name: *const u16, target: *mut i32) -> i32;
    fn InitPropVariantFromStringVector(
        list: *const *const u16,
        count: u32,
        target: *mut Value,
    ) -> i32;
    fn PropVariantToString(value: *const Value, target: *mut u16, size: u32) -> i32;
    fn PropVariantGetElementCount(value: *const Value) -> u32;
}

#[link(name = "ole32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CoTaskMemFree(block: *mut u8);
    fn PropVariantClear(value: *mut Value) -> i32;
    fn FmtIdToPropStgName(set: *const Id, name: *mut u16) -> i32;
    fn PropStgNameToFmtId(name: *const u16, set: *mut Id) -> i32;
    fn StgCreateDocfile(name: *const u16, mode: u32, reserved: u32, target: *mut u64) -> i32;
    fn StgCreatePropSetStg(storage: u64, reserved: u32, target: *mut u64) -> i32;
    fn CreateFileMoniker(path: *const u16, target: *mut u64) -> i32;
    fn CreateStreamOnHGlobal(block: u64, frees: i32, target: *mut u64) -> i32;
}

#[link(name = "comctl32", kind = "raw-dylib")]
unsafe extern "system" {
    fn ImageList_Create(width: i32, height: i32, flags: u32, count: i32, grow: i32) -> u64;
    fn ImageList_SetImageCount(list: u64, count: u32) -> i32;
    fn ImageList_GetImageCount(list: u64) -> i32;
    fn ImageList_GetIconSize(list: u64, width: *mut i32, height: *mut i32) -> i32;
    fn ImageList_Destroy(list: u64) -> i32;
    fn ImageList_Write(list: u64, stream: u64) -> i32;
    fn ImageList_Read(stream: u64) -> u64;
}

#[link(name = "dbghelp", kind = "raw-dylib")]
unsafe extern "system" {
    fn EnumerateLoadedModulesW64(process: u64, each: u64, argument: *mut u32) -> i32;
    fn ImageRvaToSection(headers: u64, base: u64, address: u32) -> *const [u8; 40];
}

#[link(name = "setupapi", kind = "raw-dylib")]
unsafe extern "system" {
    fn SetupInstallFileW() -> i32;
}

#[link(name = "netapi32", kind = "raw-dylib")]
unsafe extern "system" {
    fn NetApiBufferAllocate(size: u32, target: *mut u64) -> u32;
    fn NetApiBufferSize(block: u64, size: *mut u32) -> u32;
    fn NetApiBufferFree(block: u64) -> u32;
}

#[link(name = "winspool.drv", kind = "raw-dylib", modifiers = "+verbatim")]
unsafe extern "system" {
    fn EnumPortsW(
        server: u64,
        level: u32,
        target: u64,
        size: u32,
        needed: *mut u32,
        count: *mut u32,
    ) -> i32;
}

#[link(name = "d2d1", kind = "raw-dylib")]
unsafe extern "system" {
    #[rustfmt::skip]
    fn D2D1GetGradientMeshInteriorPointsFromCoonsPatch(
        a: *const Point,
        b: *const Point,
        c: *const Point,
        d: *const Point,
        e: *const Point,
        f: *const Point,
        g: *const Point,
        h: *const Point,
        i: *const Point,
        j: *const Point,
        k: *const Point,
        l: *const Point,
        w: *mut Point,
        x: *mut Point,
        y: *mut Point,
        z: *mut Point,
    );
}

type Point = [f32; 2];

unsafe fn taken(text: *mut u16) -> String {
    unsafe {
        let copy = read(text);
        CoTaskMemFree(text.cast());
        copy
    }
}

unsafe fn system() {
    unsafe {
        // Two enter and only one is told that it is the last.
        let mut barrier = [0u64; 4];
        check(
            "barrera",
            InitializeSynchronizationBarrier(&mut barrier, 2, -1),
            1,
        );
        let place = (&raw mut barrier) as usize;
        let other =
            std::thread::spawn(move || EnterSynchronizationBarrier(place as *mut [u64; 4], 0));
        let own = EnterSynchronizationBarrier(place as *mut [u64; 4], 0);
        check("uno es el último", own + other.join().unwrap(), 1);
        DeleteSynchronizationBarrier(&mut barrier);

        // "hola " and nine letters repeated from the beginning.
        let packed = b"SZDD\x88\xF0\x27\x33At\x0E\0\0\0\x1Fhola \xF0\xF6";
        std::fs::write(r"C:\breve.tx_", packed).unwrap();
        let source = LZOpenFileW(wide(r"C:\breve.tx_").as_ptr(), &mut [0; 136], 0);
        let target = LZOpenFileW(wide(r"C:\breve.txt").as_ptr(), &mut [0; 136], 0x1000);
        let size = LZCopy(source, target);
        LZClose(source);
        LZClose(target);
        check("descomprimir", size, 14);
        let text = std::fs::read_to_string(r"C:\breve.txt").unwrap();
        check("lo descomprimido", text.as_str(), "hola hola hola");
        for name in [r"C:\breve.tx_", r"C:\breve.txt"] {
            std::fs::remove_file(name).unwrap();
        }

        let before = GetEnvironmentStringsW();
        let new = wide("UNA=1\0OTRA=2\0");
        check(
            "cambiar el entorno",
            SetEnvironmentStringsW(new.as_ptr()),
            1,
        );
        let found = ["UNA", "OTRA", "PATH"].map(|name| std::env::var(name).unwrap_or_default());
        check("el entorno nuevo", found.join(","), "1,2,".into());
        SetEnvironmentStringsW(before);
        FreeEnvironmentStringsW(before);
        check("el de antes", std::env::var("PATH").is_ok(), true);

        let name = wide("átomo suelto");
        let atom = GlobalAddAtomExW(name.as_ptr(), 0);
        check("átomo", GlobalFindAtomW(name.as_ptr()), atom);
        GlobalDeleteAtom(atom);

        unsafe extern "system" fn count(_: *const u16, _: u64, size: u32, total: *mut u32) -> i32 {
            unsafe { *total += (size > 0) as u32 };
            1
        }
        let mut total = 0;
        let each = count as *const () as u64;
        let done = EnumerateLoadedModulesW64(GetCurrentProcess(), each, &mut total);
        check("módulos cargados", (done, total > 3), (1, true));
        let base = GetModuleHandleW(null());
        let headers = base + *((base + 60) as *const u32) as u64;
        let section = ImageRvaToSection(headers, base, *((headers + 40) as *const u32));
        let name = section.as_ref().map(|section| &section[..5]);
        check("dónde empieza el programa", name, Some(b".text"));
    }
}

unsafe fn network() {
    unsafe {
        let text = wide("10.1.2.3:80");
        let (mut end, mut address) = (null(), [0; 4]);
        let status = RtlIpv4StringToAddressW(text.as_ptr(), 1, &mut end, &mut address);
        check(
            "leer una dirección",
            (status, address, read(end)),
            (0, [10, 1, 2, 3], ":80".into()),
        );
        let mut target = [0u16; 46];
        let mut six = [0; 16];
        six[15] = 1;
        RtlIpv6AddressToStringW(&six, target.as_mut_ptr());
        check("escribir otra", read(target.as_ptr()), "::1".into());

        const IPV4_SERVICE: u32 = 2;
        let (mut found, mut port, mut prefix) = ([0; 132], 0, 0);
        let whole = wide("127.0.0.1:80");
        let status = ParseNetworkString(
            whole.as_ptr(),
            IPV4_SERVICE,
            &mut found,
            &mut port,
            &mut prefix,
        );
        check("dirección y puerto", (status, port != 0), (0, true));
        let wrong = wide("127.0.0.1");
        let status = ParseNetworkString(
            wrong.as_ptr(),
            IPV4_SERVICE,
            &mut found,
            &mut port,
            &mut prefix,
        );
        check("sin puerto", status, 87);
        check("cuentas de TCP", GetTcpStatistics(&mut [0; 15]), 0);
    }
}

unsafe fn secrets() {
    unsafe {
        let mut algorithm = 0;
        let name = wide("ECDH_P256");
        BCryptOpenAlgorithmProvider(&mut algorithm, name.as_ptr(), null(), 0);
        let mut keys = [0; 2];
        for key in &mut keys {
            BCryptGenerateKeyPair(algorithm, key, 256, 0);
            check("dos claves", BCryptFinalizeKeyPair(*key, 0), 0);
        }
        let shared = [(0, 1), (1, 0)].map(|(own, other)| {
            let (mut secret, mut key, mut size) = (0, [0; 32], 0);
            BCryptSecretAgreement(keys[own], keys[other], &mut secret, 0);
            let how = wide("HASH");
            let place = key.as_mut_ptr();
            let status = BCryptDeriveKey(secret, how.as_ptr(), 0, place, 32, &mut size, 0);
            // With SHA-1 if nothing is specified.
            check("el secreto", (status, size), (0, 20));
            key
        });
        check("es el mismo", shared[0], shared[1]);
        check("y no está vacío", shared[0] != [0; 32], true);

        let id = c"2.16.840.1.101.3.4.2.1";
        // The size and how it is written, and the algorithm.
        let with = [0x1_0001 << 32 | 56, 0, id.as_ptr() as u64, 0, 0, 0, 0];
        let (text, size) = (b"hola".as_ptr(), 4);
        let (mut message, mut length) = ([0u8; 256], 256);
        let none = null_mut();
        let place = message.as_mut_ptr();
        let done = CryptHashMessage(
            &with,
            0,
            1,
            &text,
            &size,
            place,
            &mut length,
            null_mut(),
            none,
        );
        check("mensaje resumido", (done, message[0]), (1, 0x30));
        let (mut back, mut room) = ([0u8; 16], 16);
        let mut verify = |message: &[u8]| {
            CryptVerifyMessageHash(
                &with,
                message.as_ptr(),
                length,
                back.as_mut_ptr(),
                &mut room,
                null_mut(),
                null_mut(),
            )
        };
        check("está bien", verify(&message), 1);
        message[length as usize - 1] ^= 1;
        check(
            "cambiado",
            (verify(&message), GetLastError()),
            (0, 0x8009_1007),
        );
        check("lo resumido", &back[..4], b"hola");

        unsafe extern "system" fn count(
            _: *const u16,
            _: u32,
            _: u64,
            _: u64,
            total: *mut u32,
        ) -> i32 {
            unsafe { *total += 1 };
            1
        }
        let mut total = 0;
        CertEnumSystemStore(0x1_0000, 0, &mut total, count as *const () as u64);
        check("almacenes", total > 3, true);
        let name = CryptFindLocalizedName(wide("my").as_ptr());
        check("cómo se llama", read(name), "Personal".into());
    }
}

unsafe fn addresses() {
    unsafe {
        let mut uri = 0;
        let url = wide("http://ana@Ejemplo.es:8080/a/b.txt?c=1#d");
        check("dirección", CreateUri(url.as_ptr(), 0, 0, &mut uri), 0);
        let text: extern "system" fn(u64, u32, *mut *const u16, u32) -> i32 =
            transmute(method(uri, 3));
        // Extension, fragment, server, path, query and user.
        let parts = [4, 5, 6, 8, 10, 14].map(|part| {
            let mut found = null();
            text(uri, part, &mut found, 0);
            read(found)
        });
        check(
            "sus partes",
            parts.join(" "),
            ".txt #d ejemplo.es /a/b.txt ?c=1 ana".into(),
        );
        let number: extern "system" fn(u64, u32, *mut u32, u32) -> i32 = transmute(method(uri, 5));
        let numbers = [16, 17].map(|part| {
            let mut found = 0;
            number(uri, part, &mut found, 0);
            found
        });
        check("puerto y clase", numbers, [8080, 2]);
        release(uri);

        let (mut whole, mut size) = ([0u16; 100], 0);
        let base = wide("http://ejemplo.es/a/b/c.html");
        let other = wide("../d.png");
        let room = whole.len() as u32;
        let place = whole.as_mut_ptr();
        CoInternetCombineUrl(base.as_ptr(), other.as_ptr(), 0, place, room, &mut size, 0);
        check(
            "combinar",
            read(whole.as_ptr()),
            "http://ejemplo.es/a/d.png".into(),
        );

        let mut kind = null_mut();
        let data = b"GIF89a\x01\0\x01\0\0\0\0";
        FindMimeFromData(0, null(), data.as_ptr(), 13, null(), 0, &mut kind, 0);
        check("de qué clase es", taken(kind), "image/gif".into());

        // `FORMATETC`: `CF_UNICODETEXT`, all of its content, in memory.
        let format = [13, 0, 0xFFFF_FFFF_0000_0001, 1];
        let (mut list, mut found, mut count) = (0, [0u64; 4], 0);
        let status = CreateFormatEnumerator(1, &format, &mut list);
        check("lista de formatos", status, 0);
        let next: extern "system" fn(u64, u32, *mut [u64; 4], *mut u32) -> i32 =
            transmute(method(list, 3));
        let status = next(list, 1, &mut found, &mut count);
        check("el formato", (status, count, found[0] as u16), (0, 1, 13));
        let status = next(list, 1, &mut found, &mut count);
        check("no hay más", (status, count), (1, 0));
        release(list);
        let status = CoInstall(0, 0, null(), null(), null());
        check("instalar un control", status < 0, true);

        const CONTENT_TYPE: u32 = 14;
        let (mut kind, mut size) = ([0u16; 64], 64);
        let status = AssocQueryStringW(
            0,
            CONTENT_TYPE,
            wide(".txt").as_ptr(),
            null(),
            kind.as_mut_ptr(),
            &mut size,
        );
        check(
            "la de un archivo",
            (status, read(kind.as_ptr())),
            (0, "text/plain".into()),
        );

        let host = c"ejemplo.es";
        let mut parts = [0u64; 13];
        parts[0] = 104;
        parts[2] = 3 << 32;
        parts[3] = host.as_ptr() as u64;
        parts[4] = 8080 << 32 | host.count_bytes() as u64;
        let path = c"/a b";
        parts[9] = path.as_ptr() as u64;
        let (mut whole, mut size) = ([0u8; 64], 64);
        let done = InternetCreateUrlA(&parts, 0, whole.as_mut_ptr(), &mut size);
        let text = CStr::from_bytes_until_nul(&whole).unwrap().to_str();
        check(
            "unir las partes",
            (done, text.unwrap()),
            (1, "http://ejemplo.es:8080/a b"),
        );
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetModuleHandleA(name: *const u8) -> u64;
            fn GetProcAddress(module: u64, name: *const u8) -> u64;
        }
        // Windows only provides it by its number: linked by name, the program would not open. Here
        // it belongs to `shell32`, which acts as `wininet`.
        type Legal = unsafe extern "system" fn(*const u16, *const u16) -> i32;
        let library = GetModuleHandleA(c"shell32.dll".as_ptr().cast());
        let is_legal = GetProcAddress(library, c"IsDomainLegalCookieDomainW".as_ptr().cast());
        assert_ne!(is_legal, 0);
        let is_legal: Legal = transmute(is_legal);
        let legal = |domain, host| is_legal(wide(domain).as_ptr(), wide(host).as_ptr());
        let found = [
            legal("ejemplo.es", "www.ejemplo.es"),
            legal("es", "www.ejemplo.es"),
        ];
        check("dominio de una galleta", found, [1, 0]);
    }
}

unsafe fn download() {
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = server.local_addr().unwrap().port();
    let answering = std::thread::spawn(move || {
        let (mut client, _) = server.accept().unwrap();
        let mut asked = Vec::new();
        let mut part = [0; 512];
        while !asked.windows(4).any(|end| end == b"\r\n\r\n") {
            match client.read(&mut part) {
                Ok(size @ 1..) => asked.extend_from_slice(&part[..size]),
                _ => break,
            }
        }
        let answer = "HTTP/1.1 200 OK\r\nContent-Length: 7\r\nConnection: close\r\n\r\nbajado\n";
        client.write_all(answer.as_bytes()).unwrap();
        String::from_utf8_lossy(&asked)
            .lines()
            .next()
            .unwrap_or_default()
            .to_string()
    });
    let url = wide(&format!("http://127.0.0.1:{port}/cosa.txt"));
    let path = r"C:\bajado.txt";
    let status = unsafe { URLDownloadToFileW(0, url.as_ptr(), wide(path).as_ptr(), 0, 0) };
    check("bajar", status, 0);
    check(
        "lo que se pide",
        answering.join().unwrap(),
        "GET /cosa.txt HTTP/1.1".into(),
    );
    let text = std::fs::read_to_string(path).unwrap_or_default();
    check("lo bajado", text.as_str(), "bajado\n");
    let _ = std::fs::remove_file(path);
}

unsafe fn shared() {
    unsafe {
        let own = GetCurrentProcessId();
        let block = SHAllocShared(b"compartido".as_ptr(), 10, own);
        let data = SHLockShared(block, own);
        let text = match data.is_null() {
            true => &[],
            false => std::slice::from_raw_parts(data, 10),
        };
        check("memoria compartida", text, b"compartido");
        SHUnlockShared(data);
        check("y soltarla", SHFreeShared(block, own), 1);
    }
}

unsafe fn properties() {
    unsafe {
        let text = "{F29F85E0-4FF9-1068-AB91-08002B27B3D9} 2";
        let none = Key {
            set: [0; 16],
            number: 0,
        };
        let mut key = none;
        let status = PSPropertyKeyFromString(wide(text).as_ptr(), &mut key);
        check("clave escrita", (status, key), (0, TITLE));
        let mut back = [0; 64];
        PSStringFromPropertyKey(&key, back.as_mut_ptr(), 64);
        check("escribirla", read(back.as_ptr()), text.into());
        let mut key = none;
        PSGetPropertyKeyFromName(wide("System.Title").as_ptr(), &mut key);
        check("por su nombre", key, TITLE);
        let mut name = null_mut();
        PSGetNameFromPropertyKey(&key, &mut name);
        check("su nombre", taken(name), "System.Title".into());

        let mut bag = 0;
        let status = PSCreateMemoryPropertyStore(&PROPERTY_BAG, &mut bag);
        check("bolsa", (status, bag != 0), (0, true));
        let (size, title) = (wide("Tamaño"), wide("Título"));
        PSPropertyBag_WriteInt(bag, size.as_ptr(), 42);
        PSPropertyBag_WriteStr(bag, title.as_ptr(), wide("Uno").as_ptr());
        let mut number = 0;
        PSPropertyBag_ReadInt(bag, size.as_ptr(), &mut number);
        let mut text = [0; 16];
        PSPropertyBag_ReadStr(bag, title.as_ptr(), text.as_mut_ptr(), 16);
        check(
            "lo de la bolsa",
            (number, read(text.as_ptr())),
            (42, "Uno".into()),
        );
        release(bag);

        let texts = ["rojo", "verde"].map(wide);
        let list = texts.each_ref().map(|text| text.as_ptr());
        let mut value = [0; 3];
        InitPropVariantFromStringVector(list.as_ptr(), 2, &mut value);
        check("lista de textos", PropVariantGetElementCount(&value), 2);
        let mut text = [0; 32];
        PropVariantToString(&value, text.as_mut_ptr(), 32);
        check("juntos", read(text.as_ptr()), "rojo; verde".into());
        PropVariantClear(&mut value);
    }
}

unsafe fn property_sets() {
    unsafe {
        for (set, name) in [
            (TITLE_SET, "\u{5}SummaryInformation"),
            (SPECIAL_SET, "\u{5}Q30lsldxJoudresxAaaqpcawXc"),
        ] {
            let mut found = [0; 32];
            FmtIdToPropStgName(&set, found.as_mut_ptr());
            check("nombre de un conjunto", read(found.as_ptr()), name.into());
            let mut back = [0; 16];
            PropStgNameToFmtId(wide(name).as_ptr(), &mut back);
            check("y al revés", back, set);
        }
        const CREATE: u32 = 0x1012;
        const OPEN: u32 = 0x12;
        let path = wide(r"C:\propiedades.dat");
        let (mut storage, mut sets, mut set) = (0, 0, 0);
        StgCreateDocfile(path.as_ptr(), CREATE, 0, &mut storage);
        let status = StgCreatePropSetStg(storage, 0, &mut sets);
        check("conjuntos", status, 0);
        let create: extern "system" fn(u64, *const Id, u64, u32, u32, *mut u64) -> i32 =
            transmute(method(sets, 3));
        check(
            "crear uno",
            create(sets, &TITLE_SET, 0, 0, CREATE, &mut set),
            0,
        );
        // One property by its number and another by its name.
        let named = wide("Páginas");
        let which = [[1, 2], [0, named.as_ptr() as u64]];
        let title = wide("El título");
        let values: [Value; 2] = [[31, title.as_ptr() as u64, 0], [3, 7, 0]];
        type Put = extern "system" fn(u64, u32, *const [u64; 2], *const Value, u32) -> i32;
        type Get = extern "system" fn(u64, u32, *const [u64; 2], *mut Value) -> i32;
        let put: Put = transmute(method(set, 4));
        let status = put(set, 2, which.as_ptr(), values.as_ptr(), 2);
        check("escribir dos", status, 0);
        release(set);
        let open: extern "system" fn(u64, *const Id, u32, *mut u64) -> i32 =
            transmute(method(sets, 4));
        check("abrirlo", open(sets, &TITLE_SET, OPEN, &mut set), 0);
        let mut found: [Value; 2] = [[0; 3]; 2];
        let get: Get = transmute(method(set, 3));
        let status = get(set, 2, which.as_ptr(), found.as_mut_ptr());
        let text = match found[0][0] as u16 {
            31 => read(found[0][1] as *const u16),
            _ => String::new(),
        };
        check(
            "leerlas",
            (status, text, found[1][1] as u32),
            (0, "El título".into(), 7),
        );
        PropVariantClear(&mut found[0]);
        release(set);
        release(sets);
        release(storage);
        let _ = std::fs::remove_file(r"C:\propiedades.dat");
    }
}

unsafe fn objects() {
    unsafe {
        let [mut first, mut second, mut common] = [0; 3];
        CreateFileMoniker(wide(r"C:\a\b\uno.txt").as_ptr(), &mut first);
        CreateFileMoniker(wide(r"C:\a\c\dos.txt").as_ptr(), &mut second);
        let join: extern "system" fn(u64, u64, *mut u64) -> i32 = transmute(method(first, 18));
        let status = join(first, second, &mut common);
        check("lo que comparten", (status, common != 0), (0, true));
        let show = |name: u64| {
            type Show = extern "system" fn(u64, u64, u64, *mut *mut u16) -> i32;
            let show: Show = transmute(method(name, 20));
            let mut text = null_mut();
            show(name, 0, 0, &mut text);
            taken(text)
        };
        check("hasta dónde", show(common), r"C:\a".into());
        let mut way = 0;
        let join: extern "system" fn(u64, u64, *mut u64) -> i32 = transmute(method(first, 19));
        let status = join(first, second, &mut way);
        check(
            "cómo se llega",
            (status, show(way)),
            (0, r"..\..\c\dos.txt".into()),
        );
        let mut back = 0;
        let invert: extern "system" fn(u64, *mut u64) -> i32 = transmute(method(first, 17));
        check(
            "lo que lo anula",
            (invert(first, &mut back), back != 0),
            (0, true),
        );
        for moniker in [first, second, common, way, back] {
            if moniker != 0 {
                release(moniker);
            }
        }

        const COLOR32: u32 = 0x20;
        let list = ImageList_Create(16, 24, COLOR32, 3, 1);
        ImageList_SetImageCount(list, 3);
        let mut stream = 0;
        CreateStreamOnHGlobal(0, 1, &mut stream);
        check("guardar imágenes", ImageList_Write(list, stream), 1);
        let seek: extern "system" fn(u64, i64, u32, u64) -> i32 = transmute(method(stream, 5));
        seek(stream, 0, 0, 0);
        let back = ImageList_Read(stream);
        let (mut width, mut height) = (0, 0);
        ImageList_GetIconSize(back, &mut width, &mut height);
        check(
            "leerlas otra vez",
            (ImageList_GetImageCount(back), width, height),
            (3, 16, 24),
        );
        ImageList_Destroy(back);
        ImageList_Destroy(list);
        release(stream);

        // A straight square: the inner ones fall at thirds.
        let point = |row: f32, column: f32| [column * 3.0, row * 3.0];
        let edge = [
            (0., 0.),
            (0., 1.),
            (0., 2.),
            (0., 3.),
            (1., 3.),
            (2., 3.),
            (3., 3.),
            (3., 2.),
            (3., 1.),
            (3., 0.),
            (2., 0.),
            (1., 0.),
        ]
        .map(|(row, column)| point(row, column));
        let [a, b, c, d, e, f, g, h, i, j, k, l] = edge.each_ref().map(|one| &raw const *one);
        let mut inside = [[0f32; 2]; 4];
        let [w, x, y, z] = inside.each_mut().map(|one| &raw mut *one);
        D2D1GetGradientMeshInteriorPointsFromCoonsPatch(
            a, b, c, d, e, f, g, h, i, j, k, l, w, x, y, z,
        );
        let inside = inside.map(|point| point.map(|part| part.round() as i32));
        check("malla de colores", inside, [[3, 3], [6, 3], [3, 6], [6, 6]]);
    }
}

unsafe fn absent() {
    unsafe {
        check("instalar", (SetupInstallFileW(), GetLastError()), (0, 50));
        let (mut needed, mut count) = (9, 9);
        let done = EnumPortsW(0, 1, 0, 0, &mut needed, &mut count);
        check("puertos de impresora", (done, needed, count), (1, 0, 0));
        let (mut block, mut size) = (0, 0);
        NetApiBufferAllocate(48, &mut block);
        NetApiBufferSize(block, &mut size);
        check("bloque de red", (block != 0, size >= 48), (true, true));
        check("soltarlo", NetApiBufferFree(block), 0);
    }
}

pub fn run() {
    let parts: [unsafe fn(); 10] = [
        system,
        network,
        secrets,
        addresses,
        download,
        shared,
        properties,
        property_sets,
        objects,
        absent,
    ];
    for part in parts {
        unsafe { part() };
    }
}
