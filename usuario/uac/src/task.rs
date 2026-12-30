//! `TaskDialogIndirect`, with what these two programs use of it.

use ordenes::line::{function, wide};
use std::ffi::c_void;
use std::ptr::null;

#[repr(C, packed)]
struct Choice {
    id: i32,
    text: *const u16,
}

pub type Callback = unsafe extern "system" fn(usize, u32, usize, usize, usize) -> i32;

/// `TASKDIALOGCONFIG`.
#[repr(C, packed)]
struct Config {
    size: u32,
    owner: usize,
    instance: usize,
    flags: u32,
    common: u32,
    title: *const u16,
    icon: usize,
    instruction: *const u16,
    content: *const u16,
    button_count: u32,
    buttons: *const Choice,
    default_button: i32,
    radio_count: u32,
    radios: *const Choice,
    default_radio: i32,
    verification: *const u16,
    expanded: *const u16,
    collapse_label: *const u16,
    expand_label: *const u16,
    footer_icon: usize,
    footer: *const u16,
    callback: Option<Callback>,
    data: usize,
    width: u32,
}

const _: () = assert!(size_of::<Config>() == 160);

pub const YES: i32 = 6;
pub const NO: i32 = 7;
pub const OK: i32 = 1;
pub const CANCEL: i32 = 2;

/// `TD_WARNING_ICON` and `TD_SHIELD_ICON`.
pub const WARNING: usize = 0xFFFF;
pub const SHIELD: usize = 0xFFFC;

#[derive(Default)]
pub struct Question<'a> {
    pub owner: usize,
    pub title: &'a str,
    pub icon: usize,
    pub question: &'a str,
    pub content: &'a str,
    /// What is only seen when asked for.
    pub details: &'a str,
    /// What it says for asking for it, and for hiding it again.
    pub labels: [&'a str; 2],
    pub buttons: &'a [(i32, &'a str)],
    pub default_button: i32,
    pub radios: &'a [(i32, &'a str)],
    pub default_radio: i32,
    pub callback: Option<Callback>,
}

impl Question<'_> {
    /// The button and the option. `None` if it could not be asked.
    pub fn ask(&self) -> Option<(i32, i32)> {
        const CAN_BE_CLOSED: u32 = 8;
        const TIMER: u32 = 0x800;
        type Ask = unsafe extern "system" fn(*const Config, *mut i32, *mut i32, *mut c_void) -> i32;
        let found = function(c"comctl32.dll", c"TaskDialogIndirect")?;
        // SAFETY: it is the signature of that function.
        let ask = unsafe { std::mem::transmute::<*const c_void, Ask>(found) };

        let texts = |choices: &[(i32, &str)]| -> Vec<Vec<u16>> {
            choices.iter().map(|one| wide(one.1)).collect()
        };
        let list = |choices: &[(i32, &str)], texts: &[Vec<u16>]| -> Vec<Choice> {
            let both = choices.iter().zip(texts);
            both.map(|(one, text)| Choice {
                id: one.0,
                text: text.as_ptr(),
            })
            .collect()
        };
        let (button_texts, radio_texts) = (texts(self.buttons), texts(self.radios));
        let buttons = list(self.buttons, &button_texts);
        let radios = list(self.radios, &radio_texts);
        let [title, question, content] = [self.title, self.question, self.content].map(wide);
        let details = wide(self.details);
        let [show, hide] = self.labels.map(wide);
        let config = Config {
            size: size_of::<Config>() as u32,
            owner: self.owner,
            instance: 0,
            flags: CAN_BE_CLOSED | TIMER,
            common: 0,
            title: title.as_ptr(),
            icon: self.icon,
            instruction: question.as_ptr(),
            content: content.as_ptr(),
            button_count: buttons.len() as u32,
            buttons: buttons.as_ptr(),
            default_button: self.default_button,
            radio_count: radios.len() as u32,
            radios: radios.as_ptr(),
            default_radio: self.default_radio,
            verification: null(),
            expanded: match self.details {
                "" => null(),
                _ => details.as_ptr(),
            },
            collapse_label: hide.as_ptr(),
            expand_label: show.as_ptr(),
            footer_icon: 0,
            footer: null(),
            callback: self.callback,
            data: 0,
            width: 0,
        };
        let (mut button, mut radio) = (0, 0);
        // SAFETY: everything lasts until the window is closed.
        let status = unsafe { ask(&config, &mut button, &mut radio, std::ptr::null_mut()) };
        (status == 0).then_some((button, radio))
    }
}
