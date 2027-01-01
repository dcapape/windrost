//! Transactions: those of the kernel, those that take part in them and those of the registry.

use super::*;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateIoCompletionPort(file: u64, port: u64, key: u64, threads: u32) -> u64;
    fn GetQueuedCompletionStatus(
        port: u64,
        bytes: *mut u32,
        key: *mut u64,
        operation: *mut u64,
        ms: u32,
    ) -> i32;
}

const ALL: u32 = 0x1F_003F;
const PENDING: u32 = 0x103;
const TIMEOUT: u32 = 0x102;
const NOT_ACTIVE: u32 = 0xC019_0003;
const CONFLICT: u32 = 0xC019_0001;
const ALREADY_ABORTED: u32 = 0xC019_0015;
const ALREADY_COMMITTED: u32 = 0xC019_0016;
const NOT_REQUESTED: u32 = 0xC019_0014;
const NOT_SUPERIOR: u32 = 0xC019_0033;

const PRE_PREPARE: u32 = 1;
const PREPARE: u32 = 2;
const COMMIT: u32 = 4;
const ROLLBACK: u32 = 8;
const SINGLE: u32 = 0x200;

const OPEN: u32 = 1;
const COMMITTED: u32 = 2;
const ABORTED: u32 = 3;

const NOT_IMPLEMENTED: u32 = 0xC000_0002;

fn close(handle: u64) {
    check!(number!(NtClose, handle), 0);
}

fn new() -> u64 {
    let mut handle = 0_u64;
    let to = at(&mut handle);
    check!(
        number!(NtCreateTransaction, to, ALL, 0, 0, 0, 0, 0, 0, 0, 0),
        0
    );
    handle
}

/// The identifier, and how it has ended.
fn basic(handle: u64) -> ([u32; 4], u32) {
    let (mut data, mut size) = ([0_u32; 6], 0_u32);
    let (to, written) = (at(&mut data), at(&mut size));
    check!(
        number!(NtQueryInformationTransaction, handle, 0, to, 24, written),
        0
    );
    check!(size, 24);
    ([data[0], data[1], data[2], data[3]], data[5])
}

fn is_over(handle: u64, ms: u32) -> bool {
    // SAFETY: it only takes a handle.
    unsafe { WaitForSingleObject(handle, ms) == 0 }
}

pub fn transactions() {
    let one = new();
    let (id, outcome) = basic(one);
    check!(outcome, 1);
    check!(is_over(one, 0), false);
    let (mut id, mut same) = (id, 0_u64);
    let place = at(&mut id);
    check!(
        number!(NtOpenTransaction, at(&mut same), ALL, 0, place, 0),
        0
    );
    check!(basic(same).0, id);
    let mut other_id = [1_u32; 4];
    let place = at(&mut other_id);
    check!(
        number!(NtOpenTransaction, at(&mut same), ALL, 0, place, 0),
        0xC019_004E
    );
    // What it is called, and how long it can take.
    let mut properties = [0_u16; 40];
    for (place, letter) in properties[12..].iter_mut().zip("prueba".encode_utf16()) {
        *place = letter;
    }
    (properties[4], properties[5]) = (0x4240, 0xF);
    properties[10] = 12;
    let from = at(&mut properties);
    check!(number!(NtSetInformationTransaction, one, 1, from, 36), 0);
    let (mut read, mut size) = ([0_u16; 40], 0_u32);
    let (to, written) = (at(&mut read), at(&mut size));
    check!(
        number!(NtQueryInformationTransaction, one, 1, to, 80, written),
        0
    );
    properties[8] = 1;
    check!((size, read), (36, properties));
    // Among all of them.
    let (mut cursor, mut found) = ([0_u32; 9], false);
    while number!(NtEnumerateTransactionObject, 0, 0, at(&mut cursor), 36, 0) == 0 {
        found |= cursor[5..] == id;
    }
    check!(found, true);
    check!(number!(NtCommitTransaction, one, 1), 0);
    check!(basic(one).1, COMMITTED);
    check!(is_over(one, 0), true);
    check!(number!(NtCommitTransaction, one, 1), ALREADY_COMMITTED);
    check!(number!(NtRollbackTransaction, one, 1), ALREADY_COMMITTED);
    close(same);
    close(one);
    let one = new();
    check!(number!(NtRollbackTransaction, one, 1), 0);
    check!(basic(one).1, ABORTED);
    check!(number!(NtCommitTransaction, one, 1), ALREADY_ABORTED);
    close(one);
    // One that takes too long.
    let (mut one, mut time) = (0_u64, -500_000_i64);
    let (to, time) = (at(&mut one), at(&mut time));
    check!(
        number!(NtCreateTransaction, to, ALL, 0, 0, 0, 0, 0, 0, time, 0),
        0
    );
    check!(is_over(one, 5000), true);
    check!(basic(one).1, ABORTED);
    close(one);
    // By its name.
    let mut units = [0; 60];
    let mut name = wide(&mut units, r"\BaseNamedObjects\nativas.trato");
    let mut attributes = attributes(&mut name);
    let (mut one, mut two) = (0_u64, 0_u64);
    let place = at(&mut attributes);
    check!(
        number!(
            NtCreateTransaction,
            at(&mut one),
            ALL,
            place,
            0,
            0,
            0,
            0,
            0,
            0,
            0
        ),
        0
    );
    check!(
        number!(NtOpenTransaction, at(&mut two), ALL, place, 0, 0),
        0
    );
    check!(basic(one).0, basic(two).0);
    close(two);
    close(one);
    check!(
        number!(NtOpenTransaction, at(&mut two), ALL, place, 0, 0),
        NOT_FOUND
    );
    current();
}

/// That of the thread: files can only be read.
fn current() {
    let one = new();
    check!(call!(RtlGetCurrentTransaction), 0);
    check!(yes!(RtlSetCurrentTransaction, one), true);
    check!(call!(RtlGetCurrentTransaction), one);
    let open = |name: &str, access: u32, disposition: u32| {
        // SAFETY: the name ends in a null.
        unsafe { CreateFileW(w(name).ptr(), access, 7, 0, disposition, 0x80, 0) }
    };
    check!(open(r"C:\nativas.trato", 0x4000_0000, 2), u64::MAX);
    let read = open(r"C:\Windows\System32\ntdll.dll", 0x8000_0000, 3);
    check!(read != u64::MAX, true);
    close(read);
    check!(yes!(RtlSetCurrentTransaction, 0), true);
    check!(open(r"C:\nativas.trato", 0x4000_0000, 3), u64::MAX);
    close(one);
}

/// What a participant is asked next, with its key.
fn next(manager: u64) -> (u64, u32) {
    let (mut notice, mut size, mut time) = ([0_u64; 4], 0_u32, -10_000_000_i64);
    let (to, written, time) = (at(&mut notice), at(&mut size), at(&mut time));
    let status = number!(
        NtGetNotificationResourceManager,
        manager,
        to,
        32,
        time,
        written,
        0,
        0
    );
    check!((status, size), (0, 32));
    (notice[0], notice[1] as u32)
}

fn has_none(manager: u64) {
    let (mut notice, mut now) = ([0_u64; 4], 0_i64);
    let (to, now) = (at(&mut notice), at(&mut now));
    check!(
        number!(
            NtGetNotificationResourceManager,
            manager,
            to,
            32,
            now,
            0,
            0,
            0
        ),
        TIMEOUT
    );
}

fn enlist(manager: u64, transaction: u64, options: u32, mask: u32, key: u64) -> u64 {
    let mut handle = 0_u64;
    let to = at(&mut handle);
    check!(
        number!(
            NtCreateEnlistment,
            to,
            0xF_001F,
            manager,
            transaction,
            0,
            options,
            mask,
            key
        ),
        0
    );
    handle
}

pub fn participants() {
    let (mut root, mut manager) = (0_u64, 0_u64);
    let to = at(&mut root);
    check!(
        number!(NtCreateTransactionManager, to, 0xF_003F, 0, 0, 1, 0),
        0
    );
    let to = at(&mut manager);
    let create = |options: u32| {
        number!(
            NtCreateResourceManager,
            to,
            0x1F_007F,
            root,
            0,
            0,
            options,
            0
        )
    };
    // Without a file for it, nothing can be kept.
    check!(create(0), 0xC019_003B);
    check!(create(1), 0);
    check!(number!(NtRecoverTransactionManager, root), 0);
    check!(number!(NtRecoverResourceManager, manager), 0);
    check!(
        number!(NtRecoverResourceManager, root + 0x1000),
        0xC000_0008
    );
    let usual = PRE_PREPARE | PREPARE | COMMIT | ROLLBACK;
    let outcome = |transaction: u64| basic(transaction).1;

    // Two that say yes to everything.
    let one = new();
    let (a, b) = (
        enlist(manager, one, 0, usual, 10),
        enlist(manager, one, 0, usual, 20),
    );
    let (mut pairs, mut size) = ([0_u32; 17], 0_u32);
    let (to, written) = (at(&mut pairs), at(&mut size));
    check!(
        number!(NtQueryInformationTransaction, one, 2, to, 68, written),
        0
    );
    let (mut own, mut written) = ([0_u32; 12], 0_u32);
    let (to, written_at) = (at(&mut own), at(&mut written));
    check!(
        number!(NtQueryInformationEnlistment, a, 0, to, 48, written_at),
        0
    );
    check!((size, pairs[0]), (68, 2));
    check!((&pairs[1..5], &pairs[5..9]), (&own[..4], &own[8..]));
    check!(&own[4..8], &basic(one).0[..]);
    check!(number!(NtPrepareComplete, a, 0), NOT_REQUESTED);
    has_none(manager);
    check!(number!(NtCommitTransaction, one, 0), PENDING);
    for (what, answer) in [
        (PRE_PREPARE, "NtPrePrepareComplete"),
        (PREPARE, "NtPrepareComplete"),
        (COMMIT, "NtCommitComplete"),
    ] {
        check!((next(manager), next(manager)), ((10, what), (20, what)));
        has_none(manager);
        check!(outcome(one), 1);
        check!(
            (call(answer, &[a, 0]) as u32, call(answer, &[b, 0]) as u32),
            (0, 0)
        );
    }
    check!(is_over(one, 1000), true);
    check!(outcome(one), COMMITTED);
    [a, b, one].map(close);

    // One says no when it is asked to prepare.
    let one = new();
    let (a, b) = (
        enlist(manager, one, 0, PREPARE | ROLLBACK, 10),
        enlist(manager, one, 0, COMMIT | ROLLBACK, 20),
    );
    check!(number!(NtCommitTransaction, one, 0), PENDING);
    check!(next(manager), (10, PREPARE));
    check!(number!(NtRollbackEnlistment, a, 0), 0);
    check!(
        (next(manager), next(manager)),
        ((10, ROLLBACK), (20, ROLLBACK))
    );
    check!(number!(NtRollbackComplete, a, 0), 0);
    check!(is_over(one, 0), false);
    check!(number!(NtRollbackComplete, b, 0), 0);
    check!(is_over(one, 1000), true);
    check!(outcome(one), ABORTED);
    [a, b, one].map(close);

    // A single one can decide on its own, or not want to. Then, it does not matter to it.
    let one = new();
    let a = enlist(manager, one, 0, usual | SINGLE, 10);
    check!(number!(NtCommitTransaction, one, 0), PENDING);
    check!(next(manager), (10, SINGLE));
    check!(number!(NtSinglePhaseReject, a, 0), 0);
    check!(next(manager), (10, PRE_PREPARE));
    check!(number!(NtReadOnlyEnlistment, a, 0), 0);
    check!(is_over(one, 1000), true);
    check!(outcome(one), COMMITTED);
    [a, one].map(close);

    // Closing it is rolling it back.
    let one = new();
    let a = enlist(manager, one, 0, usual, 10);
    let mut note = *b"lo que quiero recordar";
    let from = at(&mut note);
    check!(number!(NtSetInformationEnlistment, a, 1, from, 22), 0);
    let mut read = [0_u8; 22];
    let to = at(&mut read);
    check!(number!(NtQueryInformationEnlistment, a, 1, to, 22, 0), 0);
    check!(read, note);
    close(one);
    check!(next(manager), (10, ROLLBACK));
    check!(number!(NtRecoverEnlistment, a, 11), 0);
    check!(next(manager), (11, ROLLBACK));
    check!(number!(NtRollbackComplete, a, 0), 0);
    close(a);

    // One that leads the others.
    let one = new();
    let leader = enlist(manager, one, 1, 0x400_0070, 1);
    let a = enlist(manager, one, 0, usual, 10);
    check!(number!(NtPrePrepareEnlistment, a, 0), NOT_SUPERIOR);
    check!(number!(NtCommitTransaction, one, 0), PENDING);
    check!(next(manager), (1, 0x400_0000));
    check!(number!(NtPrePrepareEnlistment, leader, 0), 0);
    check!(next(manager), (10, PRE_PREPARE));
    check!(number!(NtPrePrepareComplete, a, 0), 0);
    check!(next(manager), (1, 0x10));
    check!(number!(NtPrepareEnlistment, leader, 0), 0);
    check!(next(manager), (10, PREPARE));
    check!(number!(NtPrepareComplete, a, 0), 0);
    check!(next(manager), (1, 0x20));
    check!(number!(NtCommitEnlistment, leader, 0), 0);
    check!(next(manager), (10, COMMIT));
    check!(number!(NtCommitComplete, a, 0), 0);
    check!(next(manager), (1, 0x40));
    check!(outcome(one), COMMITTED);
    [a, leader, one].map(close);

    // With a port.
    // SAFETY: there is no file, and it is given room for everything.
    let port = unsafe { CreateIoCompletionPort(u64::MAX, 0, 0, 0) };
    let mut data = [port, 77];
    let from = at(&mut data);
    check!(
        number!(NtSetInformationResourceManager, manager, 1, from, 16),
        0
    );
    let one = new();
    let a = enlist(manager, one, 0, ROLLBACK, 30);
    check!(number!(NtRollbackTransaction, one, 0), PENDING);
    let (mut bytes, mut key, mut operation) = (0, 0, 0);
    // SAFETY: the same.
    unsafe {
        check!(
            GetQueuedCompletionStatus(port, &mut bytes, &mut key, &mut operation, 1000),
            1
        );
    }
    check!((bytes, key, operation), (ROLLBACK, 77, 30));
    check!(next(manager), (30, ROLLBACK));
    // Closing it is as good as answering.
    close(a);
    check!(outcome(one), ABORTED);
    [one, port, manager, root].map(close);
}

// --- In the registry ---

/// The key of the user for this, or one inside.
struct Place {
    units: [u16; 120],
    length: usize,
}

impl Place {
    fn new() -> Self {
        let (mut units, mut user) = ([0; 120], [0_u64; 2]);
        check!(number!(RtlFormatCurrentUserKeyPath, at(&mut user)), 0);
        // SAFETY: it is the text that has just been given.
        let start = unsafe { *(&raw const user).cast::<Str>() };
        let start_length = start.units().len();
        units[..start_length].copy_from_slice(start.units());
        call!(RtlFreeUnicodeString, at(&mut user));
        let mut place = Self {
            units,
            length: start_length,
        };
        place.length += place.put(r"\Software\windrost tratos");
        place
    }

    fn put(&mut self, rest: &str) -> usize {
        wide(&mut self.units[self.length..], rest).length as usize / 2
    }

    /// Opens it, or creates it with `is_new`; in a transaction if there is one.
    fn open(&mut self, inside: &str, deal: u64, is_new: bool) -> Result<u64, u32> {
        let rest = self.put(inside);
        let mut name = Str {
            length: (self.length + rest) as u16 * 2,
            room: 240,
            buffer: at(&mut self.units),
        };
        let mut attributes = attributes(&mut name);
        let (mut key, place, all) = (0_u64, at(&mut attributes), 0xF_003F);
        let to = at(&mut key);
        let status = match (deal, is_new) {
            (0, false) => number!(NtOpenKey, to, all, place),
            (0, true) => number!(NtCreateKey, to, all, place, 0, 0, 0, 0),
            (deal, false) => number!(NtOpenKeyTransacted, to, all, place, deal),
            (deal, true) => number!(NtCreateKeyTransacted, to, all, place, 0, 0, 0, deal, 0),
        };
        match status {
            0 => Ok(key),
            other => Err(other),
        }
    }
}

fn set(key: u64, name: &str, mut value: u32) -> u32 {
    let mut units = [0; 20];
    let mut name = wide(&mut units, name);
    let data = at(&mut value);
    number!(NtSetValueKey, key, at(&mut name), 0, 4, data, 4)
}

fn get(key: u64, name: &str) -> Result<u32, u32> {
    let mut units = [0; 20];
    let mut name = wide(&mut units, name);
    let (mut data, mut size) = ([0_u32; 4], 0_u32);
    let (to, written) = (at(&mut data), at(&mut size));
    match number!(NtQueryValueKey, key, at(&mut name), 2, to, 16, written) {
        0 => Ok(data[3]),
        other => Err(other),
    }
}

fn new_of_registry() -> u64 {
    let mut handle = 0_u64;
    let to = at(&mut handle);
    check!(number!(NtCreateRegistryTransaction, to, ALL, 0, 0), 0);
    handle
}

fn delete(key: u64) {
    check!(number!(NtDeleteKey, key), 0);
    close(key);
}

pub fn registry() {
    let mut place = Place::new();
    let base = place.open("", 0, true).unwrap_or(0);
    check!(set(base, "antes", 1), 0);

    // Nobody sees anything until it is committed.
    let deal = new_of_registry();
    check!(place.open(r"\nueva\dentro", deal, true), Err(NOT_FOUND));
    close(place.open(r"\nueva", deal, true).unwrap_or(0));
    let inside = place.open(r"\nueva\dentro", deal, true).unwrap_or(0);
    check!(set(inside, "valor", 5), 0);
    check!(get(inside, "valor"), Ok(5));
    let own = place.open("", deal, false).unwrap_or(0);
    check!(set(own, "antes", 2), 0);
    check!(set(own, "otro", 3), 0);
    check!((get(own, "antes"), get(own, "otro")), (Ok(2), Ok(3)));
    check!(
        (get(base, "antes"), get(base, "otro")),
        (Ok(1), Err(NOT_FOUND))
    );
    check!(place.open(r"\nueva", 0, false), Err(NOT_FOUND));
    let again = place.open(r"\nueva\dentro", deal, false).unwrap_or(0);
    check!(get(again, "valor"), Ok(5));
    check!(number!(NtCommitRegistryTransaction, deal, 0), 0);
    check!((get(base, "antes"), get(base, "otro")), (Ok(2), Ok(3)));
    let real = place.open(r"\nueva\dentro", 0, false).unwrap_or(0);
    check!(get(real, "valor"), Ok(5));
    // Those keys no longer do anything.
    check!(get(inside, "valor"), Err(NOT_ACTIVE));
    check!(set(own, "antes", 9), NOT_ACTIVE);
    check!(place.open("", deal, false), Err(NOT_ACTIVE));
    [inside, own, again, deal].map(close);

    // Nor if it is rolled back, or if it is closed without saying anything.
    for is_closed in [false, true] {
        let deal = new();
        let own = place.open("", deal, false).unwrap_or(0);
        let gone = place.open(r"\nueva\dentro", deal, false).unwrap_or(0);
        check!(set(own, "antes", 7), 0);
        check!(number!(NtDeleteKey, gone), 0);
        check!(place.open(r"\nueva\dentro", deal, false), Err(NOT_FOUND));
        check!(get(real, "valor"), Ok(5));
        if !is_closed {
            check!(number!(NtRollbackTransaction, deal, 1), 0);
        }
        close(deal);
        check!(get(own, "antes"), Err(NOT_ACTIVE));
        check!((get(base, "antes"), get(real, "valor")), (Ok(2), Ok(5)));
        [own, gone].map(close);
    }

    // What is created and deleted. Changing a name is not for transactions.
    let deal = new();
    close(place.open(r"\pasajera", deal, true).unwrap_or(0));
    let gone = place.open(r"\pasajera\otra", deal, true).unwrap_or(0);
    check!(set(gone, "valor", 1), 0);
    delete(gone);
    let gone = place.open(r"\pasajera", deal, false).unwrap_or(0);
    delete(gone);
    let own = place.open(r"\nueva\dentro", deal, false).unwrap_or(0);
    let mut units = [0; 20];
    let mut name = wide(&mut units, "fuera");
    check!(set(own, "valor", 6), 0);
    check!(number!(NtRenameKey, own, at(&mut name)), NOT_IMPLEMENTED);
    check!(set(own, "más", 8), 0);
    check!(number!(NtCommitTransaction, deal, 1), 0);
    check!(place.open(r"\pasajera", 0, false), Err(NOT_FOUND));
    check!((get(real, "valor"), get(real, "más")), (Ok(6), Ok(8)));
    [own, deal].map(close);

    // Someone from outside changes the same thing.
    let deal = new();
    let own = place.open("", deal, false).unwrap_or(0);
    check!(set(own, "antes", 7), 0);
    check!(basic(deal).1, OPEN);
    check!(set(base, "otro", 33), 0);
    check!(basic(deal).1, ABORTED);
    check!(number!(NtCommitTransaction, deal, 1), ALREADY_ABORTED);
    check!(basic(deal).1, ABORTED);
    check!((get(base, "antes"), get(base, "otro")), (Ok(2), Ok(33)));
    [own, deal].map(close);

    // Nobody else can create one that is already created, with or without another transaction. Another
    // one beside it can be.
    let (deal, other) = (new(), new());
    let own = place.open(r"\repetida", deal, true).unwrap_or(0);
    check!(set(own, "valor", 1), 0);
    for outside in [0, other] {
        check!(place.open(r"\repetida", outside, true), Err(NOT_FOUND));
        check!(
            place.open(r"\REPETIDA\dentro", outside, true),
            Err(NOT_FOUND)
        );
    }
    let beside = place.open(r"\otra", 0, true).unwrap_or(0);
    check!((basic(deal).1, basic(other).1), (OPEN, OPEN));
    check!(number!(NtCommitTransaction, deal, 1), 0);
    [own, deal, other].map(close);
    let own = place.open(r"\repetida", 0, false).unwrap_or(0);
    check!(get(own, "valor"), Ok(1));
    [own, beside].map(delete);

    // Of two, only the first one can change something.
    let (deal, other) = (new(), new());
    let own = place.open("", deal, false).unwrap_or(0);
    let second = place.open("", other, false).unwrap_or(0);
    check!(
        (set(own, "antes", 77), set(second, "otro", 1)),
        (0, CONFLICT)
    );
    check!(number!(NtRollbackTransaction, deal, 1), 0);
    check!(set(second, "otro", 33), 0);
    check!(number!(NtCommitTransaction, other, 1), 0);
    [own, second, deal, other].map(close);

    // If the one that created it does not go on, its name is free.
    let deal = new();
    let own = place.open(r"\repetida", deal, true).unwrap_or(0);
    [own, deal].map(close);
    delete(place.open(r"\repetida", 0, true).unwrap_or(0));

    // With someone else who has to agree, and without waiting.
    let (mut root, mut manager) = (0_u64, 0_u64);
    let to = at(&mut root);
    check!(
        number!(NtCreateTransactionManager, to, 0xF_003F, 0, 0, 1, 0),
        0
    );
    let to = at(&mut manager);
    let mut id = [7_u32; 4];
    let id = at(&mut id);
    check!(
        number!(NtCreateResourceManager, to, 0x1F_007F, root, id, 0, 1, 0),
        0
    );
    let deal = new();
    let a = enlist(manager, deal, 0, PREPARE | COMMIT | ROLLBACK, 10);
    let own = place.open("", deal, false).unwrap_or(0);
    check!(set(own, "antes", 44), 0);
    check!(number!(NtCommitTransaction, deal, 0), PENDING);
    check!(next(manager), (10, PREPARE));
    check!(get(base, "antes"), Ok(2));
    // In Windows the registry may still be preparing its own part.
    let status = number!(NtPrepareComplete, a, 0);
    check!(status == 0 || status == PENDING, true);
    check!(next(manager), (10, COMMIT));
    check!(get(base, "antes"), Ok(44));
    check!(number!(NtCommitComplete, a, 0), 0);
    check!(is_over(deal, 1000), true);
    [a, own, deal, manager, root].map(close);

    delete(real);
    let upper = place.open(r"\nueva", 0, false).unwrap_or(0);
    delete(upper);
    delete(base);
}
