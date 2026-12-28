//! `advapi32`: permission lists, descriptors, events and what is missing of the encryption.

use crate::{done, hex, wide};
use std::ptr::null;

#[link(name = "advapi32", kind = "raw-dylib")]
unsafe extern "system" {
    fn InitializeAcl(list: *mut u8, size: u32, revision: u32) -> i32;
    fn IsValidAcl(list: *const u8) -> i32;
    fn AddAccessAllowedAce(list: *mut u8, revision: u32, rights: u32, sid: *const u8) -> i32;
    fn AddAccessAllowedAceEx(
        list: *mut u8,
        revision: u32,
        flags: u32,
        rights: u32,
        sid: *const u8,
    ) -> i32;
    fn AddAccessDeniedAceEx(
        list: *mut u8,
        revision: u32,
        flags: u32,
        rights: u32,
        sid: *const u8,
    ) -> i32;
    fn AddMandatoryAce(
        list: *mut u8,
        revision: u32,
        flags: u32,
        policy: u32,
        sid: *const u8,
    ) -> i32;
    fn AddAce(list: *mut u8, revision: u32, before: u32, rules: *const u8, size: u32) -> i32;
    fn DeleteAce(list: *mut u8, index: u32) -> i32;
    fn GetAce(list: *const u8, index: u32, target: *mut *const u8) -> i32;
    fn GetAclInformation(list: *const u8, target: *mut u32, size: u32, class: u32) -> i32;
    fn InitializeSecurityDescriptor(descriptor: *mut u8, revision: u32) -> i32;
    fn SetSecurityDescriptorDacl(
        descriptor: *mut u8,
        present: i32,
        list: *const u8,
        by_default: i32,
    ) -> i32;
    fn SetSecurityDescriptorOwner(descriptor: *mut u8, sid: *const u8, by_default: i32) -> i32;
    fn SetSecurityDescriptorGroup(descriptor: *mut u8, sid: *const u8, by_default: i32) -> i32;
    fn SetSecurityDescriptorControl(descriptor: *mut u8, which: u16, values: u16) -> i32;
    fn GetSecurityDescriptorDacl(
        descriptor: *const u8,
        present: *mut i32,
        list: *mut *const u8,
        by_default: *mut i32,
    ) -> i32;
    fn GetSecurityDescriptorSacl(
        descriptor: *const u8,
        present: *mut i32,
        list: *mut *const u8,
        by_default: *mut i32,
    ) -> i32;
    fn GetSecurityDescriptorOwner(
        descriptor: *const u8,
        sid: *mut *const u8,
        by_default: *mut i32,
    ) -> i32;
    fn GetSecurityDescriptorGroup(
        descriptor: *const u8,
        sid: *mut *const u8,
        by_default: *mut i32,
    ) -> i32;
    fn GetSecurityDescriptorControl(
        descriptor: *const u8,
        control: *mut u16,
        revision: *mut u32,
    ) -> i32;
    fn GetSecurityDescriptorLength(descriptor: *const u8) -> u32;
    fn IsValidSecurityDescriptor(descriptor: *const u8) -> i32;
    fn ConvertStringSecurityDescriptorToSecurityDescriptorA(
        text: *const u8,
        revision: u32,
        target: *mut *mut u8,
        size: *mut u32,
    ) -> i32;
    fn EventRegister(provider: *const u128, callback: u64, context: u64, handle: *mut u64) -> u32;
    fn EventUnregister(handle: u64) -> u32;
    fn EventWrite(handle: u64, event: *const [u64; 2], count: u32, data: u64) -> u32;
    fn EventWriteTransfer(
        handle: u64,
        event: *const [u64; 2],
        activity: u64,
        related: u64,
        count: u32,
        data: u64,
    ) -> u32;
    fn EventActivityIdControl(what: u32, id: *mut u128) -> u32;
    fn LsaNtStatusToWinError(status: u32) -> u32;
    fn CryptAcquireContextW(
        provider: *mut u64,
        container: *const u16,
        name: *const u16,
        kind: u32,
        flags: u32,
    ) -> i32;
    fn CryptReleaseContext(provider: u64, flags: u32) -> i32;
    fn CryptGetProvParam(
        provider: u64,
        parameter: u32,
        data: *mut u8,
        size: *mut u32,
        flags: u32,
    ) -> i32;
    fn CryptCreateHash(
        provider: u64,
        algorithm: u32,
        key: u64,
        flags: u32,
        target: *mut u64,
    ) -> i32;
    fn CryptSetHashParam(hash: u64, parameter: u32, data: *const u8, flags: u32) -> i32;
    fn CryptGetHashParam(
        hash: u64,
        parameter: u32,
        data: *mut u8,
        size: *mut u32,
        flags: u32,
    ) -> i32;
    fn CryptHashData(hash: u64, data: *const u8, size: u32, flags: u32) -> i32;
    fn CryptDestroyHash(hash: u64) -> i32;
}

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn LocalFree(block: *mut u8) -> *mut u8;
}

const EVERYONE: [u8; 12] = [1, 1, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0];
const SYSTEM: [u8; 12] = [1, 1, 0, 0, 0, 0, 0, 5, 18, 0, 0, 0];
const MEDIUM: [u8; 12] = [1, 1, 0, 0, 0, 0, 0, 16, 0, 0x20, 0, 0];

/// Aligned, as these functions require.
#[repr(C, align(8))]
struct Block([u8; 104]);

unsafe fn list_sizes(list: *const u8) -> [u32; 3] {
    let mut sizes = [0; 3];
    unsafe { GetAclInformation(list, sizes.as_mut_ptr(), 12, 2) };
    sizes
}

unsafe fn lists() -> Block {
    let mut block = Block([0xAA; 104]);
    let list = block.0.as_mut_ptr();
    unsafe {
        println!("pequeña: {:?}", done(InitializeAcl(list, 7, 2)));
        println!("versión: {:?}", done(InitializeAcl(list, 104, 1)));
        println!(
            "nueva: {:?} {:?}",
            done(InitializeAcl(list, 104, 2)),
            list_sizes(list)
        );
        println!(
            "deja: {:?}",
            done(AddAccessAllowedAce(list, 2, 0x1F01FF, EVERYONE.as_ptr()))
        );
        println!(
            "no deja: {:?}",
            done(AddAccessDeniedAceEx(list, 2, 3, 1, SYSTEM.as_ptr()))
        );
        println!(
            "etiqueta: {:?}",
            done(AddMandatoryAce(list, 2, 0, 1, MEDIUM.as_ptr()))
        );
        println!("válida: {} {:?}", IsValidAcl(list), list_sizes(list));
        println!("bytes: {}", hex(&block.0[..68]));
        let mut rule = null();
        println!("la segunda: {:?}", done(GetAce(list, 1, &mut rule)));
        println!("está en: {}", rule.offset_from(list));
        println!("la cuarta: {:?}", done(GetAce(list, 3, &mut rule)));
        // A copy of the first one, ahead of all of them.
        let first = block.0[8..28].to_vec();
        let list = block.0.as_mut_ptr();
        println!(
            "delante: {:?}",
            done(AddAce(list, 2, 0, first.as_ptr(), 20))
        );
        println!(
            "no cabe: {:?}",
            done(AddAce(list, 2, 0, first.as_ptr(), 20))
        );
        let status = AddAccessAllowedAceEx(list, 2, 0, 1, EVERYONE.as_ptr());
        println!("tampoco: {:?} {:?}", done(status), list_sizes(list));
        println!(
            "quitada: {:?} {:?}",
            done(DeleteAce(list, 2)),
            list_sizes(list)
        );
        println!("bytes: {}", hex(&block.0[..68]));
        let mut revision = 0;
        let list = block.0.as_ptr();
        let status = GetAclInformation(list, &mut revision, 4, 1);
        println!("de: {:?} {revision}", done(status));
        println!(
            "sin sitio: {:?}",
            done(GetAclInformation(list, &mut revision, 3, 1))
        );
    }
    block
}

unsafe fn describe(descriptor: *const u8) {
    unsafe {
        let (mut control, mut revision) = (0, 0);
        let valid = IsValidSecurityDescriptor(descriptor);
        GetSecurityDescriptorControl(descriptor, &mut control, &mut revision);
        let length = GetSecurityDescriptorLength(descriptor);
        println!("descriptor: {valid} {control:#x} {revision} {length}");
        for get in [GetSecurityDescriptorOwner, GetSecurityDescriptorGroup] {
            let (mut sid, mut by_default) = (null(), 9);
            let status = done(get(descriptor, &mut sid, &mut by_default));
            let sid = match sid.is_null() {
                true => "nadie".into(),
                false => hex(std::slice::from_raw_parts(sid, 12)),
            };
            println!("  {status:?} {sid} {by_default}");
        }
        for get in [GetSecurityDescriptorDacl, GetSecurityDescriptorSacl] {
            let (mut present, mut list, mut by_default) = (9, null(), 9);
            let status = done(get(descriptor, &mut present, &mut list, &mut by_default));
            let sizes = match list.is_null() {
                true => [0; 3],
                false => list_sizes(list),
            };
            println!("  {status:?} {present} {sizes:?} {by_default}");
        }
    }
}

unsafe fn descriptors(list: &Block) {
    let mut block = Block([0xAA; 104]);
    let descriptor = block.0.as_mut_ptr();
    unsafe {
        println!(
            "mal: {:?}",
            done(InitializeSecurityDescriptor(descriptor, 2))
        );
        println!(
            "vacío: {:?}",
            done(InitializeSecurityDescriptor(descriptor, 1))
        );
        describe(descriptor);
        let status = SetSecurityDescriptorDacl(descriptor, 1, list.0.as_ptr(), 0);
        println!("lista: {:?}", done(status));
        let status = SetSecurityDescriptorOwner(descriptor, SYSTEM.as_ptr(), 1);
        println!("dueño: {:?}", done(status));
        let status = SetSecurityDescriptorGroup(descriptor, EVERYONE.as_ptr(), 0);
        println!("grupo: {:?}", done(status));
        let status = SetSecurityDescriptorControl(descriptor, 0x1000, 0x1000);
        println!("protegido: {:?}", done(status));
        println!(
            "eso no: {:?}",
            done(SetSecurityDescriptorControl(descriptor, 4, 0))
        );
        describe(descriptor);
        SetSecurityDescriptorDacl(descriptor, 1, null(), 1);
        describe(descriptor);

        let (mut relative, mut size) = (std::ptr::null_mut(), 0);
        let text = c"O:SYG:WDD:P(A;;GA;;;WD)S:(ML;;NW;;;ME)";
        let status = ConvertStringSecurityDescriptorToSecurityDescriptorA(
            text.as_ptr().cast(),
            1,
            &mut relative,
            &mut size,
        );
        println!("de un texto: {:?} {size}", done(status));
        describe(relative);
        let status = SetSecurityDescriptorOwner(relative, SYSTEM.as_ptr(), 0);
        println!("de una pieza no se cambia: {:?}", done(status));
        LocalFree(relative);
    }
}

unsafe fn events() {
    unsafe {
        let (provider, event) = (0x1234_5678_9ABC_u128, [1, 0]);
        let mut handle = 0;
        println!(
            "emisor: {} {}",
            EventRegister(&provider, 0, 0, &mut handle),
            handle != 0
        );
        println!("suceso: {}", EventWrite(handle, &event, 0, 0));
        println!(
            "con otro: {}",
            EventWriteTransfer(handle, &event, 0, 0, 0, 0)
        );
        println!("fuera: {} {}", EventUnregister(handle), EventUnregister(0));
        let (mut id, mut old) = (0, 0);
        println!(
            "actividad: {} {}",
            EventActivityIdControl(3, &mut id),
            id != 0
        );
        let mut new = id;
        println!("puesta: {}", EventActivityIdControl(2, &mut new));
        println!(
            "leída: {} {}",
            EventActivityIdControl(1, &mut old),
            old == id
        );
        new = 0;
        println!(
            "cambiada: {} {}",
            EventActivityIdControl(4, &mut new),
            new == id
        );
        EventActivityIdControl(1, &mut old);
        println!("ninguna: {}", old == 0);
        println!("mal: {}", EventActivityIdControl(9, &mut old));
    }
}

unsafe fn hashes() {
    const RSA_AES: u32 = 24;
    const VERIFY_ONLY: u32 = 0xF000_0000;
    unsafe {
        let (mut provider, mut hash) = (0, 0);
        let name = wide("Microsoft Enhanced RSA and AES Cryptographic Provider");
        let status =
            CryptAcquireContextW(&mut provider, null(), name.as_ptr(), RSA_AES, VERIFY_ONLY);
        println!("proveedor: {:?}", done(status));
        let (mut data, mut size) = ([0; 80], 80);
        let status = CryptGetProvParam(provider, 4, data.as_mut_ptr(), &mut size, 0);
        let title = String::from_utf8_lossy(&data[..size as usize]);
        println!("se llama: {:?} {title:?}", done(status));
        size = 80;
        let status = CryptGetProvParam(provider, 16, data.as_mut_ptr(), &mut size, 0);
        println!("de tipo: {:?} {size} {}", done(status), data[0]);
        size = 3;
        let status = CryptGetProvParam(provider, 4, data.as_mut_ptr(), &mut size, 0);
        println!("no cabe: {:?} {size}", done(status));
        println!(
            "raro: {:x?}",
            done(CryptGetProvParam(
                provider,
                999,
                data.as_mut_ptr(),
                &mut size,
                0
            ))
        );

        CryptCreateHash(provider, 0x8004, 0, 0, &mut hash);
        let given: Vec<u8> = (0..20).collect();
        println!(
            "resumen puesto: {:?}",
            done(CryptSetHashParam(hash, 2, given.as_ptr(), 0))
        );
        size = 80;
        let status = CryptGetHashParam(hash, 2, data.as_mut_ptr(), &mut size, 0);
        println!("leído: {:?} {}", done(status), hex(&data[..size as usize]));
        println!(
            "cerrado: {:x?}",
            done(CryptHashData(hash, given.as_ptr(), 20, 0))
        );
        CryptDestroyHash(hash);
        CryptReleaseContext(provider, 0);
    }
}

pub fn run() {
    unsafe {
        let list = lists();
        descriptors(&list);
        events();
        hashes();
        for status in [0, 0xC000_0022, 0xC000_0034, 0xC000_000D] {
            println!("{status:#x}: {}", LsaNtStatusToWinError(status));
        }
    }
}
