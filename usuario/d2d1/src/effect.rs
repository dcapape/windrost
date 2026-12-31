//! Effects as objects (`ID2D1Effect`): what can be changed in each one (`ID2D1Properties`) and its
//! inputs. What each one does is in `effects`.

use crate::effects::{self, Call, Description, Property, Start};
use crate::error::{INVALID_PROPERTY, NO_SUBPROPERTIES, NOT_REGISTERED};
use crate::factory::nothing;
use crate::image::{self, Scene};
use crate::object::{Object, Table, query};
use crate::owned::{Owned, id_bytes};
use crate::picture::{Cells, Picture};
use crate::target::own_factory;
use crate::types::{EFFECT, IMAGE, PROPERTIES, RESOURCE, Rect};
use crate::{E_INVALIDARG, S_OK, give};
use alloc::vec::Vec;
use comun::user::Lock;

/// `D2D1_PROPERTY_TYPE`.
pub mod kind {
    pub const UNKNOWN: u32 = 0;
    pub const TEXT: u32 = 1;
    pub const YES_NO: u32 = 2;
    pub const NUMBER: u32 = 3;
    pub const INTEGER: u32 = 4;
    pub const FLOAT: u32 = 5;
    pub const TWO: u32 = 6;
    pub const THREE: u32 = 7;
    pub const FOUR: u32 = 8;
    pub const BYTES: u32 = 9;
    pub const OBJECT: u32 = 10;
    pub const CHOICE: u32 = 11;
    pub const LIST: u32 = 12;
    pub const ID: u32 = 13;
    pub const MATRIX: u32 = 14;
    pub const MATRIX_4X4: u32 = 16;
    pub const MATRIX_5X4: u32 = 17;
    pub const COLORS: u32 = 18;
}

/// The value of a property.
#[derive(Clone)]
pub enum Value {
    Bytes(Vec<u8>),
    Object(Owned),
}

impl Value {
    fn first(property: &Property) -> Self {
        let bytes = |all: &[u32]| all.iter().flat_map(|part| part.to_le_bytes()).collect();
        match property.start {
            Start::One(value) => Self::Bytes(bytes(&[value])),
            Start::Whole(all) => Self::Bytes(bytes(all)),
            Start::Parts(all) => Self::Bytes(all.iter().flat_map(|x| x.to_le_bytes()).collect()),
            Start::Nothing => Self::Object(Owned(0)),
        }
    }
}

struct State {
    values: Vec<Value>,
    inputs: Vec<Owned>,
    /// Whether the output is kept, and with how much precision: it is only remembered.
    hints: [u32; 2],
}

pub struct Data {
    factory: Owned,
    what: &'static Description,
    state: Lock<State>,
}

type Effect = Object<Data>;

static TABLE: Table<19> = Table([
    query_effect as *const (),
    Effect::add_reference as *const (),
    Effect::release as *const (),
    count as *const (),
    name as *const (),
    name_length as *const (),
    get_type as *const (),
    index as *const (),
    set_by_name as *const (),
    set as *const (),
    get_by_name as *const (),
    get as *const (),
    size as *const (),
    subproperties as *const (),
    set_input as *const (),
    set_input_count as *const (),
    input as *const (),
    input_count as *const (),
    output as *const (),
]);

/// The output of an effect, which is an image.
type Output = Object<Owned>;

static OUTPUT_TABLE: Table<4> = Table([
    query_output as *const (),
    Output::add_reference as *const (),
    Output::release as *const (),
    output_factory as *const (),
]);

/// Creates an effect. It is the context's function.
pub unsafe extern "system" fn create(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe {
        let Some(what) = effects::find(crate::object::guid(id)) else {
            return nothing(target, NOT_REGISTERED);
        };
        let state = State {
            values: what.own.iter().map(Value::first).collect(),
            inputs: alloc::vec![Owned(0); what.first_inputs as usize],
            hints: [0; 2],
        };
        let data = Data {
            factory: own_factory(this).clone(),
            what,
            state: Lock::new(state),
        };
        *target = Effect::create(&TABLE, data);
    }
    S_OK
}

/// The effect an image comes from.
pub unsafe fn of_output<'a>(object: u64) -> Option<&'a Data> {
    unsafe {
        let own = Output::is(object, &OUTPUT_TABLE);
        own.then(|| &Effect::at(Output::at(object).data.0).data)
    }
}

impl Data {
    fn with<T>(&self, scene: &Scene, make: impl FnOnce(&Call) -> Result<T, i32>) -> Result<T, i32> {
        let scene = scene.deeper()?;
        // The copies leave the lock free: the input can be another effect.
        let (values, inputs) = {
            let state = self.state.lock();
            (state.values.clone(), state.inputs.clone())
        };
        make(&Call {
            scene,
            values: &values,
            inputs: &inputs,
            what: self.what,
        })
    }

    pub fn bounds(&self, scene: &Scene) -> Result<Rect, i32> {
        let [x, y] = scene.scale;
        let bounds = self.with(scene, |call| Ok(call.plan()?.bounds))?;
        Ok(Rect {
            left: bounds.left / x,
            top: bounds.top / y,
            right: bounds.right / x,
            bottom: bounds.bottom / y,
        })
    }

    pub fn render(&self, cells: Cells, scene: &Scene) -> Result<Picture, i32> {
        self.with(scene, |call| {
            // Outside what it takes up there is nothing to compute.
            let plan = call.plan()?;
            let inside = image::outer(&plan.bounds).within(&cells);
            let made = match inside.is_empty() {
                true => Picture::new(inside),
                false => (plan.render)(inside)?,
            };
            if inside == cells {
                return Ok(made);
            }
            Ok(Picture::made(cells, |x, y| made.at(x, y)))
        })
    }
}

/// What one input takes up.
pub unsafe fn input_bounds(effect: u64, index: u32, scene: &Scene) -> Result<Rect, i32> {
    unsafe {
        if !Effect::is(effect, &TABLE) {
            return Err(E_INVALIDARG);
        }
        let own = &Effect::at(effect).data;
        own.with(scene, |call| call.input_bounds(index as usize))
    }
}

unsafe extern "system" fn query_effect(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe {
        if !target.is_null() && matches!(crate::object::guid(id), IMAGE | RESOURCE) {
            output(this, target);
            return S_OK;
        }
        query(this, id, target, &[PROPERTIES, EFFECT])
    }
}

unsafe extern "system" fn query_output(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[RESOURCE, IMAGE]) }
}

unsafe extern "system" fn output_factory(this: u64, target: *mut u64) {
    unsafe { give(&Effect::at(Output::at(this).data.0).data.factory, target) }
}

unsafe extern "system" fn output(this: u64, target: *mut u64) {
    unsafe { *target = Output::create(&OUTPUT_TABLE, Owned::new(this)) }
}

// --- The inputs ---

unsafe fn state<'a>(this: u64) -> comun::user::Guard<'a, State> {
    // SAFETY: the caller guarantees it.
    unsafe { &Effect::at(this).data }.state.lock()
}

unsafe extern "system" fn set_input(this: u64, index: u32, image: u64, _invalidate: i32) {
    unsafe {
        let image = image::kept(image).unwrap_or(Owned(0));
        // The previous one is released once outside the lock.
        let _before = state(this)
            .inputs
            .get_mut(index as usize)
            .map(|own| core::mem::replace(own, image));
    }
}

unsafe extern "system" fn set_input_count(this: u64, count: u32) -> i32 {
    /// More makes no sense.
    const MOST: u32 = 4096;
    unsafe {
        let what = Effect::at(this).data.what;
        if count < what.least_inputs || count > what.most_inputs || count > MOST {
            return E_INVALIDARG;
        }
        state(this).inputs.resize(count as usize, Owned(0));
    }
    S_OK
}

unsafe extern "system" fn input(this: u64, index: u32, target: *mut u64) {
    unsafe {
        let none = Owned(0);
        give(
            state(this).inputs.get(index as usize).unwrap_or(&none),
            target,
        );
    }
}

unsafe extern "system" fn input_count(this: u64) -> u32 {
    unsafe { state(this) }.inputs.len() as u32
}

// --- The properties ---

/// The ones they all have.
const SYSTEM: u32 = 0x8000_0000;
const COMMON: [(&str, u32); 10] = [
    ("CLSID", kind::ID),
    ("DisplayName", kind::TEXT),
    ("Author", kind::TEXT),
    ("Category", kind::TEXT),
    ("Description", kind::TEXT),
    ("Inputs", kind::LIST),
    ("Cached", kind::YES_NO),
    ("Precision", kind::CHOICE),
    ("MinInputs", kind::NUMBER),
    ("MaxInputs", kind::NUMBER),
];
const FIRST_HINT: u32 = SYSTEM + 6;

/// The name and the type of one.
fn known(what: &Description, index: u32) -> Option<(&'static str, u32)> {
    match index.checked_sub(SYSTEM) {
        Some(index) => COMMON.get(index as usize).copied(),
        None => what.own.get(index as usize).map(|own| (own.name, own.kind)),
    }
}

/// The value of a property, the way the program wants it.
fn read(this: &Data, index: u32) -> Option<Vec<u8>> {
    let number = |value: u32| value.to_le_bytes().to_vec();
    let text = |text: &str| {
        let units = text.encode_utf16().chain([0]);
        units.flat_map(u16::to_le_bytes).collect::<Vec<u8>>()
    };
    // What the histogram counts is computed on request.
    if this.what.name == "Histogram" && index == 2 {
        let all = this.with(&Scene::new([1.0; 2]), effects::histogram_of);
        let all = all.unwrap_or_default();
        return Some(all.iter().flat_map(|part| part.to_le_bytes()).collect());
    }
    let (state, what) = (this.state.lock(), this.what);
    Some(match index.checked_sub(SYSTEM) {
        None => match state.values.get(index as usize)? {
            Value::Bytes(bytes) => bytes.clone(),
            Value::Object(object) => {
                // It is given with another reference.
                let mut given = 0;
                // SAFETY: it is a live object, or none.
                unsafe { give(object, &mut given) };
                given.to_le_bytes().to_vec()
            }
        },
        Some(0) => id_bytes(what.id).to_vec(),
        Some(1) => text(what.name),
        Some(2) => text("windrost"),
        Some(3) => text(what.category),
        Some(4) => text(what.name),
        Some(5) => number(state.inputs.len() as u32),
        Some(6) => number(state.hints[0]),
        Some(7) => number(state.hints[1]),
        Some(8) => number(what.least_inputs),
        Some(9) => number(what.most_inputs),
        Some(_) => return None,
    })
}

unsafe fn what(this: u64) -> &'static Description {
    // SAFETY: the caller guarantees it.
    unsafe { Effect::at(this).data.what }
}

unsafe extern "system" fn count(this: u64) -> u32 {
    unsafe { what(this) }.own.len() as u32
}

unsafe extern "system" fn name(this: u64, index: u32, target: *mut u16, count: u32) -> i32 {
    unsafe {
        let Some((name, _)) = known(what(this), index) else {
            return INVALID_PROPERTY;
        };
        if count as usize <= name.len() {
            const TOO_SMALL: i32 = 0x8007_007A_u32 as i32;
            return TOO_SMALL;
        }
        for (at, unit) in name.encode_utf16().chain([0]).enumerate() {
            target.add(at).write(unit);
        }
    }
    S_OK
}

unsafe extern "system" fn name_length(this: u64, index: u32) -> u32 {
    let known = known(unsafe { what(this) }, index);
    known.map_or(0, |(name, _)| name.len() as u32)
}

unsafe extern "system" fn get_type(this: u64, index: u32) -> u32 {
    let known = known(unsafe { what(this) }, index);
    known.map_or(kind::UNKNOWN, |(_, kind)| kind)
}

unsafe extern "system" fn index(this: u64, name: *const u16) -> u32 {
    const NONE: u32 = u32::MAX;
    unsafe {
        let mut length = 0;
        while *name.add(length) != 0 {
            length += 1;
        }
        let wanted = core::slice::from_raw_parts(name, length);
        let is_it = |name: &str| name.encode_utf16().eq(wanted.iter().copied());
        let own = what(this).own.iter().position(|own| is_it(own.name));
        let system = || COMMON.iter().position(|(name, _)| is_it(name));
        match own {
            Some(at) => at as u32,
            None => system().map_or(NONE, |at| SYSTEM + at as u32),
        }
    }
}

unsafe extern "system" fn set_by_name(
    this: u64,
    name: *const u16,
    kind: u32,
    data: *const u8,
    size: u32,
) -> i32 {
    unsafe { set(this, index(this, name), kind, data, size) }
}

unsafe extern "system" fn set(this: u64, index: u32, kind: u32, data: *const u8, size: u32) -> i32 {
    unsafe {
        let Some((_, own)) = known(what(this), index) else {
            return INVALID_PROPERTY;
        };
        if kind != kind::UNKNOWN && kind != own || data.is_null() && size != 0 {
            return E_INVALIDARG;
        }
        let bytes = core::slice::from_raw_parts(if size == 0 { &0 } else { data }, size as usize);
        let hint = index.wrapping_sub(FIRST_HINT) as usize;
        if index >= SYSTEM {
            let Ok(value) = bytes.try_into().map(u32::from_le_bytes) else {
                return E_INVALIDARG;
            };
            return match state(this).hints.get_mut(hint) {
                Some(own) => {
                    *own = value;
                    S_OK
                }
                None => E_INVALIDARG,
            };
        }
        let property = &what(this).own[index as usize];
        if let Err(status) = property.check(bytes) {
            return status;
        }
        let value = match own {
            kind::OBJECT | kind::COLORS => {
                let Ok(object) = bytes.try_into().map(u64::from_le_bytes) else {
                    return E_INVALIDARG;
                };
                Value::Object(Owned::new(object))
            }
            _ => Value::Bytes(bytes.to_vec()),
        };
        // The previous one is released once outside the lock.
        let _before = core::mem::replace(&mut state(this).values[index as usize], value);
    }
    S_OK
}

unsafe extern "system" fn get_by_name(
    this: u64,
    name: *const u16,
    kind: u32,
    target: *mut u8,
    size: u32,
) -> i32 {
    unsafe { get(this, index(this, name), kind, target, size) }
}

unsafe extern "system" fn get(this: u64, index: u32, kind: u32, target: *mut u8, size: u32) -> i32 {
    unsafe {
        let Some((_, own)) = known(what(this), index) else {
            return INVALID_PROPERTY;
        };
        if kind != kind::UNKNOWN && kind != own || value_size(this, index) != size {
            return E_INVALIDARG;
        }
        if let Some(value) = read(&Effect::at(this).data, index) {
            core::ptr::copy_nonoverlapping(value.as_ptr(), target, value.len());
        }
    }
    S_OK
}

unsafe fn value_size(this: u64, index: u32) -> u32 {
    unsafe { size(this, index) }
}

unsafe extern "system" fn size(this: u64, index: u32) -> u32 {
    unsafe {
        let own = &Effect::at(this).data;
        if let Some(Value::Object(_)) = own.state.lock().values.get(index as usize) {
            return 8;
        }
        read(own, index).map_or(0, |value| value.len() as u32)
    }
}

/// The names of what can be chosen and the limits are not given.
unsafe extern "system" fn subproperties(this: u64, index: u32, target: *mut u64) -> i32 {
    unsafe {
        let is_known = known(what(this), index).is_some();
        nothing(
            target,
            if is_known {
                NO_SUBPROPERTIES
            } else {
                INVALID_PROPERTY
            },
        )
    }
}

// --- What the factory knows ---

/// `GetRegisteredEffects`.
pub unsafe extern "system" fn registered(
    _: u64,
    target: *mut [u8; 16],
    count: u32,
    returned: *mut u32,
    all: *mut u32,
) -> i32 {
    /// `HRESULT` of `ERROR_INSUFFICIENT_BUFFER`.
    const TOO_SMALL: i32 = 0x8007_007A_u32 as i32;
    unsafe {
        let own = effects::ALL;
        let given = if target.is_null() {
            0
        } else {
            own.len().min(count as usize)
        };
        for (at, effect) in own.iter().take(given).enumerate() {
            target.add(at).write(id_bytes(effect.id));
        }
        for (target, value) in [(returned, given), (all, own.len())] {
            if !target.is_null() {
                *target = value as u32;
            }
        }
        if !target.is_null() && given < own.len() {
            return TOO_SMALL;
        }
    }
    S_OK
}

/// `GetEffectProperties`: those of one, without creating it for use.
pub unsafe extern "system" fn properties(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe {
        let Some(what) = effects::find(crate::object::guid(id)) else {
            return nothing(target, NOT_REGISTERED);
        };
        let state = State {
            values: what.own.iter().map(Value::first).collect(),
            inputs: Vec::new(),
            hints: [0; 2],
        };
        let data = Data {
            factory: Owned::new(this),
            what,
            state: Lock::new(state),
        };
        *target = Effect::create(&TABLE, data);
    }
    S_OK
}
