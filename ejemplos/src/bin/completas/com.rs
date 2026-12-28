//! `ole32`: in-memory streams, WinRT texts, object names and notifications.

use crate::automation::guid;
use crate::{Hex, hex, method, read, release, wide};
use std::mem::transmute;
use std::ptr::{null, null_mut};

#[link(name = "ole32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CoInitializeEx(reserved: u64, how: u32) -> i32;
    fn CoUninitialize();
    fn CoTaskMemFree(block: *mut u8);
    fn CreateStreamOnHGlobal(block: u64, delete: i32, target: *mut u64) -> i32;
    fn GetHGlobalFromStream(stream: u64, target: *mut u64) -> i32;
    fn WriteClassStm(stream: u64, class: *const [u8; 16]) -> i32;
    fn ReadClassStm(stream: u64, class: *mut [u8; 16]) -> i32;
    fn CreateFileMoniker(path: *const u16, target: *mut u64) -> i32;
    fn CreateItemMoniker(mark: *const u16, item: *const u16, target: *mut u64) -> i32;
    fn CreateBindCtx(reserved: u32, target: *mut u64) -> i32;
    fn GetRunningObjectTable(reserved: u32, target: *mut u64) -> i32;
    fn CreateOleAdviseHolder(target: *mut u64) -> i32;
    fn CreateDataAdviseHolder(target: *mut u64) -> i32;
    fn PropVariantCopy(target: *mut [u64; 3], source: *const [u64; 3]) -> i32;
    fn PropVariantClear(variant: *mut [u64; 3]) -> i32;
    fn StgIsStorageFile(name: *const u16) -> i32;
    fn CoMarshalInterThreadInterfaceInStream(
        id: *const [u8; 16],
        object: u64,
        target: *mut u64,
    ) -> i32;
    fn CoGetInterfaceAndReleaseStream(stream: u64, id: *const [u8; 16], target: *mut u64) -> i32;
    fn CoGetCurrentProcess() -> u32;
    fn CoFileTimeNow(target: *mut u64) -> i32;
    fn IIDFromString(text: *const u16, target: *mut [u8; 16]) -> i32;
    fn CoRegisterMessageFilter(new: u64, old: *mut u64) -> i32;
    fn CoAddRefServerProcess() -> u32;
    fn CoReleaseServerProcess() -> u32;
}

#[link(name = "combase", kind = "raw-dylib")]
unsafe extern "system" {
    fn WindowsCreateString(text: *const u16, length: u32, target: *mut u64) -> i32;
    fn WindowsCreateStringReference(
        text: *const u16,
        length: u32,
        place: *mut [u64; 3],
        target: *mut u64,
    ) -> i32;
    fn WindowsDeleteString(string: u64) -> i32;
    fn WindowsDuplicateString(string: u64, target: *mut u64) -> i32;
    fn WindowsGetStringLen(string: u64) -> u32;
    fn WindowsGetStringRawBuffer(string: u64, length: *mut u32) -> *const u16;
    fn WindowsIsStringEmpty(string: u64) -> i32;
    fn WindowsStringHasEmbeddedNull(string: u64, answer: *mut i32) -> i32;
    fn WindowsCompareStringOrdinal(left: u64, right: u64, answer: *mut i32) -> i32;
    fn WindowsConcatString(left: u64, right: u64, target: *mut u64) -> i32;
    fn WindowsSubstringWithSpecifiedLength(
        string: u64,
        start: u32,
        length: u32,
        target: *mut u64,
    ) -> i32;
    fn WindowsPreallocateStringBuffer(length: u32, text: *mut *mut u16, buffer: *mut u64) -> i32;
    fn WindowsPromoteStringBuffer(buffer: u64, target: *mut u64) -> i32;
}

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GlobalSize(block: u64) -> usize;
}

const ISTREAM: u128 = 0x0000000C_0000_0000_C000_000000000046;

unsafe fn seek(stream: u64, by: i64, from: u32) -> (Hex, u64) {
    unsafe {
        let seek: extern "system" fn(u64, i64, u32, *mut u64) -> i32 = transmute(method(stream, 5));
        let mut at = 0;
        let status = seek(stream, by, from, &mut at);
        (Hex(status), at)
    }
}

unsafe fn write(stream: u64, data: &[u8]) -> (Hex, u32) {
    unsafe {
        let write: extern "system" fn(u64, *const u8, u32, *mut u32) -> i32 =
            transmute(method(stream, 4));
        let mut count = 0;
        let status = write(stream, data.as_ptr(), data.len() as u32, &mut count);
        (Hex(status), count)
    }
}

unsafe fn read_stream(stream: u64, size: u32) -> (Hex, String) {
    unsafe {
        let read: extern "system" fn(u64, *mut u8, u32, *mut u32) -> i32 =
            transmute(method(stream, 3));
        let mut data = vec![0; size as usize];
        let mut count = 0;
        let status = read(stream, data.as_mut_ptr(), size, &mut count);
        (Hex(status), hex(&data[..count as usize]))
    }
}

unsafe fn size(stream: u64) -> (Hex, u32, u64) {
    unsafe {
        let stat: extern "system" fn(u64, *mut [u64; 10], u32) -> i32 =
            transmute(method(stream, 12));
        let mut found = [0; 10];
        let status = stat(stream, &mut found, 1);
        (Hex(status), found[1] as u32, found[2])
    }
}

unsafe fn streams() {
    unsafe {
        let mut stream = 0;
        println!("flujo: {:?}", Hex(CreateStreamOnHGlobal(0, 1, &mut stream)));
        println!("escribe: {:?}", write(stream, b"hola mundo"));
        println!("tamaño: {:?}", size(stream));
        println!("al principio: {:?}", seek(stream, 0, 0));
        println!("lee: {:?}", read_stream(stream, 4));
        println!("lee de más: {:?}", read_stream(stream, 40));
        println!("al final: {:?}", read_stream(stream, 4));
        println!("más allá: {:?}", seek(stream, 5, 2));
        println!("antes: {:?}", seek(stream, -40, 0));
        println!("mal: {:?}", seek(stream, 0, 7));
        println!("allí escribe: {:?} {:?}", write(stream, b"!"), size(stream));
        println!(
            "desde el final: {:?} {:?}",
            seek(stream, -8, 2),
            read_stream(stream, 8)
        );
        let set_size: extern "system" fn(u64, u64) -> i32 = transmute(method(stream, 6));
        println!(
            "acortado: {:?} {:?}",
            Hex(set_size(stream, 4)),
            size(stream)
        );
        let mut block = 0;
        let status = GetHGlobalFromStream(stream, &mut block);
        println!("bloque: {:?} {}", Hex(status), GlobalSize(block) >= 4);
        let clone: extern "system" fn(u64, *mut u64) -> i32 = transmute(method(stream, 13));
        let mut other = 0;
        println!("clon: {:?}", Hex(clone(stream, &mut other)));
        seek(other, 0, 0);
        println!("lo mismo: {:?}", read_stream(other, 9));
        println!("quedan: {}", release(other));
        seek(stream, 0, 0);
        let class = guid(0x00112233_4455_6677_8899_AABBCCDDEEFF);
        let written = WriteClassStm(stream, &class);
        seek(stream, 0, 0);
        let mut found = [0; 16];
        let status = ReadClassStm(stream, &mut found);
        println!(
            "clase: {:?} {:?} {}",
            Hex(written),
            Hex(status),
            hex(&found)
        );
        let status = ReadClassStm(stream, &mut found);
        println!("otra: {:?} {}", Hex(status), hex(&found));

        // From one thread to another. Here it is the same one.
        let (mut packed, mut back) = (0, 0);
        let id = guid(ISTREAM);
        let status = CoMarshalInterThreadInterfaceInStream(&id, stream, &mut packed);
        println!("empaquetado: {:?}", Hex(status));
        let status = CoGetInterfaceAndReleaseStream(packed, &id, &mut back);
        println!("vuelve: {:?} {}", Hex(status), back != 0);
        release(back);
        println!("quedan: {}", release(stream));
    }
}

unsafe fn string(text: &str) -> u64 {
    let text: Vec<u16> = text.encode_utf16().collect();
    let mut string = 0;
    unsafe { WindowsCreateString(text.as_ptr(), text.len() as u32, &mut string) };
    string
}

unsafe fn show(string: u64) -> String {
    unsafe {
        let mut length = 0;
        let text = WindowsGetStringRawBuffer(string, &mut length);
        let units = std::slice::from_raw_parts(text, length as usize + 1);
        format!("{:?}", String::from_utf16_lossy(units))
    }
}

unsafe fn strings() {
    unsafe {
        let (one, two) = (string("uno"), string("dos"));
        let mut target = 0;
        println!("vacío: {} {}", string("") == 0, show(0));
        println!(
            "{} {} {}",
            show(one),
            WindowsGetStringLen(one),
            WindowsIsStringEmpty(one)
        );
        println!(
            "juntos: {:?} {}",
            Hex(WindowsConcatString(one, two, &mut target)),
            show(target)
        );
        let mut part = 0;
        let status = WindowsSubstringWithSpecifiedLength(target, 2, 3, &mut part);
        println!("parte: {:?} {}", Hex(status), show(part));
        WindowsDeleteString(part);
        part = 0;
        let status = WindowsSubstringWithSpecifiedLength(target, 5, 3, &mut part);
        println!("fuera: {:?} {}", Hex(status), part == 0);
        let mut order = 9;
        let status = WindowsCompareStringOrdinal(one, two, &mut order);
        println!("orden: {:?} {order}", Hex(status));
        WindowsCompareStringOrdinal(0, two, &mut order);
        println!("vacío y otro: {order}");
        let mut copy = 0;
        WindowsDuplicateString(one, &mut copy);
        println!("el mismo: {}", copy == one);
        WindowsDeleteString(copy);
        let with_null = string("a\0b");
        let mut answer = 9;
        WindowsStringHasEmbeddedNull(with_null, &mut answer);
        println!("nulo dentro: {answer}");
        let (text, mut place) = (wide("prestado"), [0; 3]);
        let status = WindowsCreateStringReference(text.as_ptr(), 8, &mut place, &mut target);
        println!("prestado: {:?} {}", Hex(status), show(target));
        let status = WindowsCreateStringReference(text.as_ptr(), 4, &mut place, &mut target);
        println!("sin nulo: {:?}", Hex(status));
        let (mut buffer, mut place) = (0, null_mut());
        let status = WindowsPreallocateStringBuffer(2, &mut place, &mut buffer);
        place.copy_from_nonoverlapping([b'o' as u16, b'k' as u16].as_ptr(), 2);
        let promoted = WindowsPromoteStringBuffer(buffer, &mut target);
        println!(
            "a mano: {:?} {:?} {}",
            Hex(status),
            Hex(promoted),
            show(target)
        );
        for string in [one, two, with_null, target] {
            WindowsDeleteString(string);
        }
    }
}

unsafe fn name(moniker: u64, context: u64) -> String {
    unsafe {
        let get: extern "system" fn(u64, u64, u64, *mut *mut u16) -> i32 =
            transmute(method(moniker, 20));
        let mut text = null_mut();
        let status = get(moniker, context, 0, &mut text);
        let answer = format!("{:?} {}", Hex(status), read(text));
        CoTaskMemFree(text.cast());
        answer
    }
}

unsafe fn monikers() {
    type Object = extern "system" fn(u64, u64) -> i32;
    unsafe {
        let mut context = 0;
        println!("contexto: {:?}", Hex(CreateBindCtx(0, &mut context)));
        let [mut file, mut same, mut item] = [0; 3];
        let path = wide(r"C:\carpeta\archivo.txt");
        println!(
            "archivo: {:?}",
            Hex(CreateFileMoniker(path.as_ptr(), &mut file))
        );
        CreateFileMoniker(wide(r"C:\CARPETA\archivo.TXT").as_ptr(), &mut same);
        let (mark, word) = (wide("!"), wide("completas-de-mi-os"));
        let status = CreateItemMoniker(mark.as_ptr(), word.as_ptr(), &mut item);
        println!("elemento: {:?}", Hex(status));
        println!("nombres: {}, {}", name(file, context), name(item, context));
        let is_equal: Object = transmute(method(file, 13));
        println!(
            "iguales: {:?} {:?}",
            Hex(is_equal(file, same)),
            Hex(is_equal(file, item))
        );
        for moniker in [file, item] {
            let system: extern "system" fn(u64, *mut u32) -> i32 = transmute(method(moniker, 22));
            let mut kind = 0;
            let status = system(moniker, &mut kind);
            println!("de sistema: {:?} {kind}", Hex(status));
        }

        let (mut table, mut stream) = (0, 0);
        println!("en marcha: {:?}", Hex(GetRunningObjectTable(0, &mut table)));
        CreateStreamOnHGlobal(0, 1, &mut stream);
        let is_running: Object = transmute(method(table, 5));
        println!("aún no: {:?}", Hex(is_running(table, item)));
        let register: extern "system" fn(u64, u32, u64, u64, *mut u32) -> i32 =
            transmute(method(table, 3));
        let mut cookie = 0;
        println!(
            "puesto: {:?}",
            Hex(register(table, 1, stream, item, &mut cookie))
        );
        println!("ya: {:?}", Hex(is_running(table, item)));
        let get: extern "system" fn(u64, u64, *mut u64) -> i32 = transmute(method(table, 6));
        let mut found = 0;
        println!(
            "está: {:?} {}",
            Hex(get(table, item, &mut found)),
            found != 0
        );
        release(found);
        found = 0;
        println!(
            "ese no: {:?} {}",
            Hex(get(table, file, &mut found)),
            found == 0
        );
        let revoke: extern "system" fn(u64, u32) -> i32 = transmute(method(table, 4));
        println!("quitado: {:?}", Hex(revoke(table, cookie)));
        println!("ya no: {:?}", Hex(is_running(table, item)));

        let set: extern "system" fn(u64, *const u16, u64) -> i32 = transmute(method(context, 9));
        let find: extern "system" fn(u64, *const u16, *mut u64) -> i32 =
            transmute(method(context, 10));
        println!("parámetro: {:?}", Hex(set(context, word.as_ptr(), stream)));
        println!(
            "leído: {:?} {}",
            Hex(find(context, word.as_ptr(), &mut found)),
            found == stream
        );
        release(found);
        println!("otro: {:?}", Hex(find(context, mark.as_ptr(), &mut found)));
        for object in [context, file, same, item, table, stream] {
            release(object);
        }
    }
}

unsafe fn rest() {
    unsafe {
        let mut holder = 0;
        println!("avisos: {:?}", Hex(CreateOleAdviseHolder(&mut holder)));
        println!("quedan: {}", release(holder));
        println!("de datos: {:?}", Hex(CreateDataAdviseHolder(&mut holder)));
        println!("quedan: {}", release(holder));

        // Some bytes (`VT_BLOB`), which have to be copied, and a number.
        let bytes = [1u8, 2, 3];
        let source = [65, 3, bytes.as_ptr() as u64];
        let mut copy = [0; 3];
        let status = PropVariantCopy(&mut copy, &source);
        let copied = std::slice::from_raw_parts(copy[2] as *const u8, 3);
        println!(
            "propiedad: {:?} {} {}",
            Hex(status),
            hex(copied),
            copy[2] != source[2]
        );
        let status = PropVariantClear(&mut copy);
        println!("borrada: {:?} {copy:?}", Hex(status));
        println!("rara: {:?}", Hex(PropVariantClear(&mut [0xFFF0, 0, 0])));

        let missing = wide(r"C:\no-existe-de-mi-os.doc");
        println!("sin archivo: {:?}", Hex(StgIsStorageFile(missing.as_ptr())));
        let file = std::env::temp_dir().join(format!("completas-{}.txt", std::process::id()));
        std::fs::write(&file, "esto no es un documento compuesto").unwrap();
        let path = wide(&file.display().to_string());
        println!("otro archivo: {:?}", Hex(StgIsStorageFile(path.as_ptr())));
        std::fs::remove_file(&file).unwrap();

        let mut id = [0; 16];
        for text in [
            "{0000000C-0000-0000-C000-000000000046}",
            "0000000C",
            "{mal}",
        ] {
            let status = IIDFromString(wide(text).as_ptr(), &mut id);
            println!("{text}: {:?}", Hex(status));
        }
        println!(
            "nulo: {:?} {}",
            Hex(IIDFromString(null(), &mut id)),
            hex(&id)
        );
        let mut now = 0;
        println!(
            "ahora: {:?} {}",
            Hex(CoFileTimeNow(&mut now)),
            now > 0x1D0_0000_0000_0000
        );
        println!("proceso: {}", CoGetCurrentProcess() != 0);
        let mut old = 9;
        let status = CoRegisterMessageFilter(0, &mut old);
        println!("filtro: {:?} {old}", Hex(status));
        println!(
            "servidor: {} {}",
            CoAddRefServerProcess(),
            CoReleaseServerProcess()
        );
    }
}

pub fn run() {
    unsafe {
        println!("empieza: {:?}", Hex(CoInitializeEx(0, 2)));
        streams();
        strings();
        monikers();
        rest();
        CoUninitialize();
    }
}
