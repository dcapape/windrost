//! The guardian: what `keeper.exe` does. It is the only one that has the private keys, and nobody
//! can answer its questions for the user, because the kernel only lets the keyboard and the mouse
//! reach its windows.
//!
//! Whoever made a key uses it without asking. The user decides about the rest: always, until the
//! program is closed, or not. Taking the private part out is always asked, because it is no longer
//! guarded after that.

use super::keeper::{self, Done, New, ORPHAN, Parts, REPLACES, Reader, request};
use super::ncrypt::{code, code_of_file, error};
use super::saved::{self, Place, Saved};
use super::{Kind, Pair, plain};
use crate::certificate::Data;
use alloc::string::String;
use alloc::vec::Vec;
use comun::user::Lock;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CloseHandle(handle: u64) -> i32;
    fn ConnectNamedPipe(pipe: u64, overlapped: u64) -> i32;
    fn CreateNamedPipeW(
        name: *const u16,
        open: u32,
        mode: u32,
        most: u32,
        outgoing: u32,
        incoming: u32,
        timeout: u32,
        security: u64,
    ) -> u64;
    fn CreateThread(
        security: u64,
        stack: usize,
        start: unsafe extern "system" fn(u64) -> u32,
        parameter: u64,
        flags: u32,
        id: *mut u32,
    ) -> u64;
    fn FlushFileBuffers(file: u64) -> i32;
    fn GetLastError() -> u32;
    fn GetNamedPipeClientProcessId(pipe: u64, id: *mut u32) -> i32;
    fn GetProcessTimes(
        process: u64,
        born: *mut u64,
        rest: *mut u64,
        _: *mut u64,
        _: *mut u64,
    ) -> i32;
    fn OpenProcess(access: u32, inherits: i32, id: u32) -> u64;
    fn QueryFullProcessImageNameW(process: u64, flags: u32, name: *mut u16, size: *mut u32) -> i32;
}

type Callback = unsafe extern "system" fn(u64, u32, u64, u64, *const Choice) -> i32;

mod windows {
    crate::lazy::lazy! { c"comctl32.dll":
        fn TaskDialogIndirect(config: *const super::Config, button: *mut i32, radio: u64, is_checked: u64) -> i32;
    }
    crate::lazy::lazy! { c"kernel32.dll":
        fn MiosIdentityOf(process: u64, target: *mut u8, size: u32) -> u32;
    }
    crate::lazy::lazy! { c"user32.dll":
        fn SendMessageW(window: u64, message: u32, first: u64, second: u64) -> i64;
    }
}

// --- Who asks ---

/// The program at the other side.
struct Client {
    path: String,
    /// Its number can be of another one later: with when it was born, not.
    id: u32,
    born: u64,
    /// The number of its account.
    user: u32,
}

/// The number at the end of the identifier of whoever a program is of.
unsafe fn user_of(process: u64) -> Option<u32> {
    const LARGEST: u32 = 4096;
    let mut data = alloc::vec![0; LARGEST as usize];
    // SAFETY: what fits is stated, and the caller guarantees the handle.
    let size = unsafe { windows::MiosIdentityOf(process, data.as_mut_ptr(), LARGEST) };
    let user = comun::access::sid(data.get(..size as usize)?)?;
    Some(u32::from_le_bytes(*user.last_chunk()?))
}

impl Client {
    fn of(pipe: u64) -> Option<Self> {
        const QUERY_LIMITED: u32 = 0x1000;
        let (mut id, mut born, mut other) = (0, 0, [0; 3]);
        let mut path = [0; 1024];
        let mut size = path.len() as u32;
        // SAFETY: what fits is stated, and the process is closed.
        unsafe {
            if GetNamedPipeClientProcessId(pipe, &mut id) == 0 {
                return None;
            }
            let process = OpenProcess(QUERY_LIMITED, 0, id);
            if process == 0 {
                return None;
            }
            let [first, second, third] = &mut other;
            let is_known = QueryFullProcessImageNameW(process, 0, path.as_mut_ptr(), &mut size)
                != 0
                && GetProcessTimes(process, &mut born, first, second, third) != 0;
            let user = user_of(process);
            CloseHandle(process);
            let user = user.filter(|_| is_known)?;
            Some(Self {
                path: String::from_utf16_lossy(&path[..size as usize]),
                id,
                born,
                user,
            })
        }
    }

    fn is(&self, program: &str) -> bool {
        !program.is_empty() && self.path.to_lowercase() == program.to_lowercase()
    }

    fn name(&self) -> String {
        let name = self.path.rsplit('\\').next().unwrap_or(&self.path);
        clean(name)
    }
}

// --- The questions ---

/// `TASKDIALOGCONFIG`.
#[repr(C, packed)]
struct Config {
    size: u32,
    owner: u64,
    instance: u64,
    flags: u32,
    common: u32,
    title: *const u16,
    icon: u64,
    instruction: *const u16,
    content: *const u16,
    button_count: u32,
    buttons: *const Choice,
    default_button: i32,
    radios: [u32; 4],
    verification: u64,
    expanded: u64,
    labels: [u64; 2],
    footer: [u64; 2],
    callback: Callback,
    choices: *const Choice,
    width: u32,
}

#[repr(C, packed)]
struct Choice {
    id: i32,
    text: *const u16,
}

const _: () = assert!(size_of::<Config>() == 160);

const TITLE: &str = "Advertencia de seguridad";
const ALWAYS: i32 = 101;
const FOR_NOW: i32 = 102;
const NO: i32 = 103;

/// Whoever wrote it may want it to look like part of the question.
fn clean(text: &str) -> String {
    const LONGEST: usize = 300;
    // Nor those that are not seen, or that turn the rest around.
    let is_hidden = |letter: &char| {
        letter.is_control()
            || matches!(letter, '\u{200B}'..='\u{200F}' | '\u{2028}'..='\u{202E}')
            || matches!(letter, '\u{2060}'..='\u{206F}' | '\u{FEFF}')
    };
    let text = text.chars().filter(|letter| !is_hidden(letter));
    text.take(LONGEST).collect()
}

/// The answers other than no wait a moment: whoever was typing or clicking on something else when
/// the question came up has not answered it. `choices` ends with the one that says no.
unsafe extern "system" fn hold(
    window: u64,
    notice: u32,
    elapsed: u64,
    _: u64,
    choices: *const Choice,
) -> i32 {
    const CREATED: u32 = 0;
    const TIMER: u32 = 4;
    const ENABLE_BUTTON: u32 = 0x46F;
    const WAIT: u64 = 1000;
    let is_enabled = match notice {
        CREATED => false,
        TIMER if elapsed >= WAIT => true,
        _ => return 0,
    };
    // SAFETY: they last as long as the window.
    unsafe {
        let ids = (0..).map(|at| choices.add(at).read_unaligned().id);
        for id in ids.take_while(|&id| id != NO) {
            windows::SendMessageW(window, ENABLE_BUTTON, id as u64, is_enabled as u64);
        }
    }
    0
}

/// Which one is chosen. Whoever cannot answer, because there is no screen, has said no.
fn choose(question: &str, details: &str, choices: &[(i32, &str)]) -> i32 {
    /// `TD_WARNING_ICON`.
    const WARNING: u64 = 0xFFFF;
    const CAN_BE_CLOSED: u32 = 8;
    const TIMER: u32 = 0x800;
    // One at a time.
    static ASKING: Lock<()> = Lock::new(());
    let _turn = ASKING.lock();
    let [title, question, details] = [TITLE, question, details].map(keeper::text_with_nul);
    let texts = choices.iter().map(|one| keeper::text_with_nul(one.1));
    let texts: Vec<_> = texts.collect();
    let buttons = choices.iter().zip(&texts).map(|(one, text)| Choice {
        id: one.0,
        text: text.as_ptr(),
    });
    let buttons: Vec<_> = buttons.collect();
    let config = Config {
        size: size_of::<Config>() as u32,
        owner: 0,
        instance: 0,
        flags: CAN_BE_CLOSED | TIMER,
        common: 0,
        title: title.as_ptr(),
        icon: WARNING,
        instruction: question.as_ptr(),
        content: details.as_ptr(),
        button_count: buttons.len() as u32,
        buttons: buttons.as_ptr(),
        default_button: NO,
        radios: [0; 4],
        verification: 0,
        expanded: 0,
        labels: [0; 2],
        footer: [0; 2],
        callback: hold,
        choices: buttons.as_ptr(),
        width: 0,
    };
    let mut chosen = NO;
    // SAFETY: everything lasts until the window is closed.
    match unsafe { windows::TaskDialogIndirect(&config, &mut chosen, 0, 0) } {
        0 => chosen,
        _ => NO,
    }
}

/// What a program wants a key for.
#[derive(Clone, Copy, PartialEq)]
enum Use {
    Sign,
    Decrypt,
    Agree,
    Export,
    /// Deleting it, or putting another one in its place.
    Remove,
}

/// What the user has said of a program until it is closed.
struct Decision {
    id: u32,
    born: u64,
    file: String,
    is_allowed: bool,
}

static DECISIONS: Lock<Vec<Decision>> = Lock::new(Vec::new());

fn decided(client: &Client, file: &str) -> Option<bool> {
    let decisions = DECISIONS.lock();
    let mut own = decisions
        .iter()
        .filter(|one| (one.id, one.born) == (client.id, client.born));
    Some(own.find(|one| one.file == file)?.is_allowed)
}

fn decide(client: &Client, file: &str, is_allowed: bool) {
    const MOST: usize = 1000;
    let mut decisions = DECISIONS.lock();
    if decisions.len() >= MOST {
        decisions.remove(0);
    }
    decisions.push(Decision {
        id: client.id,
        born: client.born,
        file: file.into(),
        is_allowed,
    });
}

/// Its name for the decisions, which tells those of the machine from those of the user.
fn mark(place: &Place) -> String {
    alloc::format!("{}{}", place.of_machine as u32, place.file())
}

/// Lets it through, or says why not.
fn check(client: &Client, place: &Place, wanted: Use, flags: u32) -> Done<Saved> {
    const SILENT: u32 = 0x40;
    let saved = place.load().map_err(code_of_file)?;
    let is_known = client.is(&saved.owner) || saved.allowed.iter().any(|one| client.is(one));
    let asks_each_time = saved.asks || wanted == Use::Export;
    if is_known && (!asks_each_time || wanted == Use::Remove) {
        return Ok(saved);
    }
    let file = mark(place);
    let answered = || match decided(client, &file) {
        Some(false) => Some(Err(error::CANCELLED)),
        Some(true) if !asks_each_time => Some(Ok(())),
        _ => None,
    };
    if let Some(answer) = answered() {
        return answer.map(|()| saved);
    }
    if flags & SILENT != 0 {
        return Err(error::SILENT);
    }
    // While it waited for its turn, another thread of the same program may have been answered.
    static TURN: Lock<()> = Lock::new(());
    let _turn = TURN.lock();
    if let Some(answer) = answered() {
        return answer.map(|()| saved);
    }
    match ask(client, &saved, place, wanted, asks_each_time) {
        ALWAYS if !asks_each_time => {
            // It may have changed in the meantime.
            let mut saved = place.load().map_err(code_of_file)?;
            saved.allowed.push(client.path.clone());
            let _ = saved.save(place.of_machine, place.user, true);
            Ok(saved)
        }
        FOR_NOW => {
            if !asks_each_time {
                decide(client, &file, true);
            }
            Ok(saved)
        }
        _ => {
            decide(client, &file, false);
            Err(error::CANCELLED)
        }
    }
}

fn ask(client: &Client, saved: &Saved, place: &Place, wanted: Use, each_time: bool) -> i32 {
    let program = client.name();
    let question = match wanted {
        Use::Export => alloc::format!("«{program}» quiere llevarse una clave privada"),
        Use::Remove => alloc::format!("«{program}» quiere borrar una clave privada"),
        _ => alloc::format!("«{program}» quiere usar una clave privada"),
    };
    let purpose = match wanted {
        Use::Sign => "Firmará con ella en tu nombre.",
        Use::Decrypt => "Abrirá con ella lo que está cifrado para ti.",
        Use::Agree => "Acordará con ella una clave con otra persona u otro equipo.",
        Use::Export => {
            "Tendrá una copia, y windrost ya no podrá protegerla: hazlo solo si lo has pedido tú."
        }
        Use::Remove => "Lo que esté cifrado para ella no se podrá volver a abrir.",
    };
    let about = match clean(&saved.about) {
        about if about.is_empty() => String::new(),
        about => alloc::format!("De: {about}\n"),
    };
    let whose = if place.of_machine {
        " (del equipo)"
    } else {
        ""
    };
    let details = alloc::format!(
        "{purpose}\n\n{about}Clave: {}{whose}\nPrograma: {}",
        clean(&place.name),
        clean(&client.path)
    );
    let choices: &[(i32, &str)] = match each_time || wanted == Use::Remove {
        true => &[(FOR_NOW, "Permitir esta vez"), (NO, "No permitir")],
        false => &[
            (ALWAYS, "Permitir siempre"),
            (FOR_NOW, "Hasta que se cierre"),
            (NO, "No permitir"),
        ],
    };
    choose(&question, &details, choices)
}

/// What stands for them in the decisions: a program that has been told no does not insist.
const ROOTS: &str = "roots";

/// Whether a certificate goes into the roots, or out of them.
fn trust(client: &Client, certificate: &[u8], is_new: bool) -> Done {
    let digest = plain(Kind::Sha256, &[certificate]);
    let digest: [u8; 32] = digest.try_into().map_err(|_| error::FAILED)?;
    if saved::roots(client.user).contains(&digest) == is_new {
        return Ok(());
    }
    if decided(client, ROOTS) == Some(false) {
        return Err(error::CANCELLED);
    }
    let data = Data::parse(certificate).ok_or(error::BAD_DATA)?;
    let name = clean(&crate::names::whole(data.subject()));
    let print: String = digest.iter().map(|b| alloc::format!("{b:02X}")).collect();
    let who = alloc::format!(
        "{name}\n\nHuella digital (SHA-256): {print}\n\nPrograma: {}",
        clean(&client.path)
    );
    let program = client.name();
    let answer = match is_new {
        true => choose(
            &alloc::format!("«{program}» quiere que confíes en esta entidad de certificación"),
            &alloc::format!(
                "{who}\n\nwindrost no puede comprobar que sea de quien dice. Si la añades, se dará por \
                 bueno cualquier programa o servidor que ella certifique. Hazlo solo si la \
                 esperabas y su huella es la que te han dado."
            ),
            &[(FOR_NOW, "Sí, añadirla"), (NO, "No")],
        ),
        false => choose(
            &alloc::format!(
                "«{program}» quiere que dejes de confiar en esta entidad de certificación"
            ),
            &who,
            &[(FOR_NOW, "Sí, quitarla"), (NO, "No")],
        ),
    };
    if answer != FOR_NOW {
        decide(client, ROOTS, false);
        return Err(error::CANCELLED);
    }
    static WRITING: Lock<()> = Lock::new(());
    let _turn = WRITING.lock();
    let mut roots = saved::roots(client.user);
    roots.retain(|other| *other != digest);
    if is_new {
        roots.push(digest);
    }
    saved::save_roots(&roots, client.user).map_err(code_of_file)
}

// --- What it does ---

fn known(saved: &Saved) -> Option<Parts> {
    Parts::default()
        .put(saved.name.as_bytes())
        .put(saved.algorithm.as_bytes())
        .number(saved.exports)
        .number(saved.uses)
        .number(saved.asks as u32)
        .public(&saved.pair.public())
}

fn save(client: &Client, place: Place, new: &New, flags: u32) -> Done {
    let exchanges = new.algorithm.starts_with("ECDH");
    let pair = Pair::from_pkcs8(new.key, exchanges).map_err(code)?;
    let replaces = flags & REPLACES != 0;
    if place.load().is_ok() {
        if !replaces {
            return Err(error::EXISTS);
        }
        check(client, &place, Use::Remove, flags)?;
        forget(&place);
    }
    let owner = match flags & ORPHAN {
        0 => client.path.clone(),
        _ => String::new(),
    };
    let (of_machine, user) = (place.of_machine, place.user);
    let saved = Saved {
        name: place.name,
        algorithm: new.algorithm.into(),
        exports: new.exports,
        uses: new.uses,
        pair,
        about: new.about.into(),
        asks: new.asks,
        owner,
        allowed: Vec::new(),
    };
    saved.save(of_machine, user, replaces).map_err(code_of_file)
}

/// What was said of that one is not for the next one with its name.
fn forget(place: &Place) {
    let file = mark(place);
    DECISIONS.lock().retain(|one| one.file != file);
}

/// What it answers, after saying that it went well.
fn serve(client: &Client, body: &[u8]) -> Done<Parts> {
    const BAD: i32 = error::INVALID_PARAMETER;
    let answer = Parts::default().number(0);
    let mut parts = Reader(body);
    let (kind, flags) = (parts.number().ok_or(BAD)?, parts.number().ok_or(BAD)?);
    match kind {
        request::ALL => {
            let of_machine = parts.number().ok_or(BAD)? != 0;
            let mut answer = answer;
            for one in saved::all(of_machine, client.user).iter().filter_map(known) {
                answer.0.extend(one.0);
            }
            return Ok(answer);
        }
        request::TRUST => {
            let is_new = parts.number().ok_or(BAD)? != 0;
            trust(client, parts.take().ok_or(BAD)?, is_new)?;
            return Ok(answer);
        }
        request::TRUSTED => return Ok(answer.put(saved::roots(client.user).as_flattened())),
        _ => {}
    }
    let mut place = parts.place().ok_or(BAD)?;
    place.user = client.user;
    Ok(match kind {
        request::OPEN => {
            let saved = place.load().map_err(code_of_file)?;
            let mut answer = answer;
            answer.0.extend(known(&saved).ok_or(error::FAILED)?.0);
            answer
        }
        request::SAVE => {
            let algorithm = parts.text().ok_or(BAD)?;
            let (exports, uses) = (parts.number().ok_or(BAD)?, parts.number().ok_or(BAD)?);
            let about = parts.text().ok_or(BAD)?;
            let new = New {
                algorithm: &algorithm,
                exports,
                uses,
                about: &about,
                asks: parts.number().ok_or(BAD)? != 0,
                key: parts.take().ok_or(BAD)?,
            };
            save(client, place, &new, flags)?;
            answer
        }
        request::DELETE => {
            check(client, &place, Use::Remove, flags)?;
            place.delete().map_err(code_of_file)?;
            forget(&place);
            answer
        }
        request::SIGN => {
            let (padding, hash) = (parts.padding().ok_or(BAD)?, parts.take().ok_or(BAD)?);
            let saved = check(client, &place, Use::Sign, flags)?;
            answer.put(&saved.pair.sign(hash, &padding).map_err(code)?)
        }
        request::DECRYPT => {
            let (padding, data) = (parts.padding().ok_or(BAD)?, parts.take().ok_or(BAD)?);
            let saved = check(client, &place, Use::Decrypt, flags)?;
            answer.put(&saved.pair.decrypt(data, &padding).map_err(code)?)
        }
        request::AGREE => {
            let other = parts.public().ok_or(BAD)?;
            let saved = check(client, &place, Use::Agree, flags)?;
            answer.put(&saved.pair.shared(&other).map_err(code)?)
        }
        request::EXPORT => {
            const CAN_LEAVE: u32 = 3;
            if place.load().map_err(code_of_file)?.exports & CAN_LEAVE == 0 {
                return Err(error::PERMISSION);
            }
            let saved = check(client, &place, Use::Export, flags)?;
            answer.put(&saved.pair.to_pkcs8().map_err(code)?)
        }
        _ => return Err(BAD),
    })
}

unsafe extern "system" fn attend(pipe: u64) -> u32 {
    if let Some(client) = Client::of(pipe)
        && let Some(body) = keeper::receive(pipe)
    {
        let answer = serve(&client, &body);
        let answer = answer.unwrap_or_else(|code| Parts::default().number(code as u32));
        keeper::send(pipe, &answer.0);
        // SAFETY: it is still open. Closing it would take away what has not been read.
        unsafe { FlushFileBuffers(pipe) };
    }
    // SAFETY: it is of this thread.
    unsafe { CloseHandle(pipe) };
    0
}

/// Attends to the programs, each one in its own thread. It only returns if it cannot, because it is
/// not the one that the kernel opens.
#[unsafe(no_mangle)]
pub extern "system" fn KeepKeys() {
    const BOTH_WAYS: u32 = 3;
    const UNLIMITED: u32 = 255;
    const ROOM: u32 = 0x1_0000;
    const ALREADY_CONNECTED: u32 = 535;
    let name = keeper::name_of_pipe();
    loop {
        // SAFETY: the name ends in a null, and the thread closes the pipe.
        unsafe {
            let pipe = CreateNamedPipeW(name.as_ptr(), BOTH_WAYS, 0, UNLIMITED, ROOM, ROOM, 0, 0);
            if pipe == u64::MAX {
                return;
            }
            if ConnectNamedPipe(pipe, 0) == 0 && GetLastError() != ALREADY_CONNECTED {
                CloseHandle(pipe);
                continue;
            }
            match CreateThread(0, 0, attend, pipe, 0, core::ptr::null_mut()) {
                0 => CloseHandle(pipe),
                thread => CloseHandle(thread),
            };
        }
    }
}
