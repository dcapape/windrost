//! The privileges of the credentials, and the permissions that are made from a list of rules.

use super::*;

const PROCESS: i64 = -4;
const CHANGE_NOTIFY: u32 = 23;
const SHUTDOWN: u32 = 19;
const TCB: u32 = 7;
const NOT_HELD: u32 = 0xC000_0061;

#[link(name = "advapi32")]
unsafe extern "system" {
    fn LookupPrivilegeValueW(system: u64, name: *const u16, value: *mut u64) -> i32;
    fn LookupPrivilegeNameW(system: u64, value: *const u64, name: *mut u16, size: *mut u32) -> i32;
    fn OpenProcessToken(process: u64, access: u32, token: *mut u64) -> i32;
    fn GetTokenInformation(
        token: u64,
        class: u32,
        target: *mut u8,
        size: u32,
        needed: *mut u32,
    ) -> i32;
}

/// `PRIVILEGE_SET` with one, and what is said about it.
fn has(token: u64, number: u32) -> bool {
    let mut wanted = [1_u32, 1, number, 0, 0];
    let mut result = 9_u8;
    check!(
        number!(NtPrivilegeCheck, token, at(&mut wanted), at(&mut result)),
        0
    );
    check!(wanted[4], (result as u32) << 31);
    result != 0
}

pub fn privileges() {
    let (mut token, mut was, mut value) = (0_u64, 9_u8, 0_u64);
    // SAFETY: the pointers are valid during the calls.
    unsafe {
        check!(
            LookupPrivilegeValueW(0, w("SeShutdownPrivilege").ptr(), &mut value),
            1
        );
        check!(value, SHUTDOWN as u64);
        check!(
            LookupPrivilegeValueW(0, w("SeNadaPrivilege").ptr(), &mut value),
            0
        );
        value = CHANGE_NOTIFY as u64;
        let (mut name, mut size) = ([0_u16; 40], 5);
        let place = name.as_mut_ptr();
        check!(
            (LookupPrivilegeNameW(0, &value, place, &mut size), size),
            (0, 24)
        );
        check!(
            (LookupPrivilegeNameW(0, &value, place, &mut size), size),
            (1, 23)
        );
        check!(
            name[..23]
                .iter()
                .copied()
                .eq("SeChangeNotifyPrivilege".encode_utf16()),
            true
        );
        check!(OpenProcessToken(-1_i64 as u64, 0x2A, &mut token), 1);
    }
    check!(
        (has(token, CHANGE_NOTIFY), has(token, SHUTDOWN)),
        (true, false)
    );
    // The program is not the system.
    check!(
        number!(RtlAdjustPrivilege, TCB, 1, 0, at(&mut was)),
        NOT_HELD
    );
    check!(number!(RtlAdjustPrivilege, SHUTDOWN, 1, 0, at(&mut was)), 0);
    check!((was, has(token, SHUTDOWN)), (0, true));
    check!(number!(RtlAdjustPrivilege, SHUTDOWN, 0, 0, at(&mut was)), 0);
    check!((was, has(token, SHUTDOWN)), (1, false));
    // This thread does not have its own.
    check!(
        number!(RtlAdjustPrivilege, SHUTDOWN, 1, 1, at(&mut was)),
        0xC000_007C
    );

    // For one thread, with what is needed to go back.
    let (mut wanted, mut state) = (SHUTDOWN, 0_u64);
    let place = at(&mut wanted);
    check!(number!(RtlAcquirePrivilege, place, 1, 0, at(&mut state)), 0);
    check!(
        (has(-6_i64 as u64, SHUTDOWN), has(token, SHUTDOWN)),
        (true, false)
    );
    call!(RtlReleasePrivilege, state);
    check!(has(-6_i64 as u64, SHUTDOWN), false);
    wanted = TCB;
    check!(
        number!(RtlAcquirePrivilege, place, 1, 0, at(&mut state)),
        NOT_HELD
    );

    // Those that change are told, and it is said if one is missing.
    let (mut new, mut old, mut size) = ([2_u32, SHUTDOWN, 0, 2, TCB, 0, 2], [0_u32; 8], 0_u32);
    let (old_at, size_at) = (at(&mut old), at(&mut size));
    let status = number!(
        NtAdjustPrivilegesToken,
        token,
        0,
        at(&mut new),
        28,
        old_at,
        size_at
    );
    check!((status, size), (0x106, 16));
    check!(old[..4], [1, SHUTDOWN, 0, 0]);
    check!(
        number!(NtAdjustPrivilegesToken, token, 0, at(&mut old), 32, 0, 0),
        0
    );
    check!(has(token, SHUTDOWN), false);

    // A copy with only what is on, which has no way back.
    let mut copy = 0_u64;
    check!(
        number!(NtDuplicateToken, token, 0, 0, 1, 2, at(&mut copy)),
        0
    );
    // SAFETY: as before.
    unsafe {
        let (mut list, mut needed) = ([0_u32; 120], 0);
        let place = list.as_mut_ptr().cast();
        check!(GetTokenInformation(copy, 3, place, 480, &mut needed), 1);
        check!(needed, 4 + 12 * list[0]);
        check!((0..list[0] as usize).all(|at| list[3 + at * 3] == 3), true);
        CloseHandle(copy);
        CloseHandle(token);
    }
    let mut attributes = [9_u64; 2];
    let place = at(&mut attributes);
    let status = number!(
        NtQuerySecurityAttributesToken,
        PROCESS,
        0,
        0,
        place,
        16,
        size_at
    );
    check!((status, attributes), (0, [1, 0]));
    check!(
        number!(
            NtCreateToken,
            at(&mut copy),
            0,
            0,
            1,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
            0
        ),
        NOT_HELD
    );
}

pub fn others() {
    // The name that Microsoft gives as an example, with its identifiers.
    let mut units = [0; 40];
    let mut name = wide(&mut units, "internetClient");
    let (mut group, mut capability) = ([0_u32; 12], [0_u32; 12]);
    let status = number!(
        RtlDeriveCapabilitySidsFromName,
        at(&mut name),
        at(&mut group),
        at(&mut capability)
    );
    check!(status, 0);
    check!((group[0], group[2]), (0x901, 32));
    check!(
        (capability[0], capability[2], capability[3]),
        (0xA01, 3, 1024)
    );
    check!(group[3..11] == capability[4..12], true);

    // Everyone reads, and the users write.
    let mut everyone = [0x101_u32, 0x100_0000, 0];
    let mut users = [0x201_u32, 0x500_0000, 32, 545];
    let (mut one, mut two) = (at(&mut everyone), at(&mut users));
    let mut rules = [0_u64, at(&mut one), 0x4000_0000 << 32, at(&mut two)];
    rules[0] = 0x8000_0000 << 32;
    let mut descriptor = 0_u64;
    let (list, target) = (at(&mut rules), at(&mut descriptor));
    check!(number!(RtlCreateAndSetSD, list, 2, two, two, target), 0);
    check!(
        yes!(RtlValidRelativeSecurityDescriptor, descriptor, 104, 7),
        true
    );
    // SAFETY: it has just been made.
    let header = unsafe { (descriptor as *const [u32; 5]).read_unaligned() };
    check!(header, [0x8004_0001, 20, 36, 0, 52]);
    let mut mapping = [1_u32, 2, 4, 7];
    let map = at(&mut mapping);
    let status = number!(
        RtlCreateUserSecurityObject,
        list,
        2,
        two,
        two,
        0,
        map,
        target
    );
    check!(status, 0);
    // SAFETY: as before.
    let rights = unsafe {
        let list = ((descriptor + 16) as *const u32).read_unaligned() as u64;
        ((descriptor + list + 12) as *const u32).read_unaligned()
    };
    check!(rights, 1);
    let mut untrusted = 9_u8;
    check!(
        number!(RtlIsUntrustedObject, 0, descriptor, at(&mut untrusted)),
        0
    );
    check!(untrusted, 0);
    check!(number!(RtlDeleteSecurityObject, target), 0);

    // With nothing changed, nothing is done again.
    let (mut before, mut now) = (0_u64, 0_u64);
    let (before_at, now_at) = (at(&mut before), at(&mut now));
    let mut make = |parent| {
        number!(
            RtlNewInstanceSecurityObject,
            parent,
            0,
            before_at,
            now_at,
            0,
            0,
            target,
            0,
            0,
            map
        )
    };
    check!(make(1), 0);
    check!(number!(RtlDeleteSecurityObject, target), 0);
    // SAFETY: they are this function's own.
    unsafe { (before_at as *mut u64).write_volatile((now_at as *const u64).read_volatile()) };
    check!(make(0), 0);
    check!(unsafe { (target as *const u64).read_volatile() }, 0);

    let (mut set, mut size, mut left) = ([9_u32; 5], 20_u32, 0_u32);
    let (set_at, size_at) = (at(&mut set), at(&mut size));
    let place = at(&mut left);
    let ask = |rights: u32| {
        number!(
            RtlNewSecurityGrantedAccess,
            rights,
            set_at,
            size_at,
            0,
            map,
            place
        )
    };
    check!((ask(0x8000_0000), size, left, set[0]), (0, 8, 1, 0));
    check!(ask(0x0100_0000), BUFFER_TOO_SMALL);
    check!(ask(0x0100_0000), NOT_HELD);

    let (mut source, mut result) = ([0; 40], name);
    let mut text = wide(&mut source, "uno; dos tres ,\"cua,tro\"  ;");
    let status = number!(RtlConvertUiListToApiList, at(&mut text), at(&mut result), 0);
    check!((status, result.is("uno \"dos tres\" cua,tro")), (0, true));
    call!(RtlFreeUnicodeString, at(&mut result));

    let (mut list, mut place) = ([0_u64; 4], 0_u64);
    let (list, found) = (at(&mut list), at(&mut place));
    let status = number!(
        RtlFindRange,
        list,
        0x100,
        0x1FFF,
        0x10,
        0x100,
        0,
        0,
        0,
        0,
        found
    );
    check!((status, place), (0, 0x1F00));
    check!(
        number!(RtlFindRange, list, 0x100, 0x10F, 0x20, 1, 0, 0, 0, 0, found),
        0xC000_0001
    );
    check!(number!(RtlDeleteRange, list, 0, 9, 0), 0xC000_028C);
    check!(number!(RtlDeleteOwnersRanges, list, 0), 0);
}
