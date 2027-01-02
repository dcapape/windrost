//! The window that asks who someone is: a user and its password. `winlogon.exe` shows it when
//! the computer is turned on, `services.exe` when it is locked and `consent.exe` when whoever uses it
//! cannot change the system. All three are of the system: the kernel only lets the keyboard and the
//! mouse reach the windows of a program of that level while one is seen.

use crate::either;
use crate::line::{function, wide};
use crate::tasks::time::{DAY, parts, week_day};
use std::cell::RefCell;
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};

const WITHOUT_PASSWORD: u32 = 0x20;
const DISABLED: u32 = 2;
const LOGON_FAILURE: u32 = 1326;
const RESTRICTION: u32 = 1327;
const ACCOUNT_DISABLED: u32 = 1331;
const MUST_CHANGE: u32 = 1907;
const LOCKED: u32 = 1909;

pub(crate) type Rect = [i32; 4];

#[repr(C)]
#[derive(Default)]
pub(crate) struct Message {
    window: usize,
    kind: u32,
    first: usize,
    rest: [usize; 4],
}

impl Message {
    /// Waits for the next one. Whether there is any.
    pub(crate) fn take(&mut self) -> bool {
        // SAFETY: the pointer is valid during the call.
        unsafe { GetMessageW(self, 0, 0, 0) > 0 }
    }

    pub(crate) fn dispatch(&self) {
        // SAFETY: the same.
        unsafe {
            TranslateMessage(self);
            DispatchMessageW(self);
        }
    }
}

type Procedure = unsafe extern "system" fn(usize, u32, usize, usize) -> isize;

/// `WNDCLASSW`.
#[repr(C)]
struct Class {
    style: u32,
    procedure: Procedure,
    extra: [i32; 2],
    instance: usize,
    icon: usize,
    cursor: usize,
    background: usize,
    menu: usize,
    name: *const u16,
}

#[link(name = "user32")]
unsafe extern "system" {
    fn BeginPaint(window: usize, paint: *mut [usize; 9]) -> usize;
    fn CreateWindowExW(
        extended: u32,
        class: *const u16,
        title: *const u16,
        style: u32,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        owner: usize,
        menu: usize,
        instance: usize,
        parameter: usize,
    ) -> usize;
    pub(crate) fn DefWindowProcW(window: usize, message: u32, first: usize, second: usize)
    -> isize;
    fn DestroyWindow(window: usize) -> i32;
    fn DispatchMessageW(message: *const Message) -> isize;
    fn DrawTextW(target: usize, text: *const u16, count: i32, area: *mut Rect, how: u32) -> i32;
    fn EndPaint(window: usize, paint: *const [usize; 9]) -> i32;
    fn FillRect(target: usize, area: *const Rect, brush: usize) -> i32;
    fn GetClientRect(window: usize, area: *mut Rect) -> i32;
    fn GetMessageW(message: *mut Message, window: usize, first: u32, last: u32) -> i32;
    fn GetSystemMetrics(index: i32) -> i32;
    fn GetWindowTextW(window: usize, text: *mut u16, count: i32) -> i32;
    fn InvalidateRect(window: usize, area: usize, erases: i32) -> i32;
    fn LoadCursorW(instance: usize, name: usize) -> usize;
    fn RegisterClassW(class: *const Class) -> u16;
    fn SendMessageW(window: usize, message: u32, first: usize, second: usize) -> isize;
    fn SetFocus(window: usize) -> usize;
    fn SetForegroundWindow(window: usize) -> i32;
    fn SetTimer(window: usize, id: usize, every: u32, function: usize) -> usize;
    fn SetWindowTextW(window: usize, text: *const u16) -> i32;
    fn ShowWindow(window: usize, how: i32) -> i32;
    fn TranslateMessage(message: *const Message) -> i32;
}

#[link(name = "gdi32")]
unsafe extern "system" {
    fn CreateFontW(
        height: i32,
        width: i32,
        escapement: i32,
        orientation: i32,
        weight: i32,
        italic: u32,
        underline: u32,
        strike: u32,
        charset: u32,
        precision: u32,
        clip: u32,
        quality: u32,
        family: u32,
        name: *const u16,
    ) -> usize;
    fn CreateSolidBrush(color: u32) -> usize;
    fn DeleteObject(object: usize) -> i32;
    fn SelectObject(target: usize, object: usize) -> usize;
    fn SetBkMode(target: usize, mode: i32) -> i32;
    fn SetTextColor(target: usize, color: u32) -> u32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CloseHandle(handle: usize) -> i32;
}

#[link(name = "advapi32")]
unsafe extern "system" {
    fn LookupAccountSidW(
        computer: *const u16,
        sid: *const u8,
        name: *mut u16,
        name_size: *mut u32,
        domain: *mut u16,
        domain_size: *mut u32,
        kind: *mut u32,
    ) -> i32;
    fn LogonUserW(
        name: *const u16,
        domain: *const u16,
        password: *const u16,
        kind: u32,
        provider: u32,
        token: *mut usize,
    ) -> i32;
}

#[link(name = "netapi32", kind = "raw-dylib")]
unsafe extern "system" {
    fn NetApiBufferFree(block: *mut u8) -> u32;
    fn NetUserChangePassword(
        computer: *const u16,
        name: *const u16,
        old: *const u16,
        new: *const u16,
    ) -> u32;
    fn NetUserEnum(
        computer: *const u16,
        level: u32,
        filter: u32,
        target: *mut *mut UserInfo,
        preferred: u32,
        read: *mut u32,
        total: *mut u32,
        resume: *mut u32,
    ) -> u32;
}

/// `USER_INFO_2`, up to where it is used.
#[repr(C)]
struct UserInfo {
    name: *const u16,
    password: *const u16,
    password_age: u32,
    kind: u32,
    home: *const u16,
    comment: *const u16,
    flags: u32,
    script: *const u16,
    rights: u32,
    full_name: *const u16,
    texts: [*const u16; 3],
    numbers: [u32; 5],
    hours: *const u8,
    counts: [u32; 2],
    server: *const u16,
    places: [u32; 2],
}

const _: () = assert!(size_of::<UserInfo>() == 152);

/// Someone who can sign in.
#[derive(Clone, PartialEq)]
pub struct Person {
    pub name: String,
    /// What is shown.
    pub title: String,
    pub has_password: bool,
    pub is_administrator: bool,
}

unsafe fn text_at(from: *const u16) -> String {
    if from.is_null() {
        return String::new();
    }
    // SAFETY: the caller guarantees that it ends in a null.
    unsafe {
        let length = (0..).take_while(|&at| *from.add(at) != 0).count();
        String::from_utf16_lossy(std::slice::from_raw_parts(from, length))
    }
}

/// Those whose account is active. If it is not known, nobody.
pub fn people() -> Vec<Person> {
    const ADMINISTRATOR: u32 = 2;
    let (mut block, mut count, mut total) = (null_mut(), 0, 0);
    // SAFETY: the block has as many as it says, its texts are valid and it is freed here.
    unsafe {
        let all = u32::MAX;
        let (read, total) = (&mut count, &mut total);
        if NetUserEnum(null(), 2, 0, &mut block, all, read, total, null_mut()) != 0 {
            return Vec::new();
        }
        let users = (0..count as usize).map(|at| &*block.add(at));
        let users = users.filter(|user| user.flags & DISABLED == 0).map(|user| {
            let (name, full) = (text_at(user.name), text_at(user.full_name));
            Person {
                title: if full.is_empty() { name.clone() } else { full },
                name,
                has_password: user.flags & WITHOUT_PASSWORD == 0,
                is_administrator: user.kind == ADMINISTRATOR,
            }
        });
        let users = users.collect();
        NetApiBufferFree(block.cast());
        users
    }
}

/// The identifier of whoever has signed in, or nothing if nobody has.
pub fn session_sid() -> Vec<u8> {
    const LONGEST: usize = 68;
    let mut sid = vec![0; LONGEST];
    let size = function(c"kernel32.dll", c"MiosSessionUser").map_or(0, |get| {
        // SAFETY: it is of that type, and what fits is stated.
        unsafe {
            let get: unsafe extern "system" fn(*mut u8, u32) -> u32 = std::mem::transmute(get);
            get(sid.as_mut_ptr(), LONGEST as u32)
        }
    });
    sid.truncate(size as usize);
    sid
}

/// Whether someone has to sign in and has not yet, or has left.
pub fn is_nobody_in() -> bool {
    function(c"kernel32.dll", c"MiosIsNobodyIn").is_some_and(|is| {
        // SAFETY: it is of that type.
        unsafe {
            std::mem::transmute::<*const std::ffi::c_void, extern "system" fn() -> i32>(is)() != 0
        }
    })
}

/// The name of whoever the desktop is of.
pub fn session_name() -> Option<String> {
    name_of(&session_sid())
}

pub fn name_of(sid: &[u8]) -> Option<String> {
    const LONGEST_NAME: usize = 257;
    if sid.is_empty() {
        return None;
    }
    let (mut name, mut domain) = ([0; LONGEST_NAME], [0; LONGEST_NAME]);
    let (mut size, mut domain_size, mut kind) = (name.len() as u32, domain.len() as u32, 0);
    // SAFETY: the sizes are those of each thing.
    let is_found = unsafe {
        LookupAccountSidW(
            null(),
            sid.as_ptr(),
            name.as_mut_ptr(),
            &mut size,
            domain.as_mut_ptr(),
            &mut domain_size,
            &mut kind,
        ) != 0
    };
    is_found.then(|| String::from_utf16_lossy(&name[..size as usize]))
}

/// Credentials, which are closed when they are dropped.
pub struct Token(pub usize);

impl Drop for Token {
    fn drop(&mut self) {
        // SAFETY: it belongs to this object.
        unsafe { CloseHandle(self.0) };
    }
}

/// Signs in, or gives the error.
pub fn sign_in(name: &str, password: &str) -> Result<Token, u32> {
    const INTERACTIVE: u32 = 2;
    let (name, domain, password) = (wide(name), wide("."), wide(password));
    let mut token = 0;
    // SAFETY: the texts end in a null.
    let is_done = unsafe {
        let (name, domain, password) = (name.as_ptr(), domain.as_ptr(), password.as_ptr());
        LogonUserW(name, domain, password, INTERACTIVE, 0, &mut token)
    };
    match is_done {
        0 => Err(std::io::Error::last_os_error().raw_os_error().unwrap_or(0) as u32),
        _ => Ok(Token(token)),
    }
}

/// Turns off the computer or restarts it: one of `comun::nt::power`. If some program refuses, it
/// returns after a while.
pub fn turn(action: u32) {
    order(action, false);
}

/// Ends the session of whoever has signed in, without any program being able to refuse.
pub fn sign_out() {
    order(comun::nt::power::SIGN_OUT, true);
}

fn order(action: u32, is_forced: bool) {
    const LIMIT: Duration = Duration::from_secs(10);
    type Control = unsafe extern "system" fn(u32, u64, u64, u64, u64, u64) -> u32;
    if let Some(control) = function(c"ntdll.dll", c"NtUserWindowControl") {
        // SAFETY: it is of that type, and takes no pointers.
        unsafe {
            let control: Control = std::mem::transmute(control);
            control(
                comun::window::operation::END,
                0,
                action as u64,
                is_forced as u64,
                0,
                0,
            );
        }
    }
    std::thread::sleep(LIMIT);
}

fn change_password(name: &str, old: &str, new: &str) -> u32 {
    let (name, old, new) = (wide(name), wide(old), wide(new));
    // SAFETY: the texts end in a null.
    unsafe { NetUserChangePassword(null(), name.as_ptr(), old.as_ptr(), new.as_ptr()) }
}

/// What the window is for.
pub enum Why {
    /// To open the desktop.
    Start,
    /// To go back to it.
    Unlock,
    /// To let a program change the system. What it says.
    Consent { title: String, details: String },
    /// To change the password of whoever has signed in.
    Change,
}

impl Why {
    fn can_cancel(&self) -> bool {
        matches!(self, Self::Consent { .. } | Self::Change)
    }
}

/// What someone has chosen.
pub enum Answer {
    Signed(Person, Token),
    Restart,
    TurnOff,
    Cancelled,
    /// Whoever it was for has left.
    Left,
}

#[derive(Clone, Copy, PartialEq)]
enum Step {
    /// The password of who is chosen.
    Password,
    /// It has to be changed: the new one, and again.
    New,
    Repeat,
}

/// What can be clicked on besides the users.
#[derive(Clone, Copy, PartialEq)]
enum Button {
    Enter,
    Restart,
    TurnOff,
    Cancel,
}

struct State {
    why: Why,
    people: Vec<Person>,
    chosen: usize,
    step: Step,
    /// The one that is being changed, and the new one while it is repeated.
    old: String,
    new: String,
    notice: String,
    edit: usize,
    fonts: Vec<usize>,
    size: [i32; 2],
    /// Whose the desktop was when asking.
    session: Vec<u8>,
    answer: Option<Answer>,
    since: Instant,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

fn with<T>(act: impl FnOnce(&mut State) -> T) -> Option<T> {
    STATE.with(|state| {
        // Changing a control may come back here.
        let mut state = state.try_borrow_mut().ok()?;
        state.as_mut().map(act)
    })
}

fn date_text(date: i64) -> String {
    let [_, month, day, ..] = parts(date);
    let week = week_day(date.div_euclid(DAY)) as usize;
    either!(
        {
            let week = [
                "domingo",
                "lunes",
                "martes",
                "miércoles",
                "jueves",
                "viernes",
                "sábado",
            ][week];
            let month = [
                "enero",
                "febrero",
                "marzo",
                "abril",
                "mayo",
                "junio",
                "julio",
                "agosto",
                "septiembre",
                "octubre",
                "noviembre",
                "diciembre",
            ][month as usize - 1];
            format!("{week}, {day} de {month}")
        },
        {
            let week = crate::tasks::definition::WEEK[week];
            let month = crate::tasks::definition::MONTHS[month as usize - 1];
            format!("{week}, {month} {day}")
        }
    )
}

/// Where the users start and what each one takes, in thousandths of the height.
const FIRST: i32 = 470;
const EACH: i32 = 55;
/// How many are seen at once.
const MOST: usize = 5;

impl State {
    fn height(&self, thousandths: i32) -> i32 {
        self.size[1] * thousandths / 1000
    }

    fn person(&self) -> Option<&Person> {
        self.people.get(self.chosen)
    }

    fn needs_text(&self) -> bool {
        self.step != Step::Password || self.person().is_some_and(|one| one.has_password)
    }

    /// The first of those that are seen.
    fn top(&self) -> usize {
        (self.chosen + 1).saturating_sub(MOST)
    }

    fn rows(&self) -> impl Iterator<Item = (usize, Rect)> + use<> {
        let (top, count) = (self.top(), self.people.len());
        let (half, width) = (self.size[0] / 2, self.height(300));
        let (first, each) = (self.height(FIRST), self.height(EACH));
        (top..count.min(top + MOST)).map(move |at| {
            let y = first + (at - top) as i32 * each;
            (at, [half - width, y, half + width, y + each])
        })
    }

    fn edit_place(&self) -> Rect {
        let (half, width) = (self.size[0] / 2, self.height(170));
        let top = self.height(FIRST + EACH * MOST as i32 + 20);
        [half - width, top, half + width, top + self.height(42)]
    }

    fn buttons(&self) -> Vec<(Button, String, Rect)> {
        let (_, _, right, bottom) = (0, 0, self.size[0], self.size[1]);
        let (width, tall, gap) = (self.height(170), self.height(45), self.height(25));
        let corner = |from_right: i32| {
            let end = right - gap - from_right * (width + gap);
            [end - width, bottom - gap - tall, end, bottom - gap]
        };
        let [_, top, end, low] = self.edit_place();
        let enter = match self.needs_text() {
            true => [end + gap / 2, top, end + gap / 2 + self.height(110), low],
            false => {
                let (half, width) = (self.size[0] / 2, self.height(85));
                [half - width, top, half + width, low]
            }
        };
        let text = either!("Entrar", "Sign in");
        let text = match self.why {
            Why::Consent { .. } => either!("Sí", "Yes"),
            Why::Change => either!("Seguir", "Continue"),
            _ => text,
        };
        let mut all = vec![(Button::Enter, text.to_owned(), enter)];
        match self.why {
            Why::Consent { .. } => {
                all.push((Button::Cancel, either!("No", "No").into(), corner(0)));
            }
            Why::Change => {
                all.push((
                    Button::Cancel,
                    either!("Cancelar", "Cancel").into(),
                    corner(0),
                ));
            }
            Why::Start | Why::Unlock => {
                let off = either!("Apagar", "Shut down");
                let restart = either!("Reiniciar", "Restart");
                all.push((Button::TurnOff, off.into(), corner(0)));
                all.push((Button::Restart, restart.into(), corner(1)));
            }
        }
        all
    }

    fn hint(&self) -> String {
        if !self.notice.is_empty() {
            return self.notice.clone();
        }
        let hint = match (self.step, self.needs_text()) {
            (Step::New, _) => either!("Escribe la contraseña nueva", "Type the new password"),
            (Step::Repeat, _) => either!("Escríbela otra vez", "Type it again"),
            (Step::Password, true) => match self.why {
                Why::Change => either!(
                    "Escribe la contraseña de ahora",
                    "Type the current password"
                ),
                _ => either!("Escribe la contraseña", "Type the password"),
            },
            (Step::Password, false) => match self.why {
                Why::Unlock => either!(
                    "Pulsa una tecla o haz clic para entrar",
                    "Press a key or click to sign in"
                ),
                _ => either!("No tiene contraseña", "It has no password"),
            },
        };
        hint.into()
    }
}

/// One of the sizes, in thousandths of the height.
fn font(height: i32, size: i32) -> usize {
    let face = wide("Segoe UI");
    let size = height * size / 1000;
    // SAFETY: the name ends in a null.
    unsafe { CreateFontW(-size, 0, 0, 0, 300, 0, 0, 0, 1, 0, 0, 0, 0, face.as_ptr()) }
}

const BLUE: u32 = 0x50_2810;
const LIGHTER: u32 = 0x80_4828;
pub(crate) const WHITE: u32 = 0xFF_FFFF;
const YELLOW: u32 = 0x80_E0FF;

pub(crate) fn fill(target: usize, area: &Rect, color: u32) {
    // SAFETY: a context that is not one only fails, and the brush is deleted here.
    unsafe {
        let brush = CreateSolidBrush(color);
        FillRect(target, area, brush);
        DeleteObject(brush);
    }
}

/// The size is in thousandths of the height of the screen.
pub(crate) fn write(target: usize, height: i32, text: &str, size: i32, area: Rect, color: u32) {
    /// In the middle, in one line, without looking for `&`, and with dots if it does not fit.
    const CENTRED: u32 = 0x1 | 0x4 | 0x20 | 0x800 | 0x8000;
    let (text, mut area) = (wide(text), area);
    // SAFETY: the text ends in a null, and the font is deleted here.
    unsafe {
        let font = font(height, size);
        let before = SelectObject(target, font);
        SetTextColor(target, color);
        DrawTextW(target, text.as_ptr(), -1, &mut area, CENTRED);
        SelectObject(target, before);
        DeleteObject(font);
    }
}

/// Answers `WM_PAINT`. What is written does not erase what is behind.
pub(crate) fn paint_with(window: usize, draw: impl FnOnce(usize)) {
    const TRANSPARENT: i32 = 1;
    let mut data = [0; 9];
    // SAFETY: the pointers are valid during the calls.
    unsafe {
        let target = BeginPaint(window, &mut data);
        SetBkMode(target, TRANSPARENT);
        draw(target);
        EndPaint(window, &data);
    }
}

pub(crate) fn repaint(window: usize) {
    // SAFETY: one that is not there only fails.
    unsafe { InvalidateRect(window, 0, 0) };
}

pub(crate) fn close(window: usize) {
    // SAFETY: the same.
    unsafe { DestroyWindow(window) };
}

fn paint(window: usize) {
    paint_with(window, |target| {
        with(|state| {
            let [width, height] = state.size;
            fill(target, &[0, 0, width, height], BLUE);
            let line = |top: i32, size: i32| {
                let top = state.height(top);
                [0, top, width, top + state.height(size * 2)]
            };
            match &state.why {
                Why::Change => {
                    let title = either!("Cambiar la contraseña", "Change a password");
                    write(target, height, title, 36, line(170, 36), WHITE);
                }
                Why::Consent { title, details } => {
                    write(target, height, title, 36, line(170, 36), WHITE);
                    let lines = details.lines().zip(0..);
                    for (text, index) in lines {
                        write(target, height, text, 22, line(260 + index * 36, 22), WHITE);
                    }
                }
                _ => {
                    let now = crate::tasks::now();
                    let [_, _, _, hour, minute, _] = parts(now);
                    let clock = format!("{hour:02}:{minute:02}");
                    write(target, height, &clock, 120, line(110, 120), WHITE);
                    write(target, height, &date_text(now), 38, line(340, 38), WHITE);
                }
            }
            for (at, area) in state.rows() {
                if at == state.chosen && state.people.len() > 1 {
                    fill(target, &area, LIGHTER);
                }
                write(target, height, &state.people[at].title, 34, area, WHITE);
            }
            let color = if state.notice.is_empty() {
                WHITE
            } else {
                YELLOW
            };
            let [_, _, _, below] = state.edit_place();
            let hint = [0, below, width, below + state.height(60)];
            write(target, height, &state.hint(), 23, hint, color);
            for (_, text, area) in state.buttons() {
                fill(target, &area, LIGHTER);
                write(target, height, &text, 23, area, WHITE);
            }
        });
    });
}

/// The place of the password only when one has to be typed.
fn arrange(window: usize) {
    const HIDE: i32 = 0;
    const SHOW: i32 = 5;
    let Some((edit, needs)) = with(|state| (state.edit, state.needs_text())) else {
        return;
    };
    // SAFETY: they are its own windows, and the text ends in a null.
    unsafe {
        SetWindowTextW(edit, wide("").as_ptr());
        ShowWindow(edit, if needs { SHOW } else { HIDE });
        SetFocus(if needs { edit } else { window });
        InvalidateRect(window, 0, 0);
    }
}

fn choose(window: usize, which: usize) {
    with(|state| {
        if which < state.people.len() {
            state.chosen = which;
            state.step = Step::Password;
            state.notice.clear();
        }
    });
    arrange(window);
}

/// Each second: the time has to be painted, and what was asked of someone who has left is no use, and
/// would be on top of what asks who comes in next.
fn look(window: usize) {
    let has_left = with(|state| !matches!(state.why, Why::Start) && state.session != session_sid());
    match has_left {
        Some(true) => finish(window, Answer::Left),
        // SAFETY: it is its own.
        _ => _ = unsafe { InvalidateRect(window, 0, 0) },
    }
}

fn finish(window: usize, answer: Answer) {
    with(|state| state.answer = Some(answer));
    // SAFETY: it is its own.
    unsafe { DestroyWindow(window) };
}

fn notice_of(error: u32) -> String {
    match error {
        LOGON_FAILURE => either!(
            "La contraseña no es correcta. Inténtalo otra vez.",
            "The password is not correct. Try again."
        )
        .into(),
        LOCKED => either!(
            "Demasiados intentos. Espera unos minutos.",
            "Too many attempts. Wait a few minutes."
        )
        .into(),
        ACCOUNT_DISABLED => {
            either!("La cuenta está desactivada.", "The account is disabled.").into()
        }
        RESTRICTION => either!(
            "Esa cuenta no puede entrar aquí.",
            "That account cannot sign in here."
        )
        .into(),
        error => either!(
            format!("No se puede entrar: error {error}."),
            format!("Cannot sign in: error {error}.")
        ),
    }
}

/// The user has said who they are.
fn submit(window: usize) {
    const MOST_UNITS: usize = 256;
    const WAIT: Duration = Duration::from_secs(1);
    // Whoever was typing or clicking on something else when the question came up has not answered it.
    let is_early = |state: &mut State| {
        matches!(state.why, Why::Consent { .. }) && state.since.elapsed() < WAIT
    };
    if with(is_early) != Some(false) {
        return;
    }
    let Some((edit, needs)) = with(|state| (state.edit, state.needs_text())) else {
        return;
    };
    let mut typed = [0; MOST_UNITS];
    let length = match needs {
        // SAFETY: the size is that of the text.
        true => unsafe { GetWindowTextW(edit, typed.as_mut_ptr(), MOST_UNITS as i32) },
        false => 0,
    };
    let typed_text = String::from_utf16_lossy(&typed[..length.max(0) as usize]);
    typed.fill(0);
    std::hint::black_box(&typed);
    let Some(Some((person, step, old, new))) = with(|state| {
        let person = state.person()?.clone();
        Some((person, state.step, state.old.clone(), state.new.clone()))
    }) else {
        return;
    };
    let password = match step {
        Step::Password => typed_text,
        Step::New => {
            with(|state| {
                state.new = typed_text;
                state.step = Step::Repeat;
                state.notice.clear();
            });
            return arrange(window);
        }
        Step::Repeat => {
            let notice = match typed_text == new {
                false => either!(
                    "No son iguales. Escribe la contraseña nueva.",
                    "They are not the same. Type the new password."
                )
                .into(),
                true => match change_password(&person.name, &old, &new) {
                    0 => String::new(),
                    error => notice_of(error),
                },
            };
            if !notice.is_empty() {
                with(|state| {
                    state.step = Step::New;
                    state.notice = notice;
                });
                return arrange(window);
            }
            new
        }
    };
    let is_change =
        step == Step::Password && with(|state| matches!(state.why, Why::Change)) == Some(true);
    match sign_in(&person.name, &password) {
        // It is the right one: now, the new one.
        Ok(_) if is_change => {
            with(|state| {
                state.old = password;
                state.step = Step::New;
                state.notice.clear();
            });
            arrange(window);
        }
        Ok(token) => finish(window, Answer::Signed(person, token)),
        Err(MUST_CHANGE) => {
            with(|state| {
                state.old = password;
                state.step = Step::New;
                state.notice = either!(
                    "Hay que cambiar la contraseña. Escribe la nueva.",
                    "The password has to be changed. Type the new one."
                )
                .into();
            });
            arrange(window);
        }
        Err(error) => {
            with(|state| {
                state.step = Step::Password;
                state.notice = notice_of(error);
            });
            arrange(window);
        }
    }
}

fn press(window: usize, button: Button) {
    match button {
        Button::Enter => submit(window),
        Button::Restart => finish(window, Answer::Restart),
        Button::TurnOff => finish(window, Answer::TurnOff),
        Button::Cancel => finish(window, Answer::Cancelled),
    }
}

fn click(window: usize, x: i32, y: i32) {
    let is_in = |area: &Rect| (area[0]..area[2]).contains(&x) && (area[1]..area[3]).contains(&y);
    let found = with(|state| {
        let button = state.buttons().into_iter().find(|(.., area)| is_in(area));
        let row = state.rows().find(|(_, area)| is_in(area));
        let is_open = matches!(state.why, Why::Unlock) && !state.needs_text();
        (button.map(|one| one.0), row.map(|one| one.0), is_open)
    });
    match found {
        Some((Some(button), ..)) => press(window, button),
        // Without a password, anywhere.
        Some((_, _, true)) => submit(window),
        Some((_, Some(row), _)) => choose(window, row),
        _ => {}
    }
}

/// Whether the key was for the window and not for the place of the password.
fn key(window: usize, key: usize, is_repeated: bool) -> bool {
    const ENTER: usize = 0xD;
    const ESCAPE: usize = 0x1B;
    const TAB: usize = 9;
    const UP: usize = 0x26;
    const DOWN: usize = 0x28;
    // Those with which it was locked may still be coming.
    const ALONE: [usize; 9] = [0x10, 0x11, 0x12, 0x5B, 0x5C, 0xA0, 0xA1, 0xA2, 0xA3];
    let Some((count, chosen, needs, is_lock, can_cancel)) = with(|state| {
        let is_lock = matches!(state.why, Why::Unlock);
        let can_cancel = state.why.can_cancel();
        let needs = state.needs_text();
        (state.people.len(), state.chosen, needs, is_lock, can_cancel)
    }) else {
        return false;
    };
    match key {
        ENTER if !is_repeated => submit(window),
        ESCAPE if can_cancel => press(window, Button::Cancel),
        UP if chosen > 0 => choose(window, chosen - 1),
        DOWN | TAB if chosen + 1 < count => choose(window, chosen + 1),
        TAB if count > 1 => choose(window, 0),
        UP | DOWN | TAB | ESCAPE if !is_lock || needs => {}
        _ if is_lock && !needs => {
            if !ALONE.contains(&key) && !is_repeated {
                submit(window);
            }
        }
        _ => return false,
    }
    true
}

unsafe extern "system" fn procedure(
    window: usize,
    message: u32,
    first: usize,
    second: usize,
) -> isize {
    const PAINT: u32 = 0xF;
    const CLOSE: u32 = 0x10;
    const ERASE: u32 = 0x14;
    const SYSTEM_KEY: u32 = 0x104;
    const TIMER: u32 = 0x113;
    const CLICK: u32 = 0x201;
    // SAFETY: they are those that it has received.
    unsafe {
        match message {
            PAINT => paint(window),
            ERASE => return 1,
            TIMER => look(window),
            CLICK => click(window, second as i16 as i32, (second >> 16) as i16 as i32),
            // Nor with Alt and F4.
            CLOSE | SYSTEM_KEY => {}
            _ => return DefWindowProcW(window, message, first, second),
        }
    }
    0
}

/// A window that covers the whole screen, still hidden, and how large it is inside. `None` without a
/// screen.
pub(crate) fn open_window(name: &[u16], procedure: Procedure) -> Option<(usize, [i32; 2])> {
    const TOPMOST: u32 = 8;
    const TOOL: u32 = 0x80;
    /// What it has inside is not painted over.
    const CLIP_CHILDREN: u32 = 0x200_0000;
    const POPUP: u32 = 0x8000_0000;
    const ARROW: usize = 32512;
    const PRIMARY: [i32; 2] = [0, 1];
    // SAFETY: the pointers are valid during the calls. Registering it again does nothing.
    unsafe {
        RegisterClassW(&Class {
            style: 0,
            procedure,
            extra: [0; 2],
            instance: 0,
            icon: 0,
            cursor: LoadCursorW(0, ARROW),
            background: 0,
            menu: 0,
            name: name.as_ptr(),
        });
        let [width, height] = PRIMARY.map(|index| GetSystemMetrics(index));
        let (class, title) = (name.as_ptr(), name.as_ptr());
        let (extended, style) = (TOPMOST | TOOL, POPUP | CLIP_CHILDREN);
        let window = CreateWindowExW(
            extended, class, title, style, 0, 0, width, height, 0, 0, 0, 0,
        );
        let mut area = [0; 4];
        GetClientRect(window, &mut area);
        (window != 0).then_some((window, [area[2], area[3]]))
    }
}

/// Shows it in front of everything, and tells it each second that time goes by.
pub(crate) fn show_window(window: usize) {
    const SHOW: i32 = 5;
    // SAFETY: one that is not there only fails.
    unsafe {
        ShowWindow(window, SHOW);
        SetForegroundWindow(window);
        SetFocus(window);
        SetTimer(window, 1, 1000, 0);
    }
}

/// Shows it until someone signs in or chooses something else. `None` without a screen. The user of
/// `first` is the one that is chosen at the start.
pub fn ask(why: Why, people: Vec<Person>, first: &str) -> Option<Answer> {
    const CHILD: u32 = 0x4000_0000;
    const PASSWORD: u32 = 0x20;
    const SCROLLS: u32 = 0x80;
    const SET_FONT: u32 = 0x30;
    const MOST_TEXT: u32 = 0xC5;
    const KEY: u32 = 0x100;
    const IS_REPEATED: usize = 1 << 30;
    const LONGEST: usize = 127;
    let chosen = people
        .iter()
        .position(|one| one.name.eq_ignore_ascii_case(first));
    let mut message = Message::default();
    let (window, size) = open_window(&wide("mi-os lock"), procedure)?;
    // SAFETY: the pointers are valid during the calls.
    unsafe {
        let mut state = State {
            why,
            people,
            chosen: chosen.unwrap_or(0),
            step: Step::Password,
            old: String::new(),
            new: String::new(),
            notice: String::new(),
            edit: 0,
            fonts: Vec::new(),
            size,
            session: session_sid(),
            answer: None,
            since: Instant::now(),
        };
        let [x, y, right, bottom] = state.edit_place();
        let (class, empty) = (wide("EDIT"), wide(""));
        let style = CHILD | PASSWORD | SCROLLS;
        state.edit = CreateWindowExW(
            0,
            class.as_ptr(),
            empty.as_ptr(),
            style,
            x,
            y,
            right - x,
            bottom - y,
            window,
            0,
            0,
            0,
        );
        let letters = font(size[1], 27);
        state.fonts.push(letters);
        SendMessageW(state.edit, SET_FONT, letters, 1);
        SendMessageW(state.edit, MOST_TEXT, LONGEST, 0);
        STATE.with(|own| *own.borrow_mut() = Some(state));
        show_window(window);
        arrange(window);
        while message.take() {
            let is_used = message.kind == KEY
                && key(window, message.first, message.rest[0] & IS_REPEATED != 0);
            if !is_used {
                message.dispatch();
            }
            if with(|state| state.answer.is_some()) != Some(false) {
                break;
            }
        }
        let state = STATE.with(|own| own.borrow_mut().take())?;
        for font in state.fonts {
            DeleteObject(font);
        }
        state.answer
    }
}
