//! Where things are: how to reach a member or an element, read it and write to it.

use super::Result;
use super::ast::*;
use super::code::*;
use super::layout::{self, Packing};
use super::lower::{Local, Lowerer, Storage};
use super::parse::lane_of;
use alloc::format;
use alloc::rc::Rc;
use alloc::vec::Vec;

#[derive(Clone, Debug)]
pub enum Root {
    /// Something already calculated.
    Value(Value),
    /// The first of its registers.
    Registers(u32),
    Array(u32),
    /// A block and, if it is an array of them, which one.
    Block(u32, Instance),
    /// An array of blocks. The offset counts blocks.
    Blocks(u32),
    /// Textures, samplers or buffers, by their number. The offset counts them.
    Resource(u32),
    /// An element of a structured buffer or of `groupshared` memory.
    Structured {
        object: Operand,
        index: Operand,
    },
    /// A point of a texture.
    Typed {
        object: Operand,
        at: Operand,
    },
}

/// Which block of an array: a known number plus one that is known when running.
#[derive(Clone, Copy, Debug, Default)]
pub struct Instance {
    number: u32,
    dynamic: Option<Operand>,
}

#[derive(Clone, Debug)]
pub struct Place {
    pub ty: Type,
    pub root: Root,
    /// Rows, except in blocks and structured buffers, where they are bytes.
    pub offset: u32,
    /// What has to be added to it when running: rows, registers in blocks and bytes in structured
    /// buffers.
    pub dynamic: Option<Operand>,
    /// How many rows the variable has.
    pub extent: u32,
    /// The numbers it takes from this value, by row and column.
    pub chosen: Option<(Numeric, Vec<(u8, u8)>)>,
    /// `v[i]`: the lane, only known when running.
    pub lane: Option<Operand>,
    pub guard: Option<Operand>,
    pub is_const: bool,
    /// Which resource or block it is may change from one thread to another.
    pub is_uneven: bool,
}

impl Lowerer<'_> {
    pub fn place_of(&self, local: &Local) -> Place {
        let mut offset = 0;
        let root = match &local.storage {
            Storage::Value(value) => Root::Value(value.clone()),
            Storage::Registers(first) => Root::Registers(*first),
            Storage::Array(number) => Root::Array(*number),
            Storage::Block(number, at) => {
                offset = *at;
                Root::Block(*number, Instance::default())
            }
            Storage::Blocks(number) => Root::Blocks(*number),
            Storage::Resource(number) => Root::Resource(*number),
            Storage::Shared(number) => Root::Structured {
                object: Operand::new(File::Shared(*number)),
                index: Operand::bits(0),
            },
        };
        Place {
            ty: local.ty.clone(),
            root,
            offset,
            dynamic: None,
            extent: local.ty.rows(),
            chosen: None,
            lane: None,
            guard: local.guard,
            is_const: local.is_const,
            is_uneven: false,
        }
    }

    pub fn place_of_value(&self, value: Value) -> Place {
        let local = Local {
            ty: value.ty.clone(),
            storage: Storage::Value(value),
            guard: self.guard,
            is_const: true,
        };
        self.place_of(&local)
    }

    /// The place an expression names, or that of its value if it does not name any.
    pub fn place(&mut self, one: &Expr) -> Result<Place> {
        self.at = one.at;
        match &one.kind {
            Node::Name(name) => match self.find(name) {
                Some(local) => {
                    let local = local.clone();
                    Ok(self.place_of(&local))
                }
                None => self.error("X3004", format!("undeclared identifier '{name}'")),
            },
            Node::Field(inner, name) => {
                let place = self.place(inner)?;
                self.at = one.at;
                self.field(place, name)
            }
            Node::Index(inner, index) => {
                let mut place = self.place(inner)?;
                let is_choice = matches!(place.ty, Type::Array(..))
                    && (place.ty.has_object() || matches!(place.root, Root::Blocks(_)));
                place.is_uneven |= is_choice && self.is_uneven(index);
                let index = self.value(index)?;
                self.at = one.at;
                self.element(place, index)
            }
            // `(float2)x = …` writes to `x`.
            Node::Cast(ty, inner) => {
                let place = self.place(inner)?;
                match place.ty == *ty {
                    true => Ok(place),
                    false => {
                        let value = self.load(&place)?;
                        let value = self.cast(value, ty)?;
                        Ok(self.place_of_value(value))
                    }
                }
            }
            _ => {
                let value = self.value(one)?;
                Ok(self.place_of_value(value))
            }
        }
    }

    /// How the constants of the program are placed.
    pub fn block_packing(&self) -> Packing {
        match self.is_legacy() {
            true => Packing::Rows,
            false => Packing::Registers,
        }
    }

    /// In what the places of this root are measured.
    fn packing(&self, root: &Root) -> Option<Packing> {
        match root {
            Root::Block(..) => Some(self.block_packing()),
            Root::Structured { .. } => Some(Packing::Tight),
            _ => None,
        }
    }

    pub fn field(&mut self, mut place: Place, name: &str) -> Result<Place> {
        match place.ty.clone() {
            Type::Struct(one) => {
                let found = one.fields.iter().position(|field| field.name == name);
                let Some(index) = found else {
                    return self.error("X3018", format!("invalid subscript '{name}'"));
                };
                self.member(&mut place, &one, index);
                Ok(place)
            }
            Type::Numeric(numeric) => {
                let Some(chosen) = swizzle(numeric, name) else {
                    return self.error("X3018", format!("invalid subscript '{name}'"));
                };
                self.pick(place, numeric, chosen)
            }
            _ => self.error("X3018", format!("invalid subscript '{name}'")),
        }
    }

    fn member(&mut self, place: &mut Place, one: &Struct, index: usize) {
        place.offset += match self.packing(&place.root) {
            Some(packing) => layout::place(&one.fields, index, packing),
            None => one.fields[..index]
                .iter()
                .map(|field| field.ty.rows())
                .sum(),
        };
        place.ty = one.fields[index].ty.clone();
    }

    /// Some numbers of a value, which may already be some of another one.
    fn pick(&mut self, mut place: Place, numeric: Numeric, list: Vec<(u8, u8)>) -> Result<Place> {
        if place.lane.is_some() {
            // `v[i].x` is the same as `v[i]`.
            if list.iter().all(|one| *one == (0, 0)) && list.len() == 1 {
                return Ok(place);
            }
            let value = self.load(&place)?;
            place = self.place_of_value(value);
        }
        place.ty = Type::vector(numeric.scalar, list.len() as u8);
        place.chosen = Some(match place.chosen.take() {
            Some((whole, before)) => {
                let list = list.iter().map(|(_, lane)| before[*lane as usize]);
                (whole, list.collect())
            }
            None => (numeric, list),
        });
        Ok(place)
    }

    /// `place[index]`.
    pub fn element(&mut self, mut place: Place, index: Value) -> Result<Place> {
        if let Type::Object(object) = place.ty.clone() {
            return self.object_element(place, &object, index);
        }
        let index = self.cast(index, &Type::INT)?;
        let known = index.number().map(|bits| match self.is_legacy() {
            true => f32::from_bits(bits) as i32 as u32,
            false => bits,
        });
        let index = index.row().lane(0);
        match place.ty.clone() {
            Type::Array(inner, count) => {
                // Without a size, only the program knows how many there are.
                let is_endless =
                    count == 0 && matches!(place.root, Root::Blocks(_) | Root::Resource(_));
                if let Some(known) = known
                    && known >= count
                    && !is_endless
                {
                    return self.error("X3504", "array index out of bounds");
                }
                if let Root::Structured {
                    object,
                    index: first,
                } = &mut place.root
                    && matches!(object.file, File::Shared(_))
                    && place.extent != 0
                {
                    // The outermost one is that of the elements.
                    *first = index;
                    let first = *first;
                    let object = *object;
                    let index = self.settle(first);
                    place.root = Root::Structured { object, index };
                    place.extent = 0;
                    place.ty = inner.as_ref().clone();
                    return Ok(place);
                }
                let stride = match (self.packing(&place.root), &place.root) {
                    (Some(packing), _) => layout::stride(&inner, packing),
                    (_, Root::Blocks(_)) => blocks(&inner),
                    _ => inner.rows(),
                };
                place.ty = inner.as_ref().clone();
                let can_choose = self.program.target.has_ranges();
                match known {
                    Some(known) => {
                        place.offset = place.offset.wrapping_add(known.wrapping_mul(stride));
                    }
                    None if place.ty.has_object() && !can_choose => {
                        let message =
                            "texture and sampler array indices must be literal expressions";
                        return self.error("X3512", message);
                    }
                    None => {
                        // The vertices of a geometry shader are not rows, but another index.
                        let is_vertex = matches!(&place.root, Root::Value(value)
                            if matches!(value.row().file, File::Vertex(_)));
                        let scale = match place.root {
                            Root::Block(..) => stride / 16,
                            _ if is_vertex => 1,
                            _ => stride,
                        };
                        self.advance(&mut place, index, scale);
                    }
                }
                if let (Root::Blocks(number), Type::Struct(_)) = (&place.root, &place.ty) {
                    // From here on it is measured inside the block.
                    let instance = Instance {
                        number: place.offset,
                        dynamic: place.dynamic.take(),
                    };
                    (place.root, place.offset) = (Root::Block(*number, instance), 0);
                }
                Ok(place)
            }
            Type::Numeric(numeric) if numeric.shape == Shape::Matrix => {
                let columns = numeric.columns;
                match known {
                    Some(row) if row < numeric.rows as u32 => {
                        let list = (0..columns).map(|column| (row as u8, column)).collect();
                        self.pick(place, numeric, list)
                    }
                    Some(_) => self.error("X3030", "array index out of bounds"),
                    None => {
                        let value = self.load(&place)?;
                        // Written to by row, only variables.
                        if let (Root::Registers(_) | Root::Array(_), None) =
                            (&place.root, &place.chosen)
                        {
                            self.advance(&mut place, index, 1);
                            place.ty = Type::vector(numeric.scalar, columns);
                            return Ok(place);
                        }
                        let value = self.straight(value);
                        let row = Type::vector(numeric.scalar, columns);
                        let ty = Type::Array(Rc::new(row.clone()), numeric.rows as u32);
                        let mut place = self.place_of_value(Value::new(ty, value.rows));
                        self.advance(&mut place, index, 1);
                        place.ty = row;
                        place.is_const = true;
                        Ok(place)
                    }
                }
            }
            Type::Numeric(numeric) => match known {
                Some(lane) if lane < numeric.columns as u32 => {
                    self.pick(place, numeric, Vec::from([(0, lane as u8)]))
                }
                Some(_) => self.error("X3030", "array index out of bounds"),
                None => {
                    place.lane = Some(self.settle(index));
                    // What the lane chooses from is remembered.
                    if place.chosen.is_none() {
                        let all = (0..numeric.columns).map(|lane| (0, lane)).collect();
                        place.chosen = Some((numeric, all));
                    }
                    place.ty = Type::vector(numeric.scalar, 1);
                    Ok(place)
                }
            },
            _ => self.error(
                "X3121",
                "array, matrix, vector, or indexable object type expected",
            ),
        }
    }

    /// Adds `index * scale` to where the place is.
    fn advance(&mut self, place: &mut Place, index: Operand, scale: u32) {
        let scale = self.integer(scale);
        let more = self.binary_row(Binary::Multiply, Scalar::Int, index, scale, 1);
        let total = match place.dynamic {
            Some(before) => self.binary_row(Binary::Add, Scalar::Int, before, more, 1),
            None => more,
        };
        place.dynamic = Some(self.settle(total));
    }

    /// Leaves an operand in a register that nobody else changes.
    pub fn settle(&mut self, operand: Operand) -> Operand {
        let is_settled = matches!(operand.file, File::Temp(_))
            && !operand.has_modifier()
            && !self.is_mutable(&operand);
        if is_settled || operand.known().is_some() {
            return operand;
        }
        self.copy(operand, 4)
    }

    pub fn copy(&mut self, operand: Operand, width: u8) -> Operand {
        let register = self.fresh();
        let to = Vec::from([Slot::temp(register, (1 << width) - 1)]);
        self.push(Instruction::new(Op::Mov, to, Vec::from([operand])));
        let lanes: [u8; 4] = core::array::from_fn(|lane| (lane as u8).min(width - 1));
        Operand::temp(register).choose(&lanes)
    }

    /// The same value, which will not change if its variable does.
    pub fn snapshot(&mut self, mut value: Value) -> Value {
        let width = value.width();
        for row in &mut value.rows {
            if self.is_mutable(row) {
                *row = self.copy(*row, width);
            }
        }
        value
    }

    /// The dynamic part of an operand.
    fn relative(&mut self, dynamic: Operand) -> Option<(u32, u8)> {
        let settled = match dynamic.file {
            File::Temp(_) => dynamic,
            _ => self.copy(dynamic, 1),
        };
        match settled.file {
            File::Temp(register) => Some((register, settled.lanes[0])),
            _ => None,
        }
    }

    // Reading.

    pub fn load(&mut self, place: &Place) -> Result<Value> {
        match place.ty.clone() {
            Type::Void => Ok(Value::void()),
            Type::Struct(one) => {
                let mut rows = Vec::new();
                for index in 0..one.fields.len() {
                    let mut place = place.clone();
                    self.member(&mut place, &one, index);
                    let value = self.load(&place)?;
                    rows.extend(self.straight(value).rows);
                }
                Ok(Value::new(place.ty.clone(), rows))
            }
            Type::Array(..) if matches!(place.root, Root::Blocks(_)) => {
                self.error("X3000", "arrays of constant buffers can only be indexed")
            }
            Type::Array(_, 0) if matches!(place.root, Root::Resource(_)) => {
                self.error("X3000", "unbounded resource arrays can only be indexed")
            }
            Type::Array(inner, count) => {
                let mut rows = Vec::new();
                for index in 0..count {
                    let mut place = place.clone();
                    if let Root::Structured {
                        object,
                        index: first,
                    } = &mut place.root
                        && matches!(object.file, File::Shared(_))
                        && place.extent != 0
                    {
                        *first = Operand::bits(index);
                        place.extent = 0;
                    } else {
                        place.offset += index
                            * match self.packing(&place.root) {
                                Some(packing) => layout::stride(&inner, packing),
                                None => inner.rows(),
                            };
                    }
                    place.ty = inner.as_ref().clone();
                    let value = self.load(&place)?;
                    rows.extend(self.straight(value).rows);
                }
                Ok(Value::new(place.ty.clone(), rows))
            }
            Type::Object(_) => match &place.root {
                Root::Resource(number) => {
                    let dynamic = place.dynamic.and_then(|dynamic| self.relative(dynamic));
                    let row = Operand {
                        row: place.offset,
                        dynamic,
                        is_uneven: place.is_uneven,
                        ..Operand::new(File::Resource(*number))
                    };
                    Ok(Value::single(place.ty.clone(), row))
                }
                Root::Value(value) => {
                    let row = value.rows.get(place.offset as usize).copied();
                    let mut row = row.unwrap_or(Operand::bits(0));
                    if let Some(dynamic) = place.dynamic {
                        // An array that was passed to a function: it has to be whole.
                        let rows = value.rows.iter().enumerate();
                        let is_whole = value.rows[0].dynamic.is_none()
                            && rows.into_iter().all(|(index, one)| {
                                Operand {
                                    row: value.rows[0].row + index as u32,
                                    ..value.rows[0]
                                } == *one
                            });
                        if !is_whole {
                            let message = "the resources to choose from must be a single array";
                            return self.error("X3512", message);
                        }
                        row.dynamic = self.relative(dynamic);
                        row.is_uneven |= place.is_uneven;
                    }
                    Ok(Value::single(place.ty.clone(), row))
                }
                _ => self.error("X3000", "objects cannot be stored"),
            },
            Type::Numeric(numeric) => self.load_numbers(place, numeric),
        }
    }

    fn load_numbers(&mut self, place: &Place, numeric: Numeric) -> Result<Value> {
        let (whole, chosen) = match &place.chosen {
            Some((whole, chosen)) => (*whole, Some(chosen)),
            None => (numeric, None),
        };
        let whole = self.load_whole(place, whole)?;
        let Some(chosen) = chosen else {
            return Ok(whole);
        };
        let lanes: Vec<Operand> = chosen
            .iter()
            .map(|(row, column)| match whole.is_transposed {
                true => whole.rows[*column as usize].lane(*row as usize),
                false => whole.rows[*row as usize].lane(*column as usize),
            })
            .collect();
        let row = self.gather(&lanes);
        let Some(lane) = place.lane else {
            return Ok(Value::single(place.ty.clone(), row));
        };
        let row = self.lane_at(row, lanes.len() as u8, lane);
        Ok(Value::single(place.ty.clone(), row))
    }

    /// The lane of a vector that another number says.
    fn lane_at(&mut self, row: Operand, width: u8, lane: Operand) -> Operand {
        let mut result = row.lane(0);
        for index in 1..width {
            let number = self.integer(index as u32);
            let is_it = self.compare(Binary::Equal, Scalar::Int, lane, number, 1);
            result = self.select(is_it, row.lane(index as usize), result, 1);
        }
        result
    }

    /// An integer constant, as this shader model has them.
    pub fn integer(&self, value: u32) -> Operand {
        match self.is_legacy() {
            true => Operand::float(value as i32 as f32),
            false => Operand::bits(value),
        }
    }

    /// All the numbers of a value.
    fn load_whole(&mut self, place: &Place, numeric: Numeric) -> Result<Value> {
        let ty = Type::Numeric(numeric);
        let rows = numeric.rows as u32;
        let is_matrix = numeric.shape == Shape::Matrix;
        match &place.root {
            Root::Value(value) => {
                let first = place.offset as usize;
                if let Some(dynamic) = place.dynamic {
                    return self.load_from_list(place, numeric, value.clone(), dynamic);
                }
                if value.is_transposed {
                    return Ok(value.clone());
                }
                let rows = value.rows.get(first..first + rows as usize);
                Ok(Value::new(ty, rows.unwrap_or(&[]).to_vec()))
            }
            Root::Registers(first) => {
                let first = *first;
                let list = |from: u32| {
                    (0..rows)
                        .map(move |row| Operand::temp(from + row))
                        .collect()
                };
                let Some(dynamic) = place.dynamic else {
                    return Ok(Value::new(ty, list(first + place.offset)));
                };
                let all = (0..place.extent)
                    .map(|row| Operand::temp(first + row))
                    .collect();
                let all = Value::new(ty, all);
                self.load_from_list(place, numeric, all, dynamic)
            }
            Root::Array(number) => {
                let dynamic = place.dynamic.and_then(|dynamic| self.relative(dynamic));
                let rows = (0..rows).map(|row| Operand {
                    row: place.offset + row,
                    dynamic,
                    ..Operand::new(File::Array(*number))
                });
                Ok(Value::new(ty, rows.collect()))
            }
            Root::Blocks(_) | Root::Resource(_) => self.error("X3000", "objects are not numbers"),
            Root::Block(number, instance) => {
                let (number, instance) = (*number, *instance);
                if self.program.blocks[number as usize].is_texture {
                    return self.fetch(place, numeric, number, instance);
                }
                let (registers, _) = layout::shape(numeric);
                if let Some(dynamic) = place.dynamic
                    && self.is_legacy()
                    && self.program.target.stage == super::Stage::Pixel
                {
                    return self.load_constants(place, numeric, number, dynamic);
                }
                let dynamic = place.dynamic.and_then(|dynamic| self.relative(dynamic));
                let chooser = instance.dynamic.and_then(|one| self.relative(one));
                let shift = (place.offset % 16 / 4) as u8;
                let rows = (0..registers).map(|register| {
                    let operand = Operand {
                        row: place.offset / 16 + register,
                        dynamic,
                        instance: instance.number,
                        chooser,
                        is_uneven: place.is_uneven,
                        ..Operand::new(File::Block(number))
                    };
                    operand.choose(&core::array::from_fn::<u8, 4, _>(|lane| {
                        (lane as u8 + shift).min(3)
                    }))
                });
                let value = Value {
                    ty,
                    rows: rows.collect(),
                    is_transposed: is_matrix && !numeric.is_row_major,
                };
                Ok(self.uniform_bools(value, numeric))
            }
            Root::Structured { object, index } => {
                let (registers, lanes) = layout::shape(numeric);
                let mut rows = Vec::new();
                for register in 0..registers {
                    let offset = self.byte_offset(place, register * lanes * 4);
                    let to = self.fresh();
                    let slots = Vec::from([Slot::temp(to, (1 << lanes) - 1)]);
                    let from = Vec::from([index.lane(0), offset, *object]);
                    self.push(Instruction::new(Op::LdStructured, slots, from));
                    rows.push(Operand::temp(to).choose(&[0, 1, 2, 3][..lanes as usize]));
                }
                Ok(Value {
                    ty,
                    rows,
                    is_transposed: is_matrix && !numeric.is_row_major,
                })
            }
            Root::Typed { object, at } => self.load_point(*object, *at, numeric),
        }
    }

    /// The constants of a `tbuffer`, which are read like a texture.
    fn fetch(
        &mut self,
        place: &Place,
        numeric: Numeric,
        number: u32,
        instance: Instance,
    ) -> Result<Value> {
        if self.is_legacy() {
            let target = self.program.target.name();
            let message = format!("Reading from texture buffers is unsupported on {target}");
            return self.error("X3546", message);
        }
        let (registers, lanes) = layout::shape(numeric);
        let chooser = instance.dynamic.and_then(|one| self.relative(one));
        let shift = (place.offset % 16 / 4) as u8;
        let mut rows = Vec::new();
        for register in 0..registers {
            let row = place.offset / 16 + register;
            let at = match place.dynamic {
                None => Operand::bits(row),
                Some(dynamic) => {
                    let row = Operand::bits(row);
                    let at = self.binary_row(Binary::Add, Scalar::Int, dynamic, row, 1);
                    at.lane(0)
                }
            };
            let object = Operand {
                row,
                instance: instance.number,
                chooser,
                is_uneven: place.is_uneven,
                ..Operand::new(File::Block(number))
            };
            let from: Vec<u8> = (shift..shift + lanes as u8).collect();
            let to = self.fresh();
            let slots = Vec::from([Slot::temp(to, (1 << lanes) - 1)]);
            let from = Vec::from([at, object.choose(&from)]);
            self.push(Instruction::new(Op::Ld, slots, from));
            rows.push(Operand::temp(to).choose(&[0, 1, 2, 3][..lanes as usize]));
        }
        let value = Value {
            ty: Type::Numeric(numeric),
            rows,
            is_transposed: numeric.shape == Shape::Matrix && !numeric.is_row_major,
        };
        Ok(self.uniform_bools(value, numeric))
    }

    /// Those that come from the program can be true with any number.
    fn uniform_bools(&mut self, mut value: Value, numeric: Numeric) -> Value {
        if numeric.scalar == Scalar::Bool {
            let width = value.width();
            for row in &mut value.rows {
                let zero = Operand::bits(0);
                *row = self.compare(Binary::NotEqual, Scalar::Int, *row, zero, width);
            }
        }
        value
    }

    /// The byte within a structured element.
    pub fn byte_offset(&mut self, place: &Place, more: u32) -> Operand {
        let fixed = Operand::bits(place.offset + more);
        match place.dynamic {
            None => fixed,
            Some(dynamic) => self
                .binary_row(Binary::Add, Scalar::Uint, dynamic, fixed, 1)
                .lane(0),
        }
    }

    /// One of the values of a list that is not in memory.
    fn load_from_list(
        &mut self,
        place: &Place,
        numeric: Numeric,
        list: Value,
        dynamic: Operand,
    ) -> Result<Value> {
        let ty = Type::Numeric(numeric);
        let (first, rows) = (place.offset as usize, numeric.rows as usize);
        if matches!(list.row().file, File::Vertex(_)) {
            let relative = self.relative(dynamic);
            let rows = list.rows[first..first + rows].iter().map(|row| Operand {
                dynamic: relative,
                ..*row
            });
            return Ok(Value::new(ty, rows.collect()));
        }
        if self.is_legacy() {
            return self.choose_row(place, numeric, &list.rows, dynamic);
        }
        let relative = self.relative(dynamic);
        let file = if list.is_known() {
            // Known numbers go in a table of the program.
            let known: Vec<[u32; 4]> = list.rows.iter().filter_map(Operand::known).collect();
            let table = &mut self.program.table;
            let found = table.windows(known.len()).position(|some| some == known);
            let start = found.unwrap_or_else(|| {
                table.extend_from_slice(&known);
                table.len() - known.len()
            });
            let rows = (0..rows).map(|row| Operand {
                row: (start + first + row) as u32,
                dynamic: relative,
                ..Operand::new(File::Table)
            });
            return Ok(Value::new(ty, rows.collect()));
        } else {
            self.program.arrays.push(list.rows.len() as u32);
            File::Array(self.program.arrays.len() as u32 - 1)
        };
        for (row, one) in list.rows.iter().enumerate() {
            let slot = Slot {
                row: row as u32,
                ..Slot::new(file, 0b1111)
            };
            self.push(Instruction::new(
                Op::Mov,
                Vec::from([slot]),
                Vec::from([*one]),
            ));
        }
        let rows = (0..rows).map(|row| Operand {
            row: (first + row) as u32,
            dynamic: relative,
            ..Operand::new(file)
        });
        Ok(Value::new(ty, rows.collect()))
    }

    /// Without registers that can be chosen: comparing one by one.
    fn choose_row(
        &mut self,
        place: &Place,
        numeric: Numeric,
        list: &[Operand],
        dynamic: Operand,
    ) -> Result<Value> {
        let (first, rows) = (place.offset as usize, numeric.rows as usize);
        if list.len() > 256 {
            return self.error(
                "X3500",
                "the array is too long to be indexed in this shader model",
            );
        }
        let mut chosen = list[first..first + rows].to_vec();
        for start in 1..=list.len().saturating_sub(first + rows) {
            let number = self.integer(start as u32);
            let is_it = self.compare(Binary::Equal, Scalar::Int, dynamic, number, 1);
            for (row, slot) in chosen.iter_mut().enumerate() {
                let other = list[first + start + row];
                *slot = self.select(is_it, other, *slot, numeric.columns);
            }
        }
        Ok(Value::new(Type::Numeric(numeric), chosen))
    }

    /// The same with the constants of a pixel shader.
    fn load_constants(
        &mut self,
        place: &Place,
        numeric: Numeric,
        block: u32,
        dynamic: Operand,
    ) -> Result<Value> {
        let members = &self.program.blocks[block as usize].members;
        let end = members.iter().find_map(|one| {
            let end = one.offset + layout::size(&one.ty, Packing::Rows);
            (one.offset <= place.offset && place.offset < end).then_some(end)
        });
        let end = end.unwrap_or(place.offset).div_ceil(16);
        let first = place.offset / 16;
        let (registers, lanes) = layout::shape(numeric);
        let list = (first..end).map(|row| Operand {
            row,
            ..Operand::new(File::Block(block))
        });
        let list: Vec<Operand> = list.collect();
        let is_transposed = numeric.shape == Shape::Matrix && !numeric.is_row_major;
        let stored = Numeric {
            rows: registers as u8,
            columns: lanes as u8,
            ..numeric
        };
        let mut from = place.clone();
        from.offset = 0;
        let value = self.choose_row(&from, stored, &list, dynamic)?;
        Ok(Value {
            ty: Type::Numeric(numeric),
            rows: value.rows,
            is_transposed,
        })
    }

    /// Joins up to four numbers from anywhere.
    pub fn gather(&mut self, lanes: &[Operand]) -> Operand {
        let Some(first) = lanes.first().copied() else {
            return Operand::bits(0);
        };
        let known: Option<Vec<u32>> = lanes
            .iter()
            .map(|one| one.known().map(|values| values[0]))
            .collect();
        if let Some(known) = known {
            let last = known[known.len() - 1];
            let values = core::array::from_fn(|lane| known.get(lane).copied().unwrap_or(last));
            return Operand::new(File::Immediate(values));
        }
        let same = |one: &Operand, other: &Operand| {
            one.is_same_place(other)
                && one.is_negative == other.is_negative
                && one.is_absolute == other.is_absolute
        };
        if lanes.iter().all(|one| same(one, &first)) {
            let last = lanes[lanes.len() - 1].lanes[0];
            let pick = |lane: usize| lanes.get(lane).map_or(last, |one| one.lanes[0]);
            return Operand {
                lanes: core::array::from_fn(pick),
                ..first
            };
        }
        let register = self.fresh();
        let mut done = 0u8;
        for (index, one) in lanes.iter().enumerate() {
            if done & 1 << index != 0 {
                continue;
            }
            let (mut mask, mut from) = (0, *one);
            let mut values = [0; 4];
            for (lane, other) in lanes.iter().enumerate().skip(index) {
                let is_known = one.known().is_some() && other.known().is_some();
                if done & 1 << lane == 0 && (same(one, other) || is_known) {
                    mask |= 1 << lane;
                    from.lanes[lane] = other.lanes[0];
                    values[lane] = other.known().map_or(0, |values| values[0]);
                }
            }
            if one.known().is_some() {
                from = Operand::new(File::Immediate(values));
            } else {
                // The lanes that are not written say the same as one that is.
                for lane in 0..4 {
                    if mask & 1 << lane == 0 {
                        from.lanes[lane] = one.lanes[0];
                    }
                }
            }
            done |= mask;
            let to = Vec::from([Slot::temp(register, mask)]);
            self.push(Instruction::new(Op::Mov, to, Vec::from([from])));
        }
        let last = lanes.len() as u8 - 1;
        let lanes: [u8; 4] = core::array::from_fn(|lane| (lane as u8).min(last));
        Operand::temp(register).choose(&lanes)
    }

    /// With a matrix, an operand for each row.
    pub fn straight(&mut self, value: Value) -> Value {
        let (true, Type::Numeric(numeric)) = (value.is_transposed, &value.ty) else {
            return value;
        };
        let rows = (0..numeric.rows as usize).map(|row| {
            let lanes: Vec<Operand> = value.rows.iter().map(|column| column.lane(row)).collect();
            self.gather(&lanes)
        });
        let rows = rows.collect();
        Value::new(value.ty, rows)
    }

    // Writing.

    /// Writes in some lanes of a register, if the guard says so.
    pub fn write(&mut self, slot: Slot, value: Operand, declared: Option<Operand>) {
        let guard = self.guard.filter(|guard| Some(*guard) != declared);
        let to = Vec::from([slot]);
        let Some(guard) = guard else {
            self.push(Instruction::new(Op::Mov, to, Vec::from([value])));
            return;
        };
        let before = Operand {
            row: slot.row,
            dynamic: slot.dynamic,
            ..Operand::new(slot.file)
        };
        let value = self.plain(value, 4);
        let from = Vec::from([guard.lane(0), value, before]);
        self.push(Instruction::new(Op::Movc, to, from));
    }

    /// Without sign changes, for the instructions that do not understand them.
    pub fn plain(&mut self, operand: Operand, width: u8) -> Operand {
        match operand.has_modifier() && !self.is_legacy() {
            true => self.copy(operand, width),
            false => operand,
        }
    }

    pub fn store(&mut self, place: &Place, value: Value) -> Result {
        let value = self.straight(value);
        // If it takes several instructions, the first ones cannot change what the rest read.
        let value = match value.rows.len() > 1 {
            true => self.snapshot(value),
            false => value,
        };
        self.store_rows(place, &value.rows)
    }

    fn store_rows(&mut self, place: &Place, rows: &[Operand]) -> Result {
        match place.ty.clone() {
            Type::Void => Ok(()),
            Type::Object(_) => self.error("X3000", "objects cannot be assigned"),
            Type::Struct(one) => {
                let mut first = 0;
                for index in 0..one.fields.len() {
                    let mut place = place.clone();
                    self.member(&mut place, &one, index);
                    let count = place.ty.rows() as usize;
                    self.store_rows(&place, &rows[first..first + count])?;
                    first += count;
                }
                Ok(())
            }
            Type::Array(inner, count) => {
                let each = inner.rows() as usize;
                for index in 0..count {
                    let mut place = place.clone();
                    let number = self.integer(index);
                    let value = Value::single(Type::INT, number);
                    if self.is_legacy() || !matches!(place.root, Root::Value(_)) {
                        place = self.element(place, value)?;
                    }
                    let first = index as usize * each;
                    self.store_rows(&place, &rows[first..first + each])?;
                }
                Ok(())
            }
            Type::Numeric(numeric) => self.store_numbers(place, numeric, rows),
        }
    }

    fn store_numbers(&mut self, place: &Place, numeric: Numeric, rows: &[Operand]) -> Result {
        let whole = place.chosen.as_ref().map_or(numeric, |(whole, _)| *whole);
        // What goes in each lane of each row.
        let mut changes: Vec<(u8, u8, Operand)> = Vec::new();
        match &place.chosen {
            None => {
                for row in 0..numeric.rows {
                    let from = rows[row as usize];
                    changes.extend(
                        (0..numeric.columns).map(|lane| (row, lane, from.lane(lane as usize))),
                    );
                }
            }
            Some((_, chosen)) => {
                for (index, (row, lane)) in chosen.iter().enumerate() {
                    let from = match place.lane {
                        Some(_) => rows[0].lane(0),
                        None => rows[0].lane(index),
                    };
                    changes.push((*row, *lane, from));
                }
            }
        }
        if let Some(lane) = place.lane {
            return self.store_lane(place, whole, &changes, lane);
        }
        match &place.root {
            Root::Value(_) | Root::Block(..) | Root::Blocks(_) | Root::Resource(_) => {
                self.error("X3025", "l-value specifies const object")
            }
            Root::Registers(first) => {
                let first = *first;
                let Some(dynamic) = place.dynamic else {
                    for (row, mask, from) in self.join(&changes) {
                        let register = first + place.offset + row as u32;
                        self.write(Slot::temp(register, mask), from, place.guard);
                    }
                    return Ok(());
                };
                // Only in Direct3D 9: the one it is, comparing.
                for (row, mask, from) in self.join(&changes) {
                    let base = place.offset + row as u32;
                    for index in 0..place.extent.saturating_sub(base) {
                        let number = self.integer(index);
                        let is_it = self.compare(Binary::Equal, Scalar::Int, dynamic, number, 1);
                        let slot = Slot::temp(first + base + index, mask);
                        self.guarded_write(is_it, slot, from);
                    }
                }
                Ok(())
            }
            Root::Array(number) => {
                let number = *number;
                let dynamic = place.dynamic.and_then(|dynamic| self.relative(dynamic));
                for (row, mask, from) in self.join(&changes) {
                    let slot = Slot {
                        row: place.offset + row as u32,
                        dynamic,
                        ..Slot::new(File::Array(number), mask)
                    };
                    self.write(slot, from, place.guard);
                }
                Ok(())
            }
            Root::Structured { object, index } => {
                let (object, index) = (*object, *index);
                self.check_writable(object)?;
                for (row, lane, from) in self.runs(whole, &changes) {
                    let byte = layout::number(whole, row as u32, lane as u32, Packing::Tight);
                    let offset = self.byte_offset(place, byte);
                    let width = from.len() as u8;
                    let from = self.gather(&from);
                    let from = self.plain(from, width);
                    let slot = Slot::of(&object, (1 << width) - 1);
                    let from = Vec::from([index.lane(0), offset, from]);
                    self.push(Instruction::new(
                        Op::StoreStructured,
                        Vec::from([slot]),
                        from,
                    ));
                }
                Ok(())
            }
            Root::Typed { object, at } => {
                let (object, at) = (*object, *at);
                self.check_writable(object)?;
                if place.chosen.is_some() && changes.len() < whole.columns as usize {
                    let message = "typed UAV stores must write all declared components";
                    return self.error("X3676", message);
                }
                let mut lanes: Vec<Operand> = Vec::new();
                for lane in 0..whole.columns {
                    let found = changes.iter().find(|(_, to, _)| *to == lane);
                    lanes.push(found.map_or(Operand::bits(0), |(_, _, from)| *from));
                }
                let from = self.gather(&lanes);
                let from = self.plain(from, whole.columns);
                let slot = Slot::of(&object, 0b1111);
                let from = Vec::from([at, from]);
                self.push(Instruction::new(Op::StoreUavTyped, Vec::from([slot]), from));
                Ok(())
            }
        }
    }

    fn check_writable(&self, object: Operand) -> Result {
        match object.file {
            File::Resource(number)
                if !self.program.resources[number as usize].object.is_writable =>
            {
                self.error("X3025", "l-value specifies const object")
            }
            _ => Ok(()),
        }
    }

    fn guarded_write(&mut self, condition: Operand, slot: Slot, from: Operand) {
        let before = self.guard;
        self.guard = Some(match before {
            Some(guard) => self.both(guard, condition, 1),
            None => condition,
        });
        self.write(slot, from, None);
        self.guard = before;
    }

    /// `v[i] = …`.
    fn store_lane(
        &mut self,
        place: &Place,
        whole: Numeric,
        changes: &[(u8, u8, Operand)],
        lane: Operand,
    ) -> Result {
        if let Root::Structured { .. } = place.root {
            let mut place = place.clone();
            let (row, first, from) = changes[0];
            place.offset += layout::number(whole, row as u32, first as u32, Packing::Tight);
            let step = match whole.shape == Shape::Matrix && !whole.is_row_major {
                true => whole.rows as u32 * 4,
                false => 4,
            };
            self.advance(&mut place, lane, step);
            (place.lane, place.chosen) = (None, None);
            place.ty = Type::vector(whole.scalar, 1);
            return self.store_rows(&place, &[from]);
        }
        for (index, (row, to, from)) in changes.iter().enumerate() {
            let number = self.integer(index as u32);
            let is_it = self.compare(Binary::Equal, Scalar::Int, lane, number, 1);
            let mut one = place.clone();
            one.lane = None;
            one.chosen = Some((whole, Vec::from([(*row, *to)])));
            one.guard = None;
            let before = self.guard;
            self.guard = Some(match before {
                Some(guard) => self.both(guard, is_it, 1),
                None => is_it,
            });
            let result = self.store_rows(&one, &[*from]);
            self.guard = before;
            result?;
        }
        Ok(())
    }

    /// Changes grouped by row, with their mask and what goes in each lane.
    fn join(&mut self, changes: &[(u8, u8, Operand)]) -> Vec<(u8, u8, Operand)> {
        let mut found: Vec<(u8, u8, Operand)> = Vec::new();
        for row in 0..4 {
            let mut list: Vec<_> = changes.iter().filter(|(one, ..)| *one == row).collect();
            list.sort_by_key(|(_, lane, _)| *lane);
            if list.is_empty() {
                continue;
            }
            let mask = list.iter().fold(0, |mask, (_, lane, _)| mask | 1 << lane);
            let lanes: Vec<Operand> = list.iter().map(|(_, _, from)| *from).collect();
            found.push((row, mask, self.gather(&lanes).place(mask)));
        }
        found
    }

    /// Changes that are next to each other in memory, from where they start.
    fn runs(&self, whole: Numeric, changes: &[(u8, u8, Operand)]) -> Vec<(u8, u8, Vec<Operand>)> {
        let byte =
            |row: u8, lane: u8| layout::number(whole, row as u32, lane as u32, Packing::Tight);
        let mut sorted = changes.to_vec();
        sorted.sort_by_key(|(row, lane, _)| byte(*row, *lane));
        let mut found: Vec<(u8, u8, Vec<Operand>)> = Vec::new();
        for (row, lane, from) in sorted {
            if let Some((first, start, list)) = found.last_mut()
                && list.len() < 4
                && byte(*first, *start) + list.len() as u32 * 4 == byte(row, lane)
            {
                list.push(from);
                continue;
            }
            found.push((row, lane, Vec::from([from])));
        }
        found
    }
}

/// How many blocks an array of them has.
pub fn blocks(ty: &Type) -> u32 {
    match ty {
        Type::Array(inner, count) => blocks(inner) * count,
        _ => 1,
    }
}

/// `.xyz`, `._m00_m11`, `._11_22`: which numbers, by row and column.
fn swizzle(numeric: Numeric, name: &str) -> Option<Vec<(u8, u8)>> {
    let mut found = Vec::new();
    if numeric.shape == Shape::Matrix {
        let mut parts = name.split('_');
        if !parts.next()?.is_empty() {
            return None;
        }
        for part in parts {
            let (digits, first) = match part.strip_prefix('m') {
                Some(digits) => (digits, b'0'),
                None => (part, b'1'),
            };
            let [row, column] = digits.as_bytes() else {
                return None;
            };
            let (row, column) = (row.checked_sub(first)?, column.checked_sub(first)?);
            if row >= numeric.rows || column >= numeric.columns {
                return None;
            }
            found.push((row, column));
        }
    } else {
        let is_color = name.starts_with(['r', 'g', 'b', 'a']);
        for letter in name.chars() {
            let lane = lane_of(letter.encode_utf8(&mut [0; 4]))?;
            if lane >= numeric.columns || is_color != matches!(letter, 'r' | 'g' | 'b' | 'a') {
                return None;
            }
            found.push((0, lane));
        }
    }
    (1..=4).contains(&found.len()).then_some(found)
}
