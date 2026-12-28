//! Calling a function of an object from what its library says about it: this is what almost every
//! `IDispatch` does. The arguments come as `VARIANT`; they are converted to the type each one asks
//! for, the missing ones are filled in and whatever it returns is collected.

use super::information::{Found, Information, chain, place_in_table};
use super::library::{Place, number_of, resolve};
use super::model::{Place as Stored, *};
use super::{DISPATCH, NO_MEMBER, Result, record};
use crate::call::invoke;
use crate::errors::exchange;
use crate::object::{UNKNOWN, method, release};
use crate::variant::{
    self, VariantChangeType, VariantClear, VariantCopy, content, follow, kind, kind_of,
};
use crate::{E_INVALIDARG, S_OK, TYPE_MISMATCH};
use alloc::boxed::Box;
use alloc::vec::Vec;
use core::ptr::null_mut;

const BAD_COUNT: i32 = 0x8002_000E_u32 as i32;
const NOT_OPTIONAL: i32 = 0x8002_000F_u32 as i32;
/// `DISP_E_PARAMNOTFOUND`: what an argument that is not given holds.
const NOT_GIVEN: u32 = 0x8002_0004;
/// `DISP_E_EXCEPTION`: the function has failed, and `EXCEPINFO` says why.
const EXCEPTION: i32 = 0x8002_0009_u32 as i32;
/// `DISP_E_NOTACOLLECTION`: there are not several to choose from.
const NOT_A_COLLECTION: i32 = 0x8002_0011_u32 as i32;
/// `DISPID_PROPERTYPUT`: the argument is the value being set.
const NEW_VALUE: i32 = -3;
/// `DISPID_VALUE`: what the object is if nothing in particular is asked for.
const VALUE: i32 = 0;

type Whole = [u64; 3];

/// `DISPPARAMS`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Arguments {
    values: *mut Whole,
    named: *const i32,
    count: u32,
    named_count: u32,
}

/// `EXCEPINFO`.
#[repr(C)]
pub struct Exception {
    code: u16,
    reserved: [u16; 3],
    source: *mut u16,
    description: *mut u16,
    file: *mut u16,
    topic: u64,
    more: u64,
    fill: u64,
    status: i32,
}

/// What `Invoke` receives.
pub struct Call {
    pub object: u64,
    pub member: i32,
    pub flags: u16,
    pub arguments: *mut Arguments,
    pub result: *mut Whole,
    pub exception: *mut Exception,
    pub wrong: *mut u32,
}

type Invoke = unsafe extern "system" fn(
    u64,
    i32,
    *const Id,
    u32,
    u16,
    *mut Arguments,
    *mut Whole,
    *mut Exception,
    *mut u32,
) -> i32;

/// How a piece of data is passed.
#[derive(Clone)]
enum Shape {
    /// One of those of `VARIANT`.
    Value(u16),
    /// The interface itself: what is passed is its address, which is an `Object`.
    Interface(Id, u16),
    Object(Id, u16),
    List(u16),
    Record(Place, u32),
    Reference(Box<Shape>),
}

impl Shape {
    /// The type it would have in a `VARIANT`.
    fn kind(&self) -> Option<u16> {
        Some(match self {
            Self::Value(only::VOID) => return None,
            Self::Value(simple) => *simple,
            Self::Object(_, kind) => *kind,
            Self::List(element) => kind::ARRAY | element,
            Self::Record(..) => only::RECORD,
            Self::Reference(inner) => kind::BY_REFERENCE | inner.kind()?,
            Self::Interface(..) => return None,
        })
    }
}

unsafe fn shape(owner: u64, of: &Kind, depth: usize) -> Result<Shape> {
    const DEEPEST: usize = 32;
    if depth > DEEPEST {
        return Err(TYPE_MISMATCH);
    }
    Ok(match of {
        Kind::Simple(simple) => match *simple {
            kind::INT => Shape::Value(kind::I4),
            kind::UINT => Shape::Value(kind::UI4),
            only::RESULT => Shape::Value(kind::ERROR),
            kind::UNKNOWN => Shape::Object(id_bytes(UNKNOWN), kind::UNKNOWN),
            kind::DISPATCH => Shape::Object(id_bytes(DISPATCH), kind::DISPATCH),
            simple @ (2..=21 | only::VOID) => Shape::Value(simple),
            _ => return Err(TYPE_MISMATCH),
        },
        Kind::Pointer(inner) => match unsafe { shape(owner, inner, depth + 1) }? {
            Shape::Interface(id, kind) => Shape::Object(id, kind),
            other => Shape::Reference(Box::new(other)),
        },
        Kind::List(inner) => {
            let inner = unsafe { shape(owner, inner, depth + 1) }?;
            Shape::List(inner.kind().ok_or(TYPE_MISMATCH)?)
        }
        Kind::Table(..) => return Err(TYPE_MISMATCH),
        Kind::Named(number) => {
            let place = unsafe { resolve(owner, *number) }?;
            let one = unsafe { place.get() }?;
            match (one.which, &one.alias) {
                (which::ENUM, _) => Shape::Value(kind::I4),
                (which::ALIAS, Some(alias)) => {
                    return unsafe { shape(place.owner, alias, depth + 1) };
                }
                (which::RECORD | which::UNION, _) => {
                    let size = unsafe { super::information::size_and_align(place, &one) }?.0;
                    Shape::Record(place, size)
                }
                (which::INTERFACE | which::DISPATCH, _) => {
                    let types = unsafe { chain(place) }.unwrap_or_default();
                    let is_dispatch = one.which == which::DISPATCH
                        || types.iter().any(|(_, one)| number_of(&one.id) == DISPATCH);
                    let kind = if is_dispatch {
                        kind::DISPATCH
                    } else {
                        kind::UNKNOWN
                    };
                    Shape::Interface(one.id, kind)
                }
                (which::CLASS, _) => {
                    // It is passed by its main interface.
                    const MAIN: u32 = 1;
                    const EVENTS: u32 = 2;
                    let is_main = |base: &&Base| base.flags & (MAIN | EVENTS) == MAIN;
                    let base = one.bases.iter().find(is_main).or(one.bases.first());
                    let number = base.ok_or(TYPE_MISMATCH)?.number;
                    return unsafe { shape(place.owner, &Kind::Named(number), depth + 1) };
                }
                _ => return Err(TYPE_MISMATCH),
            }
        }
    })
}

/// The reverse of `number_of`.
fn id_bytes(id: u128) -> Id {
    let mut bytes = id.to_be_bytes();
    bytes[..4].reverse();
    bytes[4..6].reverse();
    bytes[6..8].reverse();
    bytes
}

/// Asks an object for another of its interfaces.
unsafe fn ask(object: u64, id: &Id) -> Result<u64> {
    type Query = unsafe extern "system" fn(u64, *const Id, *mut u64) -> i32;
    let mut found = 0;
    match unsafe { method::<Query>(object, 0)(object, id, &mut found) } {
        S_OK => Ok(found),
        _ => Err(TYPE_MISMATCH),
    }
}

/// What has to be kept while the call lasts, and what has to be returned afterwards.
#[derive(Default)]
struct Frame {
    values: Vec<u64>,
    /// Places the arguments point to.
    // Each one stays in its place: the arguments hold addresses of them.
    #[allow(clippy::vec_box)]
    cells: Vec<Box<Whole>>,
    /// Values converted here, which have to be released.
    owned: Vec<Whole>,
    /// Those the function changes and that were not already in the type it wants: the place, its
    /// type and the argument where it is expected.
    back: Vec<(usize, u16, *const u8)>,
}

impl Drop for Frame {
    fn drop(&mut self) {
        for value in &mut self.owned {
            // SAFETY: they were made here.
            unsafe { VariantClear((&raw mut *value).cast()) };
        }
    }
}

const fn missing() -> Whole {
    [kind::ERROR as u64, NOT_GIVEN as u64, 0]
}

/// Whether it is an argument that has been left blank.
unsafe fn is_missing(argument: *const u8) -> bool {
    unsafe { kind_of(argument) == kind::ERROR && content::<u32>(argument) == NOT_GIVEN }
}

impl Frame {
    /// A new place, and its address.
    fn cell(&mut self, value: Whole) -> u64 {
        self.cells.push(Box::new(value));
        let cell: *mut Whole = &mut **self.cells.last_mut().unwrap();
        cell as u64
    }

    /// What has to be passed to give that argument in that way.
    unsafe fn give(&mut self, shape: &Shape, argument: *const u8, flags: u16) -> Result<u64> {
        unsafe {
            Ok(match shape {
                Shape::Value(kind::VARIANT) => {
                    let whole = argument.cast::<Whole>();
                    let is_other = kind_of(argument) == kind::VARIANT | kind::BY_REFERENCE;
                    let value = if is_other {
                        follow(argument)?
                    } else {
                        whole.read()
                    };
                    self.cell(value)
                }
                Shape::Value(wanted) => {
                    let mut value = follow(argument)?;
                    let start = (&raw const value).cast::<u8>();
                    if kind_of(start) != *wanted {
                        value = [0; 3];
                        let target = (&raw mut value).cast();
                        let done = VariantChangeType(target, argument, 0, *wanted);
                        if done != S_OK {
                            return Err(done);
                        }
                        self.owned.push(value);
                    }
                    match *wanted {
                        // It does not fit: its address goes.
                        kind::DECIMAL => self.cell(value),
                        _ => value[1],
                    }
                }
                Shape::Object(id, wanted) => {
                    let value = follow(argument)?;
                    let given = value[0] as u16;
                    if !matches!(given, kind::UNKNOWN | kind::DISPATCH) {
                        return Err(TYPE_MISMATCH);
                    }
                    let is_plain = number_of(id) == UNKNOWN
                        || number_of(id) == DISPATCH && given == kind::DISPATCH;
                    if value[1] == 0 || is_plain {
                        return Ok(value[1]);
                    }
                    let found = ask(value[1], id)?;
                    self.owned.push([*wanted as u64, found, 0]);
                    found
                }
                Shape::List(element) => {
                    let value = follow(argument)?;
                    if value[0] as u16 != kind::ARRAY | element {
                        return Err(TYPE_MISMATCH);
                    }
                    value[1]
                }
                Shape::Record(_, size) => {
                    let value = follow(argument)?;
                    if value[0] as u16 != only::RECORD {
                        return Err(TYPE_MISMATCH);
                    }
                    let mut small = 0_u64;
                    match size {
                        1 | 2 | 4 | 8 => {
                            let from = value[1] as *const u8;
                            (&raw mut small)
                                .cast::<u8>()
                                .copy_from_nonoverlapping(from, *size as usize);
                            small
                        }
                        _ => value[1],
                    }
                }
                Shape::Reference(inner) => self.reference(inner, argument, flags)?,
                Shape::Interface(..) => return Err(TYPE_MISMATCH),
            })
        }
    }

    /// The same for one that is passed by address.
    unsafe fn reference(&mut self, inner: &Shape, argument: *const u8, flags: u16) -> Result<u64> {
        unsafe {
            let given = kind_of(argument);
            let wanted = inner.kind().ok_or(TYPE_MISMATCH)?;
            let is_reference = given & kind::BY_REFERENCE != 0;
            if is_reference && given == wanted | kind::BY_REFERENCE {
                return Ok(content(argument));
            }
            if wanted == kind::VARIANT {
                return Ok(argument as u64);
            }
            if wanted == only::RECORD {
                let value = follow(argument)?;
                return match value[0] as u16 == only::RECORD {
                    true => Ok(value[1]),
                    false => Err(TYPE_MISMATCH),
                };
            }
            // Inside another `VARIANT` that is already of the type.
            if given == kind::VARIANT | kind::BY_REFERENCE {
                let other: *const u8 = content(argument);
                if !other.is_null() && kind_of(other) == wanted {
                    return Ok(other as u64 + 8);
                }
            }
            let is_out = flags & how::OUT != 0;
            const IN: u16 = 1;
            let value = match self.give(inner, argument, flags) {
                Ok(value) => value,
                // What only comes out need not be valid as input.
                Err(_) if is_out && flags & IN == 0 => 0,
                Err(error) => return Err(error),
            };
            let cell = self.cell([value, 0, 0]);
            if is_out && is_reference {
                self.back.push((self.cells.len() - 1, wanted, argument));
            }
            Ok(cell)
        }
    }

    /// Takes whatever has changed to where the caller expects it.
    unsafe fn finish(&mut self) {
        for (cell, given, argument) in core::mem::take(&mut self.back) {
            let mut value = [given as u64, self.cells[cell][0], 0];
            let source = (&raw mut value).cast::<u8>();
            unsafe {
                let target: *mut u8 = content(argument);
                let wanted = kind_of(argument) & !kind::BY_REFERENCE;
                if wanted == kind::VARIANT {
                    VariantCopy(target, source);
                    continue;
                }
                let mut new = [0; 3];
                let changed = (&raw mut new).cast::<u8>();
                let size = variant::size_of_kind(wanted);
                if let (S_OK, Some(size)) = (VariantChangeType(changed, source, 0, wanted), size) {
                    target.copy_from_nonoverlapping(changed.add(8), size);
                }
            }
        }
    }
}

/// Leaves in `EXCEPINFO` what the object has explained.
unsafe fn explain(target: *mut Exception, status: i32) {
    type GetText = unsafe extern "system" fn(u64, *mut *mut u16) -> i32;
    type GetTopic = unsafe extern "system" fn(u64, *mut u64) -> i32;
    let error = exchange(0);
    unsafe {
        if !target.is_null() {
            let mut new = Exception {
                code: 0,
                reserved: [0; 3],
                source: null_mut(),
                description: null_mut(),
                file: null_mut(),
                topic: 0,
                more: 0,
                fill: 0,
                status,
            };
            if error != 0 {
                method::<GetText>(error, 4)(error, &mut new.source);
                method::<GetText>(error, 5)(error, &mut new.description);
                method::<GetText>(error, 6)(error, &mut new.file);
                method::<GetTopic>(error, 7)(error, &mut new.topic);
            }
            target.write(new);
        }
        release(error);
    }
}

impl Call {
    unsafe fn given(&self) -> Arguments {
        const NONE: Arguments = Arguments {
            values: null_mut(),
            named: core::ptr::null(),
            count: 0,
            named_count: 0,
        };
        unsafe { self.arguments.as_ref() }.copied().unwrap_or(NONE)
    }

    /// Leaves it to the object, which is the one that knows.
    unsafe fn forward(&self, object: u64, member: i32) -> Result<()> {
        if object == 0 {
            return Err(E_INVALIDARG);
        }
        let done = unsafe {
            method::<Invoke>(object, 6)(
                object,
                member,
                &NO_ID,
                0,
                self.flags,
                self.arguments,
                self.result,
                self.exception,
                self.wrong,
            )
        };
        super::status_to_result(done)
    }

    pub unsafe fn run(&self, own: &Information) -> Result<()> {
        unsafe {
            let how = self.flags as u32;
            let fits = |one: &Function| one.id == self.member && one.how & how != 0;
            let found = match own.member(fits) {
                Ok(found) => found,
                Err(_) => return self.variable(own),
            };
            match found.function().kind {
                how::FUNCTION_DISPATCH => self.forward(self.object, self.member),
                how::FUNCTION_STATIC => Err(NO_MEMBER),
                _ if self.object == 0 => Err(E_INVALIDARG),
                _ => self.function(&found),
            }
        }
    }

    unsafe fn variable(&self, own: &Information) -> Result<()> {
        unsafe {
            let one = own.place.get()?;
            let variable = one.variables.iter().find(|one| one.id == self.member);
            let variable = variable.ok_or(NO_MEMBER)?;
            match &variable.place {
                Stored::Constant(value) if self.flags as u32 & how::GET != 0 => {
                    super::give(self.result, value.variant()?);
                    Ok(())
                }
                _ if variable.storage == how::VARIABLE_DISPATCH => {
                    self.forward(self.object, self.member)
                }
                _ => Err(NO_MEMBER),
            }
        }
    }

    /// Which of the given arguments that is.
    unsafe fn find(&self, given: &Arguments, at: usize, is_new_value: bool) -> Option<usize> {
        let (count, named) = (given.count as usize, given.named_count as usize);
        let by_name = |id: i32| (0..named).find(|&one| unsafe { *given.named.add(one) } == id);
        // They go from last to first.
        let by_place = || (at < count - named).then(|| count - 1 - at);
        match is_new_value {
            true => by_name(NEW_VALUE).or_else(by_place),
            false => by_place().or_else(|| by_name(at as i32)),
        }
    }

    unsafe fn function(&self, found: &Found) -> Result<()> {
        let one = found.function();
        let owner = found.place.owner;
        let given = unsafe { self.given() };
        if given.named_count > given.count {
            return Err(BAD_COUNT);
        }
        let is_visible = |one: &Parameter| one.flags & (how::LANGUAGE | how::RETURNED) == 0;
        let visible = one.parameters.iter().filter(|one| is_visible(one)).count();
        let by_place = (given.count - given.named_count) as usize;
        // With -1, the last one is a list with all that remain.
        let has_rest = one.optional == -1 && visible > 0;
        if by_place > visible && !has_rest {
            let has_value = visible == 0 && one.how & how::GET != 0;
            return match has_value {
                true => unsafe { self.through_value(found) },
                false => Err(BAD_COUNT),
            };
        }
        let is_put = one.how & (how::PUT | how::PUT_REFERENCE) != 0;
        // Each name has to belong to some argument, and the value being set has to say that it is.
        let mut names = (0..given.named_count as usize).map(|at| unsafe { *given.named.add(at) });
        let is_known = |id: i32| is_put && id == NEW_VALUE || (0..visible as i32).contains(&id);
        if !names.clone().all(is_known) || is_put && !names.any(|id| id == NEW_VALUE) {
            return Err(NOT_GIVEN as i32);
        }
        let mut frame = Frame::default();
        frame.values.push(self.object);
        let returned = unsafe { shape(owner, &one.returns, 0) }?;
        // What does not fit in a register is left where it is told, ahead of everything else.
        let is_large = matches!(returned, Shape::Value(kind::VARIANT | kind::DECIMAL));
        let mut result = None;
        if is_large {
            let cell = frame.cell([0; 3]);
            frame.values.push(cell);
            result = Some((cell, returned.clone()));
        }
        let mut rest = Rest(null_mut());
        let mut seen = 0;
        for parameter in &one.parameters {
            let value = if parameter.flags & how::LANGUAGE != 0 {
                // The caller does not say it: the library's one.
                unsafe { super::library::model(owner) }.language as u64
            } else if parameter.flags & how::RETURNED != 0 {
                let Shape::Reference(inner) = unsafe { shape(owner, &parameter.kind, 0) }? else {
                    return Err(TYPE_MISMATCH);
                };
                let cell = match &*inner {
                    Shape::Record(place, _) => unsafe { record::create(*place) }?,
                    _ => frame.cell([0; 3]),
                };
                result = Some((cell, *inner));
                cell
            } else {
                seen += 1;
                let at = seen - 1;
                let is_last = seen == visible;
                if is_last && has_rest {
                    let from = given.count as usize - given.named_count as usize;
                    rest = unsafe { Rest::collect(&given, at.min(from)) }?;
                    let is_reference = matches!(parameter.kind, Kind::Pointer(_));
                    let list = rest.0 as u64;
                    if is_reference {
                        frame.cell([list, 0, 0])
                    } else {
                        list
                    }
                } else {
                    let index = unsafe { self.find(&given, at, is_put && is_last) };
                    let is_optional = parameter.flags & (how::OPTIONAL | how::HAS_DEFAULT) != 0
                        || at + one.optional.max(0) as usize >= visible;
                    unsafe { self.argument(&mut frame, owner, parameter, index, is_optional) }?
                }
            };
            frame.values.push(value);
        }
        let mut answer = [0; 2];
        unsafe {
            release(exchange(0));
            let table = *(self.object as *const u64);
            let place = place_in_table(owner, one.place) as u64;
            let function = *((table + place) as *const u64);
            invoke(
                function,
                frame.values.as_ptr(),
                frame.values.len(),
                &mut answer,
            );
            frame.finish();
        }
        drop(rest);
        if one.returns == Kind::Simple(only::RESULT) {
            let status = answer[0] as i32;
            if status < 0 {
                unsafe { explain(self.exception, status) };
                return Err(EXCEPTION);
            }
        } else if let (None, Some(kind)) = (&result, returned.kind()) {
            let is_real = matches!(kind, kind::R4 | kind::R8 | kind::DATE);
            let cell = frame.cell([answer[is_real as usize], 0, 0]);
            result = Some((cell, returned));
        }
        if let Some((cell, shape)) = result {
            unsafe { self.answer(cell, &shape) }?;
        } else if !self.result.is_null() {
            unsafe { *self.result = [0; 3] };
        }
        Ok(())
    }

    /// An argument, or its value if it is not given.
    unsafe fn argument(
        &self,
        frame: &mut Frame,
        owner: u64,
        parameter: &Parameter,
        index: Option<usize>,
        is_optional: bool,
    ) -> Result<u64> {
        unsafe {
            let shape = shape(owner, &parameter.kind, 0)?;
            let given = self.given();
            if let Some(index) = index {
                let argument = given.values.add(index).cast::<u8>().cast_const();
                let takes_any = match &shape {
                    Shape::Reference(inner) => inner.kind() == Some(kind::VARIANT),
                    shape => shape.kind() == Some(kind::VARIANT),
                };
                let is_blank = is_missing(argument);
                if is_blank && !is_optional && !takes_any {
                    super::give(self.wrong, index as u32);
                    return Err(NOT_OPTIONAL);
                }
                if !is_blank || takes_any && parameter.default.is_none() {
                    return frame
                        .give(&shape, argument, parameter.flags)
                        .inspect_err(|_| super::give(self.wrong, index as u32));
                }
            }
            if let Some(default) = &parameter.default {
                let value = default.variant()?;
                frame.owned.push(value);
                let kept = frame.cell(value);
                return frame.give(&shape, kept as *const u8, parameter.flags);
            }
            if !is_optional {
                return Err(BAD_COUNT);
            }
            Ok(match shape {
                Shape::Value(kind::VARIANT) => frame.cell(missing()),
                Shape::Reference(inner) if inner.kind() == Some(kind::VARIANT) => {
                    frame.cell(missing())
                }
                Shape::Value(kind::DECIMAL) | Shape::Reference(_) => frame.cell([0; 3]),
                _ => 0,
            })
        }
    }

    /// Leaves what the function has returned where the caller wants it.
    unsafe fn answer(&self, cell: u64, shape: &Shape) -> Result<()> {
        unsafe {
            let mut value = match shape {
                Shape::Value(kind::VARIANT) => *(cell as *const Whole),
                Shape::Value(kind::DECIMAL) => {
                    let [first, second, _] = *(cell as *const Whole);
                    [first & !0xFFFF | kind::DECIMAL as u64, second, 0]
                }
                Shape::Record(place, _) => {
                    [only::RECORD as u64, cell, record::information(*place)?]
                }
                shape => {
                    let kind = shape.kind().unwrap_or(kind::EMPTY);
                    [kind as u64, *(cell as *const u64), 0]
                }
            };
            match self.result.is_null() {
                true => _ = VariantClear((&raw mut value).cast()),
                false => *self.result = value,
            }
        }
        Ok(())
    }

    /// A property without arguments that is asked for with them: they are for what it holds.
    unsafe fn through_value(&self, found: &Found) -> Result<()> {
        let mut object = [0; 3];
        let mut none = Arguments {
            values: null_mut(),
            named: core::ptr::null(),
            count: 0,
            named_count: 0,
        };
        let first = Call {
            arguments: &mut none,
            result: &mut object,
            ..*self
        };
        unsafe {
            first.function(found)?;
            let done = match object[0] as u16 {
                kind::DISPATCH => self.forward(object[1], VALUE),
                kind if kind & kind::ARRAY != 0 => self.element(object[1], kind & !kind::ARRAY),
                _ => Err(NOT_A_COLLECTION),
            };
            VariantClear((&raw mut object).cast());
            done
        }
    }
}

impl Call {
    /// The element of a list that the arguments say.
    unsafe fn element(&self, list: u64, kind: u16) -> Result<()> {
        let given = unsafe { self.given() };
        let mut places = Vec::new();
        for at in (0..given.count as usize).rev() {
            let mut place: Whole = [0; 3];
            // SAFETY: there are as many arguments as they say.
            let done = unsafe {
                let argument = given.values.add(at).cast::<u8>();
                VariantChangeType((&raw mut place).cast(), argument, 0, kind::I4)
            };
            super::status_to_result(done)?;
            places.push(place[1] as i32);
        }
        let array = list as *const crate::array::Array;
        if unsafe { crate::array::SafeArrayGetDim(array) } as usize != places.len() {
            return Err(BAD_COUNT);
        }
        let mut value: Whole = [0; 3];
        let start = (&raw mut value).cast::<u8>();
        unsafe {
            let target = if kind == kind::VARIANT {
                start
            } else {
                start.add(8)
            };
            let done = crate::array::SafeArrayGetElement(array, places.as_ptr(), target);
            super::status_to_result(done)?;
            if kind != kind::VARIANT {
                value[0] = kind as u64;
            }
            match self.result.is_null() {
                true => _ = VariantClear((&raw mut value).cast()),
                false => *self.result = value,
            }
        }
        Ok(())
    }
}

/// The remaining arguments, in a list.
struct Rest(*mut crate::array::Array);

impl Drop for Rest {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: it was made here.
            unsafe { crate::array::SafeArrayDestroy(self.0) };
        }
    }
}

impl Rest {
    unsafe fn collect(given: &Arguments, from: usize) -> Result<Self> {
        use crate::array::{SafeArrayCreateVector, SafeArrayPutElement};
        unsafe {
            let count = (given.count - given.named_count) as usize - from;
            let list = SafeArrayCreateVector(kind::VARIANT, 0, count as u32);
            if list.is_null() {
                return Err(crate::E_OUTOFMEMORY);
            }
            let rest = Self(list);
            for at in 0..count {
                let argument = given.values.add(given.count as usize - 1 - from - at);
                let done = SafeArrayPutElement(list, &(at as i32), argument.cast());
                if done != S_OK {
                    return Err(done);
                }
            }
            Ok(rest)
        }
    }
}
