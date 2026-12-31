//! The descriptors that say who can do what with something, and their lists of rules.

use crate::line::wide;
use comun::access::{self, Rule, Rules};
use std::ffi::c_void;
use std::io;

#[link(name = "advapi32")]
unsafe extern "system" {
    fn ConvertSecurityDescriptorToStringSecurityDescriptorW(
        descriptor: *const u8,
        revision: u32,
        parts: u32,
        text: *mut *mut u16,
        size: *mut u32,
    ) -> i32;
    fn ConvertStringSecurityDescriptorToSecurityDescriptorW(
        text: *const u16,
        revision: u32,
        descriptor: *mut *mut u8,
        size: *mut u32,
    ) -> i32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn LocalFree(block: *mut c_void) -> *mut c_void;
}

/// A rule of a list, on its own.
#[derive(Clone, PartialEq, Debug)]
pub struct Entry {
    pub kind: u8,
    pub flags: u8,
    pub rights: u32,
    pub who: Vec<u8>,
}

impl Entry {
    pub fn is_inherited(&self) -> bool {
        self.flags & access::INHERITED != 0
    }
}

/// The parts of a descriptor that are used here.
#[derive(Clone, Default)]
pub struct Descriptor {
    pub owner: Vec<u8>,
    pub group: Vec<u8>,
    pub is_protected: bool,
    /// `None` allows everything.
    pub list: Option<Vec<Entry>>,
    pub label: Option<Entry>,
}

fn entries(list: &[u8]) -> Option<Vec<Entry>> {
    let rules = Rules(access::rules_of(list)?);
    let entry = |rule: Rule| Entry {
        kind: rule.kind,
        flags: rule.flags,
        rights: rule.rights,
        who: rule.who.to_vec(),
    };
    Some(rules.map(entry).collect())
}

pub fn list(entries: &[Entry]) -> Vec<u8> {
    let mut rules = Vec::new();
    for entry in entries {
        rules.extend([entry.kind, entry.flags]);
        rules.extend(((access::RULE + entry.who.len()) as u16).to_le_bytes());
        rules.extend(entry.rights.to_le_bytes());
        rules.extend(&entry.who);
    }
    let header = [
        2,
        (access::LIST + rules.len()) as u16,
        entries.len() as u16,
        0,
    ];
    let mut list: Vec<u8> = header
        .iter()
        .flat_map(|part: &u16| part.to_le_bytes())
        .collect();
    list.extend(rules);
    list
}

impl Descriptor {
    /// From a single block.
    pub fn parse(data: &[u8]) -> Option<Self> {
        let control = u16::from_le_bytes([*data.get(2)?, *data.get(3)?]);
        let part = |index: usize| {
            let at = *data.get(4 + index * 4..)?.first_chunk()?;
            match u32::from_le_bytes(at) as usize {
                0 => None,
                at => data.get(at..),
            }
        };
        let labels = part(2).and_then(entries).unwrap_or_default();
        Some(Self {
            owner: part(0).and_then(access::sid).unwrap_or_default().to_vec(),
            group: part(1).and_then(access::sid).unwrap_or_default().to_vec(),
            is_protected: control & access::PROTECTED != 0,
            list: match part(3) {
                None => None,
                Some(list) => Some(entries(list)?),
            },
            label: labels.into_iter().find(|entry| entry.kind == access::LABEL),
        })
    }

    /// Only the rules of the audit, as if they were those of the list.
    pub fn parse_audit(data: &[u8]) -> Option<Self> {
        let control = u16::from_le_bytes([*data.get(2)?, *data.get(3)?]);
        let rules = access::part(data, 2).and_then(entries).unwrap_or_default();
        let rules = rules.into_iter().filter(|rule| rule.kind == access::AUDIT);
        Some(Self {
            is_protected: control & access::AUDIT_PROTECTED != 0,
            list: Some(rules.collect()),
            ..Self::default()
        })
    }

    /// And the other way round: a block that only has those rules.
    pub fn audit_bytes(&self) -> Vec<u8> {
        const START: u32 = 20;
        let mut control = access::SELF_RELATIVE | access::AUDIT_PRESENT;
        if self.is_protected {
            control |= access::AUDIT_PROTECTED;
        }
        let mut data = vec![1, 0];
        data.extend(control.to_le_bytes());
        data.extend(
            [0, 0, START, 0]
                .iter()
                .flat_map(|at: &u32| at.to_le_bytes()),
        );
        data.extend(list(self.list.as_deref().unwrap_or_default()));
        data
    }

    /// In a single block, with those options and its own.
    pub fn bytes(&self, options: u16) -> Vec<u8> {
        const START: usize = 20;
        let mut control = access::SELF_RELATIVE | access::LIST_PRESENT | options;
        if self.is_protected {
            control |= access::PROTECTED;
        }
        let label = self
            .label
            .as_ref()
            .map(|label| list(std::slice::from_ref(label)));
        if label.is_some() {
            control |= access::AUDIT_PRESENT;
        }
        let owner = (!self.owner.is_empty()).then(|| self.owner.clone());
        let group = (!self.group.is_empty()).then(|| self.group.clone());
        let parts = [owner, group, label, self.list.as_deref().map(list)];
        let (mut positions, mut body) = (Vec::new(), Vec::new());
        for part in parts {
            let at = part.as_ref().map_or(0, |_| START + body.len());
            positions.extend((at as u32).to_le_bytes());
            body.extend(part.unwrap_or_default());
        }
        let mut data = vec![1, 0];
        data.extend(control.to_le_bytes());
        data.extend(positions);
        data.extend(body);
        data
    }
}

/// The error of the last function, or nothing if it has worked.
fn done(result: i32) -> io::Result<()> {
    match result {
        0 => Err(io::Error::last_os_error()),
        _ => Ok(()),
    }
}

/// A whole descriptor written as text (SDDL), only with the parts that are asked for.
pub fn to_text(data: &[u8], parts: u32) -> io::Result<String> {
    let (mut text, none) = (std::ptr::null_mut(), std::ptr::null_mut());
    // SAFETY: the descriptor is whole, and the text comes from the function and ends in a null.
    unsafe {
        done(ConvertSecurityDescriptorToStringSecurityDescriptorW(
            data.as_ptr(),
            1,
            parts,
            &mut text,
            none,
        ))?;
        let length = (0..).take_while(|&at| *text.add(at) != 0).count();
        let copy = String::from_utf16_lossy(std::slice::from_raw_parts(text, length));
        LocalFree(text.cast());
        Ok(copy)
    }
}

/// And the other way round.
pub fn from_text(text: &str) -> io::Result<Vec<u8>> {
    let (mut block, mut size) = (std::ptr::null_mut(), 0);
    // SAFETY: the text ends in a null, and the block has that size.
    unsafe {
        done(ConvertStringSecurityDescriptorToSecurityDescriptorW(
            wide(text).as_ptr(),
            1,
            &mut block,
            &mut size,
        ))?;
        let data = std::slice::from_raw_parts(block, size as usize).to_vec();
        LocalFree(block.cast());
        Ok(data)
    }
}
