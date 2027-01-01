//! The variables of the firmware: with a BIOS there are none.

use super::*;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetLastError() -> u32;
    fn GetFirmwareType(target: *mut u32) -> i32;
    fn GetFirmwareEnvironmentVariableW(
        name: *const u16,
        owner: *const u16,
        target: *mut u8,
        size: u32,
    ) -> u32;
    fn SetFirmwareEnvironmentVariableA(
        name: *const u8,
        owner: *const u8,
        value: *const u8,
        size: u32,
    ) -> i32;
}

pub fn variables() {
    /// `EFI_GLOBAL_VARIABLE`: 8be4df61-93ca-11d2-aa0d-00e098032b8c.
    const GLOBAL: [u32; 4] = [0x8BE4_DF61, 0x11D2_93CA, 0xE000_0DAA, 0x8C2B_0398];
    const OWN: [u32; 4] = [0x3344_5566, 0x4777_2211, 0x0102_0304, 0x0506_0708];
    const OWN_TEXT: &core::ffi::CStr = c"{33445566-2211-4777-0403-020108070605}";
    const PRIVILEGE_NOT_HELD: u32 = 0xC000_0061;
    const VARIABLE_NOT_FOUND: u32 = 0xC000_0100;
    let mut kind = 0;
    // SAFETY: there is room for everything.
    unsafe { GetFirmwareType(&mut kind) };
    let mut units = [0; 20];
    let mut name = wide(&mut units, "BootOrder");
    let (mut global, mut own) = (GLOBAL, OWN);
    let (mut data, mut size, mut kept) = ([0_u8; 64], 64_u32, 0_u32);
    let mut get = |name: &mut Str, owner: u64, room: u32| {
        size = room;
        let (to, length, attributes) = (at(&mut data), at(&mut size), at(&mut kept));
        let status = number!(
            NtQuerySystemEnvironmentValueEx,
            at(name),
            owner,
            to,
            length,
            attributes
        );
        (status, size, kept, data[0])
    };
    let global = at(&mut global);
    check!(get(&mut name, global, 64).0, PRIVILEGE_NOT_HELD);
    let mut old = 0_u8;
    check!(number!(RtlAdjustPrivilege, 22, 1, 0, at(&mut old)), 0);
    let first = get(&mut name, global, 64);
    if first.0 == 0xC000_0002 {
        // With a BIOS.
        check!(kind, 1);
        let mut data = [0_u8; 8];
        let owner = w("{8be4df61-93ca-11d2-aa0d-00e098032b8c}");
        unsafe {
            let name = w("BootOrder");
            let size =
                GetFirmwareEnvironmentVariableW(name.ptr(), owner.ptr(), data.as_mut_ptr(), 8);
            check!((size, GetLastError()), (0, 1));
        }
        return;
    }
    check!(kind, 2);
    check!((first.0, first.1 >= 2, first.2), (0, true, 7));
    check!(get(&mut name, global, 1).0, BUFFER_TOO_SMALL);
    let mut units = [0; 20];
    let mut name = wide(&mut units, "NativasDePrueba");
    let owner = at(&mut own);
    check!(get(&mut name, owner, 64).0, VARIABLE_NOT_FOUND);
    let (mut value, place) = (*b"valor", at(&mut name));
    let value_at = at(&mut value);
    let set = |size: u32| {
        number!(
            NtSetSystemEnvironmentValueEx,
            place,
            owner,
            value_at,
            size,
            7
        )
    };
    check!(set(5), 0);
    check!(get(&mut name, owner, 64), (0, 5, 7, b'v'));
    // Among all of them, with what it has.
    let (mut all, mut size) = (Vec::<u32>::new(), 0_u32);
    let mut list = |class: u32| {
        all = Vec::new();
        size = 0;
        let length = at(&mut size);
        check!(
            number!(NtEnumerateSystemEnvironmentValuesEx, class, 0, length),
            BUFFER_TOO_SMALL
        );
        all.resize(size as usize / 4 + 1, 0);
        let to = all.as_mut_ptr() as u64;
        check!(
            number!(NtEnumerateSystemEnvironmentValuesEx, class, to, length),
            0
        );
        let (mut at, mut found, mut count) = (0, 0, 0);
        loop {
            count += 1;
            let start = if class == 1 { 1 } else { 4 };
            if all[at + start..at + start + 4] == OWN {
                found = match class {
                    1 => 1,
                    _ => all[at + all[at + 1] as usize / 4],
                };
            }
            match all[at] {
                0 => return (found, count),
                next => at += next as usize / 4,
            }
        }
    };
    let (names, values) = (list(1), list(2));
    check!(names.0, 1);
    check!(values, (u32::from_le_bytes(*b"valo"), names.1));
    // SAFETY: the texts end in a null.
    unsafe {
        let name = c"NativasDePrueba".as_ptr().cast();
        let owner = OWN_TEXT.as_ptr().cast();
        check!(
            SetFirmwareEnvironmentVariableA(name, owner, c"otro".as_ptr().cast(), 4),
            1
        );
        check!(
            get(
                &mut super::wide(&mut [0; 20], "NativasDePrueba"),
                at(&mut own),
                64
            ),
            (0, 4, 7, b'o')
        );
        check!(
            SetFirmwareEnvironmentVariableA(name, owner, core::ptr::null(), 0),
            1
        );
    }
    let mut name = wide(&mut units, "NativasDePrueba");
    check!(get(&mut name, at(&mut own), 64).0, VARIABLE_NOT_FOUND);
    check!(number!(RtlAdjustPrivilege, 22, 0, 0, at(&mut old)), 0);
}
