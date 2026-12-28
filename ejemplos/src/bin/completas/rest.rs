//! The functions that have been gradually completed in the other libraries. What is expected comes
//! from Microsoft's documentation.

use crate::own::check;
use crate::{Hex, done, method, read, release, wide};
use std::mem::transmute;
use std::ptr::{null, null_mut};

type Id = [u32; 4];

#[link(name = "ole32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CoInitializeEx(reserved: u64, mode: u32) -> i32;
    fn CreateItemMoniker(bar: *const u16, item: *const u16, target: *mut u64) -> i32;
    fn CreateFileMoniker(path: *const u16, target: *mut u64) -> i32;
    fn CreateAntiMoniker(target: *mut u64) -> i32;
    fn CreateGenericComposite(first: u64, rest: u64, target: *mut u64) -> i32;
    fn CreateBindCtx(reserved: u32, target: *mut u64) -> i32;
    fn MkParseDisplayName(context: u64, name: *const u16, eaten: *mut u32, target: *mut u64)
    -> i32;
    fn CoCreateFreeThreadedMarshaler(outer: u64, target: *mut u64) -> i32;
    fn CoGetContextToken(target: *mut u64) -> i32;
    fn CoTaskMemFree(block: *mut u8);
}

#[link(name = "combase", kind = "raw-dylib")]
unsafe extern "system" {
    fn WindowsCreateString(text: *const u16, length: u32, target: *mut u64) -> i32;
    fn WindowsDeleteString(text: u64) -> i32;
    fn WindowsGetStringRawBuffer(text: u64, length: *mut u32) -> *const u16;
    fn WindowsTrimStringStart(text: u64, extra: u64, target: *mut u64) -> i32;
    fn WindowsTrimStringEnd(text: u64, extra: u64, target: *mut u64) -> i32;
    fn RoGetActivationFactory(name: u64, id: *const Id, target: *mut u64) -> i32;
    fn RoRegisterActivationFactories(
        names: *const u64,
        factories: *const extern "system" fn(u64, *mut u64) -> i32,
        count: u32,
        cookie: *mut u64,
    ) -> i32;
    fn RoRevokeActivationFactories(cookie: u64);
}

const UNKNOWN: Id = [0, 0, 0xC0, 0x4600_0000];
const MARSHAL: Id = [3, 0, 0xC0, 0x4600_0000];

unsafe fn shown(moniker: u64) -> String {
    unsafe {
        let mut context = 0;
        CreateBindCtx(0, &mut context);
        let show: extern "system" fn(u64, u64, u64, *mut *mut u16) -> i32 =
            transmute(method(moniker, 20));
        let mut text = null_mut();
        show(moniker, context, 0, &mut text);
        let name = read(text);
        CoTaskMemFree(text.cast());
        release(context);
        name
    }
}

/// Gives any object as the factory: the one that acts as `IMarshal`.
extern "system" fn factory(_name: u64, target: *mut u64) -> i32 {
    unsafe { CoCreateFreeThreadedMarshaler(0, target) }
}

unsafe fn objects() {
    unsafe {
        CoInitializeEx(0, 2);
        let (mut file, mut item, mut both, mut anti, mut left) = (0, 0, 0, 0, 0);
        CreateFileMoniker(wide(r"C:\uno.txt").as_ptr(), &mut file);
        CreateItemMoniker(wide("!").as_ptr(), wide("dos").as_ptr(), &mut item);
        let status = CreateGenericComposite(file, item, &mut both);
        check(
            "juntar nombres",
            (status, shown(both)),
            (0, r"C:\uno.txt!dos".into()),
        );
        let mut kind = 0u32;
        let system: extern "system" fn(u64, *mut u32) -> i32 = transmute(method(both, 22));
        check(
            "clase del conjunto",
            (system(both, &mut kind), kind),
            (0, 1),
        );
        CreateAntiMoniker(&mut anti);
        CreateGenericComposite(both, anti, &mut left);
        check("anular el último", shown(left), r"C:\uno.txt".into());
        let mut again = 0;
        let compose: extern "system" fn(u64, u64, i32, *mut u64) -> i32 =
            transmute(method(file, 11));
        compose(file, item, 0, &mut again);
        let is_equal: extern "system" fn(u64, u64) -> i32 = transmute(method(both, 13));
        check(
            "conjuntos iguales",
            (is_equal(both, again), is_equal(both, file)),
            (0, 1),
        );
        for object in [file, item, both, anti, left, again] {
            release(object);
        }

        let (mut context, mut eaten, mut class) = (0, 0, 0);
        CreateBindCtx(0, &mut context);
        let text = "clsid:00000001-0000-0000-C000-000000000046:";
        let status = MkParseDisplayName(context, wide(text).as_ptr(), &mut eaten, &mut class);
        check(
            "nombre de una clase",
            (status, eaten),
            (0, text.len() as u32),
        );
        check(
            "cómo se escribe",
            shown(class).to_uppercase(),
            text.to_uppercase(),
        );
        release(class);
        let status = MkParseDisplayName(context, wide("nada").as_ptr(), &mut eaten, &mut class);
        check("nombre sin sentido", (status < 0, class), (true, 0));
        release(context);

        let (mut free, mut marshal, mut own) = (0, 0, 0);
        let status = CoCreateFreeThreadedMarshaler(0, &mut free);
        let ask: extern "system" fn(u64, *const Id, *mut u64) -> i32 = transmute(method(free, 0));
        check(
            "de cualquier hilo",
            (status, ask(free, &MARSHAL, &mut marshal)),
            (0, 0),
        );
        let ask: extern "system" fn(u64, *const Id, *mut u64) -> i32 =
            transmute(method(marshal, 0));
        ask(marshal, &UNKNOWN, &mut own);
        check("el mismo objeto", own, free);
        release(own);
        release(marshal);
        check("sin nadie más", release(free), 0);

        let (mut one, mut two) = (0, 0);
        CoGetContextToken(&mut one);
        CoGetContextToken(&mut two);
        check("contexto", (one != 0, one), (true, two));
    }
}

unsafe fn string(text: &str) -> u64 {
    let mut string = 0;
    unsafe { WindowsCreateString(wide(text).as_ptr(), text.len() as u32, &mut string) };
    string
}

unsafe fn runtime() {
    unsafe {
        let (text, extra) = (string("--uno-dos--"), string("-"));
        let (mut start, mut end) = (0, 0);
        WindowsTrimStringStart(text, extra, &mut start);
        WindowsTrimStringEnd(text, extra, &mut end);
        let show = |text| read(WindowsGetStringRawBuffer(text, null_mut()));
        check(
            "recortar",
            (show(start), show(end)),
            ("uno-dos--".into(), "--uno-dos".into()),
        );
        let name = string("MiOs.Prueba.Clase");
        let (mut cookie, mut found) = (0, 0);
        let missing = RoGetActivationFactory(name, &UNKNOWN, &mut found);
        check("clase sin poner", Hex(missing).0 as u32, 0x8004_0154);
        let factories: [extern "system" fn(u64, *mut u64) -> i32; 1] = [factory];
        RoRegisterActivationFactories(&name, factories.as_ptr(), 1, &mut cookie);
        let status = RoGetActivationFactory(name, &UNKNOWN, &mut found);
        check("clase del programa", (status, found != 0), (0, true));
        release(found);
        RoRevokeActivationFactories(cookie);
        let status = RoGetActivationFactory(name, &UNKNOWN, &mut found);
        check("clase quitada", (status < 0, found), (true, 0));
        for text in [text, extra, start, end, name] {
            WindowsDeleteString(text);
        }
    }
}

// --- Permissions and registry ---

#[repr(C)]
struct Access {
    rights: u32,
    mode: u32,
    inheritance: u32,
    trustee: [u64; 4],
}

#[link(name = "advapi32", kind = "raw-dylib")]
unsafe extern "system" {
    fn ConvertStringSecurityDescriptorToSecurityDescriptorW(
        text: *const u16,
        revision: u32,
        target: *mut *mut u8,
        size: *mut u32,
    ) -> i32;
    fn ConvertSecurityDescriptorToStringSecurityDescriptorW(
        descriptor: *const u8,
        revision: u32,
        wanted: u32,
        target: *mut *mut u16,
        size: *mut u32,
    ) -> i32;
    fn ConvertStringSidToSidW(text: *const u16, target: *mut u64) -> i32;
    fn SetEntriesInAclW(
        count: u32,
        entries: *const Access,
        old: *const u8,
        target: *mut *mut u8,
    ) -> u32;
    fn GetExplicitEntriesFromAclW(
        list: *const u8,
        count: *mut u32,
        target: *mut *mut Access,
    ) -> u32;
    fn InitializeSecurityDescriptor(descriptor: *mut u8, revision: u32) -> i32;
    fn SetSecurityDescriptorDacl(d: *mut u8, present: i32, list: *const u8, d: i32) -> i32;
    fn MakeSelfRelativeSD(descriptor: *const u8, target: *mut u8, size: *mut u32) -> i32;
    fn MakeAbsoluteSD(
        descriptor: *const u8,
        target: *mut u8,
        size: *mut u32,
        list: *mut u8,
        list_size: *mut u32,
        audit: *mut u8,
        audit_size: *mut u32,
        owner: *mut u8,
        owner_size: *mut u32,
        group: *mut u8,
        group_size: *mut u32,
    ) -> i32;
    fn RegCreateKeyW(key: u64, path: *const u16, target: *mut u64) -> u32;
    fn RegCloseKey(key: u64) -> u32;
    fn RegCopyTreeW(from: u64, path: *const u16, to: u64) -> u32;
    fn RegDeleteTreeW(key: u64, path: *const u16) -> u32;
    fn RegDeleteKeyW(key: u64, path: *const u16) -> u32;
    fn RegSetKeyValueA(
        key: u64,
        path: *const u8,
        name: *const u8,
        kind: u32,
        data: *const u8,
        size: u32,
    ) -> u32;
    fn RegDeleteKeyValueW(key: u64, path: *const u16, name: *const u16) -> u32;
    fn RegGetValueW(
        key: u64,
        path: *const u16,
        name: *const u16,
        flags: u32,
        kind: *mut u32,
        data: *mut u16,
        size: *mut u32,
    ) -> u32;
    fn RegLoadMUIStringW(
        key: u64,
        name: *const u16,
        target: *mut u16,
        size: u32,
        needed: *mut u32,
        flags: u32,
        folder: *const u16,
    ) -> u32;
    fn RegLoadKeyW(key: u64, path: *const u16, file: *const u16) -> u32;
    fn CryptAcquireContextW(
        provider: *mut u64,
        container: *const u16,
        name: *const u16,
        kind: u32,
        flags: u32,
    ) -> i32;
    fn CryptCreateHash(p: u64, algorithm: u32, key: u64, flags: u32, target: *mut u64) -> i32;
    fn CryptHashData(hash: u64, data: *const u8, size: u32, flags: u32) -> i32;
    fn CryptDuplicateHash(hash: u64, reserved: u64, flags: u32, target: *mut u64) -> i32;
    fn CryptGetHashParam(h: u64, what: u32, target: *mut u8, size: *mut u32, flags: u32) -> i32;
}

unsafe fn permissions() {
    const LIST: u32 = 4;
    const EVERYTHING: u32 = 0xF;
    unsafe {
        let show = |descriptor: *const u8, wanted| {
            let (mut text, mut size) = (null_mut(), 0);
            let status = ConvertSecurityDescriptorToStringSecurityDescriptorW(
                descriptor, 1, wanted, &mut text, &mut size,
            );
            done(status).map(|()| read(text))
        };
        let whole =
            "O:BAG:SYD:PAI(D;;FA;;;BG)(A;OICI;FRFX;;;BU)(A;;0x1301bf;;;AU)S:(AU;SAFA;GA;;;WD)";
        // Those that are several names together are written at once, or with their number.
        let expected =
            "O:BAG:SYD:PAI(D;;FA;;;BG)(A;OICI;0x1200a9;;;BU)(A;;0x1301bf;;;AU)S:(AU;SAFA;GA;;;WD)";
        let mut descriptor = null_mut();
        let mut size = 0;
        let status = ConvertStringSecurityDescriptorToSecurityDescriptorW(
            wide(whole).as_ptr(),
            1,
            &mut descriptor,
            &mut size,
        );
        check("permisos leídos", done(status), Ok(()));
        check(
            "y escritos",
            show(descriptor, EVERYTHING),
            Ok(expected.into()),
        );
        check("solo el dueño", show(descriptor, 1), Ok("O:BA".into()));

        let mut sizes = [0; 5];
        let none = null_mut();
        let [a, b, c, d, e] = &mut sizes;
        let status = MakeAbsoluteSD(descriptor, none, a, none, b, none, c, none, d, none, e);
        check("sin sitio", (done(status), sizes[0]), (Err(122), 40));
        let mut parts = sizes.map(|size| vec![0u8; size as usize]);
        let [a, b, c, d, e] = &mut sizes;
        let [whole, list, audit, owner, group] = &mut parts;
        let status = MakeAbsoluteSD(
            descriptor,
            whole.as_mut_ptr(),
            a,
            list.as_mut_ptr(),
            b,
            audit.as_mut_ptr(),
            c,
            owner.as_mut_ptr(),
            d,
            group.as_mut_ptr(),
            e,
        );
        check("con punteros", done(status), Ok(()));
        check(
            "dice lo mismo",
            show(parts[0].as_ptr(), EVERYTHING),
            Ok(expected.into()),
        );
        let mut packed = [0; 512];
        let mut size = packed.len() as u32;
        let status = MakeSelfRelativeSD(parts[0].as_ptr(), packed.as_mut_ptr(), &mut size);
        check("en un bloque", done(status), Ok(()));
        check(
            "y sigue igual",
            show(packed.as_ptr(), EVERYTHING),
            Ok(expected.into()),
        );

        let mut users = 0;
        ConvertStringSidToSidW(wide("S-1-5-32-545").as_ptr(), &mut users);
        let entry = |mode, rights| Access {
            rights,
            mode,
            inheritance: 0,
            trustee: [0, 0, 0, users],
        };
        let (mut list, mut wider) = (null_mut(), null_mut());
        let entries = [entry(1, 0x12_0089), entry(3, 0x1_0000)];
        let status = SetEntriesInAclW(2, entries.as_ptr(), null(), &mut list);
        let more = entry(1, 0x12_00A0);
        SetEntriesInAclW(1, &more, list, &mut wider);
        let mut descriptor = [0; 40];
        InitializeSecurityDescriptor(descriptor.as_mut_ptr(), 1);
        SetSecurityDescriptorDacl(descriptor.as_mut_ptr(), 1, wider, 0);
        check("lista nueva", status, 0);
        check(
            "ampliada",
            show(descriptor.as_ptr(), LIST),
            Ok("D:(D;;SD;;;BU)(A;;0x1200a9;;;BU)".into()),
        );
        let (mut count, mut found) = (0, null_mut());
        GetExplicitEntriesFromAclW(wider, &mut count, &mut found);
        let found = std::slice::from_raw_parts(found, count as usize);
        let found: Vec<_> = found.iter().map(|one| (one.mode, one.rights)).collect();
        check(
            "quién puede qué",
            found,
            vec![(3, 0x1_0000), (1, 0x12_00A9)],
        );

        let (mut provider, mut hash, mut copy) = (0, 0, 0);
        CryptAcquireContextW(&mut provider, null(), null(), 24, 0xF000_0000);
        CryptCreateHash(provider, 0x8003, 0, 0, &mut hash);
        CryptHashData(hash, b"ab".as_ptr(), 2, 0);
        CryptDuplicateHash(hash, 0, 0, &mut copy);
        CryptHashData(copy, b"c".as_ptr(), 1, 0);
        let (mut result, mut size) = ([0; 16], 16);
        CryptGetHashParam(copy, 2, result.as_mut_ptr(), &mut size, 0);
        let expected = "900150983cd24fb0d6963f7d28e17f72";
        check("resumen copiado", crate::hex(&result), expected.into());
    }
}

unsafe fn registry() {
    const USER: u64 = 0x8000_0001;
    const TEXT: u32 = 1;
    unsafe {
        let path = |rest: &str| wide(&format!(r"Software\mi-os-resto{rest}"));
        let set = |rest: &str, value: &str| {
            let path = format!("Software\\mi-os-resto{rest}\0");
            let value = format!("{value}\0");
            let name = c"nombre".as_ptr().cast();
            let size = value.len() as u32;
            RegSetKeyValueA(USER, path.as_ptr(), name, TEXT, value.as_ptr(), size)
        };
        let get = |rest: &str| {
            let (mut text, mut size) = ([0u16; 64], 128);
            let name = wide("nombre");
            let status = RegGetValueW(
                USER,
                path(rest).as_ptr(),
                name.as_ptr(),
                2,
                null_mut(),
                text.as_mut_ptr(),
                &mut size,
            );
            (status, read(text.as_ptr()))
        };
        check("valor en una clave nueva", set(r"\uno\dentro", "ñu"), 0);
        set(r"\uno", "fuera");
        let mut target = 0;
        RegCreateKeyW(USER, path(r"\copia").as_ptr(), &mut target);
        check(
            "copiar claves",
            RegCopyTreeW(USER, path(r"\uno").as_ptr(), target),
            0,
        );
        RegCloseKey(target);
        check("copia", get(r"\copia"), (0, "fuera".into()));
        check("copia de dentro", get(r"\copia\dentro"), (0, "ñu".into()));
        let name = wide("nombre");
        check(
            "quitar un valor",
            RegDeleteKeyValueW(USER, path(r"\copia").as_ptr(), name.as_ptr()),
            0,
        );
        check("ya no está", get(r"\copia").0, 2);

        let mut key = 0;
        RegCreateKeyW(USER, path(r"\uno").as_ptr(), &mut key);
        let load = || {
            let (mut text, mut needed) = ([0; 64], 0);
            let place = text.as_mut_ptr();
            let status = RegLoadMUIStringW(key, name.as_ptr(), place, 128, &mut needed, 0, null());
            (status, read(text.as_ptr()), needed)
        };
        check("texto corriente", load(), (0, "fuera".into(), 12));
        set(r"\uno", "@noexiste.dll,-5");
        check("texto de una DLL que no está", load().0 != 0, true);
        RegCloseKey(key);
        check(
            "cargar un archivo",
            RegLoadKeyW(USER, name.as_ptr(), name.as_ptr()),
            1314,
        );
        RegDeleteTreeW(USER, path("").as_ptr());
        check("sin rastro", RegDeleteKeyW(USER, path("").as_ptr()), 2);
    }
}

// --- `shlwapi`, `shell32` and `propsys` ---

#[repr(C)]
struct Offered {
    id: *const Id,
    offset: u32,
}

#[link(name = "shlwapi", kind = "raw-dylib")]
unsafe extern "system" {
    #[link_ordinal(12)]
    fn SHCreateMemStream(data: *const u8, size: u32) -> u64;
    #[link_ordinal(184)]
    fn IStream_Read(stream: u64, target: *mut u8, size: u32) -> i32;
    #[link_ordinal(213)]
    fn IStream_Reset(stream: u64) -> i32;
    #[link_ordinal(214)]
    fn IStream_Size(stream: u64, size: *mut u64) -> i32;
    #[link_ordinal(219)]
    fn QISearch(object: u64, offered: *const Offered, id: *const Id, target: *mut u64) -> i32;
    fn PathMatchSpecW(name: *const u16, patterns: *const u16) -> i32;
    fn StrFormatByteSizeW(size: i64, target: *mut u16, room: u32) -> *mut u16;
    fn StrToInt64ExW(text: *const u16, flags: u32, target: *mut i64) -> i32;
    fn UrlGetPartW(url: *const u16, t: *mut u16, size: *mut u32, part: u32, flags: u32) -> i32;
    fn UrlCanonicalizeW(url: *const u16, target: *mut u16, size: *mut u32, flags: u32) -> i32;
}

#[link(name = "shell32", kind = "raw-dylib")]
unsafe extern "system" {
    #[link_ordinal(171)]
    fn PathCleanupSpec(folder: *const u16, name: *mut u16) -> i32;
    #[link_ordinal(190)]
    fn ILCreateFromPathW(path: *const u16) -> *mut u8;
    #[link_ordinal(155)]
    fn ILFree(list: *mut u8);
    fn SHGetPathFromIDListW(list: *const u8, target: *mut u16) -> i32;
}

type Value = [u64; 3];

#[link(name = "propsys", kind = "raw-dylib")]
unsafe extern "system" {
    fn InitPropVariantFromStringVector(
        texts: *const *const u16,
        count: u32,
        target: *mut Value,
    ) -> i32;
    fn PropVariantToStringAlloc(value: *const Value, target: *mut *mut u16) -> i32;
    fn PropVariantGetElementCount(value: *const Value) -> u32;
    fn PropVariantChangeType(t: *mut Value, value: *const Value, flags: u32, kind: u16) -> i32;
    fn PropVariantToInt32(value: *const Value, target: *mut i32) -> i32;
    fn PropVariantCompareEx(a: *const Value, b: *const Value, unit: u32, flags: u32) -> i32;
}

unsafe fn shell() {
    unsafe {
        let mut object = 0;
        CoCreateFreeThreadedMarshaler(0, &mut object);
        let offered = [
            Offered {
                id: &MARSHAL,
                offset: 0,
            },
            Offered {
                id: null(),
                offset: 0,
            },
        ];
        let mut found = 0;
        let status = QISearch(object, offered.as_ptr(), &MARSHAL, &mut found);
        check("buscar una interfaz", (status, found), (0, object));
        check("con otra referencia", release(object), 1);
        let status = QISearch(object, offered.as_ptr(), &[5, 6, 7, 8], &mut found);
        check(
            "interfaz que no tiene",
            (status as u32, found),
            (0x8000_4002, 0),
        );
        release(object);

        let stream = SHCreateMemStream(b"hola".as_ptr(), 4);
        let (mut size, mut data) = (0, [0; 4]);
        IStream_Size(stream, &mut size);
        let first = IStream_Read(stream, data.as_mut_ptr(), 4);
        let rest = IStream_Read(stream, data.as_mut_ptr(), 1);
        IStream_Reset(stream);
        let again = IStream_Read(stream, data.as_mut_ptr(), 4);
        check(
            "flujo",
            (size, first, rest < 0, again, &data),
            (4, 0, true, 0, b"hola"),
        );
        release(stream);

        let mut name = wide("uno:dos?.txt");
        let changed = PathCleanupSpec(null(), name.as_mut_ptr());
        check(
            "nombre limpio",
            (changed, read(name.as_ptr())),
            (1, "uno-dos-.txt".into()),
        );
        let list = ILCreateFromPathW(wide(r"C:\Windows").as_ptr());
        let mut path = [0; 260];
        SHGetPathFromIDListW(list, path.as_mut_ptr());
        check(
            "lista de una ruta",
            read(path.as_ptr()),
            r"C:\Windows".into(),
        );
        ILFree(list);
        check(
            "ruta que no está",
            ILCreateFromPathW(wide(r"C:\no\está").as_ptr()),
            null_mut(),
        );

        let matches = |name, patterns| PathMatchSpecW(wide(name).as_ptr(), wide(patterns).as_ptr());
        check(
            "máscaras",
            (matches("a.txt", "*.doc;*.TXT"), matches("a.txt", "?.do*")),
            (1, 0),
        );
        let mut text = [0; 64];
        StrFormatByteSizeW(1536, text.as_mut_ptr(), 64);
        check("tamaño escrito", read(text.as_ptr()), "1.50 KB".into());
        let mut number = 0;
        StrToInt64ExW(wide(" 0x1F").as_ptr(), 1, &mut number);
        check("número", number, 31);
        let mut size = 64;
        UrlGetPartW(
            wide("https://ejemplo.es:81/a?b").as_ptr(),
            text.as_mut_ptr(),
            &mut size,
            2,
            0,
        );
        check(
            "equipo de una dirección",
            read(text.as_ptr()),
            "ejemplo.es".into(),
        );
        size = 64;
        let url = wide("http://ejemplo.es/a/../b");
        UrlCanonicalizeW(url.as_ptr(), text.as_mut_ptr(), &mut size, 0);
        check(
            "dirección sencilla",
            read(text.as_ptr()),
            "http://ejemplo.es/b".into(),
        );

        let (one, two) = (wide("uno"), wide("dos"));
        let (mut value, mut whole) = ([0; 3], null_mut());
        InitPropVariantFromStringVector([one.as_ptr(), two.as_ptr()].as_ptr(), 2, &mut value);
        let count = PropVariantGetElementCount(&value);
        PropVariantToStringAlloc(&value, &mut whole);
        check(
            "lista de textos",
            (count, read(whole)),
            (2, "uno; dos".into()),
        );
        let digits = wide("42");
        let text: Value = [31, digits.as_ptr() as u64, 0];
        let mut number = [0; 3];
        let status = PropVariantChangeType(&mut number, &text, 0, 3);
        check(
            "de texto a número",
            (status, number[0] as u16, number[1] as u32),
            (0, 3, 42),
        );
        let mut value = 0;
        PropVariantToInt32(&text, &mut value);
        check("lo mismo", value, 42);
        let order = PropVariantCompareEx(&[3, 5, 0], &[3, 7, 0], 0, 0);
        check("cuál va antes", order, -1);
    }
}

// --- `crypt32` ---

#[repr(C)]
struct Blob {
    size: u32,
    data: *mut u8,
}

#[link(name = "crypt32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CryptBinaryToStringW(
        data: *const u8,
        size: u32,
        flags: u32,
        target: *mut u16,
        room: *mut u32,
    ) -> i32;
    fn CryptStringToBinaryW(
        text: *const u16,
        length: u32,
        flags: u32,
        target: *mut u8,
        size: *mut u32,
        skipped: *mut u32,
        used: *mut u32,
    ) -> i32;
    fn CertStrToNameW(
        encoding: u32,
        text: *const u16,
        kind: u32,
        reserved: u64,
        target: *mut u8,
        size: *mut u32,
        wrong: *mut *const u16,
    ) -> i32;
    fn CertNameToStrW(
        encoding: u32,
        name: *const Blob,
        kind: u32,
        target: *mut u16,
        size: u32,
    ) -> u32;
    fn CryptProtectData(
        data: *const Blob,
        description: *const u16,
        entropy: *const Blob,
        reserved: u64,
        prompt: u64,
        flags: u32,
        target: *mut Blob,
    ) -> i32;
    fn CryptUnprotectData(
        data: *const Blob,
        description: *mut *mut u16,
        entropy: *const Blob,
        reserved: u64,
        prompt: u64,
        flags: u32,
        target: *mut Blob,
    ) -> i32;
    fn CertOIDToAlgId(id: *const u8) -> u32;
}

unsafe fn certificates() {
    unsafe {
        let data = b"Hola, mi-os";
        let encode = |flags| {
            let mut size = 0;
            CryptBinaryToStringW(data.as_ptr(), 11, flags, null_mut(), &mut size);
            let mut text = vec![0; size as usize];
            CryptBinaryToStringW(data.as_ptr(), 11, flags, text.as_mut_ptr(), &mut size);
            read(text.as_ptr())
        };
        const BASE64: u32 = 1;
        const ONE_LINE: u32 = 0x4000_0000;
        check(
            "base64",
            encode(BASE64 | ONE_LINE),
            "SG9sYSwgbWktb3M=".into(),
        );
        check(
            "hexadecimal",
            encode(0xC | ONE_LINE),
            "486f6c612c206d692d6f73".into(),
        );
        let (mut back, mut size) = ([0; 32], 32);
        let text = wide(&encode(0));
        let status = CryptStringToBinaryW(
            text.as_ptr(),
            0,
            7, // CRYPT_STRING_ANY
            back.as_mut_ptr(),
            &mut size,
            null_mut(),
            null_mut(),
        );
        check(
            "de vuelta",
            (done(status), &back[..size as usize]),
            (Ok(()), &data[..]),
        );

        const X509: u32 = 1;
        const OID_NAMES: u32 = 3;
        let (mut name, mut size) = ([0; 256], 256);
        let text = r#"CN=Prueba, O="Uno, dos", C=ES"#;
        let status = CertStrToNameW(
            X509,
            wide(text).as_ptr(),
            OID_NAMES,
            0,
            name.as_mut_ptr(),
            &mut size,
            null_mut(),
        );
        check("nombre de un certificado", done(status), Ok(()));
        let blob = Blob {
            size,
            data: name.as_mut_ptr(),
        };
        let mut shown = [0; 256];
        CertNameToStrW(X509, &blob, OID_NAMES, shown.as_mut_ptr(), 256);
        check("escrito", read(shown.as_ptr()), text.into());
        let id = c"2.16.840.1.101.3.4.2.1".as_ptr().cast();
        check("algoritmo", CertOIDToAlgId(id), 0x800C);

        let mut secret = *b"contrase\xF1a";
        let mut extra = *b"sal";
        let secret_blob = Blob {
            size: secret.len() as u32,
            data: secret.as_mut_ptr(),
        };
        let extra = Blob {
            size: 3,
            data: extra.as_mut_ptr(),
        };
        let mut hidden = Blob {
            size: 0,
            data: null_mut(),
        };
        let mut plain = Blob {
            size: 0,
            data: null_mut(),
        };
        let title = wide("título");
        let status = CryptProtectData(&secret_blob, title.as_ptr(), &extra, 0, 0, 1, &mut hidden);
        check("guardar un secreto", done(status), Ok(()));
        let cipher = std::slice::from_raw_parts(hidden.data, hidden.size as usize);
        let is_visible = cipher.windows(secret.len()).any(|part| part == secret);
        check("no se ve", is_visible, false);
        let mut description = null_mut();
        let status = CryptUnprotectData(&hidden, &mut description, &extra, 0, 0, 1, &mut plain);
        check(
            "recuperarlo",
            (done(status), read(description)),
            (Ok(()), "título".into()),
        );
        let plain = std::slice::from_raw_parts(plain.data, plain.size as usize);
        check("es el mismo", plain, &secret[..]);
        let mut nothing = Blob {
            size: 0,
            data: null_mut(),
        };
        let status = CryptUnprotectData(&hidden, null_mut(), null(), 0, 0, 1, &mut nothing);
        check("sin la sal no", done(status).is_err(), true);
    }
}

// --- `oleaut32`, `mfplat`, `user32`, `ntdll` and the network ---

#[repr(C)]
struct FontWanted {
    size: u32,
    name: *const u16,
    height: i64,
    weight: i16,
    charset: i16,
    styles: [i32; 3],
}

type Decimal = [u64; 2];

#[link(name = "oleaut32", kind = "raw-dylib")]
unsafe extern "system" {
    fn OleCreateFontIndirect(wanted: *const FontWanted, id: *const Id, target: *mut u64) -> i32;
    fn SysFreeString(text: *mut u16);
    fn VarDecFromStr(text: *const u16, locale: u32, flags: u32, target: *mut Decimal) -> i32;
    fn VarDecMul(a: *const Decimal, b: *const Decimal, target: *mut Decimal) -> i32;
    fn VarDecDiv(a: *const Decimal, b: *const Decimal, target: *mut Decimal) -> i32;
    fn VarBstrFromDec(a: *const Decimal, locale: u32, flags: u32, target: *mut *mut u16) -> i32;
}

#[link(name = "mfplat", kind = "raw-dylib")]
unsafe extern "system" {
    fn MFStartup(version: u32, flags: u32) -> i32;
    fn MFFrameRateToAverageTimePerFrame(numerator: u32, below: u32, target: *mut u64) -> i32;
}

#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    fn RtlInitializeGenericTableAvl(
        table: *mut [u64; 13],
        compare: extern "system" fn(u64, *const u32, *const u32) -> i32,
        allocate: extern "system" fn(u64, u32) -> *mut u8,
        free: extern "system" fn(u64, *mut u8),
        context: u64,
    );
    fn RtlInsertElementGenericTableAvl(
        table: *mut [u64; 13],
        data: *const u32,
        size: u32,
        is_new: *mut u8,
    ) -> *mut u32;
    fn RtlDeleteElementGenericTableAvl(table: *mut [u64; 13], data: *const u32) -> u8;
    fn RtlEnumerateGenericTableAvl(table: *mut [u64; 13], restart: u8) -> *const u32;
    fn RtlNumberGenericTableElementsAvl(table: *mut [u64; 13]) -> u32;
    fn RtlIpv6AddressToStringExW(
        address: *const [u8; 16],
        scope: u32,
        port: u16,
        target: *mut u16,
        size: *mut u32,
    ) -> i32;
}

extern "system" fn compare(_: u64, a: *const u32, b: *const u32) -> i32 {
    match unsafe { (*a).cmp(&*b) } {
        std::cmp::Ordering::Less => 0,
        std::cmp::Ordering::Greater => 1,
        std::cmp::Ordering::Equal => 2,
    }
}

extern "system" fn allocate(_: u64, size: u32) -> *mut u8 {
    vec![0u64; (size as usize).div_ceil(8)]
        .leak()
        .as_mut_ptr()
        .cast()
}

extern "system" fn free(_: u64, _: *mut u8) {}

unsafe fn sundry() {
    const FONT: Id = [0xBEF6_E002, 0x101A_A874, 0xAA00_BA8B, 0xAB0C_3000];
    unsafe {
        let name = wide("Segoe UI");
        let wanted = FontWanted {
            size: size_of::<FontWanted>() as u32,
            name: name.as_ptr(),
            height: 12 * 10_000,
            weight: 700,
            charset: 0,
            styles: [1, 0, 0],
        };
        let mut font = 0;
        let status = OleCreateFontIndirect(&wanted, &FONT, &mut font);
        check("letra de OLE", (status, font != 0), (0, true));
        if font != 0 {
            let get_name: extern "system" fn(u64, *mut *mut u16) -> i32 =
                transmute(method(font, 3));
            let get_size: extern "system" fn(u64, *mut i64) -> i32 = transmute(method(font, 5));
            let (mut own, mut size) = (null_mut(), 0);
            get_name(font, &mut own);
            get_size(font, &mut size);
            check(
                "su nombre y tamaño",
                (read(own), size),
                ("Segoe UI".into(), 120_000),
            );
            SysFreeString(own);
            release(font);
        }
        let decimal = |text: &str| {
            let mut value = [0; 2];
            VarDecFromStr(wide(text).as_ptr(), 0x409, 0, &mut value);
            value
        };
        let show = |value: &Decimal| {
            let mut text = null_mut();
            VarBstrFromDec(value, 0x409, 0, &mut text);
            read(text)
        };
        let mut result = [0; 2];
        VarDecMul(&decimal("1.1"), &decimal("-2.5"), &mut result);
        check("multiplicar", show(&result), "-2.75".into());
        VarDecDiv(&decimal("1"), &decimal("8"), &mut result);
        check("dividir", show(&result), "0.125".into());
        let status = VarDecDiv(&decimal("1"), &decimal("0"), &mut result);
        check("dividir por cero", status as u32, 0x8002_0012);

        let mut time = 0;
        MFFrameRateToAverageTimePerFrame(25, 1, &mut time);
        check(
            "sin vídeo",
            (MFStartup(0x2_0070, 0) < 0, time),
            (true, 400_000),
        );

        let mut table = [0; 13];
        RtlInitializeGenericTableAvl(&mut table, compare, allocate, free, 0);
        for number in [5u32, 1, 9, 5, 3] {
            RtlInsertElementGenericTableAvl(&mut table, &number, 4, null_mut());
        }
        RtlDeleteElementGenericTableAvl(&mut table, &1);
        let count = RtlNumberGenericTableElementsAvl(&mut table);
        let mut found = Vec::new();
        let mut next = RtlEnumerateGenericTableAvl(&mut table, 1);
        while let Some(number) = next.as_ref() {
            found.push(*number);
            next = RtlEnumerateGenericTableAvl(&mut table, 0);
        }
        check("tabla ordenada", (count, found), (3, vec![3, 5, 9]));
        let (mut text, mut size) = ([0; 64], 64);
        let address = std::net::Ipv6Addr::LOCALHOST.octets();
        let port = 443u16.to_be();
        RtlIpv6AddressToStringExW(&address, 0, port, text.as_mut_ptr(), &mut size);
        check(
            "dirección escrita",
            (read(text.as_ptr()), size),
            ("[::1]:443".into(), 10),
        );
    }
}

#[repr(C)]
struct Extended {
    options: [i32; 4],
    length: usize,
    name: *const u16,
    address: *const [u8; 16],
    others: [u64; 3],
    next: *mut Extended,
}

#[link(name = "ws2_32", kind = "raw-dylib")]
unsafe extern "system" {
    fn WSAStartup(version: u16, target: *mut [u64; 64]) -> i32;
    fn GetAddrInfoExW(
        name: *const u16,
        service: *const u16,
        space: u32,
        provider: u64,
        hints: *const Extended,
        target: *mut *mut Extended,
        timeout: u64,
        overlapped: u64,
        routine: u64,
        handle: u64,
    ) -> i32;
    fn FreeAddrInfoExW(list: *mut Extended);
    fn WSAEnumNameSpaceProvidersW(size: *mut u32, target: *mut u64) -> i32;
}

#[link(name = "iphlpapi", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetBestInterface(address: u32, target: *mut u32) -> u32;
    fn GetNumberOfInterfaces(target: *mut u32) -> u32;
    fn IcmpCreateFile() -> u64;
    fn IcmpCloseHandle(socket: u64) -> i32;
    fn IcmpSendEcho(
        socket: u64,
        to: u32,
        data: *const u8,
        size: u16,
        options: u64,
        reply: *mut u8,
        room: u32,
        timeout: u32,
    ) -> u32;
}

unsafe fn network() {
    unsafe {
        WSAStartup(0x202, &mut [0; 64]);
        let (name, service) = (wide("localhost"), wide("80"));
        let mut list = null_mut();
        let status = GetAddrInfoExW(
            name.as_ptr(),
            service.as_ptr(),
            0,
            0,
            null(),
            &mut list,
            0,
            0,
            0,
            0,
        );
        let address = list
            .as_ref()
            .map(|first| first.address.read()[..8].to_vec());
        // The IPv6 one first, as on Windows.
        let expected = Some(vec![23, 0, 0, 80, 0, 0, 0, 0]);
        check("dirección de un nombre", (status, address), (0, expected));
        FreeAddrInfoExW(list);
        let mut room = [0; 32];
        let mut size = 256;
        let count = WSAEnumNameSpaceProvidersW(&mut size, room.as_mut_ptr());
        check(
            "quién da los nombres",
            (count, read(room[4] as *const u16)),
            (1, "Tcpip".into()),
        );
        let (mut interfaces, mut best) = (0, 0);
        GetNumberOfInterfaces(&mut interfaces);
        let status = GetBestInterface(u32::from_ne_bytes([1, 1, 1, 1]), &mut best);
        check("tarjetas", (interfaces, status, best > 0), (2, 0, true));

        // The virtual machine replies for its gateway.
        let echo = IcmpCreateFile();
        let mut reply = [0u64; 32];
        let to = u32::from_ne_bytes([10, 0, 2, 2]);
        let place = reply.as_mut_ptr().cast();
        let count = IcmpSendEcho(echo, to, b"hola".as_ptr(), 4, 0, place, 256, 4000);
        let from = reply[0] as u32;
        let status = (reply[0] >> 32) as u32;
        check("eco", (count, from == to, status), (1, true, 0));
        IcmpCloseHandle(echo);
    }
}

pub fn run() {
    unsafe {
        objects();
        runtime();
        permissions();
        registry();
        shell();
        certificates();
        sundry();
        network();
        runtime_c();
    }
}

// --- Atoms and C ---

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn AddAtomW(name: *const u16) -> u16;
    fn AddAtomA(name: *const u8) -> u16;
    fn FindAtomW(name: *const u16) -> u16;
    fn DeleteAtom(atom: u16) -> u16;
    fn GetAtomNameA(atom: u16, target: *mut u8, size: i32) -> u32;
}

#[link(name = "msvcrt", kind = "raw-dylib")]
unsafe extern "C" {
    fn _j1(x: f64) -> f64;
    fn _jn(order: i32, x: f64) -> f64;
    fn _Getdays() -> *mut u8;
    fn _wcserror_s(target: *mut u16, size: usize, error: i32) -> i32;
}

unsafe fn runtime_c() {
    unsafe {
        let one = AddAtomW(wide("Átomo").as_ptr());
        let two = AddAtomA(c"átomo".as_ptr().cast());
        check("el mismo átomo", (one >= 0xC000, one), (true, two));
        let mut name = [0; 16];
        let length = GetAtomNameA(one, name.as_mut_ptr(), 16);
        check("su nombre", &name[..length as usize], "Átomo".as_bytes());
        check("número escrito", AddAtomW(wide("#77").as_ptr()), 77);
        DeleteAtom(one);
        check("aún en uso", FindAtomW(wide("ÁTOMO").as_ptr()), one);
        DeleteAtom(one);
        check("ya no", FindAtomW(wide("ÁTOMO").as_ptr()), 0);

        let is_near = |a: f64, b: f64| (a - b).abs() < 1e-13;
        check(
            "Bessel",
            (
                is_near(_j1(1.0), 0.440_050_585_744_933_5),
                is_near(_jn(2, 10.0), 0.254_630_313_685_120_6),
            ),
            (true, true),
        );
        let days = std::ffi::CStr::from_ptr(_Getdays().cast()).to_string_lossy();
        check("días", days.starts_with(":Sun:Sunday:Mon:Monday"), true);
        let mut text = [0; 4];
        let status = _wcserror_s(text.as_mut_ptr(), 4, 2);
        check(
            "error recortado",
            (status, read(text.as_ptr())),
            (0, "No ".into()),
        );
    }
}

// --- Internet ---

#[link(name = "wininet", kind = "raw-dylib")]
unsafe extern "system" {
    fn InternetOpenW(agent: *const u16, access: u32, proxy: u64, direct: u64, flags: u32) -> u64;
    fn InternetOpenUrlW(
        session: u64,
        url: *const u16,
        headers: *const u16,
        length: u32,
        flags: u32,
        context: u64,
    ) -> u64;
    fn HttpQueryInfoW(
        request: u64,
        what: u32,
        target: *mut u32,
        size: *mut u32,
        index: *mut u32,
    ) -> i32;
    fn InternetReadFile(request: u64, target: *mut u8, size: u32, done: *mut u32) -> i32;
    fn InternetCloseHandle(handle: u64) -> i32;
}

/// Downloads a short page with encryption. It needs Internet access.
pub fn internet() {
    const STATUS: u32 = 19 | 0x2000_0000;
    unsafe {
        let session = InternetOpenW(wide("mi-os").as_ptr(), 0, 0, 0, 0);
        let url = wide("https://example.org/");
        let request = InternetOpenUrlW(session, url.as_ptr(), null(), 0, 0, 0);
        println!("abierta: {:?}", done((request != 0) as i32));
        let (mut status, mut size) = (0, 4);
        HttpQueryInfoW(request, STATUS, &mut status, &mut size, null_mut());
        let mut page = Vec::new();
        loop {
            let (mut part, mut done) = ([0; 1024], 0);
            if InternetReadFile(request, part.as_mut_ptr(), 1024, &mut done) == 0 || done == 0 {
                break;
            }
            page.extend(&part[..done as usize]);
        }
        let has_title = String::from_utf8_lossy(&page).contains("Example Domain");
        println!("descarga cifrada: {status} {has_title}");
        InternetCloseHandle(request);
        InternetCloseHandle(session);
    }
}
