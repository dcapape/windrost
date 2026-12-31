//! The services of other computers and of devices: shared folders, cards, Bluetooth, the event
//! log… They do not exist in windrost, and each one says it in its own way.

use crate::{check, hex, read, wide};
use std::io::Error;
use std::ptr::{null, null_mut};

#[link(name = "mpr", kind = "raw-dylib")]
unsafe extern "system" {
    fn WNetGetConnectionW(local: *const u16, remote: *mut u16, size: *mut u32) -> u32;
    fn WNetGetUniversalNameW(path: *const u16, level: u32, to: *mut u8, size: *mut u32) -> u32;
    fn WNetGetUserW(name: *const u16, user: *mut u16, size: *mut u32) -> u32;
    fn WNetOpenEnumW(scope: u32, kind: u32, usage: u32, from: u64, list: *mut u64) -> u32;
    fn WNetEnumResourceW(list: u64, count: *mut u32, to: *mut u8, size: *mut u32) -> u32;
    fn WNetCloseEnum(list: u64) -> u32;
    fn WNetAddConnection2W(what: u64, password: u64, user: u64, flags: u32) -> u32;
}

#[link(name = "winscard", kind = "raw-dylib")]
unsafe extern "system" {
    static g_rgSCardT1Pci: [u32; 2];
    fn SCardEstablishContext(scope: u32, a: u64, b: u64, context: *mut u64) -> i32;
}

#[link(name = "authz", kind = "raw-dylib")]
unsafe extern "system" {
    fn AuthzInitializeResourceManager(
        flags: u32,
        check: u64,
        groups: u64,
        free: u64,
        name: *const u16,
        manager: *mut u64,
    ) -> i32;
    fn AuthzInitializeContextFromSid(
        flags: u32,
        user: *const u8,
        manager: u64,
        expiration: u64,
        identifier: u64,
        arguments: u64,
        context: *mut u64,
    ) -> i32;
    fn AuthzAccessCheck(
        flags: u32,
        context: u64,
        request: *const [u64; 5],
        audit: u64,
        descriptor: *const u8,
        more: u64,
        more_count: u32,
        reply: *const [u64; 4],
        results: u64,
    ) -> i32;
    fn AuthzFreeContext(context: u64) -> i32;
    fn AuthzFreeResourceManager(manager: u64) -> i32;
}

#[link(name = "bthprops.cpl", kind = "raw-dylib", modifiers = "+verbatim")]
unsafe extern "system" {
    fn BluetoothFindFirstRadio(search: *const u32, radio: *mut u64) -> u64;
}

#[link(name = "bluetoothapis", kind = "raw-dylib")]
unsafe extern "system" {
    fn BluetoothGATTGetServices(device: u64, a: u16, b: u64, count: *mut u16, flags: u32) -> i32;
}

#[link(name = "wevtapi", kind = "raw-dylib")]
unsafe extern "system" {
    fn EvtQuery(session: u64, path: *const u16, query: *const u16, flags: u32) -> u64;
}

#[link(name = "credui", kind = "raw-dylib")]
unsafe extern "system" {
    fn CredUIParseUserNameW(
        name: *const u16,
        user: *mut u16,
        user_size: u32,
        domain: *mut u16,
        domain_size: u32,
    ) -> u32;
}

#[link(name = "avrt", kind = "raw-dylib")]
unsafe extern "system" {
    fn AvSetMmThreadCharacteristicsW(task: *const u16, index: *mut u32) -> u64;
    fn AvRevertMmThreadCharacteristics(task: u64) -> i32;
}

#[link(name = "cryptui", kind = "raw-dylib")]
unsafe extern "system" {
    fn CryptUIDlgViewCertificateW(what: u64, changed: u64) -> i32;
}

#[link(name = "normaliz", kind = "raw-dylib")]
unsafe extern "system" {
    fn IdnToAscii(flags: u32, name: *const u16, length: i32, to: *mut u16, size: i32) -> i32;
}

#[link(name = "dcomp", kind = "raw-dylib")]
unsafe extern "system" {
    fn DCompositionCreateDevice(dxgi: u64, interface: *const [u8; 16], device: *mut u64) -> i32;
}

#[link(name = "msacm32", kind = "raw-dylib")]
unsafe extern "system" {
    fn acmMetrics(object: u64, wanted: u32, to: *mut u32) -> u32;
    fn acmStreamOpen(
        stream: *mut u64,
        driver: u64,
        from: u64,
        to: u64,
        filter: u64,
        callback: u64,
        instance: u64,
        flags: u32,
    ) -> u32;
}

#[link(name = "cldapi", kind = "raw-dylib")]
unsafe extern "system" {
    fn CfGetPlaceholderStateFromAttributeTag(attributes: u32, tag: u32) -> u32;
}

#[link(name = "ktmw32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CreateTransaction(a: u64, b: u64, c: u32, d: u32, e: u32, f: u32, name: *const u16) -> u64;
    fn CommitTransaction(transaction: u64) -> i32;
}

#[link(name = "oledlg", kind = "raw-dylib")]
unsafe extern "system" {
    #[link_ordinal(8)]
    fn OleUIBusyA(what: u64) -> u32;
}

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetCurrentThread() -> u64;
    fn GetThreadPriority(thread: u64) -> i32;
}

/// What `GetLastError` says.
fn last() -> i32 {
    Error::last_os_error().raw_os_error().unwrap_or(0)
}

pub unsafe fn run() {
    unsafe {
        shares();
        others();
        authorization();
        priority();
    }
}

unsafe fn shares() {
    const NOT_CONNECTED: u32 = 2250;
    const BAD_DEVICE: u32 = 1200;
    let (drive, bad, path) = (wide("C:"), wide("nada"), wide(r"C:\Windows\win.ini"));
    let mut text = [0u16; 64];
    let mut size = 64;
    unsafe {
        let status = WNetGetConnectionW(drive.as_ptr(), text.as_mut_ptr(), &mut size);
        check("unidad que no es de la red", status, NOT_CONNECTED);
        let status = WNetGetConnectionW(bad.as_ptr(), text.as_mut_ptr(), &mut size);
        check("unidad que no lo es", status, BAD_DEVICE);
        let mut place = [0u8; 64];
        let status = WNetGetUniversalNameW(path.as_ptr(), 1, place.as_mut_ptr(), &mut size);
        check("ruta que no es de la red", status, NOT_CONNECTED);
        size = 1;
        let status = WNetGetUserW(null(), text.as_mut_ptr(), &mut size);
        check("usuario sin sitio", (status, size), (234, 8));
        let status = WNetGetUserW(null(), text.as_mut_ptr(), &mut size);
        check(
            "usuario",
            (status, read(text.as_ptr())),
            (0, "usuario".into()),
        );
        let (mut list, mut count) = (0, u32::MAX);
        let status = WNetOpenEnumW(1, 0, 0, 0, &mut list);
        check("lista de conexiones", (status, list != 0), (0, true));
        size = place.len() as u32;
        let status = WNetEnumResourceW(list, &mut count, place.as_mut_ptr().cast(), &mut size);
        check("lista vacía", (status, count), (259, 0));
        check("lista cerrada", WNetCloseEnum(list), 0);
        check("lista que no lo es", WNetCloseEnum(0), 6);
        let status = WNetOpenEnumW(2, 0, 0, 0, &mut list);
        check("toda la red", (status, list), (1222, 0));
        check("conectar a nada", WNetAddConnection2W(0, 0, 0, 0), 87);
    }
}

unsafe fn others() {
    unsafe {
        let mut made = 1;
        let status = SCardEstablishContext(0, 0, 0, &mut made);
        check(
            "tarjetas",
            (hex(status as u32), made),
            (hex(0x8010_001D), 0),
        );
        check("protocolo de tarjeta", g_rgSCardT1Pci, [2, 8]);

        let found = BluetoothFindFirstRadio(&4, &mut made);
        check("radio Bluetooth", (found, last()), (0, 259));
        let status = BluetoothGATTGetServices(0, 0, 0, &mut 0, 0);
        check("aparato Bluetooth", hex(status as u32), hex(0x8007_0006));

        let found = EvtQuery(0, wide("Nothing").as_ptr(), null(), 1);
        check("registro de sucesos", (found, last()), (0, 15007));

        let (mut user, mut domain) = ([0u16; 16], [0u16; 16]);
        let mut parse = |name: &str| {
            let name = wide(name);
            let (user, domain) = (user.as_mut_ptr(), domain.as_mut_ptr());
            let status = CredUIParseUserNameW(name.as_ptr(), user, 16, domain, 16);
            (status, read(user), read(domain))
        };
        let expected = (0, "ana".into(), "casa".into());
        check("dominio y usuario", parse(r"casa\ana"), expected);
        check("usuario sin dominio", parse("ana").0, 1315);

        check(
            "ver un certificado",
            (CryptUIDlgViewCertificateW(0, 0), last()),
            (0, 50),
        );

        let mut ascii = [0u16; 64];
        let name = wide("ñandú.es");
        let length = IdnToAscii(0, name.as_ptr(), -1, ascii.as_mut_ptr(), 64);
        check(
            "nombre de red en ASCII",
            (length > 0, read(ascii.as_ptr())),
            (true, "xn--and-6ma2c.es".into()),
        );

        made = 1;
        let status = DCompositionCreateDevice(0, &[0; 16], &mut made);
        check("capas", (hex(status as u32), made), (hex(0x8026_3001), 0));

        let mut count = u32::MAX;
        check("códecs", (acmMetrics(0, 1, &mut count), count), (0, 0));
        made = 1;
        let status = acmStreamOpen(&mut made, 0, 0, 0, 0, 0, 0, 0);
        check("conversión de sonido", (status, made), (512, 0));

        let state = CfGetPlaceholderStateFromAttributeTag(0x20, 0);
        check("archivo que no está en la nube", state, 0);
        let made = CreateTransaction(0, 0, 0, 0, 0, 0, null());
        check("transacción", CommitTransaction(made), 1);
        check("cuadro de OLE, por número", OleUIBusyA(0), 112);
    }
}

unsafe fn authorization() {
    unsafe {
        let mut manager = 0;
        let done = AuthzInitializeResourceManager(1, 0, 0, 0, null(), &mut manager);
        check("gestor de permisos", (done, manager != 0), (1, true));
        // `S-1-1-0`: everyone.
        let everyone = [1, 1, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0u8];
        let mut context = 0;
        let user = everyone.as_ptr();
        let done = AuthzInitializeContextFromSid(0, user, manager, 0, 0, 0, &mut context);
        check("usuario por su SID", (done, context != 0), (1, true));
        let request = [0x12_0089, 0, 0, 0, 0];
        let (mut granted, mut error) = (0u32, u32::MAX);
        let reply = [1, &raw mut granted as u64, 0, &raw mut error as u64];
        // Absolute, without anything set.
        let descriptor = [1u8; 1]
            .iter()
            .chain(&[0; 39])
            .copied()
            .collect::<Vec<u8>>();
        let done = AuthzAccessCheck(
            0,
            context,
            &request,
            0,
            descriptor.as_ptr(),
            0,
            0,
            &reply,
            0,
        );
        check("permisos", (done, granted, error), (1, 0x12_0089, 0));
        check("usuario liberado", AuthzFreeContext(context), 1);
        check("gestor liberado", AuthzFreeResourceManager(manager), 1);
    }
}

unsafe fn priority() {
    unsafe {
        let before = GetThreadPriority(GetCurrentThread());
        let (unknown, audio) = (wide("Otra cosa"), wide("pro audio"));
        let mut index = 0;
        let task = AvSetMmThreadCharacteristicsW(unknown.as_ptr(), &mut index);
        check("tarea desconocida", (task, last()), (0, 1550));
        let task = AvSetMmThreadCharacteristicsW(audio.as_ptr(), &mut index);
        check("tarea de sonido", (task != 0, index != 0), (true, true));
        check("más prioridad", GetThreadPriority(GetCurrentThread()), 2);
        check("tarea terminada", AvRevertMmThreadCharacteristics(task), 1);
        check("la de antes", GetThreadPriority(GetCurrentThread()), before);
        check("terminar nada", AvRevertMmThreadCharacteristics(0), 0);
    }
}
