//! `D3DReflect`: the objects that tell what a compiled shader needs.
//!
//! What each question reads follows `d3dcompiler/reflect.rs` of WIE; here they are real objects with
//! their function tables. The structures are those of `d3d11shader.h`.

use crate::chunks::{self, Definitions, Element};
use crate::object::{self, Object, Table};
use alloc::boxed::Box;
use alloc::vec::Vec;
use core::ffi::c_char;
use core::ptr::null;

const S_OK: i32 = 0;
const S_FALSE: i32 = 1;
const E_FAIL: i32 = 0x8000_4005_u32 as i32;
const E_INVALIDARG: i32 = 0x8007_0057_u32 as i32;

/// `IID_ID3D11ShaderReflection`, that of `d3dcompiler_43.dll` and that of Direct3D 12.
const REFLECTION: u128 = 0x8D536CA1_0CCA_4956_A837_786963755584;
const OLD_REFLECTION: u128 = 0x0A233719_3960_4578_9D7C_203B8B1D9CC1;
const NEW_REFLECTION: u128 = 0x5A58797D_A72C_478D_8BA2_EFC6B0EFE88E;

type Text = *const c_char;

/// What is known of a shader. The texts are inside `bytes`, which never moves.
struct Shader {
    /// Kept because the names point to it.
    #[allow(dead_code)]
    bytes: Box<[u8]>,
    /// The interface that was asked for.
    id: u128,
    version: u32,
    flags: u32,
    creator: Text,
    statistics: Vec<u32>,
    inputs: Vec<(Text, Element)>,
    outputs: Vec<(Text, Element)>,
    patches: Vec<(Text, Element)>,
    bindings: Vec<(Text, chunks::Binding)>,
    #[allow(clippy::vec_box)]
    buffers: Vec<Box<Buffer>>,
    #[allow(clippy::vec_box)] // They are pointed to, so they cannot move.
    types: Vec<Box<Type>>,
    threads: [u32; 3],
    needs: u64,
    level: u32,
}

/// `ID3D11ShaderReflectionConstantBuffer`. It has no reference count: it lives as long as the shader.
#[repr(C)]
struct Buffer {
    table: &'static Table<3>,
    /// The one that is given when the question has no answer does not have it.
    known: Option<(Text, chunks::Buffer)>,
    #[allow(clippy::vec_box)]
    variables: Vec<Box<Variable>>,
}

/// `ID3D11ShaderReflectionVariable`.
#[repr(C)]
struct Variable {
    table: &'static Table<4>,
    known: Option<(Text, chunks::Variable)>,
    value: *const u8,
    ty: *const Type,
    buffer: *const Buffer,
    /// Its register, for textures and samplers.
    slot: Option<u32>,
}

/// `ID3D11ShaderReflectionType`.
#[repr(C)]
struct Type {
    table: &'static Table<11>,
    known: Option<(Text, chunks::Type)>,
    /// Inside its structure.
    offset: u32,
    /// Where it is described: two that share it are the same type.
    place: *const u8,
    members: Vec<(Text, *const Type)>,
}

struct Shared<T>(T);
// SAFETY: nobody changes them.
unsafe impl<T> Sync for Shared<T> {}

static NO_TYPE: Shared<Type> = Shared(Type {
    table: &TYPE,
    known: None,
    offset: 0,
    place: null(),
    members: Vec::new(),
});
static NO_VARIABLE: Shared<Variable> = Shared(Variable {
    table: &VARIABLE,
    known: None,
    value: null(),
    ty: &NO_TYPE.0,
    buffer: &NO_BUFFER.0,
    slot: None,
});
static NO_BUFFER: Shared<Buffer> = Shared(Buffer {
    table: &BUFFER,
    known: None,
    variables: Vec::new(),
});

/// The reflection of a shader, with the interface that is asked for.
pub unsafe fn create(bytes: &[u8], id: *const u8, target: *mut u64) -> i32 {
    // SAFETY: the caller guarantees the pointers.
    unsafe {
        *target = 0;
        let id = object::guid(id);
        if ![REFLECTION, OLD_REFLECTION, NEW_REFLECTION, object::UNKNOWN].contains(&id) {
            return E_INVALIDARG;
        }
        match read(bytes.into(), id) {
            Some(shader) => *target = Object::create(&SHADER, shader),
            None => return E_INVALIDARG,
        }
    }
    S_OK
}

fn read(bytes: Box<[u8]>, id: u128) -> Option<Shader> {
    // SAFETY: `bytes` goes with the shader and does not change or move.
    let fixed: &'static [u8] = unsafe { &*(&raw const *bytes) };
    let chunks = chunks::open(fixed)?;
    let program = chunks::find(&chunks, &chunks::PROGRAMS)?;
    let words = chunks::Data(program.data);
    let signature = |tags: &[chunks::Tag]| {
        let mut list = Vec::new();
        if let Some(chunk) = chunks::find(&chunks, tags) {
            let data = chunks::Data(chunk.data);
            let all = chunks::signature(&chunk).into_iter();
            list.extend(all.map(|one| (text(data, one.name), one)));
        }
        list
    };
    let statistics = chunks::find(&chunks, &[*b"STAT"]).map_or(&[][..], |chunk| chunk.data);
    let statistics = statistics.chunks_exact(4);
    let needs =
        chunks::find(&chunks, &[*b"SFI0"]).and_then(|chunk| chunks::Data(chunk.data).word(0));
    let version = words.word(0)?;
    let is_old = chunks::find(&chunks, &[*b"Aon9"]).is_some();
    let mut shader = Shader {
        id,
        version,
        flags: 0,
        creator: c"".as_ptr(),
        statistics: statistics
            .map(|one| u32::from_le_bytes([one[0], one[1], one[2], one[3]]))
            .collect(),
        inputs: signature(&chunks::INPUTS),
        outputs: signature(&chunks::OUTPUTS),
        patches: signature(&chunks::PATCHES),
        bindings: Vec::new(),
        buffers: Vec::new(),
        types: Vec::new(),
        threads: threads(words),
        needs: needs.unwrap_or(0) as u64,
        level: match (version >> 4 & 15, version & 15) {
            _ if is_old => 0x9100,
            (4, 0) => 0xA000,
            (4, _) => 0xA100,
            _ => 0xB000,
        },
        bytes,
    };
    if let Some(chunk) = chunks::find(&chunks, &[*b"RDEF"]) {
        shader.describe(chunks::definitions(chunk.data)?);
    }
    Some(shader)
}

/// `dcl_thread_group`.
fn threads(program: chunks::Data) -> [u32; 3] {
    if let Some(at) = chunks::declaration(program, 155) {
        return [1, 2, 3].map(|place| program.word((at + place) * 4).unwrap_or(0));
    }
    [0; 3]
}

fn text(data: chunks::Data, at: usize) -> Text {
    data.text(at)
        .map_or(c"".as_ptr(), |text| text.as_ptr().cast())
}

impl Shader {
    fn describe(&mut self, all: Definitions) {
        self.flags = all.flags;
        self.creator = text(all.data, all.creator);
        self.bindings = all
            .bindings
            .iter()
            .map(|one| (text(all.data, one.name), *one))
            .collect();
        for one in &all.buffers {
            let name = text(all.data, one.name);
            let mut buffer = Box::new(Buffer {
                table: &BUFFER,
                known: None,
                variables: Vec::new(),
            });
            for variable in &one.variables {
                let size = variable.size as usize;
                let value = all
                    .data
                    .0
                    .get(variable.value..variable.value.saturating_add(size));
                let value = value
                    .filter(|_| variable.value != 0)
                    .map_or(null(), <[u8]>::as_ptr);
                let slot = self.bindings.iter().find(|(name, _)| {
                    // SAFETY: both end in zero.
                    unsafe { same(*name, text(all.data, variable.name)) }
                });
                let slot = slot.map(|(_, one)| one.register);
                buffer.variables.push(Box::new(Variable {
                    table: &VARIABLE,
                    known: Some((text(all.data, variable.name), *variable)),
                    value,
                    ty: self.ty(&all, variable.ty, 0, 0),
                    buffer: &raw const *buffer,
                    slot,
                }));
            }
            buffer.known = Some((
                name,
                chunks::Buffer {
                    variables: Vec::new(),
                    ..*one
                },
            ));
            self.buffers.push(buffer);
        }
    }

    fn ty(&mut self, all: &Definitions, at: usize, offset: u32, depth: usize) -> *const Type {
        // A damaged shader could go round in circles.
        let fits = depth < 32 && self.types.len() < 1 << 16;
        let Some(record) = all.ty(at).filter(|_| fits) else {
            return &NO_TYPE.0;
        };
        let mut members = Vec::new();
        for (name, ty, offset) in all.members(&record) {
            members.push((text(all.data, name), self.ty(all, ty, offset, depth + 1)));
        }
        let name = match record.name {
            0 => null(),
            place => text(all.data, place),
        };
        let made = Box::new(Type {
            table: &TYPE,
            known: Some((name, record)),
            offset,
            place: all.data.0[at..].as_ptr(),
            members,
        });
        let place = &raw const *made;
        self.types.push(made);
        place
    }

    fn statistic(&self, index: usize) -> u32 {
        self.statistics.get(index).copied().unwrap_or(0)
    }
}

unsafe fn same(one: Text, other: Text) -> bool {
    // SAFETY: the caller guarantees that both end in zero.
    unsafe {
        !one.is_null()
            && !other.is_null()
            && core::ffi::CStr::from_ptr(one) == core::ffi::CStr::from_ptr(other)
    }
}

/// Writes a structure if there is where.
unsafe fn give<T>(target: *mut T, value: T) -> i32 {
    if target.is_null() {
        return E_FAIL;
    }
    // SAFETY: the caller guarantees that there is room.
    unsafe { target.write(value) };
    S_OK
}

// The shader.

static SHADER: Table<22> = Table([
    shader_query as *const (),
    Object::<Shader>::add_reference as *const (),
    Object::<Shader>::release as *const (),
    shader_description as *const (),
    buffer_by_index as *const (),
    buffer_by_name as *const (),
    binding_by_index as *const (),
    input as *const (),
    output as *const (),
    patch as *const (),
    variable_of_shader as *const (),
    binding_by_name as *const (),
    moves as *const (),
    conditional_moves as *const (),
    conversions as *const (),
    bitwise as *const (),
    primitive as *const (),
    is_by_sample as *const (),
    interface_slots as *const (),
    least_level as *const (),
    group_size as *const (),
    requirements as *const (),
]);

unsafe fn shader<'a>(this: u64) -> &'a Shader {
    // SAFETY: the functions of the table only receive their own objects.
    unsafe { &Object::<Shader>::at(this).data }
}

unsafe extern "system" fn shader_query(this: u64, id: *const u8, target: *mut u64) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe { object::query(this, id, target, &[shader(this).id]) }
}

/// `D3D11_SHADER_DESC`.
#[repr(C)]
struct ShaderDescription {
    version: u32,
    creator: Text,
    flags: u32,
    buffers: u32,
    bindings: u32,
    inputs: u32,
    outputs: u32,
    /// From the number of instructions to the instances of a geometry shader.
    numbers: [u32; 22],
    patches: u32,
    /// Those that were added with Direct3D 11.
    more: [u32; 8],
}

unsafe extern "system" fn shader_description(this: u64, target: *mut ShaderDescription) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        let one = shader(this);
        // In the order of the structure, which is not that of the chunk.
        const ORDER: [usize; 22] = [
            0, 1, 10, 2, 3, 14, 15, 16, 17, 18, 4, 5, 6, 7, 8, 9, 11, 12, 13, 24, 25, 23,
        ];
        let description = ShaderDescription {
            version: one.version,
            creator: one.creator,
            flags: one.flags,
            buffers: one.buffers.len() as u32,
            bindings: one.bindings.len() as u32,
            inputs: one.inputs.len() as u32,
            outputs: one.outputs.len() as u32,
            numbers: ORDER.map(|index| one.statistic(index)),
            patches: one.patches.len() as u32,
            more: [29, 30, 31, 32, 33, 34, 35, 36].map(|index| one.statistic(index)),
        };
        give(target, description)
    }
}

unsafe extern "system" fn buffer_by_index(this: u64, index: u32) -> *const Buffer {
    // SAFETY: the caller guarantees it.
    let found = unsafe { shader(this) }.buffers.get(index as usize);
    found.map_or(&NO_BUFFER.0, |one| &raw const **one)
}

unsafe extern "system" fn buffer_by_name(this: u64, name: Text) -> *const Buffer {
    // SAFETY: the caller guarantees it.
    let found = unsafe {
        shader(this)
            .buffers
            .iter()
            .find(|one| one.known.as_ref().is_some_and(|one| same(one.0, name)))
    };
    found.map_or(&NO_BUFFER.0, |one| &raw const **one)
}

/// `D3D11_SHADER_INPUT_BIND_DESC`.
#[repr(C)]
struct BindingDescription {
    name: Text,
    numbers: [u32; 7],
}

/// `D3D12_SHADER_INPUT_BIND_DESC`, with its register space and its number.
#[repr(C)]
struct NewBindingDescription {
    name: Text,
    numbers: [u32; 9],
}

unsafe fn give_binding(
    shader: &Shader,
    one: Option<&(Text, chunks::Binding)>,
    target: *mut u8,
) -> i32 {
    let Some((name, one)) = one else {
        return E_INVALIDARG;
    };
    let [kind, register, count, flags] = [one.kind, one.register, one.count, one.flags];
    let [returned, dimension, samples] = [one.returned, one.dimension, one.samples];
    // SAFETY: the caller guarantees the room its interface asks for.
    unsafe {
        if shader.id != NEW_REFLECTION {
            let description = BindingDescription {
                name: *name,
                numbers: [kind, register, count, flags, returned, dimension, samples],
            };
            return give(target.cast(), description);
        }
        let [space, id] = [one.space, one.id];
        let description = NewBindingDescription {
            name: *name,
            numbers: [
                kind, register, count, flags, returned, dimension, samples, space, id,
            ],
        };
        give(target.cast(), description)
    }
}

unsafe extern "system" fn binding_by_index(this: u64, index: u32, target: *mut u8) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        let shader = shader(this);
        give_binding(shader, shader.bindings.get(index as usize), target)
    }
}

unsafe extern "system" fn binding_by_name(this: u64, name: Text, target: *mut u8) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        let shader = shader(this);
        let found = shader.bindings.iter().find(|one| same(one.0, name));
        give_binding(shader, found, target)
    }
}

/// `D3D11_SIGNATURE_PARAMETER_DESC`, up to where the first version arrived.
#[repr(C)]
struct ElementDescription {
    name: Text,
    index: u32,
    register: u32,
    system: u32,
    component: u32,
    mask: u8,
    used: u8,
    stream: u32,
}

#[repr(C)]
struct NewElementDescription {
    name: Text,
    index: u32,
    register: u32,
    system: u32,
    component: u32,
    mask: u8,
    used: u8,
    stream: u32,
    precision: u32,
}

unsafe fn give_element(
    shader: &Shader,
    list: &[(Text, Element)],
    index: u32,
    target: *mut u8,
) -> i32 {
    let Some((name, one)) = list.get(index as usize) else {
        return E_INVALIDARG;
    };
    // SAFETY: the caller guarantees the room its interface asks for.
    unsafe {
        if shader.id == OLD_REFLECTION {
            let description = ElementDescription {
                name: *name,
                index: one.index,
                register: one.register,
                system: one.system,
                component: one.component,
                mask: one.mask,
                used: one.used,
                stream: one.stream,
            };
            return give(target.cast(), description);
        }
        let description = NewElementDescription {
            name: *name,
            index: one.index,
            register: one.register,
            system: one.system,
            component: one.component,
            mask: one.mask,
            used: one.used,
            stream: one.stream,
            precision: one.precision,
        };
        give(target.cast(), description)
    }
}

unsafe extern "system" fn input(this: u64, index: u32, target: *mut u8) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe { give_element(shader(this), &shader(this).inputs, index, target) }
}

unsafe extern "system" fn output(this: u64, index: u32, target: *mut u8) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe { give_element(shader(this), &shader(this).outputs, index, target) }
}

unsafe extern "system" fn patch(this: u64, index: u32, target: *mut u8) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe { give_element(shader(this), &shader(this).patches, index, target) }
}

unsafe extern "system" fn variable_of_shader(this: u64, name: Text) -> *const Variable {
    // SAFETY: the caller guarantees it.
    unsafe {
        let mut all = shader(this).buffers.iter().flat_map(|one| &one.variables);
        let found = all.find(|one| one.known.is_some_and(|one| same(one.0, name)));
        found.map_or(&NO_VARIABLE.0, |one| &raw const **one)
    }
}

unsafe extern "system" fn moves(this: u64) -> u32 {
    // SAFETY: the caller guarantees it.
    unsafe { shader(this) }.statistic(19)
}

unsafe extern "system" fn conditional_moves(this: u64) -> u32 {
    // SAFETY: the caller guarantees it.
    unsafe { shader(this) }.statistic(20)
}

unsafe extern "system" fn conversions(this: u64) -> u32 {
    // SAFETY: the caller guarantees it.
    unsafe { shader(this) }.statistic(21)
}

unsafe extern "system" fn bitwise(this: u64) -> u32 {
    // SAFETY: the caller guarantees it.
    unsafe { shader(this) }.statistic(22)
}

unsafe extern "system" fn primitive(this: u64) -> u32 {
    // SAFETY: the caller guarantees it.
    unsafe { shader(this) }.statistic(23)
}

unsafe extern "system" fn is_by_sample(this: u64) -> i32 {
    // SAFETY: the caller guarantees it.
    (unsafe { shader(this) }.statistic(28) != 0) as i32
}

extern "system" fn interface_slots(_this: u64) -> u32 {
    0
}

unsafe extern "system" fn least_level(this: u64, target: *mut u32) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe { give(target, shader(this).level) }
}

unsafe extern "system" fn group_size(this: u64, x: *mut u32, y: *mut u32, z: *mut u32) -> u32 {
    // SAFETY: the caller guarantees it; each one can be null.
    unsafe {
        let threads = shader(this).threads;
        for (target, value) in [x, y, z].into_iter().zip(threads) {
            if !target.is_null() {
                *target = value;
            }
        }
        threads.iter().product()
    }
}

unsafe extern "system" fn requirements(this: u64) -> u64 {
    // SAFETY: the caller guarantees it.
    unsafe { shader(this) }.needs
}

// A block of constants.

static BUFFER: Table<3> = Table([
    buffer_description as *const (),
    variable_by_index as *const (),
    variable_by_name as *const (),
]);

/// `D3D11_SHADER_BUFFER_DESC`.
#[repr(C)]
struct BufferDescription {
    name: Text,
    kind: u32,
    variables: u32,
    size: u32,
    flags: u32,
}

unsafe extern "system" fn buffer_description(
    this: *const Buffer,
    target: *mut BufferDescription,
) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        let Some((name, one)) = &(*this).known else {
            return E_FAIL;
        };
        let description = BufferDescription {
            name: *name,
            kind: one.kind,
            variables: (*this).variables.len() as u32,
            size: one.size,
            flags: one.flags,
        };
        give(target, description)
    }
}

unsafe extern "system" fn variable_by_index(this: *const Buffer, index: u32) -> *const Variable {
    // SAFETY: the caller guarantees it.
    let found = unsafe { &*this }.variables.get(index as usize);
    found.map_or(&NO_VARIABLE.0, |one| &raw const **one)
}

unsafe extern "system" fn variable_by_name(this: *const Buffer, name: Text) -> *const Variable {
    // SAFETY: the caller guarantees it.
    unsafe {
        let mut all = (*this).variables.iter();
        let found = all.find(|one| one.known.is_some_and(|one| same(one.0, name)));
        found.map_or(&NO_VARIABLE.0, |one| &raw const **one)
    }
}

// A variable.

static VARIABLE: Table<4> = Table([
    variable_description as *const (),
    variable_type as *const (),
    variable_buffer as *const (),
    variable_slot as *const (),
]);

/// `D3D11_SHADER_VARIABLE_DESC`.
#[repr(C)]
struct VariableDescription {
    name: Text,
    offset: u32,
    size: u32,
    flags: u32,
    value: *const u8,
    first_texture: u32,
    textures: u32,
    first_sampler: u32,
    samplers: u32,
}

unsafe extern "system" fn variable_description(
    this: *const Variable,
    target: *mut VariableDescription,
) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        let Some((name, one)) = (*this).known else {
            return E_FAIL;
        };
        let description = VariableDescription {
            name,
            offset: one.offset,
            size: one.size,
            flags: one.flags,
            value: (*this).value,
            first_texture: one.textures.0,
            textures: one.textures.1,
            first_sampler: one.samplers.0,
            samplers: one.samplers.1,
        };
        give(target, description)
    }
}

unsafe extern "system" fn variable_type(this: *const Variable) -> *const Type {
    // SAFETY: the caller guarantees it.
    unsafe { (*this).ty }
}

unsafe extern "system" fn variable_buffer(this: *const Variable) -> *const Buffer {
    // SAFETY: the caller guarantees it.
    unsafe { (*this).buffer }
}

unsafe extern "system" fn variable_slot(this: *const Variable, index: u32) -> u32 {
    // SAFETY: the caller guarantees it.
    unsafe { &*this }.slot.map_or(!0, |slot| slot + index)
}

// A type.

static TYPE: Table<11> = Table([
    type_description as *const (),
    member_by_index as *const (),
    member_by_name as *const (),
    member_name as *const (),
    is_equal as *const (),
    no_type as *const (),
    no_type as *const (),
    interface_slots as *const (),
    no_type_by_index as *const (),
    is_of_type as *const (),
    is_of_type as *const (),
]);

/// `D3D11_SHADER_TYPE_DESC`.
#[repr(C)]
struct TypeDescription {
    class: u32,
    kind: u32,
    rows: u32,
    columns: u32,
    elements: u32,
    members: u32,
    offset: u32,
    name: Text,
}

unsafe extern "system" fn type_description(this: *const Type, target: *mut TypeDescription) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        let Some((name, one)) = (*this).known else {
            return E_FAIL;
        };
        let description = TypeDescription {
            class: one.class,
            kind: one.kind,
            rows: one.rows,
            columns: one.columns,
            elements: one.elements,
            members: one.members,
            offset: (*this).offset,
            name,
        };
        give(target, description)
    }
}

unsafe extern "system" fn member_by_index(this: *const Type, index: u32) -> *const Type {
    // SAFETY: the caller guarantees it.
    let found = unsafe { &*this }.members.get(index as usize);
    found.map_or(&NO_TYPE.0, |one| one.1)
}

unsafe extern "system" fn member_by_name(this: *const Type, name: Text) -> *const Type {
    // SAFETY: the caller guarantees it.
    unsafe {
        let found = (*this).members.iter().find(|one| same(one.0, name));
        found.map_or(&NO_TYPE.0, |one| one.1)
    }
}

unsafe extern "system" fn member_name(this: *const Type, index: u32) -> Text {
    // SAFETY: the caller guarantees it.
    let found = unsafe { &*this }.members.get(index as usize);
    found.map_or(null(), |one| one.0)
}

unsafe extern "system" fn is_equal(this: *const Type, other: *const Type) -> i32 {
    if other.is_null() {
        return E_FAIL;
    }
    // SAFETY: the caller guarantees it.
    if unsafe { (*this).place == (*other).place } {
        S_OK
    } else {
        S_FALSE
    }
}

extern "system" fn no_type(_this: *const Type) -> *const Type {
    null()
}

extern "system" fn no_type_by_index(_this: *const Type, _index: u32) -> *const Type {
    null()
}

/// There are no classes with interfaces here.
unsafe extern "system" fn is_of_type(this: *const Type, other: *const Type) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe { is_equal(this, other) }
}
