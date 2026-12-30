//! What comes in from the previous stage and what goes out to the next one.

use super::ast::*;
use super::code::*;
use super::lower::{Local, Lowerer, Storage, new_block};
use super::{Result, Stage, Target, flag};
use alloc::collections::BTreeSet;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

/// The part of a value that travels in an element: a row, or a column of a matrix that is kept by
/// columns.
#[derive(Clone, Copy, Debug)]
pub struct Part {
    pub row: usize,
    /// Which column, and from how many rows.
    column: Option<(usize, usize)>,
    /// How many registers in a row its matrix takes, if it starts here. 0 for the rest of it.
    span: usize,
    is_array: bool,
}

/// Something to write in an output when finishing: part of a variable, or of the result.
#[derive(Clone, Debug)]
pub struct Exit {
    pub local: Option<Local>,
    pub part: Part,
    pub slot: Slot,
}

/// `D3D_NAME`.
pub mod system {
    pub const NONE: u32 = 0;
    pub const POSITION: u32 = 1;
    pub const CLIP: u32 = 2;
    pub const CULL: u32 = 3;
    pub const LAYER: u32 = 4;
    pub const VIEWPORT: u32 = 5;
    pub const VERTEX: u32 = 6;
    pub const PRIMITIVE: u32 = 7;
    pub const INSTANCE: u32 = 8;
    pub const FRONT: u32 = 9;
    pub const SAMPLE: u32 = 10;
}

/// `D3D_REGISTER_COMPONENT_TYPE`.
fn component(scalar: Scalar) -> u32 {
    match scalar {
        Scalar::Bool | Scalar::Uint => 1,
        Scalar::Int => 2,
        Scalar::Float => 3,
    }
}

/// What a semantic means in a stage: the system value, and the register if it has its own.
fn meaning(target: Target, is_output: bool, name: &str) -> Option<(u32, Option<Special>)> {
    use system::*;
    let name = name.to_ascii_uppercase();
    let stage = target.stage;
    let (vertex, pixel) = (stage == Stage::Vertex, stage == Stage::Pixel);
    let (geometry, compute) = (stage == Stage::Geometry, stage == Stage::Compute);
    let own = |special| Some((NONE, Some(special)));
    match &name[..] {
        "SV_POSITION" if !(vertex && !is_output || pixel && is_output || compute) => {
            Some((POSITION, None))
        }
        "SV_CLIPDISTANCE" if !(vertex && !is_output) => Some((CLIP, None)),
        "SV_CULLDISTANCE" if !(vertex && !is_output) => Some((CULL, None)),
        "SV_RENDERTARGETARRAYINDEX" if pixel || is_output => Some((LAYER, None)),
        "SV_VIEWPORTARRAYINDEX" if pixel || is_output => Some((VIEWPORT, None)),
        "SV_VERTEXID" if vertex && !is_output => Some((VERTEX, None)),
        "SV_INSTANCEID" if vertex && !is_output => Some((INSTANCE, None)),
        "SV_PRIMITIVEID" if geometry && !is_output => Some((PRIMITIVE, Some(Special::Primitive))),
        "SV_PRIMITIVEID" if pixel || geometry => Some((PRIMITIVE, None)),
        "SV_GSINSTANCEID" if geometry => own(Special::Instance),
        "SV_ISFRONTFACE" if pixel => Some((FRONT, None)),
        "SV_SAMPLEINDEX" if pixel => Some((SAMPLE, None)),
        "SV_COVERAGE" if pixel && is_output => own(Special::Mask),
        "SV_COVERAGE" if pixel => own(Special::Coverage),
        "SV_DEPTH" if pixel && is_output => own(Special::Depth),
        "SV_DEPTHGREATEREQUAL" if pixel && is_output => own(Special::DepthGreater),
        "SV_DEPTHLESSEQUAL" if pixel && is_output => own(Special::DepthLess),
        "SV_STENCILREF" if pixel && is_output && target.major >= 5 => own(Special::Stencil),
        "SV_DISPATCHTHREADID" if compute => own(Special::Thread),
        "SV_GROUPID" if compute => own(Special::Group),
        "SV_GROUPTHREADID" if compute => own(Special::ThreadInGroup),
        "SV_GROUPINDEX" if compute => own(Special::FlatThread),
        // The colors are painted by their number, not by their name.
        "SV_TARGET" if pixel && is_output => Some((NONE, None)),
        _ => None,
    }
}

impl Lowerer<'_> {
    /// Declares the parameters and the result of the main function.
    pub fn signature(&mut self, function: &Function, written: &BTreeSet<String>) -> Result {
        let mut all = Vec::new();
        let mut inputs = Vec::new();
        let mut params = None;
        for one in &function.parameters {
            self.at = one.at;
            if let Type::Object(object) = &one.ty
                && let Kind::Stream(topology) = object.kind
            {
                self.geometry().output = topology;
                self.stream(one, object)?;
                continue;
            }
            if one.ty.has_object() {
                self.declare_object(one)?;
                continue;
            }
            if one.qualifiers.is_uniform {
                let number = *params.get_or_insert_with(|| {
                    self.program.blocks.push(new_block("$Params", false));
                    self.program.blocks.len() as u32 - 1
                });
                self.add_member(number, one)?;
                continue;
            }
            if !one.qualifiers.is_in {
                continue;
            }
            // Those of a geometry shader come once per vertex.
            let mut ty = &one.ty;
            let mut vertices = None;
            if let (Stage::Geometry, Some(primitive)) =
                (self.program.target.stage, one.qualifiers.primitive)
            {
                let Type::Array(inner, count) = ty else {
                    return self.error("X3000", "the input of a geometry shader must be an array");
                };
                self.geometry().input = primitive;
                vertices = Some(*count);
                ty = inner;
            }
            let first = all.len();
            let mut list = Vec::new();
            let mode = one.qualifiers.interpolation;
            self.elements(ty, one.semantic.as_ref(), mode, false, &mut list)?;
            all.extend(list);
            inputs.push((one, first..all.len(), vertices));
        }
        let target = self.program.target;
        pack(target, false, &mut all);
        self.program.inputs = all.into_iter().map(|(element, _)| element).collect();
        for (one, range, vertices) in inputs {
            let mut rows = Vec::new();
            for vertex in 0..vertices.unwrap_or(1) {
                for element in &self.program.inputs[range.clone()] {
                    let file = match (element.special, element.register) {
                        (Some(special), _) => File::Special(special),
                        (None, Some(register)) if vertices.is_some() => File::Vertex(register),
                        (None, register) => File::Input(register.unwrap_or(0)),
                    };
                    let operand = Operand {
                        row: vertex,
                        ..Operand::new(file)
                    };
                    let shift = element.mask.trailing_zeros() as u8;
                    let lanes: [u8; 4] = core::array::from_fn(|lane| (lane as u8 + shift).min(3));
                    rows.push(operand.choose(&lanes));
                }
            }
            let mut rows = rows.into_iter();
            let mut straight = Vec::new();
            for _ in 0..vertices.unwrap_or(1) {
                let ty = match (&one.ty, vertices) {
                    (Type::Array(inner, _), Some(_)) => inner,
                    (ty, _) => ty,
                };
                self.arrange(ty, &mut rows, &mut straight);
            }
            let value = Value::new(one.ty.clone(), straight);
            if !one.qualifiers.is_out && !written.contains(&one.name) {
                let local = Local {
                    ty: one.ty.clone(),
                    storage: Storage::Value(value),
                    guard: None,
                    is_const: true,
                };
                self.declare(&one.name, local);
                continue;
            }
            let local = self.new_local(&one.ty);
            let place = self.place_of(&local);
            self.store(&place, value)?;
            self.declare(&one.name, local);
        }
        // The outputs, in the order of the parameters and the result at the end.
        let mut exits = Vec::new();
        let mut outputs = Vec::new();
        for one in function
            .parameters
            .iter()
            .filter(|one| one.qualifiers.is_out)
        {
            if one.ty.has_object() {
                continue;
            }
            self.at = one.at;
            let local = match self.find(&one.name) {
                Some(local) if one.qualifiers.is_in => local.clone(),
                _ => {
                    let local = self.new_local(&one.ty);
                    self.declare(&one.name, local.clone());
                    local
                }
            };
            let mut list = Vec::new();
            let mode = one.qualifiers.interpolation;
            self.elements(&one.ty, one.semantic.as_ref(), mode, true, &mut list)?;
            for (element, part) in list {
                exits.push(Some(local.clone()));
                outputs.push((element, part));
            }
        }
        self.at = function.at;
        if function.result != Type::Void {
            let mut list = Vec::new();
            let (semantic, mode) = (function.semantic.as_ref(), function.interpolation);
            self.elements(&function.result, semantic, mode, true, &mut list)?;
            exits.resize(exits.len() + list.len(), None);
            outputs.extend(list);
        }
        if !self.streams.is_empty() {
            return Ok(());
        }
        pack(target, true, &mut outputs);
        for (local, (element, part)) in exits.into_iter().zip(outputs) {
            let slot = slot(&element);
            self.exits.push(Exit { local, part, slot });
            self.program.outputs.push(element);
        }
        Ok(())
    }

    fn stream(&mut self, one: &Variable, object: &Object) -> Result {
        let number = self.streams.len() as u32;
        let mut list = Vec::new();
        self.elements(
            &object.element,
            None,
            Interpolation::Undefined,
            true,
            &mut list,
        )?;
        for (element, _) in &mut list {
            element.stream = number;
        }
        pack(self.program.target, true, &mut list);
        let exits = list.iter().map(|(element, part)| Exit {
            local: None,
            part: *part,
            slot: slot(element),
        });
        self.streams
            .push((object.element.as_ref().clone(), exits.collect()));
        self.program
            .outputs
            .extend(list.into_iter().map(|(element, _)| element));
        let operand = Operand::new(File::Stream(number));
        let local = Local {
            ty: one.ty.clone(),
            storage: Storage::Value(Value::single(one.ty.clone(), operand)),
            guard: None,
            is_const: true,
        };
        self.declare(&one.name, local);
        Ok(())
    }

    /// Puts by rows what has come in as [`Lowerer::elements`] says.
    fn arrange(
        &mut self,
        ty: &Type,
        from: &mut alloc::vec::IntoIter<Operand>,
        rows: &mut Vec<Operand>,
    ) {
        match ty {
            Type::Struct(one) => {
                one.fields
                    .iter()
                    .for_each(|field| self.arrange(&field.ty, from, rows));
            }
            Type::Array(inner, count) => {
                (0..*count).for_each(|_| self.arrange(inner, from, rows));
            }
            Type::Numeric(numeric) if numeric.travels_by_columns() => {
                let columns = from.take(numeric.columns as usize).collect();
                let mut value = Value::new(ty.clone(), columns);
                value.is_transposed = true;
                rows.extend(self.straight(value).rows);
            }
            ty => rows.extend(from.take(ty.rows() as usize)),
        }
    }

    /// The part of a value that goes out in an element.
    pub fn part(&mut self, value: &Value, part: Part) -> Operand {
        let Some((column, count)) = part.column else {
            return value.rows[part.row];
        };
        let rows = value.rows[part.row..part.row + count].iter();
        let lanes: Vec<Operand> = rows.map(|row| row.lane(column)).collect();
        self.gather(&lanes)
    }

    /// One element for each row of a type, in order, or for each column if they are kept that way.
    fn elements(
        &self,
        ty: &Type,
        semantic: Option<&Semantic>,
        mode: Interpolation,
        is_output: bool,
        list: &mut Vec<(Element, Part)>,
    ) -> Result {
        let first = list
            .last()
            .map_or(0, |(_, part)| part.row + part.column.map_or(1, |of| of.1));
        match (ty, semantic) {
            (Type::Struct(one), _) => {
                let mut inherited = semantic.cloned();
                for field in &one.fields {
                    let before = list.len();
                    // A semantic of the whole structure is counted one after another.
                    let semantic = inherited.as_ref().or(field.semantic.as_ref());
                    let mode = field.interpolation.max(mode);
                    self.elements(&field.ty, semantic, mode, is_output, list)?;
                    if let Some(semantic) = &mut inherited {
                        semantic.index += (list.len() - before) as u32;
                    }
                }
                Ok(())
            }
            (Type::Array(inner, count), Some(semantic)) => {
                let mut semantic = semantic.clone();
                for _ in 0..*count {
                    let before = list.len();
                    self.elements(inner, Some(&semantic), mode, is_output, list)?;
                    semantic.index += (list.len() - before) as u32;
                    list[before..]
                        .iter_mut()
                        .for_each(|(_, part)| part.is_array = true);
                }
                Ok(())
            }
            (Type::Numeric(numeric), Some(semantic)) => {
                let is_turned = numeric.travels_by_columns();
                let (count, width) = match is_turned {
                    true => (numeric.columns, numeric.rows),
                    false => (numeric.rows, numeric.columns),
                };
                for number in 0..count as usize {
                    let index = semantic.index + number as u32;
                    let shape = Numeric::vector(numeric.scalar, width);
                    let element = self.one_element(shape, &semantic.name, index, mode, is_output);
                    // It would come out as one more color.
                    if semantic.name.eq_ignore_ascii_case("SV_StencilRef")
                        && (element.special.is_none() || shape != Numeric::vector(Scalar::Uint, 1))
                    {
                        let target = self.program.target.name();
                        let side = if is_output { "output" } else { "input" };
                        let message = format!(
                            "invalid {target} {side} semantic 'SV_StencilRef', or its type is not uint"
                        );
                        return self.error("X4502", message);
                    }
                    let part = Part {
                        row: if is_turned { first } else { first + number },
                        column: is_turned.then_some((number, width as usize)),
                        span: if number == 0 { count as usize } else { 0 },
                        is_array: false,
                    };
                    list.push((element, part));
                }
                Ok(())
            }
            _ => self.error("X3502", "input and output parameters must have a semantic"),
        }
    }

    fn one_element(
        &self,
        numeric: Numeric,
        name: &str,
        index: u32,
        mode: Interpolation,
        is_output: bool,
    ) -> Element {
        let target = self.program.target;
        let mut name = name.to_string();
        if self.flags & flag::COMPATIBLE != 0 && !target.is_legacy() {
            // The names of Direct3D 9 that did something.
            let new = match (target.stage, is_output, &name.to_ascii_uppercase()[..]) {
                (Stage::Vertex, true, "POSITION") | (Stage::Pixel, false, "VPOS") => "SV_Position",
                (Stage::Pixel, true, "COLOR") => "SV_Target",
                (Stage::Pixel, true, "DEPTH") => "SV_Depth",
                (Stage::Pixel, false, "VFACE") => "SV_IsFrontFace",
                _ => "",
            };
            if !new.is_empty() {
                name = new.to_string();
            }
        }
        let (system, special) = match target.is_legacy() {
            true => (system::NONE, None),
            false => meaning(target, is_output, &name).unwrap_or((system::NONE, None)),
        };
        let is_pixel_input = target.stage == Stage::Pixel && !is_output;
        let is_vertex_input = target.stage == Stage::Vertex && !is_output;
        let travels = is_pixel_input || target.stage != Stage::Pixel && !is_vertex_input;
        let interpolation = match (mode, numeric.scalar) {
            _ if !travels || special.is_some() => Interpolation::Undefined,
            (Interpolation::Undefined, Scalar::Float) if system == system::POSITION => {
                Interpolation::LinearNoPerspective
            }
            (Interpolation::Undefined, Scalar::Float) => Interpolation::Linear,
            (_, Scalar::Bool | Scalar::Int | Scalar::Uint) => Interpolation::Constant,
            (mode, _) => mode,
        };
        Element {
            name,
            index,
            system,
            component: component(numeric.scalar),
            register: None,
            special,
            mask: (1 << numeric.columns) - 1,
            used: 0,
            interpolation,
            stream: 0,
        }
    }
}

fn slot(element: &Element) -> Slot {
    let file = match (element.special, element.register) {
        (Some(special), _) => File::Special(special),
        (None, register) => File::Output(register.unwrap_or(0)),
    };
    Slot::new(file, element.mask)
}

/// Which elements can share a register.
#[derive(Clone, Copy, PartialEq)]
enum Class {
    Plain,
    /// The plane or the image it goes to, which can go in with the plain ones, but closes them.
    Index,
    Distance,
    Other(u32),
}

fn class(one: &Element) -> Class {
    match one.system {
        system::NONE => Class::Plain,
        system::LAYER | system::VIEWPORT => Class::Index,
        system::CLIP | system::CULL => Class::Distance,
        other => Class::Other(other),
    }
}

/// What there already is in a register.
struct Taken {
    lanes: u8,
    mode: Interpolation,
    class: Class,
}

/// Gives each element its register. Between stages, several share it if they fit, and it has to be
/// done as Microsoft's compiler does: the other stage may have been compiled with it.
fn pack(target: Target, is_output: bool, list: &mut [(Element, Part)]) {
    let is_pixel_output = target.stage == Stage::Pixel && is_output;
    let is_alone = target.is_legacy() || target.stage == Stage::Vertex && !is_output;
    let mut registers: Vec<Taken> = Vec::new();
    // The register and the shift of the matrix that is being placed.
    let mut matrix = (0, 0);
    for (one, part) in list.iter_mut().filter(|(one, _)| one.special.is_none()) {
        if is_pixel_output && !target.is_legacy() {
            one.register = Some(one.index);
            continue;
        }
        let class = class(one);
        if part.span > 0 || part.is_array {
            let span = part.span.max(1);
            // Several registers in a row with the same room, where there is the most of it.
            let place = |(first, run): (usize, &[Taken])| {
                let accepts = |taken: &Taken| {
                    taken.mode == one.interpolation
                        && (taken.class == class
                            || (taken.class, class) == (Class::Plain, Class::Index))
                };
                let lanes = run.iter().fold(0, |all, taken| all | taken.lanes);
                let mut shifts = 0..=4 - one.mask.count_ones();
                let shift = shifts.find(|shift| one.mask << shift & lanes == 0)?;
                let is_right = run.iter().all(accepts);
                is_right.then_some((lanes.count_ones(), first, shift))
            };
            let found = registers.windows(span).enumerate().filter_map(place).min();
            matrix = match found.filter(|_| !is_alone && !part.is_array) {
                Some((_, first, shift)) => (first, shift),
                None => {
                    registers.extend((0..span).map(|_| Taken {
                        lanes: 0,
                        mode: one.interpolation,
                        class,
                    }));
                    (registers.len() - span, 0)
                }
            };
        }
        let (register, shift) = matrix;
        one.mask <<= shift;
        one.register = Some(register as u32);
        registers[register].lanes |= one.mask;
        registers[register].class = class;
        matrix.0 += 1;
    }
}
