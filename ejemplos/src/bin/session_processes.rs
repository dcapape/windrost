//! Test of the processes that Windows starts with: `smss.exe`, `csrss.exe`, `wininit.exe` and
//! `lsass.exe`. It changes accounts, the policy and what is done when restarting, so it is only for
//! windrost: it must never be among the ones that are compared with Windows.

use std::collections::BTreeMap;
use std::ffi::c_void;
use std::process::{Command, ExitCode};
use std::ptr::{null, null_mut};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering::SeqCst};
use std::thread;
use std::time::{Duration, Instant};
use std::{env, fs, io};

const NAME: &str = "eva";
const PASSWORD: &str = "Correct-Horse-7";
const FOLDER: &str = r"C:\Temp\session";
const ACCESS_DENIED: u32 = 5;

/// `LSA_UNICODE_STRING`.
#[repr(C)]
struct Units {
    length: u16,
    room: u16,
    text: *const u16,
}

/// `SecBuffer`.
#[repr(C)]
struct Buffer {
    size: u32,
    kind: u32,
    data: *mut u8,
}

/// `SecBufferDesc`.
#[repr(C)]
struct Buffers {
    version: u32,
    count: u32,
    list: *mut Buffer,
}

/// `PROCESSENTRY32W`.
#[repr(C)]
struct Entry {
    size: u32,
    usage: u32,
    id: u32,
    heap: usize,
    module: u32,
    threads: u32,
    parent: u32,
    priority: i32,
    flags: u32,
    name: [u16; 260],
}

/// `SEC_WINNT_AUTH_IDENTITY_W`.
#[repr(C)]
struct Identity {
    user: *const u16,
    user_length: u32,
    domain: *const u16,
    domain_length: u32,
    password: *const u16,
    password_length: u32,
    flags: u32,
}

/// `SecHandle`, of a credential or of a conversation.
type Secured = [u64; 2];

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CloseHandle(handle: usize) -> i32;
    fn CreateToolhelp32Snapshot(what: u32, process: u32) -> usize;
    fn DefineDosDeviceW(flags: u32, name: *const u16, target: *const u16) -> i32;
    fn GetCurrentProcess() -> usize;
    fn GetExitCodeProcess(process: usize, code: *mut u32) -> i32;
    fn GetProcessShutdownParameters(level: *mut u32, flags: *mut u32) -> i32;
    fn IsProcessCritical(process: usize, is_critical: *mut i32) -> i32;
    fn MoveFileExW(from: *const u16, to: *const u16, flags: u32) -> i32;
    fn OpenProcess(access: u32, inherit: i32, id: u32) -> usize;
    fn Process32FirstW(snapshot: usize, entry: *mut Entry) -> i32;
    fn Process32NextW(snapshot: usize, entry: *mut Entry) -> i32;
    fn ProcessIdToSessionId(process: u32, session: *mut u32) -> i32;
    fn QueryDosDeviceW(name: *const u16, target: *mut u16, size: u32) -> u32;
    fn SetProcessShutdownParameters(level: u32, flags: u32) -> i32;
    fn TerminateProcess(process: usize, code: u32) -> i32;
    fn WaitForSingleObject(handle: usize, ms: u32) -> u32;
}

#[link(name = "advapi32", kind = "raw-dylib")]
unsafe extern "system" {
    fn AbortSystemShutdownW(computer: *const u16) -> i32;
    fn AdjustTokenPrivileges(
        token: usize,
        none: i32,
        new: *const [u32; 4],
        size: u32,
        old: usize,
        needed: usize,
    ) -> i32;
    fn CreateProcessWithLogonW(
        name: *const u16,
        domain: *const u16,
        password: *const u16,
        logon: u32,
        program: *const u16,
        line: *mut u16,
        flags: u32,
        environment: usize,
        folder: *const u16,
        startup: *const [usize; 13],
        created: *mut [usize; 3],
    ) -> i32;
    fn GetTokenInformation(
        token: usize,
        class: u32,
        target: *mut c_void,
        size: u32,
        needed: *mut u32,
    ) -> i32;
    fn GetUserNameW(name: *mut u16, size: *mut u32) -> i32;
    fn InitiateSystemShutdownExW(
        computer: *const u16,
        message: *const u16,
        seconds: u32,
        forces: i32,
        restarts: i32,
        reason: u32,
    ) -> i32;
    fn LogonUserW(
        name: *const u16,
        domain: *const u16,
        password: *const u16,
        kind: u32,
        provider: u32,
        token: *mut usize,
    ) -> i32;
    fn LookupAccountNameW(
        system: *const u16,
        name: *const u16,
        sid: *mut u8,
        size: *mut u32,
        domain: *mut u16,
        domain_size: *mut u32,
        kind: *mut u32,
    ) -> i32;
    fn LookupPrivilegeValueW(system: *const u16, name: *const u16, value: *mut u64) -> i32;
    fn LsaAddAccountRights(policy: usize, sid: *const u8, names: *const Units, count: u32) -> u32;
    fn LsaClose(policy: usize) -> u32;
    fn LsaEnumerateAccountRights(
        policy: usize,
        sid: *const u8,
        names: *mut *mut Units,
        count: *mut u32,
    ) -> u32;
    fn LsaFreeMemory(block: *const c_void) -> u32;
    fn LsaLookupNames2(
        policy: usize,
        flags: u32,
        count: u32,
        names: *const Units,
        domains: *mut *mut u32,
        sids: *mut *mut [u64; 4],
    ) -> u32;
    fn LsaOpenPolicy(
        system: *const Units,
        attributes: *const [u64; 6],
        access: u32,
        policy: *mut usize,
    ) -> u32;
    fn LsaQueryInformationPolicy(policy: usize, class: u32, target: *mut *mut Units) -> u32;
    fn LsaRemoveAccountRights(
        policy: usize,
        sid: *const u8,
        all: u8,
        names: *const Units,
        count: u32,
    ) -> u32;
    fn LsaRetrievePrivateData(policy: usize, name: *const Units, data: *mut *mut Units) -> u32;
    fn LsaStorePrivateData(policy: usize, name: *const Units, data: *const Units) -> u32;
    fn OpenProcessToken(process: usize, access: u32, token: *mut usize) -> i32;
}

#[link(name = "secur32", kind = "raw-dylib")]
unsafe extern "system" {
    fn AcceptSecurityContext(
        credential: *const Secured,
        old: *const Secured,
        input: *const Buffers,
        wanted: u32,
        representation: u32,
        new: *mut Secured,
        output: *mut Buffers,
        given: *mut u32,
        expires: *mut u64,
    ) -> u32;
    fn AcquireCredentialsHandleW(
        who: *const u16,
        package: *const u16,
        uses: u32,
        logon: usize,
        data: *const Identity,
        get_key: usize,
        argument: usize,
        credential: *mut Secured,
        expires: *mut u64,
    ) -> u32;
    fn DecryptMessage(
        context: *const Secured,
        message: *mut Buffers,
        number: u32,
        quality: *mut u32,
    ) -> u32;
    fn DeleteSecurityContext(context: *mut Secured) -> u32;
    fn EncryptMessage(
        context: *const Secured,
        quality: u32,
        message: *mut Buffers,
        number: u32,
    ) -> u32;
    fn FreeCredentialsHandle(credential: *mut Secured) -> u32;
    fn ImpersonateSecurityContext(context: *const Secured) -> u32;
    fn InitializeSecurityContextW(
        credential: *const Secured,
        old: *const Secured,
        target: *const u16,
        wanted: u32,
        reserved: u32,
        representation: u32,
        input: *const Buffers,
        reserved_too: u32,
        new: *mut Secured,
        output: *mut Buffers,
        given: *mut u32,
        expires: *mut u64,
    ) -> u32;
    fn LsaEnumerateLogonSessions(count: *mut u32, list: *mut *mut u64) -> u32;
    fn LsaFreeReturnBuffer(block: *const c_void) -> u32;
    fn LsaGetLogonSessionData(session: *const u64, data: *mut *mut u8) -> u32;
    fn MakeSignature(
        context: *const Secured,
        quality: u32,
        message: *mut Buffers,
        number: u32,
    ) -> u32;
    fn QuerySecurityContextToken(context: *const Secured, token: *mut usize) -> u32;
    fn RevertSecurityContext(context: *const Secured) -> u32;
    fn VerifySignature(
        context: *const Secured,
        message: *mut Buffers,
        number: u32,
        quality: *mut u32,
    ) -> u32;
}

static WRONG: AtomicU32 = AtomicU32::new(0);
static SAID: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn check<T: PartialEq + std::fmt::Debug>(what: &str, found: T, expected: T) {
    let line = if found == expected {
        format!("{what}: ok")
    } else {
        WRONG.fetch_add(1, SeqCst);
        format!("{what}: WRONG, {found:?} and not {expected:?}")
    };
    println!("{line}");
    SAID.lock().unwrap().push(line);
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn last_error() -> u32 {
    io::Error::last_os_error().raw_os_error().unwrap_or(0) as u32
}

/// Zero, or why it has failed.
fn done(result: i32) -> u32 {
    if result != 0 { 0 } else { last_error() }
}

fn net(arguments: &[&str]) -> bool {
    let output = Command::new("net").args(arguments).output();
    output.expect("net does not open").status.success()
}

// --- The processes ---

/// The identifier, the parent and the session of each one.
fn processes() -> BTreeMap<String, Vec<(u32, u32, u32)>> {
    const PROCESSES: u32 = 2;
    let mut all: BTreeMap<_, Vec<_>> = BTreeMap::new();
    // SAFETY: the entry says its size, and the handle is closed.
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(PROCESSES, 0);
        let mut entry: Entry = std::mem::zeroed();
        entry.size = size_of::<Entry>() as u32;
        let mut goes_on = Process32FirstW(snapshot, &mut entry);
        while goes_on != 0 {
            let end = entry.name.iter().position(|unit| *unit == 0).unwrap_or(0);
            let name = String::from_utf16_lossy(&entry.name[..end]).to_lowercase();
            let mut session = u32::MAX;
            ProcessIdToSessionId(entry.id, &mut session);
            let one = (entry.id, entry.parent, session);
            all.entry(name).or_default().push(one);
            goes_on = Process32NextW(snapshot, &mut entry);
        }
        CloseHandle(snapshot);
    }
    all
}

/// The same, once `wininit.exe` has had time to open its own: the kernel does not wait for them.
fn started() -> BTreeMap<String, Vec<(u32, u32, u32)>> {
    const LIMIT: Duration = Duration::from_secs(60);
    let start = Instant::now();
    loop {
        let all = processes();
        let is_whole = ["services.exe", "lsass.exe"]
            .iter()
            .all(|name| all.contains_key(*name));
        if is_whole || start.elapsed() > LIMIT {
            return all;
        }
        thread::sleep(Duration::from_millis(200));
    }
}

fn tree() {
    const QUERY: u32 = 0x1000;
    const TERMINATE: u32 = 1;
    let all = started();
    let of = |name: &str| all.get(name).cloned().unwrap_or_default();
    let sessions = |name: &str| {
        let mut all: Vec<u32> = of(name).iter().map(|one| one.2).collect();
        all.sort();
        all
    };
    check("smss", sessions("smss.exe"), vec![0]);
    check("csrss", sessions("csrss.exe"), vec![0, 1]);
    for name in ["wininit.exe", "services.exe", "lsass.exe"] {
        check(name, sessions(name), vec![0]);
    }
    let wininit = of("wininit.exe").first().map(|one| one.0);
    for name in ["services.exe", "lsass.exe"] {
        let parent = of(name).first().map(|one| one.1);
        check(&format!("who opened {name}"), parent, wininit);
    }
    for name in [
        "smss.exe",
        "csrss.exe",
        "wininit.exe",
        "services.exe",
        "lsass.exe",
    ] {
        for (id, ..) in of(name) {
            // SAFETY: the pointers are valid, and the handles are closed.
            unsafe {
                let mut is_critical = 0;
                let process = OpenProcess(QUERY, 0, id);
                let result = done(IsProcessCritical(process, &mut is_critical));
                let expected = (0, name != "services.exe" && name != "lsass.exe");
                let what = format!("{name} {id} is critical");
                // Those two come back on their own.
                check(&what, (result, is_critical != 0), expected);
                CloseHandle(process);
                let process = OpenProcess(TERMINATE, 0, id);
                let error = last_error();
                if process != 0 {
                    println!("{name} could be ended");
                    TerminateProcess(process, 1);
                }
                check(
                    &format!("{name} {id} cannot be ended"),
                    error,
                    ACCESS_DENIED,
                );
            }
        }
    }
}

// --- csrss.exe ---

fn query_device(name: &str) -> Option<String> {
    let (name, mut target) = (wide(name), [0_u16; 300]);
    // SAFETY: the size is that of the block.
    let size = unsafe { QueryDosDeviceW(name.as_ptr(), target.as_mut_ptr(), 300) };
    let end = target.iter().position(|unit| *unit == 0)?;
    (size != 0).then(|| String::from_utf16_lossy(&target[..end]))
}

/// Zero, or the error.
fn define(flags: u32, name: &str, target: Option<&str>) -> u32 {
    let (name, target) = (wide(name), target.map(wide));
    let target = target.as_ref().map_or(null(), |target| target.as_ptr());
    // SAFETY: the texts end in a null.
    done(unsafe { DefineDosDeviceW(flags, name.as_ptr(), target) })
}

fn subsystem() {
    const REMOVE: u32 = 2;
    let (mut level, mut flags) = (0, 0);
    // SAFETY: the pointers are valid.
    unsafe {
        GetProcessShutdownParameters(&mut level, &mut flags);
        check("usual shutdown order", (level, flags), (0x280, 0));
        check(
            "changing it",
            done(SetProcessShutdownParameters(0x3F0, 1)),
            0,
        );
        GetProcessShutdownParameters(&mut level, &mut flags);
        check("changed shutdown order", (level, flags), (0x3F0, 1));
        let wrong = done(SetProcessShutdownParameters(0x500, 0));
        check("one that is only of the system", wrong, 87);
    }
    fs::create_dir_all(FOLDER).unwrap();
    check("new letter", define(0, "Q:", Some(FOLDER)), 0);
    check(
        "where it leads",
        query_device("Q:"),
        Some(format!(r"\??\{FOLDER}")),
    );
    check(
        "writing in it",
        fs::write(r"Q:\in.txt", "inside").is_ok(),
        true,
    );
    let found = fs::read_to_string(format!(r"{FOLDER}\in.txt"));
    check("it is in the folder", found.ok().as_deref(), Some("inside"));
    let names = fs::read_dir(r"Q:\").map(|all| all.flatten().count());
    check("what there is in it", names.unwrap_or(0), 1);
    // The one before comes back when the last one goes away.
    let other = format!(r"{FOLDER}\other");
    fs::create_dir_all(&other).unwrap();
    check("on top of it", define(0, "Q:", Some(&other)), 0);
    check(
        "the last one is seen",
        fs::exists(r"Q:\in.txt").unwrap(),
        false,
    );
    check("removing the last one", define(REMOVE, "Q:", None), 0);
    check(
        "the first one is back",
        fs::exists(r"Q:\in.txt").unwrap(),
        true,
    );
    check("removing it", define(REMOVE, "Q:", None), 0);
    check(
        "there is no letter",
        fs::exists(r"Q:\").unwrap_or(false),
        false,
    );
    check("removing what is not there", define(REMOVE, "Q:", None), 2);
}

// --- wininit.exe ---

fn enable(name: &str) -> u32 {
    const ADJUST: u32 = 0x28;
    const ENABLED: u32 = 2;
    let (name, mut value, mut token) = (wide(name), 0_u64, 0);
    // SAFETY: the texts end in a null and the pointers are valid.
    unsafe {
        LookupPrivilegeValueW(null(), name.as_ptr(), &mut value);
        OpenProcessToken(GetCurrentProcess(), ADJUST, &mut token);
        let new = [1, value as u32, (value >> 32) as u32, ENABLED];
        AdjustTokenPrivileges(token, 0, &new, 0, 0, 0);
        let error = last_error();
        CloseHandle(token);
        error
    }
}

fn timed_shutdown() {
    const IN_PROGRESS: u32 = 1115;
    const NOT_IN_PROGRESS: u32 = 1116;
    check("privilege", enable("SeShutdownPrivilege"), 0);
    let message = wide("Only a test");
    let start = || {
        // SAFETY: the text ends in a null.
        done(unsafe { InitiateSystemShutdownExW(null(), message.as_ptr(), 300, 0, 1, 0) })
    };
    // SAFETY: a null is this computer.
    let abort = || done(unsafe { AbortSystemShutdownW(null()) });
    check("nothing to abort", abort(), NOT_IN_PROGRESS);
    check("restarting later", start(), 0);
    check("only one", start(), IN_PROGRESS);
    check("aborting it", abort(), 0);
    check("it is not there", abort(), NOT_IN_PROGRESS);
}

// --- lsass.exe: the policy ---

fn units(text: &[u16]) -> Units {
    let length = text.len() as u16 * 2 - 2;
    Units {
        length,
        room: length + 2,
        text: text.as_ptr(),
    }
}

impl Units {
    unsafe fn text(&self) -> String {
        if self.text.is_null() {
            return String::new();
        }
        // SAFETY: whoever gave it guarantees it.
        let all = unsafe { std::slice::from_raw_parts(self.text, self.length as usize / 2) };
        String::from_utf16_lossy(all)
    }
}

const EVERYTHING: u32 = 0xF_0FFF;
const LOOK_UP: u32 = 0x801;

fn open_policy(access: u32) -> Result<usize, u32> {
    let mut policy = 0;
    // SAFETY: the pointers are valid.
    match unsafe { LsaOpenPolicy(null(), &[48, 0, 0, 0, 0, 0], access, &mut policy) } {
        0 => Ok(policy),
        error => Err(error),
    }
}

fn identifier(name: &str) -> Vec<u8> {
    let name = wide(name);
    let (mut sid, mut domain) = (vec![0_u8; 68], [0_u16; 64]);
    let (mut size, mut domain_size, mut kind) = (68, 64, 0);
    // SAFETY: the sizes are those of the blocks.
    unsafe {
        LookupAccountNameW(
            null(),
            name.as_ptr(),
            sid.as_mut_ptr(),
            &mut size,
            domain.as_mut_ptr(),
            &mut domain_size,
            &mut kind,
        )
    };
    sid.truncate(8 + 4 * usize::from(sid[1]));
    sid
}

fn rights(policy: usize, sid: &[u8]) -> Result<Vec<String>, u32> {
    let (mut list, mut count) = (null_mut(), 0);
    // SAFETY: the pointers are valid, and there are as many as it says.
    unsafe {
        match LsaEnumerateAccountRights(policy, sid.as_ptr(), &mut list, &mut count) {
            0 => {
                let names = (0..count as usize).map(|at| (*list.add(at)).text());
                let names = names.collect();
                LsaFreeMemory(list.cast());
                Ok(names)
            }
            error => Err(error),
        }
    }
}

/// The error of signing in, or its credentials.
fn sign_in(name: &str, password: &str, kind: u32) -> Result<usize, u32> {
    let (name, domain, password) = (wide(name), wide("."), wide(password));
    let mut token = 0;
    // SAFETY: the texts end in a null.
    let result = unsafe {
        let (name, domain, password) = (name.as_ptr(), domain.as_ptr(), password.as_ptr());
        LogonUserW(name, domain, password, kind, 0, &mut token)
    };
    if result != 0 {
        Ok(token)
    } else {
        Err(last_error())
    }
}

fn close(token: usize) {
    // SAFETY: it is its own.
    unsafe { CloseHandle(token) };
}

fn has_privilege(token: usize, name: &str) -> bool {
    const PRIVILEGES: u32 = 3;
    let (name, mut wanted) = (wide(name), 0_u64);
    let (mut data, mut needed) = ([0_u32; 200], 0);
    // SAFETY: the text ends in a null, and the size is that of the block.
    unsafe {
        LookupPrivilegeValueW(null(), name.as_ptr(), &mut wanted);
        GetTokenInformation(
            token,
            PRIVILEGES,
            data.as_mut_ptr().cast(),
            800,
            &mut needed,
        );
    }
    let all = data[1..].chunks(3).take(data[0] as usize);
    let mut numbers = all.map(|one| u64::from(one[0]) | u64::from(one[1]) << 32);
    numbers.any(|one| one == wanted)
}

const NETWORK: u32 = 3;
const BATCH: u32 = 4;
const KIND_NOT_GRANTED: u32 = 1385;
const NOT_THERE: u32 = 0xC000_0034;

fn policy() {
    const ACCOUNT_DOMAIN: u32 = 5;
    const NO_SUCH_PRIVILEGE: u32 = 0xC000_0060;
    const SOME_NOT_MAPPED: u32 = 0x107;
    let policy = open_policy(EVERYTHING).unwrap();
    let sid = identifier(NAME);
    // SAFETY: the pointers are valid, and what is given is released.
    unsafe {
        let mut domain = null_mut();
        let result = LsaQueryInformationPolicy(policy, ACCOUNT_DOMAIN, &mut domain);
        let name = (*domain).text();
        check(
            "domain of the accounts",
            (result, name),
            (0, env::var("COMPUTERNAME").unwrap()),
        );
        LsaFreeMemory(domain.cast());

        let texts = [NAME, "nobody-has-this"].map(wide);
        let names = [units(&texts[0]), units(&texts[1])];
        let (mut domains, mut sids) = (null_mut(), null_mut());
        let result = LsaLookupNames2(policy, 0, 2, names.as_ptr(), &mut domains, &mut sids);
        let [found, missing] = [0, 1].map(|at| *sids.add(at));
        check("looking up two names", result, SOME_NOT_MAPPED);
        check("their kinds", (found[0] as u32, missing[0] as u32), (1, 8));
        let same = std::slice::from_raw_parts(found[1] as *const u8, sid.len()) == sid;
        check("the identifier of the first one", same, true);
        LsaFreeMemory(domains.cast());
        LsaFreeMemory(sids.cast());

        check(
            "without rights of its own",
            rights(policy, &sid),
            Err(NOT_THERE),
        );
        let give = |name: &str| {
            let text = wide(name);
            LsaAddAccountRights(policy, sid.as_ptr(), &units(&text), 1)
        };
        check(
            "one that does not exist",
            give("SeNothingPrivilege"),
            NO_SUCH_PRIVILEGE,
        );
        check("a privilege", give("SeSystemtimePrivilege"), 0);
        check("not over the network", give("SeDenyNetworkLogonRight"), 0);
        let mut all = rights(policy, &sid).unwrap_or_default();
        all.sort();
        let expected = ["SeDenyNetworkLogonRight", "SeSystemtimePrivilege"].map(String::from);
        check("its rights", all, expected.to_vec());
        let refused = sign_in(NAME, PASSWORD, NETWORK).map(close);
        check("the policy refuses it", refused, Err(KIND_NOT_GRANTED));
        match sign_in(NAME, PASSWORD, 2) {
            Ok(token) => {
                let has = has_privilege(token, "SeSystemtimePrivilege");
                check("it has the privilege", has, true);
                check(
                    "and no other one",
                    has_privilege(token, "SeDebugPrivilege"),
                    false,
                );
                close(token);
            }
            Err(error) => check("signing in", error, 0),
        }
        let all = LsaRemoveAccountRights(policy, sid.as_ptr(), 1, null(), 0);
        check(
            "taking them all away",
            (all, rights(policy, &sid)),
            (0, Err(NOT_THERE)),
        );
        let batch = sign_in(NAME, PASSWORD, BATCH).map(close);
        check(
            "as a task, only who has the right",
            batch,
            Err(KIND_NOT_GRANTED),
        );
        match sign_in(NAME, PASSWORD, 2) {
            Ok(token) => {
                let has = has_privilege(token, "SeSystemtimePrivilege");
                check("it no longer has it", has, false);
                close(token);
            }
            Err(error) => check("signing in again", error, 0),
        }

        let (name, data) = (wide("session-test"), wide("a secret"));
        let (name, data) = (units(&name), units(&data));
        check(
            "keeping a secret",
            LsaStorePrivateData(policy, &name, &data),
            0,
        );
        let mut found = null_mut();
        let result = LsaRetrievePrivateData(policy, &name, &mut found);
        let text = if result == 0 {
            (*found).text()
        } else {
            String::new()
        };
        check("reading it", (result, text.as_str()), (0, "a secret"));
        LsaFreeMemory(found.cast());
        check(
            "forgetting it",
            LsaStorePrivateData(policy, &name, null()),
            0,
        );
        let result = LsaRetrievePrivateData(policy, &name, &mut found);
        check("it is not there", result, NOT_THERE);
        LsaClose(policy);
    }
}

fn rules() {
    const TOO_SHORT: &str = "Short-7";
    check("longer passwords", net(&["accounts", "/minpwlen:10"]), true);
    check(
        "one that is too short",
        net(&["user", NAME, TOO_SHORT]),
        false,
    );
    check(
        "one that is long enough",
        net(&["user", NAME, PASSWORD]),
        true,
    );
    check("as they were", net(&["accounts", "/minpwlen:0"]), true);
}

// --- lsass.exe: NTLM ---

/// One side of a conversation.
struct Side {
    credential: Secured,
    context: Secured,
    is_server: bool,
}

const TOKEN: u32 = 2;
const DATA: u32 = 1;

fn buffer(kind: u32, data: &mut [u8]) -> Buffer {
    Buffer {
        size: data.len() as u32,
        kind,
        data: data.as_mut_ptr(),
    }
}

fn buffers(list: &mut [Buffer]) -> Buffers {
    Buffers {
        version: 0,
        count: list.len() as u32,
        list: list.as_mut_ptr(),
    }
}

impl Side {
    fn new(package: &str, password: Option<&str>) -> Result<Self, u32> {
        const INBOUND: u32 = 1;
        const OUTBOUND: u32 = 2;
        const WIDE: u32 = 2;
        let (package, user, domain) = (wide(package), wide(NAME), wide("."));
        let given = password.map(wide);
        let identity = given.as_ref().map(|password| Identity {
            user: user.as_ptr(),
            user_length: user.len() as u32 - 1,
            domain: domain.as_ptr(),
            domain_length: domain.len() as u32 - 1,
            password: password.as_ptr(),
            password_length: password.len() as u32 - 1,
            flags: WIDE,
        });
        let is_server = password.is_none();
        let uses = if is_server { INBOUND } else { OUTBOUND };
        let (mut credential, mut expires) = ([0; 2], 0);
        let identity = identity.as_ref().map_or(null(), std::ptr::from_ref);
        // SAFETY: the texts last until the end of the call.
        let result = unsafe {
            AcquireCredentialsHandleW(
                null(),
                package.as_ptr(),
                uses,
                0,
                identity,
                0,
                0,
                &mut credential,
                &mut expires,
            )
        };
        let new = Self {
            credential,
            context: [0; 2],
            is_server,
        };
        if result == 0 { Ok(new) } else { Err(result) }
    }

    /// Reads a message and writes the next one.
    fn step(&mut self, message: &mut [u8]) -> (u32, Vec<u8>) {
        /// The order of the messages, signing them, making them secret and the style of remote calls.
        const WANTED: u32 = 4 | 8 | 0x10 | 0x200 | 0x1_0000 | 0x2_0000;
        let (is_first, has_message) = (self.context == [0; 2], !message.is_empty());
        let mut input = [buffer(TOKEN, message)];
        let input = buffers(&mut input);
        let mut data = vec![0; 4096];
        let mut output = [buffer(TOKEN, &mut data)];
        let mut target = buffers(&mut output);
        let input = if has_message {
            &raw const input
        } else {
            null()
        };
        let context = &raw mut self.context;
        let old = if is_first {
            null()
        } else {
            context.cast_const()
        };
        let (mut given, mut expires) = (0, 0);
        // SAFETY: everything lasts until the end of the call.
        let result = unsafe {
            match self.is_server {
                true => AcceptSecurityContext(
                    &self.credential,
                    old,
                    input,
                    WANTED & !0x1_0000,
                    0x10,
                    context,
                    &mut target,
                    &mut given,
                    &mut expires,
                ),
                false => InitializeSecurityContextW(
                    &self.credential,
                    old,
                    null(),
                    WANTED & !0x2_0000,
                    0,
                    0x10,
                    input,
                    0,
                    context,
                    &mut target,
                    &mut given,
                    &mut expires,
                ),
            }
        };
        data.truncate(output[0].size as usize);
        (result, data)
    }
}

impl Drop for Side {
    fn drop(&mut self) {
        // SAFETY: they are its own.
        unsafe {
            if self.context != [0; 2] {
                DeleteSecurityContext(&mut self.context);
            }
            FreeCredentialsHandle(&mut self.credential);
        }
    }
}

/// Both sides in this program: the one that comes in, with its password, and the one that lets it in,
/// which only knows that `lsass.exe` is there. Gives what the second one ends with.
fn talk(package: &str, password: &str) -> Result<(Side, Side), u32> {
    const CONTINUE: u32 = 0x9_0312;
    let (mut client, mut server) = (
        Side::new(package, Some(password))?,
        Side::new(package, None)?,
    );
    let mut message = Vec::new();
    for _ in 0..6 {
        let (state, answer) = client.step(&mut message);
        if state != 0 && state != CONTINUE {
            return Err(state);
        }
        let is_over = state == 0 && answer.is_empty();
        message = answer;
        if is_over {
            break;
        }
        let (state, answer) = server.step(&mut message);
        if state != 0 && state != CONTINUE {
            return Err(state);
        }
        message = answer;
        if state == 0 && message.is_empty() {
            break;
        }
    }
    Ok((client, server))
}

fn user_name() -> String {
    let (mut name, mut size) = ([0; 64], 64);
    // SAFETY: the size is that of the block.
    unsafe { GetUserNameW(name.as_mut_ptr(), &mut size) };
    String::from_utf16_lossy(&name[..size.max(1) as usize - 1])
}

/// Each side sends the other one a message, twice, so that the counts go on too.
fn messages(package: &str, client: &Side, server: &Side) {
    for (way, from, to) in [("in", client, server), ("out", server, client)] {
        for turn in 0..2 {
            let text = format!("message {turn} {way}");
            let (mut data, mut signature) = (text.clone().into_bytes(), [0; 16]);
            let mut list = [buffer(DATA, &mut data), buffer(TOKEN, &mut signature)];
            let mut message = buffers(&mut list);
            let mut quality = 0;
            // SAFETY: everything lasts until the end of the calls.
            let result = unsafe {
                let made = MakeSignature(&from.context, 0, &mut message, 0);
                let good = VerifySignature(&to.context, &mut message, 0, &mut quality);
                (made, good)
            };
            check(&format!("{package}: signed {way} {turn}"), result, (0, 0));
            // SAFETY: the same.
            let result = unsafe { EncryptMessage(&from.context, 0, &mut message, 0) };
            let is_secret = data != text.as_bytes();
            check(
                &format!("{package}: sealed {way} {turn}"),
                (result, is_secret),
                (0, true),
            );
            let mut list = [buffer(DATA, &mut data), buffer(TOKEN, &mut signature)];
            let mut message = buffers(&mut list);
            // SAFETY: the same.
            let result = unsafe { DecryptMessage(&to.context, &mut message, 0, &mut quality) };
            let found = (result, String::from_utf8_lossy(&data).into_owned());
            check(&format!("{package}: opened {way} {turn}"), found, (0, text));
        }
    }
    // As remote calls do: the header and the end are signed, and only the middle is secret.
    for (way, from, to) in [("in", client, server), ("out", server, client)] {
        const ONLY_SIGNED: u32 = DATA | 0x1000_0000;
        for touches in [false, true] {
            let mut parts = [b"header".to_vec(), b"middle".to_vec(), b"end".to_vec()];
            let mut signature = [0; 16];
            let mut list = || {
                let [header, middle, end] = &mut parts;
                let all = [(ONLY_SIGNED, header), (DATA, middle), (ONLY_SIGNED, end)];
                let mut all = all.map(|(kind, part)| buffer(kind, part)).into_iter();
                let mut next = || all.next().unwrap();
                [next(), next(), next(), buffer(TOKEN, &mut signature)]
            };
            let (mut first, mut second, mut quality) = (list(), list(), 0);
            // SAFETY: everything lasts until the end of the calls.
            let (made, opened) = unsafe {
                let made = EncryptMessage(&from.context, 0, &mut buffers(&mut first), 0);
                if touches {
                    *first[0].data = b'H';
                }
                let mut message = buffers(&mut second);
                (
                    made,
                    DecryptMessage(&to.context, &mut message, 0, &mut quality),
                )
            };
            let text = parts.concat();
            let what = format!("{package}: in parts {way}, touched: {touches}");
            match touches {
                false => check(&what, (made, opened, &text[..]), (0, 0, b"headermiddleend")),
                true => check(&what, (made, opened), (0, 0x8009_030F)),
            }
        }
    }
    // One that somebody has touched.
    let (mut data, mut signature) = (b"amount: 10".to_vec(), [0; 16]);
    let mut list = [buffer(DATA, &mut data), buffer(TOKEN, &mut signature)];
    let mut message = buffers(&mut list);
    // SAFETY: the same.
    let result = unsafe {
        MakeSignature(&client.context, 0, &mut message, 0);
        *message.list.read().data.add(8) = b'9';
        VerifySignature(&server.context, &mut message, 0, null_mut())
    };
    check(&format!("{package}: touched"), result, 0x8009_030F);
}

fn over_the_network() {
    const DENIED: u32 = 0x8009_030C;
    for package in ["NTLM", "Negotiate"] {
        match talk(package, PASSWORD) {
            Ok((client, server)) => {
                // SAFETY: the context is of this program, and it goes back to itself.
                let (result, name, back) = unsafe {
                    let result = ImpersonateSecurityContext(&server.context);
                    let name = user_name();
                    (result, name, RevertSecurityContext(&server.context))
                };
                let expected = (0, NAME.into(), 0);
                check(
                    &format!("{package}: acting as it"),
                    (result, name, back),
                    expected,
                );
                check(
                    &format!("{package}: as itself again"),
                    user_name() != NAME,
                    true,
                );
                let mut token = 0;
                // SAFETY: the pointer is valid.
                let result = unsafe { QuerySecurityContextToken(&server.context, &mut token) };
                check(
                    &format!("{package}: its credentials"),
                    (result, token != 0),
                    (0, true),
                );
                close(token);
                messages(package, &client, &server);
            }
            Err(error) => check(&format!("{package}: signing in"), error, 0),
        }
        let refused = talk(package, "Wrong-Horse-7").map(drop);
        check(
            &format!("{package}: another password"),
            refused,
            Err(DENIED),
        );
    }
}

// --- Who is signed in ---

fn logons() {
    let token = sign_in(NAME, PASSWORD, NETWORK).unwrap_or_default();
    let users = || {
        let (mut count, mut list) = (0, null_mut());
        let mut users = Vec::new();
        // SAFETY: there are as many as it says, and what is given is released.
        unsafe {
            LsaEnumerateLogonSessions(&mut count, &mut list);
            for at in 0..count as usize {
                let mut data = null_mut();
                if LsaGetLogonSessionData(list.add(at), &mut data) == 0 {
                    let name = (*data.add(16).cast::<Units>()).text();
                    let kind = data.add(64).cast::<u32>().read();
                    users.push((name, kind));
                    LsaFreeReturnBuffer(data.cast());
                }
            }
            LsaFreeReturnBuffer(list.cast());
        }
        users
    };
    let (all, wanted) = (users(), (String::from(NAME), NETWORK));
    println!("signed in: {all:?}");
    check("it is signed in", all.contains(&wanted), true);
    check(
        "the system is too",
        all.iter().any(|one| one.0.ends_with('$')),
        true,
    );
    close(token);
    check("it has gone", users().contains(&wanted), false);
}

// --- What is done when restarting ---

/// What an account without rights can do, which is this program in another process.
fn without_rights() {
    check(
        "only looking at the policy",
        open_policy(LOOK_UP).map(drop),
        Ok(()),
    );
    check(
        "changing the policy",
        open_policy(EVERYTHING).map(drop),
        Err(0xC000_0022),
    );
    let (from, to) = (wide(r"C:\Windows\win.ini"), wide(r"C:\Windows\gone.ini"));
    // SAFETY: the texts end in a null.
    let error = done(unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), 4) });
    check("moving something when restarting", error, ACCESS_DENIED);
}

fn later() {
    const WHEN_RESTARTING: u32 = 4;
    for name in ["move.txt", "delete.txt"] {
        fs::write(format!(r"{FOLDER}\{name}"), name).unwrap();
    }
    let [from, to, gone] =
        ["move.txt", "moved.txt", "delete.txt"].map(|name| wide(&format!(r"{FOLDER}\{name}")));
    // SAFETY: the texts end in a null.
    unsafe {
        let moved = done(MoveFileExW(from.as_ptr(), to.as_ptr(), WHEN_RESTARTING));
        let deleted = done(MoveFileExW(gone.as_ptr(), null(), WHEN_RESTARTING));
        check("leaving it for later", (moved, deleted), (0, 0));
    }
    check(
        "not yet",
        fs::exists(format!(r"{FOLDER}\move.txt")).unwrap(),
        true,
    );
}

fn after() {
    let is_there = |name: &str| fs::exists(format!(r"{FOLDER}\{name}")).unwrap_or(false);
    let found = ["move.txt", "moved.txt", "delete.txt"].map(is_there);
    check("what was left for later", found, [false, true, false]);
    // Nobody has signed in with it since then.
    for package in ["NTLM", "Negotiate"] {
        check(
            &format!("{package}: after restarting"),
            talk(package, PASSWORD).map(drop),
            Ok(()),
        );
    }
    check(
        "after restarting, another password",
        talk("NTLM", "Wrong-Horse-7").map(drop),
        Err(0x8009_030C),
    );
    // The one of before is no longer good, and the new one is from the start.
    const OTHER: &str = "Another-Horse-9";
    check("changing it", net(&["user", NAME, OTHER]), true);
    let found = [PASSWORD, OTHER].map(|one| talk("NTLM", one).map(drop));
    check("after changing it", found, [Err(0x8009_030C), Ok(())]);
    check(
        "deleting the account",
        net(&["user", NAME, "/delete"]),
        true,
    );
}

fn is_windrost() -> bool {
    fs::exists(r"C:\Windows\System32\sspi_rs.dll").unwrap_or(false)
}

/// Runs this same program as the new account, which is not of an administrator. What it writes does
/// not come here, so it leaves it in a file.
fn run_without_rights() {
    const LIMIT_MS: u32 = 120_000;
    let program = env::current_exe().unwrap();
    let mut line = wide(&format!("\"{}\" without-rights", program.display()));
    let (name, domain, password) = (wide(NAME), wide("."), wide(PASSWORD));
    let mut startup = [0_usize; 13];
    startup[0] = 104;
    let (mut created, mut code) = ([0_usize; 3], u32::MAX);
    // SAFETY: the texts end in a null, and everything lasts until the end of the calls.
    let error = unsafe {
        let result = done(CreateProcessWithLogonW(
            name.as_ptr(),
            domain.as_ptr(),
            password.as_ptr(),
            0,
            null(),
            line.as_mut_ptr(),
            0,
            0,
            null(),
            &startup,
            &mut created,
        ));
        if result == 0 {
            WaitForSingleObject(created[0], LIMIT_MS);
            GetExitCodeProcess(created[0], &mut code);
            CloseHandle(created[1]);
            CloseHandle(created[0]);
        }
        result
    };
    if code != 0 {
        let said = fs::read_to_string(format!(r"C:\Users\{NAME}\result.txt"));
        println!("{}", said.unwrap_or_default());
    }
    check("an account without rights", (error, code), (0, 0));
}

/// Once to begin, and again when it has restarted.
fn main() -> ExitCode {
    if !is_windrost() {
        eprintln!("only for windrost");
        return ExitCode::FAILURE;
    }
    if env::args().nth(1).as_deref() == Some("without-rights") {
        without_rights();
        let said = SAID.lock().unwrap().join("\r\n");
        _ = fs::write(format!(r"C:\Users\{NAME}\result.txt"), said);
        return ExitCode::from((WRONG.load(SeqCst) != 0) as u8);
    }
    let is_back = fs::exists(FOLDER).unwrap_or(false);
    match is_back {
        true => after(),
        false => {
            tree();
            subsystem();
            timed_shutdown();
            check("new account", net(&["user", NAME, PASSWORD, "/add"]), true);
            policy();
            rules();
            run_without_rights();
            over_the_network();
            logons();
            later();
        }
    }
    let wrong = WRONG.load(SeqCst);
    let when = if is_back { "after" } else { "before" };
    println!("session processes {when}: {wrong} wrong");
    let what = if is_back { "/s" } else { "/r" };
    let ended = Command::new("shutdown").args([what, "/t", "0"]).status();
    ended.expect("shutdown does not open");
    ExitCode::from((wrong != 0) as u8)
}
