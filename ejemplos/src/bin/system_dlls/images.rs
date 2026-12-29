//! `imagehlp`: the signatures and the checksum of a program, in one made here.

use crate::{check, wide};
use std::fs::File;
use std::os::windows::io::AsRawHandle;
use std::ptr::null_mut;

#[link(name = "imagehlp", kind = "raw-dylib")]
unsafe extern "system" {
    fn ImageEnumerateCertificates(
        file: u64,
        filter: u16,
        count: *mut u32,
        indices: *mut u32,
        room: u32,
    ) -> i32;
    fn ImageGetCertificateHeader(file: u64, index: u32, target: *mut u8) -> i32;
    fn ImageGetCertificateData(file: u64, index: u32, target: *mut u8, size: *mut u32) -> i32;
    fn MapFileAndCheckSumW(path: *const u16, stored: *mut u32, real: *mut u32) -> u32;
}

const PE: usize = 0x80;
/// Worked out separately, with a formula that agrees with the programs of Windows.
const SUM: u32 = 0xB08B;

/// A 64-bit program that has nothing but two signatures: one of 9 bytes, which is rounded up to
/// 16, and another one of 12.
fn program() -> Vec<u8> {
    let mut data = vec![0; 0x200];
    data[..2].copy_from_slice(b"MZ");
    data[0x3C] = PE as u8;
    data[PE..PE + 4].copy_from_slice(b"PE\0\0");
    data[PE + 24..PE + 26].copy_from_slice(&0x20B_u16.to_le_bytes());
    data[PE + 24 + 64..][..4].copy_from_slice(&0x1234_u32.to_le_bytes());
    let table = PE + 24 + 112 + 4 * 8;
    data[table..table + 4].copy_from_slice(&0x200_u32.to_le_bytes());
    data[table + 4..table + 8].copy_from_slice(&32_u32.to_le_bytes());
    data.extend([9, 0, 0, 0, 0, 2, 2, 0, 7, 0, 0, 0, 0, 0, 0, 0]);
    data.extend([12, 0, 0, 0, 0, 2, 1, 0, 1, 2, 3, 4, 0, 0, 0, 0]);
    data
}

pub unsafe fn run() {
    let path = std::env::temp_dir().join("firmado.exe");
    std::fs::write(&path, program()).unwrap();
    let file = File::open(&path).unwrap();
    let handle = file.as_raw_handle() as u64;
    unsafe {
        let (mut count, mut indices) = (0, [9; 2]);
        let done = ImageEnumerateCertificates(handle, 0xFF, &mut count, indices.as_mut_ptr(), 2);
        check("firmas", (done, count, indices), (1, 2, [0, 1]));
        let done = ImageEnumerateCertificates(handle, 1, &mut count, indices.as_mut_ptr(), 2);
        check("firmas de un tipo", (done, count, indices[0]), (1, 1, 1));
        let mut header = [0; 8];
        let done = ImageGetCertificateHeader(handle, 1, header.as_mut_ptr());
        check(
            "cabecera de una firma",
            (done, header),
            (1, [12, 0, 0, 0, 0, 2, 1, 0]),
        );
        let (mut size, mut data) = (0, [0; 12]);
        let done = ImageGetCertificateData(handle, 1, null_mut(), &mut size);
        check("tamaño de una firma", (done, size), (0, 12));
        let done = ImageGetCertificateData(handle, 1, data.as_mut_ptr(), &mut size);
        let expected = [12, 0, 0, 0, 0, 2, 1, 0, 1, 2, 3, 4];
        check("firma", (done, data), (1, expected));
        check(
            "firma que no hay",
            ImageGetCertificateHeader(handle, 2, header.as_mut_ptr()),
            0,
        );

        let path = wide(path.to_str().unwrap());
        let (mut stored, mut real) = (0, 0);
        let status = MapFileAndCheckSumW(path.as_ptr(), &mut stored, &mut real);
        check("suma guardada", (status, stored), (0, 0x1234));
        check("suma de verdad", real, SUM);
        let missing = wide(r"C:\no\esta.exe");
        let status = MapFileAndCheckSumW(missing.as_ptr(), &mut stored, &mut real);
        check("suma de lo que no hay", status, 1);
    }
    drop(file);
    let _ = std::fs::remove_file(path);
}
