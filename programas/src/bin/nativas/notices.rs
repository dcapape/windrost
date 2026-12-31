//! Notices of changes (WNF): names with data, and who is told when it changes.

use super::*;
use core::ptr::{null, null_mut};
use core::sync::atomic::{AtomicU32, AtomicU64, Ordering::SeqCst};

type Callback = extern "system" fn(u64, u32, *const [u8; 16], *const Heard, *const u8, u32) -> u32;

#[link(name = "ntdll")]
unsafe extern "system" {
    fn NtCreateWnfStateName(
        target: *mut u64,
        lifetime: u32,
        scope: u32,
        is_kept: u8,
        type_id: *const [u8; 16],
        largest: u32,
        descriptor: u64,
    ) -> u32;
    fn NtDeleteWnfStateName(name: *const u64) -> u32;
    fn NtUpdateWnfStateData(
        name: *const u64,
        data: *const u8,
        size: u32,
        type_id: u64,
        scope: u64,
        expected: u32,
        is_checked: u32,
    ) -> u32;
    fn NtDeleteWnfStateData(name: *const u64, scope: u64) -> u32;
    fn NtQueryWnfStateData(
        name: *const u64,
        type_id: u64,
        scope: u64,
        stamp: *mut u32,
        data: *mut u8,
        size: *mut u32,
    ) -> u32;
    fn NtQueryWnfStateNameInformation(
        name: *const u64,
        class: u32,
        scope: u64,
        target: *mut u32,
        size: u32,
    ) -> u32;
    fn RtlSubscribeWnfStateChangeNotification(
        target: *mut u64,
        name: u64,
        stamp: u32,
        callback: Callback,
        context: *const Heard,
        type_id: *const [u8; 16],
        group: u32,
        flags: u32,
    ) -> u32;
    fn RtlUnsubscribeWnfStateChangeNotification(subscription: u64) -> u32;
    fn RtlAdjustPrivilege(number: u32, on: u8, for_thread: u8, before: *mut u8) -> u32;
    fn NtApphelpCacheControl(class: u32, context: u64) -> u32;
    fn LdrInitShimEngineDynamic(base: u64) -> u8;
}

#[link(name = "advapi32")]
unsafe extern "system" {
    fn ConvertStringSecurityDescriptorToSecurityDescriptorW(
        text: *const u16,
        revision: u32,
        target: *mut u64,
        size: *mut u32,
    ) -> i32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn Sleep(ms: u32);
    fn LocalFree(place: u64) -> u64;
}

const TEMPORARY: u32 = 3;
const MACHINE: u32 = 4;
const BUFFER_TOO_SMALL: u32 = 0xC000_0023;
const UNSUCCESSFUL: u32 = 0xC000_0001;
const NAME_NOT_FOUND: u32 = 0xC000_0034;
const ACCESS_DENIED: u32 = 0xC000_0022;
const INVALID_PARAMETER: u32 = 0xC000_000D;
const RETRY: u32 = 0xC000_022D;
/// `WNF_SHEL_QUIETHOURS_ACTIVE_PROFILE_CHANGED`
const QUIET_HOURS: u64 = 0x0D83_063E_A3BF_1C75;

/// What a function has been told.
#[derive(Default)]
#[repr(C)]
struct Heard {
    count: AtomicU32,
    stamp: AtomicU32,
    data: AtomicU64,
    /// How many times it still says that it cannot now.
    refusals: AtomicU32,
}

extern "system" fn hear(
    _name: u64,
    stamp: u32,
    _type_id: *const [u8; 16],
    heard: *const Heard,
    data: *const u8,
    size: u32,
) -> u32 {
    // SAFETY: the context is one of those of the tests, and there is that much data.
    let (heard, data) = unsafe { (&*heard, core::slice::from_raw_parts(data, size as usize)) };
    if heard.refusals.load(SeqCst) != 0 {
        heard.refusals.fetch_sub(1, SeqCst);
        return RETRY;
    }
    let mut number = [0; 8];
    number[..data.len().min(8)].copy_from_slice(&data[..data.len().min(8)]);
    heard.data.store(u64::from_le_bytes(number), SeqCst);
    heard.stamp.store(stamp, SeqCst);
    heard.count.fetch_add(1, SeqCst);
    0
}

impl Heard {
    /// Waits for that stamp, up to five seconds.
    fn waits_for(&self, stamp: u32) -> bool {
        for _ in 0..250 {
            if self.stamp.load(SeqCst) == stamp {
                return true;
            }
            // SAFETY: it has no requirements.
            unsafe { Sleep(20) };
        }
        false
    }
}

fn publish(name: u64, data: &[u8]) -> u32 {
    // SAFETY: the data is that long.
    unsafe { NtUpdateWnfStateData(&name, data.as_ptr(), data.len() as u32, 0, 0, 0, 0) }
}

/// How it went, its stamp and how much there is.
fn query(name: u64, room: &mut [u8]) -> (u32, u32, u32) {
    let (mut stamp, mut size) = (u32::MAX, room.len() as u32);
    let data = room.as_mut_ptr();
    // SAFETY: there is that much room.
    let status = unsafe { NtQueryWnfStateData(&name, 0, 0, &mut stamp, data, &mut size) };
    (status, stamp, size)
}

fn ask(name: u64, class: u32) -> u32 {
    let mut answer = u32::MAX;
    // SAFETY: there is room for the answer.
    let status = unsafe { NtQueryWnfStateNameInformation(&name, class, 0, &mut answer, 4) };
    check!(status, 0);
    answer
}

/// A name that whoever `rules` say can use.
fn create(lifetime: u32, scope: u32, largest: u32, rules: &str) -> (u32, u64) {
    let (mut name, mut descriptor) = (0, 0);
    let rules: Vec<u16> = rules.encode_utf16().chain([0]).collect();
    // SAFETY: the text ends in a null, and what is taken is freed.
    unsafe {
        let is_made = ConvertStringSecurityDescriptorToSecurityDescriptorW(
            rules.as_ptr(),
            1,
            &mut descriptor,
            null_mut(),
        );
        check!(is_made, 1);
        let status =
            NtCreateWnfStateName(&mut name, lifetime, scope, 0, null(), largest, descriptor);
        LocalFree(descriptor);
        (status, name)
    }
}

const EVERYBODY: &str = "D:(A;;GA;;;WD)";

/// What the other program does.
pub fn child() -> ! {
    let status = publish(QUIET_HOURS, &2_u32.to_le_bytes());
    // SAFETY: it has no requirements.
    unsafe { ExitProcess(status) }
}

pub fn names() {
    let (status, name) = create(TEMPORARY, MACHINE, 8, EVERYBODY);
    check!(status, 0);
    // The version, how long it lasts and its scope, under the key.
    check!((name ^ 0x41C6_4E6D_A3BC_0074) & 0x7FF, 1 | 3 << 4 | 4 << 6);
    let mut room = [0; 8];
    check!(query(name, &mut room), (0, 0, 0));
    check!(ask(name, 0), 1);
    check!(ask(name, 1), 0);
    check!(ask(name, 2), 1);
    check!(publish(name, b"abc"), 0);
    check!(query(name, &mut room), (0, 1, 3));
    check!(&room[..3], b"abc");
    check!(query(name, &mut room[..2]), (BUFFER_TOO_SMALL, 1, 3));
    check!(publish(name, &[0; 9]), INVALID_PARAMETER);
    // Only if nobody has changed it.
    let change = |expected| {
        // SAFETY: the data is that long.
        unsafe { NtUpdateWnfStateData(&name, b"de".as_ptr(), 2, 0, 0, expected, 1) }
    };
    check!(change(0), UNSUCCESSFUL);
    check!(change(1), 0);
    check!(query(name, &mut room), (0, 2, 2));
    // SAFETY: the name is valid.
    unsafe {
        check!(NtDeleteWnfStateData(&name, 0), 0);
        check!(query(name, &mut room).2, 0);
        check!(NtDeleteWnfStateName(&name), 0);
        check!(NtDeleteWnfStateName(&name), NAME_NOT_FOUND);
    }
    check!(query(name, &mut room).0, NAME_NOT_FOUND);
    check!(ask(name, 0), 0);
    // The ones of the system cannot be created, nor larger ones than a page.
    check!(create(0, MACHINE, 8, EVERYBODY).0, INVALID_PARAMETER);
    check!(create(TEMPORARY, 6, 8, EVERYBODY).0, INVALID_PARAMETER);
    check!(
        create(TEMPORARY, MACHINE, 0x1001, EVERYBODY).0,
        INVALID_PARAMETER
    );
}

/// Those that outlive the program that creates them: only the system can, and here only it runs all of this.
pub fn lasting() {
    const PERMANENT: u32 = 1;
    const PERSISTENT: u32 = 2;
    const CREATE_PERMANENT: u32 = 16;
    let mut before = 0;
    // SAFETY: there is room for the answer.
    if unsafe { RtlAdjustPrivilege(CREATE_PERMANENT, 1, 0, &mut before) } != 0 {
        say!("  sin privilegio para los que duran");
        return;
    }
    let mut room = [0; 8];
    // Everybody can read it and nobody else can write it.
    let (status, name) = create(PERSISTENT, MACHINE, 8, "D:(A;;0x1;;;WD)");
    check!(status, 0);
    check!(query(name, &mut room), (0, 0, 0));
    check!(publish(name, &[1]), ACCESS_DENIED);
    // SAFETY: the name is valid.
    unsafe { check!(NtDeleteWnfStateName(&name), ACCESS_DENIED) };
    let (status, name) = create(PERSISTENT, MACHINE, 8, "D:(A;;0x2;;;WD)");
    check!(status, 0);
    check!(publish(name, &[1]), 0);
    check!(query(name, &mut room).0, ACCESS_DENIED);
    // Each time that this runs it finds the one of the time before, if the disk is the same.
    let found = (1..2000_u64).find_map(|number| {
        let name = (1 | 1 << 4 | 4 << 6 | 1 << 10 | number << 11) ^ 0x41C6_4E6D_A3BC_0074;
        (ask(name, 0) != 0).then_some(name)
    });
    match found {
        Some(name) => {
            check!(query(name, &mut room), (0, 1, 4));
            check!(&room[..4], b"dura");
            // SAFETY: the name is valid.
            unsafe { check!(NtDeleteWnfStateName(&name), 0) };
            say!("  el permanente seguía ahí");
        }
        None => {
            let mut name = 0;
            // SAFETY: a descriptor without lists lets everybody in.
            let status = unsafe {
                let empty = [1_u64 | 0x8000 << 16, 0, 0];
                let empty = empty.as_ptr() as u64;
                NtCreateWnfStateName(&mut name, PERMANENT, MACHINE, 1, null(), 8, empty)
            };
            check!(status, 0);
            check!(publish(name, b"dura"), 0);
            say!("  queda uno permanente");
        }
    }
    // SAFETY: the same as before.
    unsafe { RtlAdjustPrivilege(CREATE_PERMANENT, before, 0, &mut before) };
}

pub fn subscriptions() {
    let (_, name) = create(TEMPORARY, MACHINE, 8, EVERYBODY);
    let (first, second) = (Heard::default(), Heard::default());
    let follow = |stamp: u32, heard: &Heard| {
        let mut subscription = 0;
        // SAFETY: what has been heard outlives the subscription, which is taken off below.
        let status = unsafe {
            RtlSubscribeWnfStateChangeNotification(
                &mut subscription,
                name,
                stamp,
                hear,
                heard,
                null(),
                0,
                0,
            )
        };
        check!(status, 0);
        subscription
    };
    check!(publish(name, &[1]), 0);
    // What there is already is told, unless it has been seen.
    let one = follow(0, &first);
    check!(first.waits_for(1), true);
    let other = follow(1, &second);
    check!(ask(name, 1), 1);
    check!(publish(name, &[2]), 0);
    check!((first.waits_for(2), second.waits_for(2)), (true, true));
    check!(second.count.load(SeqCst), 1);
    check!((first.data.load(SeqCst), second.data.load(SeqCst)), (2, 2));
    // Whoever cannot now is told again, and only them.
    second.refusals.store(2, SeqCst);
    check!(publish(name, &[3]), 0);
    check!((first.waits_for(3), second.waits_for(3)), (true, true));
    check!(first.count.load(SeqCst), 3);
    // SAFETY: both are those of before.
    unsafe {
        check!(RtlUnsubscribeWnfStateChangeNotification(one), 0);
        check!(
            RtlUnsubscribeWnfStateChangeNotification(one),
            INVALID_PARAMETER
        );
    }
    check!(publish(name, &[4]), 0);
    check!(second.waits_for(4), true);
    check!(first.count.load(SeqCst), 3);
    // SAFETY: the same.
    unsafe { check!(RtlUnsubscribeWnfStateChangeNotification(other), 0) };
    check!(ask(name, 1), 0);
    // SAFETY: the name is valid.
    unsafe { check!(NtDeleteWnfStateName(&name), 0) };

    // Another program changes one of the system.
    let mut room = [9; 4];
    let (status, stamp, size) = query(QUIET_HOURS, &mut room);
    check!((status, size, room), (0, 4, [0; 4]));
    let (heard, mut subscription) = (Heard::default(), 0);
    // SAFETY: what has been heard outlives the subscription.
    let status = unsafe {
        RtlSubscribeWnfStateChangeNotification(
            &mut subscription,
            QUIET_HOURS,
            stamp,
            hear,
            &heard,
            null(),
            0,
            0,
        )
    };
    check!(status, 0);
    check!(debugger::end_of(&debugger::start("publica", 0)), 0);
    check!(heard.waits_for(stamp + 1), true);
    check!(heard.data.load(SeqCst), 2);
    check!(publish(QUIET_HOURS, &[0; 4]), 0);
    check!(heard.waits_for(stamp + 2), true);
    // SAFETY: it is that of before.
    unsafe { check!(RtlUnsubscribeWnfStateChangeNotification(subscription), 0) };
    // One that nobody here has.
    check!(query(0x41C6_072E_A3BC_1875, &mut room).0, NAME_NOT_FOUND);

    // There is no engine for old programs, and it does not say that there is.
    // SAFETY: neither looks at what it is given.
    unsafe {
        check!(LdrInitShimEngineDynamic(0), 0);
        check!(NtApphelpCacheControl(0, 0), INVALID_PARAMETER);
        check!(NtApphelpCacheControl(10, 1), ACCESS_DENIED);
        check!(NtApphelpCacheControl(99, 1), INVALID_PARAMETER);
    }
}
