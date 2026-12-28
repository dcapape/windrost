//! `ITypeInfo2`: a type of a library.
//!
//! Dual interfaces have two faces. The one that is always given is that of the names, which also
//! has the functions of its bases and where each one returns what it really gives; the other has
//! only its own, just as they have to be called.

use super::describe::{self, KindPart, TypePart, release_block};
use super::file::INVALID;
use super::library::{
    self, AS_INTERFACE, AllCustom, Place, give_all_custom, give_custom, help_file, model,
    number_of, resolve, translate,
};
use super::model::{Place as Stored, *};
use super::{
    DISPATCH, NO_FUNCTION, NO_NAME, NOT_A_MODULE, NOT_FOUND, Result, WRONG_KIND, compiler, give,
    give_text, invoke, status,
};
use crate::object::{Object, Table, interface, query, release};
use crate::variant::kind;
use crate::{E_INVALIDARG, S_OK};
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::ffi::c_char;

const TYPE_INFORMATION: u128 = interface(0x2_0401);
const TYPE_INFORMATION_2: u128 = interface(0x2_0412);

/// `HREFTYPE` of the other face of a dual interface. To ask for it, base number -1.
const OTHER_FACE: u32 = -2_i32 as u32;
const ASK_OTHER_FACE: u32 = -1_i32 as u32;

/// More consecutive bases than these means they go in circles.
const MOST_BASES: usize = 64;

crate::lazy::lazy! { c"ole32.dll":
    fn CoCreateInstance(
        class: *const Id, outer: u64, context: u32, id: *const u8, target: *mut u64
    ) -> i32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn LoadLibraryW(name: *const u16) -> u64;
    fn GetProcAddress(module: u64, name: *const c_char) -> u64;
}

pub struct Information {
    pub place: Place,
    /// Whether it is the interface face of a dual one.
    is_interface: bool,
}

impl Drop for Information {
    fn drop(&mut self) {
        // SAFETY: it is the reference taken when creating it.
        unsafe { release(self.place.owner) };
    }
}

/// A function that was found: of which type, which of its own and whether it is from a base.
pub struct Found {
    pub place: Place,
    pub index: usize,
    pub one: Arc<Type>,
    is_inherited: bool,
}

impl Found {
    pub fn function(&self) -> &Function {
        &self.one.functions[self.index]
    }
}

/// The interfaces one derives from and itself, from the first to the last.
pub unsafe fn chain(place: Place) -> Result<Vec<(Place, Arc<Type>)>> {
    let mut found = Vec::new();
    let mut place = place;
    loop {
        let one = unsafe { place.get() }?;
        let base = match one.which {
            which::INTERFACE | which::DISPATCH if found.len() < MOST_BASES => {
                one.bases.first().map(|base| base.number)
            }
            _ => None,
        };
        found.push((place, one));
        match base {
            Some(number) => place = unsafe { resolve(place.owner, number) }?,
            None => break,
        }
    }
    found.reverse();
    Ok(found)
}

/// A function as seen by whoever uses it by name: it returns what it would give in its last
/// argument, and does not receive the language.
fn by_name(one: &Function) -> Function {
    let mut seen = one.clone();
    seen.kind = how::FUNCTION_DISPATCH;
    if seen.returns == Kind::Simple(only::RESULT) {
        let last = seen.parameters.last();
        let given = match last.map(|last| (last.flags & how::RETURNED, &last.kind)) {
            Some((how::RETURNED, Kind::Pointer(inner))) => Some((**inner).clone()),
            _ => None,
        };
        if given.is_some() {
            seen.parameters.pop();
        }
        seen.returns = given.unwrap_or(Kind::Simple(only::VOID));
    }
    let visible = |one: &Parameter| one.flags & how::LANGUAGE == 0;
    seen.parameters.retain(visible);
    seen
}

impl Information {
    pub unsafe fn create(place: Place, is_interface: bool) -> u64 {
        unsafe { library::again(place.owner) };
        let data = Self {
            place,
            is_interface,
        };
        Object::create(&TABLE, data)
    }

    pub unsafe fn at<'a>(this: u64) -> &'a Self {
        // SAFETY: the caller guarantees it: it is one of these objects.
        unsafe { &Object::<Self>::at(this).data }
    }

    /// Whether it is one of these objects, and not someone else's `ITypeInfo`.
    pub unsafe fn is_own(object: u64) -> bool {
        // SAFETY: every object starts with the address of its table.
        unsafe { *(object as *const *const ()) == (&raw const TABLE).cast() }
    }

    /// Whether it is seen as a list of names without being saved that way.
    fn is_by_name(&self, one: &Type) -> bool {
        one.is_dual() && !self.is_interface
    }

    unsafe fn number_here(&self, owner: u64, number: u32) -> u32 {
        unsafe { translate(self.place.owner, owner, number) }
    }

    /// A function by its number in the list of this face.
    pub unsafe fn function(&self, index: usize) -> Result<Found> {
        let one = unsafe { self.place.get() }?;
        let types = match self.is_by_name(&one) {
            true => unsafe { chain(self.place) }?,
            false => alloc::vec![(self.place, one)],
        };
        let last = types.len() - 1;
        let mut left = index;
        for (at, (place, one)) in types.into_iter().enumerate() {
            if left < one.functions.len() {
                return Ok(Found {
                    place,
                    index: left,
                    one,
                    is_inherited: at != last,
                });
            }
            left -= one.functions.len();
        }
        Err(NOT_FOUND)
    }

    /// A function by its member number. Its own go before those of the bases.
    pub unsafe fn member(&self, fits: impl Fn(&Function) -> bool) -> Result<Found> {
        let types = unsafe { chain(self.place) }?;
        let last = types.len() - 1;
        for (at, (place, one)) in types.into_iter().enumerate().rev() {
            if let Some(index) = one.functions.iter().position(&fits) {
                return Ok(Found {
                    place,
                    index,
                    one,
                    is_inherited: at != last,
                });
            }
        }
        Err(NOT_FOUND)
    }

    /// As seen by whoever asks through this face.
    fn seen(&self, found: &Found) -> Result<Function> {
        let one = unsafe { self.place.get() }?;
        Ok(match self.is_by_name(&one) {
            true => by_name(found.function()),
            false => found.function().clone(),
        })
    }

    /// `FUNCDESC` of a function.
    pub unsafe fn describe(&self, found: &Found) -> Result<u64> {
        let seen = self.seen(found)?;
        // Those of the bases stay as they are in their library, even if it is a 32-bit one: that is
        // also what Windows does.
        let is_in_table = found.one.which == which::INTERFACE || found.one.is_dual();
        let place = match found.is_inherited {
            true => seen.place,
            false if !is_in_table => 0,
            false => unsafe { place_in_table(found.place.owner, seen.place) },
        };
        let name = |number| unsafe { self.number_here(found.place.owner, number) };
        Ok(describe::function(&seen, place, &name))
    }

    /// `VARDESC` of a variable.
    pub unsafe fn describe_variable(&self, one: &Type, index: usize) -> Result<u64> {
        let variable = one.variables.get(index).ok_or(NOT_FOUND)?;
        let offset = match variable.place {
            Stored::Offset(offset) if variable.storage == how::IN_INSTANCE => {
                let moved = unsafe { layout(self.place, one) }?;
                moved.map_or(offset, |moved| moved.offsets[index])
            }
            Stored::Offset(offset) => offset,
            Stored::Constant(_) => 0,
        };
        Ok(describe::variable(variable, offset, &|number| number))
    }
}

// --- 32-bit libraries ---
//
// The places and sizes they give are not those of a 64-bit program, where addresses take twice as
// much.

pub struct Layout {
    pub size: u32,
    pub align: u32,
    pub offsets: Vec<u32>,
}

/// What an address takes in a 64-bit program.
const ADDRESS: u32 = 8;

unsafe fn is_64(owner: u64) -> bool {
    unsafe { model(owner) }.system == SYSTEM_64
}

/// Where a function really is in the table.
pub unsafe fn place_in_table(owner: u64, place: u16) -> u16 {
    match unsafe { is_64(owner) } {
        true => place,
        false => place.saturating_mul(2),
    }
}

/// What a type takes and what it is aligned to, if an address takes that much.
pub unsafe fn measure(owner: u64, kind: &Kind, depth: usize, address: u32) -> Result<(u32, u32)> {
    if depth > MOST_BASES {
        return Err(INVALID);
    }
    let same = |size| (size, size);
    Ok(match kind {
        Kind::Simple(simple) => match *simple {
            kind::I1 | kind::UI1 => same(1),
            kind::I2 | kind::UI2 | kind::BOOL => same(2),
            kind::I4 | kind::UI4 | kind::R4 | kind::INT | kind::UINT | kind::ERROR => same(4),
            only::RESULT => same(4),
            kind::VARIANT => (8 + address * 2, 8),
            kind::DECIMAL => (16, 8),
            kind::R8 | kind::I8 | kind::UI8 | kind::CY | kind::DATE => same(8),
            _ => same(address),
        },
        Kind::Pointer(_) | Kind::List(_) => same(address),
        Kind::Table(inner, limits) => {
            let (size, align) = unsafe { measure(owner, inner, depth + 1, address) }?;
            let count = limits
                .iter()
                .fold(1_u32, |all, one| all.saturating_mul(one.0));
            (size.saturating_mul(count), align)
        }
        Kind::Named(number) => {
            let place = unsafe { resolve(owner, *number) }?;
            let one = unsafe { place.get() }?;
            match (one.which, &one.alias) {
                (which::ENUM, _) => same(4),
                (which::RECORD | which::UNION, _) => {
                    match unsafe { layout_at(place, &one, depth + 1) }? {
                        Some(layout) if address == ADDRESS => (layout.size, layout.align),
                        _ => (one.size, one.align.max(1) as u32),
                    }
                }
                (which::ALIAS, Some(alias)) => {
                    unsafe { measure(place.owner, alias, depth + 1, address) }?
                }
                _ => same(address),
            }
        }
    })
}

unsafe fn layout(place: Place, one: &Type) -> Result<Option<Layout>> {
    unsafe { layout_at(place, one, 0) }
}

/// What a structure from a 32-bit library looks like. In a 64-bit one it is already right.
unsafe fn layout_at(place: Place, one: &Type, depth: usize) -> Result<Option<Layout>> {
    let is_union = one.which == which::UNION;
    if unsafe { is_64(place.owner) } || !is_union && one.which != which::RECORD {
        return Ok(None);
    }
    // If tighter packing than normal was requested, it stays that way.
    const NORMAL: u16 = 4;
    let most = if one.align < NORMAL {
        one.align.max(1) as u32
    } else {
        ADDRESS
    };
    unsafe { arrange(place, one, most, ADDRESS, depth) }.map(Some)
}

/// Puts the fields of a structure one after another, or all in the same place if it is a union.
/// None is aligned to more than `most`.
pub unsafe fn arrange(
    place: Place,
    one: &Type,
    most: u32,
    address: u32,
    depth: usize,
) -> Result<Layout> {
    let is_union = one.which == which::UNION;
    let mut whole = Layout {
        size: 0,
        align: 1,
        offsets: Vec::new(),
    };
    for variable in &one.variables {
        let (size, align) = unsafe { measure(place.owner, &variable.kind, depth, address) }?;
        let align = align.min(most);
        let start = match is_union {
            true => 0,
            false => whole.size.next_multiple_of(align),
        };
        whole.offsets.push(start);
        whole.size = whole.size.max(start.saturating_add(size));
        whole.align = whole.align.max(align);
    }
    whole.size = whole.size.next_multiple_of(whole.align);
    Ok(whole)
}

/// Where each field is, if it is not where the library says.
pub unsafe fn offsets(place: Place, one: &Type) -> Result<Option<Vec<u32>>> {
    Ok(unsafe { layout(place, one) }?.map(|layout| layout.offsets))
}

/// What a type of this program takes.
pub unsafe fn size_and_align(place: Place, one: &Type) -> Result<(u32, u16)> {
    let is_64 = unsafe { is_64(place.owner) };
    Ok(match one.which {
        which::INTERFACE | which::DISPATCH | which::CLASS => {
            (ADDRESS, if is_64 { one.align } else { ADDRESS as u16 })
        }
        which::RECORD | which::UNION if !is_64 => {
            let layout = unsafe { layout(place, one) }?;
            layout.map_or((one.size, one.align), |one| (one.size, one.align as u16))
        }
        which::ALIAS if !is_64 => {
            let alias = one.alias.as_ref().ok_or(NOT_FOUND)?;
            let (size, align) = unsafe { measure(place.owner, alias, 0, ADDRESS) }?;
            (size, align as u16)
        }
        _ => (one.size, one.align),
    })
}

// --- The object ---

static TABLE: Table<37> = Table([
    query_interface as *const (),
    Object::<Information>::add_reference as *const (),
    Object::<Information>::release as *const (),
    attributes as *const (),
    get_compiler as *const (),
    get_function as *const (),
    get_variable as *const (),
    names as *const (),
    base as *const (),
    base_flags as *const (),
    ids_of_names as *const (),
    invoke as *const (),
    documentation as *const (),
    entry as *const (),
    named as *const (),
    address_of as *const (),
    create_instance as *const (),
    marshaling as *const (),
    container as *const (),
    release_part as *const (),
    release_part as *const (),
    release_part as *const (),
    get_which as *const (),
    get_flags as *const (),
    function_index as *const (),
    variable_index as *const (),
    custom as *const (),
    function_custom as *const (),
    parameter_custom as *const (),
    variable_custom as *const (),
    base_custom as *const (),
    more_documentation as *const (),
    all_custom as *const (),
    all_function_custom as *const (),
    all_parameter_custom as *const (),
    all_variable_custom as *const (),
    all_base_custom as *const (),
]);

unsafe extern "system" fn query_interface(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[TYPE_INFORMATION, TYPE_INFORMATION_2]) }
}

/// This object and the type it describes.
unsafe fn itself<'a>(this: u64) -> Result<(&'a Information, Arc<Type>)> {
    unsafe {
        let own = Information::at(this);
        Ok((own, own.place.get()?))
    }
}

/// Leaves an address in `target`, or zero and the error.
unsafe fn give_block(target: *mut u64, how: impl FnOnce() -> Result<u64>) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    let made = how();
    unsafe { *target = *made.as_ref().unwrap_or(&0) };
    status(made.map(|_| ()))
}

unsafe extern "system" fn attributes(this: u64, target: *mut u64) -> i32 {
    /// The table of `IDispatch`.
    const DISPATCH_TABLE: u16 = 7 * 8;
    let run = || unsafe {
        let (own, one) = itself(this)?;
        let library = model(own.place.owner);
        let is_by_name = own.is_by_name(&one);
        let (size, align) = size_and_align(own.place, &one)?;
        let functions = match is_by_name {
            true => chain(own.place)?
                .iter()
                .map(|one| one.1.functions.len())
                .sum(),
            false => one.functions.len(),
        };
        let which = match one.is_dual() && own.is_interface {
            true => which::INTERFACE,
            false => one.which,
        };
        let part = TypePart {
            id: one.id,
            language: library.language,
            reserved: 0,
            constructor: NIL,
            destructor: NIL,
            schema: 0,
            size,
            which,
            functions: functions as u16,
            variables: one.variables.len() as u16,
            bases: if is_by_name {
                1
            } else {
                one.bases.len() as u16
            },
            table_size: match which {
                which::DISPATCH => DISPATCH_TABLE,
                which::INTERFACE => place_in_table(own.place.owner, one.table_size),
                _ => 0,
            },
            align,
            flags: match is_by_name {
                true => one.flags & !flag::OLE,
                false => one.flags,
            } as u16,
            version: one.version,
            alias: KindPart { inner: 0, kind: 0 },
            old: [0; 2],
        };
        Ok(describe::attributes(part, one.alias.as_ref(), &|number| {
            number
        }))
    };
    unsafe { give_block(target, run) }
}

unsafe extern "system" fn release_part(_this: u64, block: u64) {
    unsafe { release_block(block) };
}

unsafe extern "system" fn get_compiler(this: u64, target: *mut u64) -> i32 {
    unsafe { give_block(target, || Ok(compiler::of_type(this))) }
}

unsafe extern "system" fn get_function(this: u64, index: u32, target: *mut u64) -> i32 {
    let run = || unsafe {
        let own = Information::at(this);
        own.describe(&own.function(index as usize)?)
    };
    unsafe { give_block(target, run) }
}

unsafe extern "system" fn get_variable(this: u64, index: u32, target: *mut u64) -> i32 {
    let run = || unsafe {
        let (own, one) = itself(this)?;
        own.describe_variable(&one, index as usize)
    };
    unsafe { give_block(target, run) }
}

unsafe extern "system" fn names(
    this: u64,
    id: i32,
    target: *mut *mut u16,
    room: u32,
    count: *mut u32,
) -> i32 {
    if target.is_null() || count.is_null() {
        return E_INVALIDARG;
    }
    let run = || unsafe {
        *count = 0;
        let (own, one) = itself(this)?;
        let mut found = Vec::new();
        // If the first leaves any without a name, the one that reads or writes the same thing may
        // have it.
        let is_named = |one: &Function| one.parameters.iter().all(|one| one.name.is_some());
        let complete = own.member(|one| one.id == id && is_named(one));
        match complete.or_else(|_| own.member(|one| one.id == id)) {
            Ok(member) => {
                let seen = own.seen(&member)?;
                found.extend(seen.name);
                let given = seen.parameters.into_iter().map_while(|one| one.name);
                found.extend(given);
            }
            Err(_) => {
                let variable = one.variables.iter().find(|one| one.id == id);
                found.extend(variable.ok_or(NOT_FOUND)?.name.clone());
            }
        }
        for (at, name) in found.iter().take(room as usize).enumerate() {
            target.add(at).write(super::bstr(Some(name))?);
            *count += 1;
        }
        Ok(())
    };
    status(run())
}

/// Where `IDispatch` is among the bases, with the number by which it is known here.
unsafe fn dispatch_base(own: &Information) -> Result<u32> {
    unsafe {
        let library = model(own.place.owner);
        if let Some(number) = library.dispatch {
            return Ok(number);
        }
        let types = chain(own.place)?;
        for pair in types.windows(2) {
            let [(place, base), (derived, one)] = pair else {
                continue;
            };
            if number_of(&base.id) == DISPATCH {
                if place.owner == own.place.owner {
                    return Ok(place.index as u32 * TYPE_SIZE);
                }
                return Ok(own.number_here(derived.owner, one.bases[0].number));
            }
        }
        Err(NOT_FOUND)
    }
}

unsafe extern "system" fn base(this: u64, index: u32, target: *mut u32) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    let run = || unsafe {
        let (own, one) = itself(this)?;
        *target = match index {
            ASK_OTHER_FACE if one.is_dual() => OTHER_FACE,
            0 if own.is_by_name(&one) => dispatch_base(own)?,
            _ => {
                let base = one.bases.get(index as usize).ok_or(NOT_FOUND)?;
                match one.which == which::INTERFACE || own.is_interface {
                    true => base.number | AS_INTERFACE,
                    false => base.number,
                }
            }
        };
        Ok(())
    };
    status(run())
}

unsafe extern "system" fn base_flags(this: u64, index: u32, target: *mut u32) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    let run = || unsafe {
        let (_, one) = itself(this)?;
        *target = one.bases.get(index as usize).ok_or(NOT_FOUND)?.flags;
        Ok(())
    };
    status(run())
}

unsafe extern "system" fn ids_of_names(
    this: u64,
    names: *const *const u16,
    count: u32,
    ids: *mut i32,
) -> i32 {
    if names.is_null() || ids.is_null() || count == 0 {
        return E_INVALIDARG;
    }
    unsafe {
        let ids = core::slice::from_raw_parts_mut(ids, count as usize);
        let names = core::slice::from_raw_parts(names, count as usize);
        ids.fill(NIL);
        let (own, one) = match itself(this) {
            Ok(found) => found,
            Err(error) => return error,
        };
        let name = crate::text(names[0]);
        let is_it = |own: &Option<Text>| own.as_ref().is_some_and(|own| is_same(own, name));
        let Ok(found) = own.member(|one| is_it(&one.name)) else {
            let variable = one.variables.iter().find(|one| is_it(&one.name));
            return match variable {
                Some(variable) => {
                    ids[0] = variable.id;
                    if count == 1 { S_OK } else { NO_NAME }
                }
                None => NO_NAME,
            };
        };
        ids[0] = found.function().id;
        // The arguments are named by their place, and the language is not set by the caller.
        let parameters = by_name(found.function()).parameters;
        let mut result = S_OK;
        for (id, &name) in ids.iter_mut().zip(names).skip(1) {
            let name = crate::text(name);
            let has = |one: &Parameter| one.name.as_ref().is_some_and(|own| is_same(own, name));
            match parameters.iter().position(has) {
                Some(at) => *id = at as i32,
                None => {
                    result = NO_NAME;
                    break;
                }
            }
        }
        result
    }
}

unsafe extern "system" fn invoke(
    this: u64,
    object: u64,
    member: i32,
    flags: u16,
    arguments: *mut invoke::Arguments,
    result: *mut [u64; 3],
    exception: *mut invoke::Exception,
    wrong: *mut u32,
) -> i32 {
    unsafe {
        let call = invoke::Call {
            object,
            member,
            flags,
            arguments,
            result,
            exception,
            wrong,
        };
        status(itself(this).and_then(|(own, _)| call.run(own)))
    }
}

/// The explanation of a member or, with `NIL`, that of the type.
unsafe fn help(this: u64, id: i32) -> Result<(Option<Text>, Help)> {
    unsafe {
        let (own, one) = itself(this)?;
        if id == NIL {
            return Ok((Some(one.name.clone()), one.help.clone()));
        }
        if let Ok(found) = own.member(|one| one.id == id) {
            let one = found.function();
            return Ok((one.name.clone(), one.help.clone()));
        }
        let variable = one.variables.iter().find(|one| one.id == id);
        let variable = variable.ok_or(NOT_FOUND)?;
        Ok((variable.name.clone(), variable.help.clone()))
    }
}

unsafe extern "system" fn documentation(
    this: u64,
    id: i32,
    name: *mut *mut u16,
    text: *mut *mut u16,
    topic: *mut u32,
    file: *mut *mut u16,
) -> i32 {
    let run = || unsafe {
        let (own_name, help) = help(this, id)?;
        give_text(name, own_name.as_deref())?;
        give_text(text, help.text.as_deref())?;
        give(topic, help.topic);
        let owner = Information::at(this).place.owner;
        give_text(file, help_file(owner).as_deref())
    };
    status(run())
}

unsafe extern "system" fn more_documentation(
    this: u64,
    id: i32,
    _language: u32,
    text: *mut *mut u16,
    number: *mut u32,
    file: *mut *mut u16,
) -> i32 {
    let run = || unsafe {
        let (_, help) = help(this, id)?;
        give_text(text, help.text.as_deref())?;
        give(number, help.text_number);
        let library = model(Information::at(this).place.owner);
        give_text(file, library.text_file.as_deref())
    };
    status(run())
}

/// The function of a module, with its DLL.
unsafe fn module_entry(this: u64, id: i32, how: u32) -> Result<(Option<Text>, Entry)> {
    unsafe {
        let (_, one) = itself(this)?;
        if one.which != which::MODULE {
            return Err(NOT_A_MODULE);
        }
        let fits = |one: &&Function| one.id == id && one.how & how != 0;
        let function = one.functions.iter().find(fits).ok_or(NOT_FOUND)?;
        let library = function.library.clone().or_else(|| one.library.clone());
        Ok((library, function.entry.clone().ok_or(NOT_FOUND)?))
    }
}

unsafe extern "system" fn entry(
    this: u64,
    id: i32,
    how: u32,
    library: *mut *mut u16,
    name: *mut *mut u16,
    number: *mut u16,
) -> i32 {
    let run = || unsafe {
        give(library, core::ptr::null_mut());
        give(name, core::ptr::null_mut());
        give(number, 0);
        let (own_library, entry) = module_entry(this, id, how)?;
        give_text(library, own_library.as_deref())?;
        match entry {
            Entry::Name(own) => give_text(name, Some(&own))?,
            Entry::Number(own) => give(number, own),
        }
        Ok(())
    };
    status(run())
}

unsafe extern "system" fn named(this: u64, number: u32, target: *mut u64) -> i32 {
    let run = || unsafe {
        let (own, one) = itself(this)?;
        if number == OTHER_FACE && one.is_dual() {
            return Ok(Information::create(own.place, !own.is_interface));
        }
        let place = resolve(own.place.owner, number)?;
        let is_interface = number & AS_INTERFACE != 0 && place.get()?.is_dual();
        Ok(Information::create(place, is_interface))
    };
    unsafe { give_block(target, run) }
}

unsafe extern "system" fn address_of(this: u64, id: i32, how: u32, target: *mut u64) -> i32 {
    let run = || unsafe {
        let (library, entry) = module_entry(this, id, how)?;
        let mut library = library.ok_or(NOT_FOUND)?;
        library.push(0);
        // It stays loaded: whoever asks for it is going to use the address.
        let module = LoadLibraryW(library.as_ptr());
        let address = match entry {
            _ if module == 0 => return Err(super::CANNOT_LOAD),
            Entry::Name(name) => {
                let mut name = encode(&name);
                name.push(0);
                GetProcAddress(module, name.as_ptr().cast())
            }
            Entry::Number(number) => {
                GetProcAddress(module, core::ptr::without_provenance(number as usize))
            }
        };
        if address == 0 {
            Err(NO_FUNCTION)
        } else {
            Ok(address)
        }
    };
    unsafe { give_block(target, run) }
}

unsafe extern "system" fn create_instance(
    this: u64,
    outer: u64,
    id: *const u8,
    target: *mut u64,
) -> i32 {
    const ANYWHERE: u32 = 0x15;
    let run = || unsafe {
        let (_, one) = itself(this)?;
        if one.which != which::CLASS {
            return Err(WRONG_KIND);
        }
        let mut object = 0;
        match CoCreateInstance(&one.id, outer, ANYWHERE, id, &mut object) {
            S_OK => Ok(object),
            error => Err(error),
        }
    };
    unsafe { give_block(target, run) }
}

/// The marshaling instructions of a member, which almost nobody sets.
unsafe extern "system" fn marshaling(this: u64, id: i32, target: *mut *mut u16) -> i32 {
    let run = || unsafe {
        give(target, core::ptr::null_mut());
        help(this, id).map(|_| ())
    };
    status(run())
}

unsafe extern "system" fn container(this: u64, target: *mut u64, index: *mut u32) -> i32 {
    unsafe {
        let place = Information::at(this).place;
        if !target.is_null() {
            *target = library::again(place.owner);
        }
        give(index, place.index as u32);
    }
    S_OK
}

unsafe extern "system" fn get_which(this: u64, target: *mut u32) -> i32 {
    let run = || unsafe {
        let (own, one) = itself(this)?;
        let which = match one.is_dual() && own.is_interface {
            true => which::INTERFACE,
            false => one.which,
        };
        give(target, which);
        Ok(())
    };
    status(run())
}

unsafe extern "system" fn get_flags(this: u64, target: *mut u32) -> i32 {
    status(unsafe { itself(this).map(|(_, one)| give(target, one.flags)) })
}

unsafe extern "system" fn function_index(this: u64, id: i32, how: u32, target: *mut u32) -> i32 {
    let run = || unsafe {
        let (_, one) = itself(this)?;
        let fits = |one: &Function| one.id == id && one.how & how != 0;
        let index = one.functions.iter().position(fits).ok_or(NOT_FOUND)?;
        give(target, index as u32);
        Ok(())
    };
    status(run())
}

unsafe extern "system" fn variable_index(this: u64, id: i32, target: *mut u32) -> i32 {
    let run = || unsafe {
        let (_, one) = itself(this)?;
        let index = one.variables.iter().position(|one| one.id == id);
        give(target, index.ok_or(NOT_FOUND)? as u32);
        Ok(())
    };
    status(run())
}

// --- Datos propios ---

/// What they are requested of: the type, a function, one of its arguments, a variable or a base.
enum Part {
    Whole,
    Function(u32),
    Parameter(u32, u32),
    Variable(u32),
    Base(u32),
}

unsafe fn custom_of(this: u64, part: Part) -> Result<Custom> {
    unsafe {
        let (own, one) = itself(this)?;
        Ok(match part {
            Part::Whole => one.custom.clone(),
            Part::Function(index) => own.function(index as usize)?.function().custom.clone(),
            Part::Parameter(index, at) => {
                let found = own.function(index as usize)?;
                let parameters = &found.function().parameters;
                let one = parameters.get(at as usize).ok_or(NOT_FOUND)?;
                one.custom.clone()
            }
            Part::Variable(index) => {
                let one = one.variables.get(index as usize).ok_or(NOT_FOUND)?;
                one.custom.clone()
            }
            // Only those of classes have them.
            Part::Base(_) if one.which != which::CLASS => return Err(NOT_FOUND),
            Part::Base(index) => {
                let one = one.bases.get(index as usize).ok_or(NOT_FOUND)?;
                one.custom.clone()
            }
        })
    }
}

unsafe fn one_custom(this: u64, part: Part, id: *const Id, target: *mut u8) -> i32 {
    match unsafe { custom_of(this, part) } {
        Ok(data) => unsafe { give_custom(&data, id, target) },
        Err(error) => error,
    }
}

unsafe fn every_custom(this: u64, part: Part, target: *mut AllCustom) -> i32 {
    match unsafe { custom_of(this, part) } {
        Ok(data) => unsafe { give_all_custom(&data, target) },
        Err(error) => error,
    }
}

unsafe extern "system" fn custom(this: u64, id: *const Id, target: *mut u8) -> i32 {
    unsafe { one_custom(this, Part::Whole, id, target) }
}

unsafe extern "system" fn all_custom(this: u64, target: *mut AllCustom) -> i32 {
    unsafe { every_custom(this, Part::Whole, target) }
}

unsafe extern "system" fn parameter_custom(
    this: u64,
    index: u32,
    at: u32,
    id: *const Id,
    target: *mut u8,
) -> i32 {
    unsafe { one_custom(this, Part::Parameter(index, at), id, target) }
}

unsafe extern "system" fn all_parameter_custom(
    this: u64,
    index: u32,
    at: u32,
    target: *mut AllCustom,
) -> i32 {
    unsafe { every_custom(this, Part::Parameter(index, at), target) }
}

macro_rules! custom_of {
    ($($one:ident $all:ident $part:ident;)*) => { $(
        unsafe extern "system" fn $one(
            this: u64, index: u32, id: *const Id, target: *mut u8
        ) -> i32 {
            unsafe { one_custom(this, Part::$part(index), id, target) }
        }

        unsafe extern "system" fn $all(this: u64, index: u32, target: *mut AllCustom) -> i32 {
            unsafe { every_custom(this, Part::$part(index), target) }
        }
    )* };
}

custom_of! {
    function_custom all_function_custom Function;
    variable_custom all_variable_custom Variable;
    base_custom all_base_custom Base;
}
