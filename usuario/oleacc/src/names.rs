//! What each kind of object and each state is called.

const ROLES: [&str; 65] = [
    "",
    "title bar",
    "menu bar",
    "scroll bar",
    "grip",
    "sound",
    "cursor",
    "caret",
    "alert",
    "window",
    "client",
    "popup menu",
    "menu item",
    "tool tip",
    "application",
    "document",
    "pane",
    "chart",
    "dialog",
    "border",
    "grouping",
    "separator",
    "tool bar",
    "status bar",
    "table",
    "column header",
    "row header",
    "column",
    "row",
    "cell",
    "link",
    "help balloon",
    "character",
    "list",
    "list item",
    "outline",
    "outline item",
    "page tab",
    "property page",
    "indicator",
    "graphic",
    "text",
    "editable text",
    "push button",
    "check box",
    "radio button",
    "combo box",
    "drop down",
    "progress bar",
    "dial",
    "hot key field",
    "slider",
    "spin box",
    "diagram",
    "animation",
    "equation",
    "drop down button",
    "menu button",
    "grid drop down button",
    "white space",
    "page tab list",
    "clock",
    "split button",
    "IP address",
    "outline button",
];

/// From the lowest bit.
const STATES: [&str; 31] = [
    "unavailable",
    "selected",
    "focused",
    "pressed",
    "checked",
    "mixed",
    "read only",
    "hot tracked",
    "default",
    "expanded",
    "collapsed",
    "busy",
    "floating",
    "marqueed",
    "animated",
    "invisible",
    "offscreen",
    "sizeable",
    "moveable",
    "self voicing",
    "focusable",
    "selectable",
    "linked",
    "traversed",
    "multi selectable",
    "extended selectable",
    "alert low",
    "alert medium",
    "alert high",
    "protected",
    "has popup",
];

const NORMAL: &str = "normal";

fn role(number: u32) -> Option<&'static str> {
    ROLES
        .get(number as usize)
        .copied()
        .filter(|name| !name.is_empty())
}

/// Only one is asked for at a time.
fn state(bit: u32) -> Option<&'static str> {
    match bit {
        0 => Some(NORMAL),
        bit => STATES.get(bit.trailing_zeros() as usize).copied(),
    }
}

/// Without a buffer it gives the size; with one, what fits. Never counting the null.
unsafe fn give<T: From<u8>>(name: Option<&str>, target: *mut T, room: u32) -> u32 {
    let Some(name) = name else {
        return 0;
    };
    if target.is_null() {
        return name.len() as u32;
    }
    if room == 0 {
        return 0;
    }
    let size = name.len().min(room as usize - 1);
    // SAFETY: the caller guarantees the room.
    unsafe {
        for (at, byte) in name.bytes().take(size).chain([0]).enumerate() {
            target.add(at).write(byte.into());
        }
    }
    size as u32
}

macro_rules! texts {
    ($($name:ident: $find:ident, $letter:ty;)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name(what: u32, target: *mut $letter, room: u32) -> u32 {
            // SAFETY: the caller guarantees it.
            unsafe { give($find(what), target, room) }
        }
    )* };
}

texts! {
    GetRoleTextW: role, u16;
    GetRoleTextA: role, u8;
    GetStateTextW: state, u16;
    GetStateTextA: state, u8;
}
