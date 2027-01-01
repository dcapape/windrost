//! The folders where the names of the objects are, the links, the private namespaces, the reserves
//! and what only administrators change in the whole system.

use super::*;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn OpenEventW(access: u32, inherits: i32, name: *const u16) -> u64;
    fn GetLastError() -> u32;
    fn GetUserDefaultLCID() -> u32;
    fn GetSystemDefaultLCID() -> u32;
    fn CreateBoundaryDescriptorW(name: *const u16, flags: u32) -> u64;
    fn AddSIDToBoundaryDescriptor(descriptor: *mut u64, sid: *const u8) -> i32;
    fn DeleteBoundaryDescriptor(descriptor: u64);
    fn CreatePrivateNamespaceW(security: u64, boundary: u64, name: *const u16) -> u64;
    fn OpenPrivateNamespaceW(boundary: u64, name: *const u16) -> u64;
    fn ClosePrivateNamespace(handle: u64, flags: u32) -> u8;
    fn GetSystemTimeAdjustment(adjustment: *mut u32, increment: *mut u32, off: *mut i32) -> i32;
    fn SetSystemTimeAdjustment(adjustment: u32, off: i32) -> i32;
    fn OutputDebugStringW(text: *const u16);
}

const MISSING: u32 = 0xC000_0034;
const NO_PATH: u32 = 0xC000_003A;
const NOT_HELD: u32 = 0xC000_0061;
const MISMATCH: u32 = 0xC000_0024;
const EXISTS: u32 = 0xC000_0035;
const ALL: u32 = 0x1F_0003;

fn close(handle: u64) {
    // SAFETY: it is one of ours.
    unsafe { CloseHandle(handle) };
}

/// Calls a function with a handle to fill, some rights and a name, that may be inside a folder.
fn open(function: &str, access: u32, root: u64, name: &str, more: &[u64]) -> (u32, u64) {
    let mut units = [0; 120];
    let mut name = wide(&mut units, name);
    let mut attributes = attributes(&mut name);
    attributes[1] = root;
    let mut handle = 0_u64;
    let mut arguments = [0_u64; 8];
    arguments[..3].copy_from_slice(&[at(&mut handle), access as u64, at(&mut attributes)]);
    arguments[3..3 + more.len()].copy_from_slice(more);
    let status = call(function, &arguments[..3 + more.len()]) as u32;
    (status, handle)
}

/// Whether there is something with that name and that type in a folder.
fn has(folder: u64, name: &str, kind: &str) -> bool {
    let mut data = [0_u64; 128];
    let (mut context, mut needed) = (0_u32, 0_u32);
    loop {
        let (place, next) = (at(&mut data), at(&mut context));
        let status = number!(
            NtQueryDirectoryObject,
            folder,
            place,
            1024,
            1,
            0,
            next,
            at(&mut needed)
        );
        if status != 0 {
            check!(status, 0x8000_001A);
            return false;
        }
        // SAFETY: the answer starts with two `UNICODE_STRING` that point inside itself.
        let [one, its] = unsafe { &*data.as_ptr().cast::<[Str; 2]>() };
        if one.is(name) {
            return its.is(kind);
        }
    }
}

pub fn folders() {
    const QUERY: u32 = 1;
    let (status, base) = open("NtOpenDirectoryObject", 0x7, 0, r"\BaseNamedObjects", &[]);
    if status != 0 {
        // In Windows, those of a session are somewhere else.
        return;
    }
    let (status, folder) = open(
        "NtCreateDirectoryObject",
        0xF_000F,
        base,
        "NativasCarpeta",
        &[],
    );
    check!(status, 0);
    let again = open(
        "NtCreateDirectoryObject",
        0xF_000F,
        base,
        "NativasCarpeta",
        &[],
    );
    check!(again.0, EXISTS);
    check!(has(base, "NativasCarpeta", "Directory"), true);
    check!(has(folder, "Dentro", "Event"), false);

    let (status, event) = open("NtCreateEvent", ALL, folder, "Dentro", &[0, 1]);
    check!(status, 0);
    check!(has(folder, "Dentro", "Event"), true);
    let whole = r"\BaseNamedObjects\NativasCarpeta\Dentro";
    let (status, same) = open("NtOpenEvent", ALL, 0, whole, &[]);
    check!((status, number!(NtCompareObjects, event, same)), (0, 0));
    close(same);
    let missing = open("NtOpenEvent", ALL, 0, r"\NoEstá\Dentro", &[]);
    check!(missing.0, NO_PATH);
    check!(
        open("NtOpenDirectoryObject", 1, folder, "Otra", &[]).0,
        MISSING
    );
    check!(
        open("NtOpenEvent", ALL, folder, r"\Dentro", &[]).0,
        0xC000_0033
    );

    // A link to it, and what it says.
    let mut units = [0; 60];
    let mut target = wide(&mut units, r"\BaseNamedObjects\NativasCarpeta");
    let leads = at(&mut target);
    let made = open(
        "NtCreateSymbolicLinkObject",
        0xF_0001,
        base,
        "NativasEnlace",
        &[leads],
    );
    check!(made.0, 0);
    let name = r"\BaseNamedObjects\NativasEnlace\Dentro";
    let (status, same) = open("NtOpenEvent", ALL, 0, name, &[]);
    check!((status, number!(NtCompareObjects, event, same)), (0, 0));
    close(same);
    let (status, link) = open(
        "NtOpenSymbolicLinkObject",
        QUERY,
        base,
        "NativasEnlace",
        &[],
    );
    check!(status, 0);
    let (mut found, mut needed) = ([0_u16; 60], 0_u32);
    let mut text = Str {
        length: 0,
        room: 120,
        buffer: at(&mut found),
    };
    let size = at(&mut needed);
    check!(
        number!(NtQuerySymbolicLinkObject, link, at(&mut text), size),
        0
    );
    check!(text.is(r"\BaseNamedObjects\NativasCarpeta"), true);
    text.room = 10;
    let status = number!(NtQuerySymbolicLinkObject, link, at(&mut text), size);
    check!((status, needed), (0xC000_0023, 66));
    check!(
        number!(NtQuerySymbolicLinkObject, event, at(&mut text), 0),
        MISMATCH
    );
    for handle in [link, made.1, event, folder] {
        close(handle);
    }
    check!(
        open("NtOpenDirectoryObject", 1, base, "NativasCarpeta", &[]).0,
        MISSING
    );
    close(base);

    // The letter of the disk, which is a link to its device.
    let (status, link) = open("NtOpenSymbolicLinkObject", QUERY, 0, r"\??\C:", &[]);
    check!(status, 0);
    text.room = 120;
    check!(
        number!(NtQuerySymbolicLinkObject, link, at(&mut text), 0),
        0
    );
    check!(
        found.starts_with(&[92, 68, 101, 118, 105, 99, 101, 92]),
        true
    );
    close(link);

    // Keyed events with a name, and the one that every program has.
    let name = r"\BaseNamedObjects\NativasClave";
    check!(open("NtOpenKeyedEvent", 3, 0, name, &[]).0, MISSING);
    let (status, keyed) = open("NtCreateKeyedEvent", 3, 0, name, &[0]);
    check!(status, 0);
    let (status, same) = open("NtOpenKeyedEvent", 3, 0, name, &[]);
    check!((status, number!(NtCompareObjects, keyed, same)), (0, 0));
    let mut nothing = 0_i64;
    for event in [same, 0] {
        let status = number!(NtWaitForKeyedEvent, event, 8, 0, at(&mut nothing));
        check!(status, 0x102);
    }
    close(same);
    close(keyed);
}

pub fn namespaces() {
    /// Everyone, and the services of the network, which this program is not.
    const EVERYONE: [u8; 12] = [1, 1, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0];
    const NETWORK_SERVICE: [u8; 12] = [1, 1, 0, 0, 0, 0, 0, 5, 20, 0, 0, 0];
    let boundary = |sid: &[u8; 12]| {
        // SAFETY: the texts and the identifier are valid.
        unsafe {
            let mut descriptor = CreateBoundaryDescriptorW(w("NativasLímite").ptr(), 0);
            check!(AddSIDToBoundaryDescriptor(&mut descriptor, sid.as_ptr()), 1);
            descriptor
        }
    };
    let (own, foreign) = (boundary(&EVERYONE), boundary(&NETWORK_SERVICE));
    let (first, second) = (w("nativas"), w("otras"));
    // SAFETY: the texts end in zero and the handles are open.
    unsafe {
        check!(OpenPrivateNamespaceW(own, first.ptr()), 0);
        check!(GetLastError(), 3);
        check!(CreatePrivateNamespaceW(0, foreign, first.ptr()), 0);
        check!(GetLastError(), 5);
        let created = CreatePrivateNamespaceW(0, own, first.ptr());
        check!(created != 0, true);
        let opened = OpenPrivateNamespaceW(own, second.ptr());
        check!(opened != 0, true);
        let event = CreateEventW(0, 1, 0, w(r"nativas\Dentro").ptr());
        let same = OpenEventW(ALL, 0, w(r"otras\Dentro").ptr());
        check!(number!(NtCompareObjects, event, same), 0);
        // Nobody else sees it.
        check!(OpenEventW(ALL, 0, w("Dentro").ptr()), 0);
        close(same);
        check!(ClosePrivateNamespace(created, 1) != 0, true);
        check!(OpenEventW(ALL, 0, w(r"otras\Dentro").ptr()), 0);
        check!(ClosePrivateNamespace(opened, 0) != 0, true);
        check!(OpenPrivateNamespaceW(own, first.ptr()), 0);
        close(event);
        DeleteBoundaryDescriptor(own);
        DeleteBoundaryDescriptor(foreign);
    }
}

static CALLED: AtomicU64 = AtomicU64::new(0);

extern "system" fn on_call(a: u64, b: u64, c: u64) {
    CALLED.store(a + b + c, Relaxed);
}

pub fn reserves() {
    let (mut of_thread, mut of_port, mut port) = (0_u64, 0_u64, 0_u64);
    check!(
        number!(NtAllocateReserveObject, at(&mut of_thread), 0, 0),
        0
    );
    check!(number!(NtAllocateReserveObject, at(&mut of_port), 0, 1), 0);
    check!(number!(NtCreateIoCompletion, at(&mut port), ALL, 0, 0), 0);
    check!(number!(NtSetIoCompletionEx, port, of_port, 1, 2, 3, 4), 0);
    let wrong = number!(NtSetIoCompletionEx, port, of_thread, 1, 2, 3, 4);
    check!(wrong, MISMATCH);
    let (mut key, mut context, mut io, mut nothing) = (0_u64, 0_u64, [0_u64; 2], 0_i64);
    let places = (at(&mut key), at(&mut context), at(&mut io));
    let status = number!(
        NtRemoveIoCompletion,
        port,
        places.0,
        places.1,
        places.2,
        at(&mut nothing)
    );
    check!((status, key, context, io[1]), (0, 1, 2, 4));
    let start = on_call as *const () as u64;
    let queued = number!(NtQueueApcThreadEx, -2_i64, of_thread, start, 1, 2, 4);
    check!(queued, 0);
    call!(NtTestAlert);
    check!(CALLED.load(Relaxed), 7);
    check!(number!(NtWorkerFactoryWorkerReady, 0x7770), 0xC000_0008);
    check!(number!(NtWorkerFactoryWorkerReady, port), MISMATCH);
    for handle in [of_thread, of_port, port] {
        close(handle);
    }
}

fn privilege(number: u32, on: bool) {
    let mut was = 0_u8;
    check!(number!(RtlAdjustPrivilege, number, on, 0, at(&mut was)), 0);
}

/// They change how the whole system works.
pub fn of_administrators() {
    const SYSTEM_TIME: u32 = 12;
    const PERMANENT: u32 = 16;
    const DEBUG: u32 = 20;
    let is_windrost = traces::kernel::is_windrost();
    // Whoever starts this may have it on, as PowerShell does.
    privilege(DEBUG, false);
    // Which messages are shown.
    let shown = |level: u32| number!(DbgQueryDebugFilterState, 77, level);
    check!((shown(0), shown(3)), (1, 0));
    check!(number!(NtSetDebugFilterState, 77, 3, 1), 0xC000_0022);
    check!(number!(NtSystemDebugControl, 0, 0, 0, 0, 0, 0), 0xC000_0354);
    privilege(DEBUG, true);
    check!(number!(NtSetDebugFilterState, 77, 3, 1), 0);
    check!((shown(3), shown(4)), (1, 0));
    check!(number!(DbgSetDebugFilterState, 77, 3, 0), 0);
    check!(shown(3), 0);
    check!(number!(NtSystemDebugControl, 0, 0, 0, 0, 0, 0), 0xC000_0354);
    privilege(DEBUG, false);
    check!(number!(DbgPrintEx, 77, 0, c"%d".as_ptr(), 5), 0);
    // SAFETY: the text ends in zero.
    unsafe { OutputDebugStringW(w("Nadie lo lee").ptr()) };

    // An object that stays after closing it. Only SYSTEM can have that privilege.
    let name = r"\BaseNamedObjects\NativasPermanente";
    let (status, event) = open("NtCreateEvent", ALL, 0, name, &[0, 0]);
    check!(status, 0);
    check!(number!(NtMakePermanentObject, event), NOT_HELD);
    let mut was = 0_u8;
    if number!(RtlAdjustPrivilege, PERMANENT, 1, 0, at(&mut was)) == 0 {
        check!(number!(NtMakePermanentObject, event), 0);
        close(event);
        let (status, event) = open("NtOpenEvent", ALL, 0, name, &[]);
        check!((status, number!(NtMakeTemporaryObject, event)), (0, 0));
        close(event);
    } else {
        check!(number!(NtMakeTemporaryObject, event), 0);
        close(event);
    }
    check!(open("NtOpenEvent", ALL, 0, name, &[]).0, MISSING);

    // The clock, twice as fast for a moment.
    let (mut now, mut tick, mut off) = (0_u32, 0_u32, 0_i32);
    let mut pause = -1_000_000_i64;
    let mut elapsed = || {
        let (mut before, mut after) = (0_i64, 0_i64);
        number!(NtQuerySystemTime, at(&mut before));
        number!(NtDelayExecution, 0, at(&mut pause));
        number!(NtQuerySystemTime, at(&mut after));
        after - before
    };
    // SAFETY: the places are valid.
    unsafe {
        check!(GetSystemTimeAdjustment(&mut now, &mut tick, &mut off), 1);
        check!(tick, 156_250);
        // Windows may be putting it right by itself.
        check!((now, off) == (156_250, 1) || !is_windrost, true);
        check!(SetSystemTimeAdjustment(tick * 4, 0), 0);
        check!(GetLastError(), 1314);
        privilege(SYSTEM_TIME, true);
        check!(SetSystemTimeAdjustment(tick * 4, 0), 1);
        check!(elapsed() >= 4_000_000, true);
        check!(GetSystemTimeAdjustment(&mut now, &mut tick, &mut off), 1);
        check!((now, off), (625_000, 0));
        check!(SetSystemTimeAdjustment(0, 1), 1);
        check!(elapsed() < 4_000_000, true);
        check!(GetSystemTimeAdjustment(&mut now, &mut tick, &mut off), 1);
        check!((now, off), (156_250, 1));
    }
    // The numbers of the languages are only noted, whatever they are, and no privilege is needed.
    privilege(SYSTEM_TIME, false);
    let (mut locale, mut language) = (0_u32, 0_u16);
    let mut noted = |of_user: u32| {
        check!(number!(NtQueryDefaultLocale, of_user, at(&mut locale)), 0);
        locale
    };
    // SAFETY: they take nothing.
    let used = || unsafe { (GetUserDefaultLCID(), GetSystemDefaultLCID()) };
    let before = used();
    for of_user in [1, 0] {
        let first = noted(of_user);
        let other = noted(1 - of_user);
        for number in [0x407, 0x1234, 0x7777_7777, u32::MAX] {
            check!(number!(NtSetDefaultLocale, of_user, number), 0);
            check!((noted(of_user), noted(1 - of_user)), (number, other));
            // The formats of this program do not change.
            check!(used(), before);
        }
        // Again that of the registry, where only half of that of the system fits.
        check!(number!(NtSetDefaultLocale, of_user, 0), 0);
        let kept = if of_user == 1 { u32::MAX } else { 0xFFFF };
        check!(noted(of_user), kept);
        check!(number!(NtSetDefaultLocale, of_user, first), 0);
        check!(noted(of_user), first);
    }
    check!(number!(NtQueryDefaultUILanguage, at(&mut language)), 0);
    check!(number!(NtSetDefaultUILanguage, language), 0);
    check!(number!(NtSetDefaultUILanguage, 0), 0x8000_001A);
    check!(number!(NtSetDefaultUILanguage, 0x7777), 0);
    check!(number!(NtSetDefaultUILanguage, language), 0);
    check!(number!(NtSetSystemInformation, 9999, 0, 0), 0xC000_0003);

    // The security log is only for whoever has that privilege.
    let mut units = [0; 20];
    let mut name = wide(&mut units, "Nativas");
    let service = at(&mut name);
    let status = number!(NtCloseObjectAuditAlarm, service, 5, 1);
    check!(status, NOT_HELD);
    check!(number!(NtDeleteObjectAuditAlarm, service, 5, 1), NOT_HELD);
}
