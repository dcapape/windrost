//! `ncrypt`: the keys that only last as long as the program, and the ones that are kept.

use crate::{Hex, check, hex, wide};
use std::ptr::{null, null_mut};

#[link(name = "ncrypt", kind = "raw-dylib")]
unsafe extern "system" {
    fn NCryptOpenStorageProvider(target: *mut u64, name: *const u16, flags: u32) -> i32;
    fn NCryptIsAlgSupported(provider: u64, name: *const u16, flags: u32) -> i32;
    fn NCryptCreatePersistedKey(
        provider: u64,
        target: *mut u64,
        algorithm: *const u16,
        name: *const u16,
        kind: u32,
        flags: u32,
    ) -> i32;
    fn NCryptOpenKey(
        provider: u64,
        target: *mut u64,
        name: *const u16,
        kind: u32,
        flags: u32,
    ) -> i32;
    fn NCryptSetProperty(
        key: u64,
        name: *const u16,
        data: *const u32,
        size: u32,
        flags: u32,
    ) -> i32;
    fn NCryptGetProperty(
        key: u64,
        name: *const u16,
        data: *mut u8,
        room: u32,
        size: *mut u32,
        flags: u32,
    ) -> i32;
    fn NCryptFinalizeKey(key: u64, flags: u32) -> i32;
    fn NCryptDeleteKey(key: u64, flags: u32) -> i32;
    fn NCryptSignHash(
        key: u64,
        padding: *const Padding,
        hash: *const u8,
        hash_size: u32,
        target: *mut u8,
        room: u32,
        size: *mut u32,
        flags: u32,
    ) -> i32;
    fn NCryptVerifySignature(
        key: u64,
        padding: *const Padding,
        hash: *const u8,
        hash_size: u32,
        signature: *const u8,
        size: u32,
        flags: u32,
    ) -> i32;
    fn NCryptExportKey(
        key: u64,
        export_key: u64,
        kind: *const u16,
        parameters: u64,
        target: *mut u8,
        room: u32,
        size: *mut u32,
        flags: u32,
    ) -> i32;
    fn NCryptImportKey(
        provider: u64,
        import_key: u64,
        kind: *const u16,
        parameters: u64,
        target: *mut u64,
        data: *const u8,
        size: u32,
        flags: u32,
    ) -> i32;
    fn NCryptEncrypt(
        key: u64,
        data: *const u8,
        size: u32,
        padding: *const Padding,
        target: *mut u8,
        room: u32,
        result: *mut u32,
        flags: u32,
    ) -> i32;
    fn NCryptDecrypt(
        key: u64,
        data: *const u8,
        size: u32,
        padding: *const Padding,
        target: *mut u8,
        room: u32,
        result: *mut u32,
        flags: u32,
    ) -> i32;
    fn NCryptSecretAgreement(own: u64, other: u64, target: *mut u64, flags: u32) -> i32;
    fn NCryptDeriveKey(
        secret: u64,
        kind: *const u16,
        parameters: u64,
        target: *mut u8,
        room: u32,
        size: *mut u32,
        flags: u32,
    ) -> i32;
    fn NCryptFreeObject(object: u64) -> i32;
}

/// `BCRYPT_PKCS1_PADDING_INFO`.
#[repr(C)]
struct Padding {
    hash: *const u16,
}

const BAD_SIGNATURE: Hex = hex(0x8009_0006);
const PERMISSION: Hex = hex(0x8009_0010);
const EXISTS: Hex = hex(0x8009_000F);
const NO_KEY_SET: Hex = hex(0x8009_0016);
const NOT_SUPPORTED: Hex = hex(0x8009_0029);
const DEVICE_NOT_READY: Hex = hex(0x8009_0030);

pub unsafe fn run() {
    unsafe {
        let mut provider = 0;
        let status = NCryptOpenStorageProvider(&mut provider, null(), 0);
        check("almacén de claves", Hex(status), Hex(0));
        let device = wide("Microsoft Platform Crypto Provider");
        let status = NCryptOpenStorageProvider(&mut 0, device.as_ptr(), 0);
        check("sin TPM", Hex(status), DEVICE_NOT_READY);
        let supported = |name| Hex(NCryptIsAlgSupported(provider, wide(name).as_ptr(), 0));
        check("sabe RSA", supported("RSA"), Hex(0));
        check("no sabe otra", supported("NADA"), NOT_SUPPORTED);
        let name = wide("mi clave");
        let status = NCryptOpenKey(provider, &mut 0, name.as_ptr(), 0, 0);
        check("ninguna guardada", Hex(status), NO_KEY_SET);
        kept(provider, &name);
        curve(provider);
        rsa(provider);
        agreement(provider);
        check("soltado", NCryptFreeObject(provider), 0);
    }
}

/// One with a name is found again by it, until it is deleted. It does not leave: nobody has said
/// that it can.
unsafe fn kept(provider: u64, name: &[u16]) {
    unsafe {
        let kind = wide("ECDSA_P256");
        let create = |key: &mut u64, flags| {
            let status =
                NCryptCreatePersistedKey(provider, key, kind.as_ptr(), name.as_ptr(), 0, flags);
            Hex(status)
        };
        let mut key = 0;
        check("con nombre", create(&mut key, 0), Hex(0));
        let status = NCryptOpenKey(provider, &mut 0, name.as_ptr(), 0, 0);
        check("sin acabar no está", Hex(status), NO_KEY_SET);
        check("acabada", Hex(NCryptFinalizeKey(key, 0)), Hex(0));
        let hash = [7; 32];
        let (mut signature, mut size) = ([0; 64], 0);
        let target = signature.as_mut_ptr();
        let status = NCryptSignHash(key, null(), hash.as_ptr(), 32, target, 64, &mut size, 0);
        check("firma con ella", (Hex(status), size), (Hex(0), 64));
        NCryptFreeObject(key);

        check("ya hay una", create(&mut 0, 0), EXISTS);
        let mut key = 0;
        let status = NCryptOpenKey(provider, &mut key, name.as_ptr(), 0, 0);
        check("guardada", Hex(status), Hex(0));
        let status =
            NCryptVerifySignature(key, null(), hash.as_ptr(), 32, signature.as_ptr(), 64, 0);
        check("es la misma", Hex(status), Hex(0));
        let private = wide("ECCPRIVATEBLOB");
        let status = NCryptExportKey(key, 0, private.as_ptr(), 0, null_mut(), 0, &mut size, 0);
        check("no sale", Hex(status), PERMISSION);
        check("borrada", Hex(NCryptDeleteKey(key, 0)), Hex(0));
        let status = NCryptOpenKey(provider, &mut 0, name.as_ptr(), 0, 0);
        check("ya no está", Hex(status), NO_KEY_SET);
    }
}

unsafe fn new_key(provider: u64, algorithm: &str, bits: Option<u32>) -> u64 {
    unsafe {
        let mut key = 0;
        let kind = wide(algorithm);
        NCryptCreatePersistedKey(provider, &mut key, kind.as_ptr(), null(), 0, 0);
        if let Some(bits) = bits {
            NCryptSetProperty(key, wide("Length").as_ptr(), &bits, 4, 0);
        }
        check(algorithm, Hex(NCryptFinalizeKey(key, 0)), Hex(0));
        key
    }
}

unsafe fn export(key: u64, kind: &str) -> Result<Vec<u8>, Hex> {
    unsafe {
        let (kind, mut size) = (wide(kind), 0);
        let status = NCryptExportKey(key, 0, kind.as_ptr(), 0, null_mut(), 0, &mut size, 0);
        if status != 0 {
            return Err(Hex(status));
        }
        let mut blob = vec![0; size as usize];
        let target = blob.as_mut_ptr();
        match NCryptExportKey(key, 0, kind.as_ptr(), 0, target, size, &mut size, 0) {
            0 => Ok(blob),
            status => Err(Hex(status)),
        }
    }
}

unsafe fn curve(provider: u64) {
    unsafe {
        let key = new_key(provider, "ECDSA_P256", None);
        let (mut bits, mut size) = ([0; 4], 0);
        NCryptGetProperty(
            key,
            wide("Length").as_ptr(),
            bits.as_mut_ptr(),
            4,
            &mut size,
            0,
        );
        check("su tamaño", (u32::from_le_bytes(bits), size), (256, 4));
        let (hash, mut signature) = ([7; 32], [0; 64]);
        let status = NCryptSignHash(
            key,
            null(),
            hash.as_ptr(),
            32,
            signature.as_mut_ptr(),
            64,
            &mut size,
            0,
        );
        check("firma", (Hex(status), size), (Hex(0), 64));
        let private = export(key, "ECCPRIVATEBLOB");
        check("la privada no sale", private.err(), Some(PERMISSION));
        let blob = export(key, "ECCPUBLICBLOB").unwrap_or_default();
        let (kind, mut public) = (wide("ECCPUBLICBLOB"), 0);
        let (data, length) = (blob.as_ptr(), blob.len() as u32);
        let status = NCryptImportKey(provider, 0, kind.as_ptr(), 0, &mut public, data, length, 0);
        check("la pública, traída", Hex(status), Hex(0));
        let verify = |hash: &[u8; 32]| {
            let (hash, signature) = (hash.as_ptr(), signature.as_ptr());
            Hex(NCryptVerifySignature(
                public,
                null(),
                hash,
                32,
                signature,
                64,
                0,
            ))
        };
        check("comprobada", verify(&hash), Hex(0));
        check("de otra cosa", verify(&[8; 32]), BAD_SIGNATURE);
        NCryptFreeObject(public);
        NCryptFreeObject(key);
    }
}

unsafe fn rsa(provider: u64) {
    const PKCS1: u32 = 2;
    unsafe {
        let key = new_key(provider, "RSA", Some(1024));
        let (name, hash) = (wide("SHA256"), [7; 32]);
        let padding = Padding {
            hash: name.as_ptr(),
        };
        let (mut signature, mut size) = ([0; 128], 0);
        let target = signature.as_mut_ptr();
        let data = hash.as_ptr();
        let status = NCryptSignHash(key, &padding, data, 32, target, 128, &mut size, PKCS1);
        check("firma", (Hex(status), size), (Hex(0), 128));
        let status = NCryptVerifySignature(key, &padding, data, 32, target, 128, PKCS1);
        check("comprobada", Hex(status), Hex(0));
        let (mut secret, mut plain) = ([0; 128], [0; 128]);
        let target = secret.as_mut_ptr();
        NCryptEncrypt(
            key,
            b"hola".as_ptr(),
            4,
            null(),
            target,
            128,
            &mut size,
            PKCS1,
        );
        let target = plain.as_mut_ptr();
        let secret = secret.as_ptr();
        let status = NCryptDecrypt(key, secret, 128, null(), target, 128, &mut size, PKCS1);
        check("cifrado y descifrado", (status, size), (0, 4));
        check("lo mismo", &plain[..4], b"hola");
        NCryptFreeObject(key);
    }
}

unsafe fn agreement(provider: u64) {
    unsafe {
        let one = new_key(provider, "ECDH_P256", None);
        let other = new_key(provider, "ECDH_P256", None);
        let derive = |own, other| {
            let (mut secret, mut size, mut key) = (0, 0, [0; 32]);
            NCryptSecretAgreement(own, other, &mut secret, 0);
            let (kind, target) = (wide("HASH"), key.as_mut_ptr());
            let status = NCryptDeriveKey(secret, kind.as_ptr(), 0, target, 32, &mut size, 0);
            NCryptFreeObject(secret);
            (status, size, key)
        };
        let (ours, theirs) = (derive(one, other), derive(other, one));
        // Without parameters, SHA-1.
        check("acuerdo", (ours.0, ours.1), (0, 20));
        check("el mismo", ours == theirs && ours.2 != [0; 32], true);
        NCryptFreeObject(one);
        NCryptFreeObject(other);
    }
}
