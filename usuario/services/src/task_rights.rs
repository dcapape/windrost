//! Who can use each task and each folder of tasks. Each one keeps its descriptor as text, the tasks
//! in their definition, as Windows writes it, and the folders in the registry. The rights are those
//! of the files: reading a task is seeing it, writing it is changing it, and executing it is running
//! it and stopping it.

use crate::store::{INVALID_OWNER, INVALID_PARAMETER};
use comun::access::{self, Identity, Rules};
use comun::nt::{file, integrity};
use ordenes::descriptor::{self, Descriptor, Entry, from_text, to_text};
use ordenes::manager::Answer;

const HIGH: u32 = integrity::HIGH;
const PARTS: u32 = access::OWNER_PART | access::GROUP_PART | access::LIST_PART;

pub const READ: u32 = access::READ;
pub const WRITE: u32 = access::WRITE;
pub const RUN: u32 = access::EXECUTE;
pub const DELETE: u32 = file::DELETE;
/// Creating something in a folder.
pub const ADD: u32 = file::WRITE_DATA;
/// Everything but deciding who can use it and deleting it.
const USE: u32 = READ | WRITE | RUN;

pub fn rule(flags: u8, rights: u32, who: &[u8]) -> Entry {
    Entry {
        kind: access::ALLOW,
        flags,
        rights,
        who: who.to_vec(),
    }
}

fn with(owner: &[u8], rules: Vec<Entry>) -> Descriptor {
    Descriptor {
        owner: owner.to_vec(),
        group: owner.to_vec(),
        list: Some(rules),
        ..Descriptor::default()
    }
}

fn creator(level: u32) -> &'static [u8] {
    match level >= HIGH {
        true => access::ADMINISTRATORS,
        false => access::USER,
    }
}

/// What a task has if nobody has decided anything: what the first folder gives, and being seen by
/// whoever it runs as. Those that run as the system are seen by everyone.
pub fn of_task(own: &str, level: u32, is_of_user: bool) -> Descriptor {
    if let Some(own) = parse(own) {
        return own;
    }
    let mut rules = usual(level);
    let who = if is_of_user {
        access::USER
    } else {
        access::USERS
    };
    rules.push(rule(0, READ, who));
    with(creator(level), rules)
}

/// What the folder of the tasks of Windows gives to those that are created inside by someone of that
/// level: everything to whoever creates them, and not quite to the rest.
fn usual(level: u32) -> Vec<Entry> {
    /// Without running it nor deleting what is inside.
    const MOST: u32 = 0x1F_019F;
    let from_above = |rights, who| rule(access::INHERITED, rights, who);
    vec![
        from_above(MOST, access::ADMINISTRATORS),
        from_above(MOST, access::SYSTEM),
        from_above(access::ALL, creator(level)),
    ]
}

/// Whether a task belongs to the user, and not to the administrators. What it runs then has no more
/// rights than those of the user, whatever it asks for.
pub fn is_of_user(own: &str) -> bool {
    parse(own).is_some_and(|own| own.owner == access::USER)
}

/// A descriptor as text, now of the administrators.
pub fn taken(own: &str) -> String {
    match parse(own) {
        Some(own) => text_of(&Descriptor {
            owner: access::ADMINISTRATORS.to_vec(),
            ..own
        }),
        None => own.to_owned(),
    }
}

/// And a folder: everyone can put tasks in it, but only the administrators can take away those that
/// come with the system.
pub fn of_folder(own: &str, path: &str) -> Descriptor {
    if let Some(own) = parse(own) {
        return own;
    }
    let path = path.to_lowercase();
    let is_of_system = path == "\\" || path == r"\microsoft" || path.starts_with(r"\microsoft\");
    let of_user = if is_of_system { USE } else { access::ALL };
    let rules = vec![
        rule(0, access::ALL, access::ADMINISTRATORS),
        rule(0, access::ALL, access::SYSTEM),
        rule(0, of_user, access::USER),
    ];
    with(creator(if is_of_system { HIGH } else { 0 }), rules)
}

fn parse(text: &str) -> Option<Descriptor> {
    match text.is_empty() {
        true => None,
        // One that is not understood closes it instead of opening it.
        false => Some(
            from_text(text)
                .ok()
                .and_then(|data| Descriptor::parse(&data))
                .unwrap_or_else(|| with(access::ADMINISTRATORS, Vec::new())),
        ),
    }
}

pub fn text_of(own: &Descriptor) -> String {
    to_text(&own.bytes(0), PARTS).unwrap_or_default()
}

/// Everything that a program of that level can do.
pub fn granted(own: &Descriptor, level: u32) -> u32 {
    if level >= integrity::SYSTEM {
        return access::ALL;
    }
    let mut granted = match &own.list {
        None => access::ALL,
        Some(entries) => {
            let list = descriptor::list(entries);
            let rules = Rules(&list[access::LIST..]);
            access::granted(
                rules,
                &own.owner,
                Identity::usual(level),
                access::map_generic,
            )
        }
    };
    if level >= HIGH {
        granted |= file::WRITE_OWNER;
    }
    if level < integrity::MEDIUM {
        granted &= !access::CHANGES & !RUN | READ;
    }
    granted
}

pub fn need(own: &Descriptor, level: u32, rights: u32) -> Answer {
    match rights & !granted(own, level) {
        0 => Ok(()),
        _ => Err(crate::ACCESS_DENIED),
    }
}

/// What someone gives over what there was. `principal` also has to be able to see it, and what is
/// `above`, which is what its folder gives, is added unless it is protected.
pub fn change(
    old: Option<&Descriptor>,
    given: &str,
    level: u32,
    principal: Option<&[u8]>,
    above: &[Entry],
) -> Answer<Descriptor> {
    let given = from_text(given).map_err(|_| INVALID_PARAMETER)?;
    // Whether it has a list, which may be there and be empty.
    let has_list = given
        .get(2)
        .is_some_and(|low| u16::from(*low) & access::LIST_PRESENT != 0);
    let given = Descriptor::parse(&given).ok_or(INVALID_PARAMETER)?;
    let mut new = match old {
        Some(old) => old.clone(),
        None => with(creator(level), Vec::new()),
    };
    if !given.owner.is_empty() && given.owner != new.owner {
        if level < HIGH && given.owner != access::USER {
            return Err(INVALID_OWNER);
        }
        new.owner = given.owner;
        if let Some(old) = old {
            need(old, level, file::WRITE_OWNER)?;
        }
    }
    if !given.group.is_empty() {
        new.group = given.group;
    }
    if has_list {
        if let Some(old) = old {
            need(old, level, file::WRITE_DAC)?;
        }
        new.list = given.list;
        new.is_protected = given.is_protected;
        if let (Some(rules), Some(who)) = (&mut new.list, principal) {
            let list = descriptor::list(rules);
            let mut rules_of_who = Rules(&list[access::LIST..]);
            if !rules_of_who.any(|one| one.who == who && one.kind == access::ALLOW) {
                rules.push(rule(0, READ, who));
            }
        }
        if let Some(rules) = new.list.as_mut().filter(|_| !new.is_protected) {
            rules.extend(above.iter().cloned());
        }
    }
    Ok(new)
}

/// What a new task gets from its folder, or from the first one if that one gives nothing.
pub fn given_by(folder: &Descriptor, level: u32) -> Vec<Entry> {
    let given = inherited(folder, false, level).and_then(|given| given.list);
    given.unwrap_or_else(|| usual(level))
}

/// What something new gets from its folder, or nothing.
pub fn inherited(folder: &Descriptor, is_folder: bool, level: u32) -> Option<Descriptor> {
    use access::{FILES, FOLDERS, INHERITED, ONLY_CHILDREN};
    let wanted = if is_folder { FOLDERS } else { FILES };
    let owner = creator(level);
    let rules = folder.list.as_ref()?.iter();
    let rules = rules.filter(|one| one.flags & wanted != 0).map(|one| {
        let goes_on = match one.flags & ONLY_CHILDREN {
            0 if is_folder => one.flags & (FILES | FOLDERS),
            _ => 0,
        };
        Entry {
            flags: INHERITED | goes_on,
            who: match &one.who[..] {
                access::CREATOR_OWNER | access::CREATOR_GROUP => owner.to_vec(),
                who => who.to_vec(),
            },
            ..one.clone()
        }
    });
    let rules: Vec<Entry> = rules.collect();
    (!rules.is_empty()).then(|| with(owner, rules))
}
