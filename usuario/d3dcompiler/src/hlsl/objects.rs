//! Textures, samplers, buffers and streams: what is done with them.

use super::Result;
use super::ast::*;
use super::code::*;
use super::layout::Resource;
use super::lower::Lowerer;
use super::places::{Place, Root};
use alloc::format;
use alloc::rc::Rc;
use alloc::vec::Vec;

const fn float(columns: u8) -> Type {
    Type::vector(Scalar::Float, columns)
}

impl Lowerer<'_> {
    fn object_of(&self, value: &Value) -> Option<Object> {
        match &value.ty {
            Type::Object(object) => Some(object.clone()),
            _ => None,
        }
    }

    /// `object.name(…)`.
    pub fn method(&mut self, value: Value, name: &str, all: &[Expr]) -> Result<Value> {
        let Some(object) = self.object_of(&value) else {
            return self.error("X3018", format!("invalid subscript '{name}'"));
        };
        let at = self.at;
        let operand = value.row();
        let result = match object.kind {
            Kind::Typed(dimension) => self.texture(&object, dimension, operand, name, all)?,
            Kind::Structured(_) => self.structured(&object, value, name, all)?,
            Kind::Raw => self.raw(operand, name, all)?,
            Kind::Stream(_) => self.append(operand, name, all)?,
            _ => None,
        };
        self.at = at;
        match result {
            Some(value) => Ok(value),
            None => self.error("X3018", format!("invalid subscript '{name}'")),
        }
    }

    fn arguments(&mut self, all: &[Expr]) -> Result<Vec<Value>> {
        let mut values = Vec::new();
        for one in all {
            let value = self.value(one)?;
            values.push(self.snapshot(value));
        }
        Ok(values)
    }

    /// The numbers a point has, without doing anything with those that are left over.
    fn point(&mut self, value: &Value, scalar: Scalar, count: u8) -> Result<Operand> {
        let value = self.cast(value.clone(), &Type::vector(scalar, count))?;
        Ok(value.row())
    }

    /// Numbers that are added to the coordinates and have to be known.
    fn offset(&mut self, value: Option<&Value>) -> Result<[i8; 3]> {
        let Some(value) = value else {
            return Ok([0; 3]);
        };
        let numbers = self.numbers(value.clone());
        let mut offsets = [0; 3];
        for (slot, (one, _)) in offsets.iter_mut().zip(numbers) {
            let Some(known) = one.known() else {
                return self.error("X3512", "texture access offsets must be literal numbers");
            };
            *slot = known[0] as i32 as i8;
        }
        Ok(offsets)
    }

    /// Reads from a texture or a buffer into a new register, with the type of its elements.
    fn read(&mut self, op: Op, ty: &Type, from: Vec<Operand>, offsets: [i8; 3]) -> Result<Value> {
        let Some(numeric) = ty.numeric() else {
            return self.error("X3000", "the elements of a texture must be numbers");
        };
        let register = self.fresh();
        let mask = (1 << numeric.count().min(4)) - 1;
        self.push(Instruction {
            offsets,
            ..Instruction::new(op, Vec::from([Slot::temp(register, mask)]), from)
        });
        let lanes: Vec<u8> = (0..numeric.count().min(4) as u8).collect();
        let row = Operand::temp(register).choose(&lanes);
        let plain = Type::vector(numeric.scalar, numeric.count().min(4) as u8);
        self.cast(Value::single(plain, row), ty)
    }

    fn texture(
        &mut self,
        object: &Object,
        dimension: Dimension,
        texture: Operand,
        name: &str,
        all: &[Expr],
    ) -> Result<Option<Value>> {
        if name == "GetDimensions" {
            return self.dimensions(object, dimension, texture, all).map(Some);
        }
        let values = self.arguments(all)?;
        let coordinates = dimension.coordinates();
        // The layer of an array does not have an offset.
        if name == "Load" {
            let Some(point) = values.first() else {
                return Ok(None);
            };
            if object.is_writable {
                let at = self.point(point, Scalar::Int, coordinates)?;
                return self
                    .read(
                        Op::LdUavTyped,
                        &object.element,
                        Vec::from([at, texture]),
                        [0; 3],
                    )
                    .map(Some);
            }
            if dimension.is_many() {
                let at = self.point(point, Scalar::Int, coordinates)?;
                let Some(sample) = values.get(1) else {
                    return Ok(None);
                };
                let sample = self.point(sample, Scalar::Int, 1)?;
                let offsets = self.offset(values.get(2))?;
                let from = Vec::from([at, texture, sample]);
                return self
                    .read(Op::LdMs, &object.element, from, offsets)
                    .map(Some);
            }
            let at = match dimension {
                Dimension::Buffer => self.point(point, Scalar::Int, 1)?,
                _ => {
                    let point = self.point(point, Scalar::Int, coordinates + 1)?;
                    // The level always goes last.
                    let lanes: [u8; 4] = core::array::from_fn(|lane| match lane {
                        3 => coordinates,
                        lane => (lane as u8).min(coordinates - 1),
                    });
                    point.choose(&lanes)
                }
            };
            let offsets = self.offset(values.get(1))?;
            return self
                .read(Op::Ld, &object.element, Vec::from([at, texture]), offsets)
                .map(Some);
        }
        if name == "GetSamplePosition" {
            let Some(sample) = values.first() else {
                return Ok(None);
            };
            let sample = self.point(sample, Scalar::Int, 1)?;
            return self
                .read(
                    Op::SamplePos,
                    &float(2),
                    Vec::from([texture, sample]),
                    [0; 3],
                )
                .map(Some);
        }
        // The rest go through a sampler.
        let [sampler, point, rest @ ..] = &values[..] else {
            return Ok(None);
        };
        if !matches!(
            &sampler.ty,
            Type::Object(Object {
                kind: Kind::Sampler(_) | Kind::Comparison,
                ..
            })
        ) {
            return self.error(
                "X3013",
                format!("'{name}': the first argument must be a sampler"),
            );
        }
        let at = self.point(point, Scalar::Float, coordinates)?;
        let mut sampler = sampler.row();
        let mut texture = texture;
        if self.is_legacy() {
            // Direct3D 9 only has one thing for both.
            sampler = self.joined(sampler, texture, dimension);
            texture = sampler;
        }
        let mut from = Vec::from([at, texture, sampler]);
        let slope = match dimension.is_array() {
            true => coordinates - 1,
            false => coordinates,
        };
        let element = &object.element;
        // How many numbers go after the point, and what each one is.
        let (op, extra): (Op, &[u8]) = match name {
            "Sample" => (Op::Sample, &[]),
            "SampleLevel" => (Op::SampleL, &[1]),
            "SampleBias" => (Op::SampleB, &[1]),
            "SampleCmp" => (Op::SampleC, &[1]),
            "SampleCmpLevelZero" => (Op::SampleCLz, &[1]),
            "SampleGrad" => (Op::SampleD, &[0, 0]),
            "CalculateLevelOfDetail" | "CalculateLevelOfDetailUnclamped" => {
                let from = Vec::from([self.point(point, Scalar::Float, slope)?, texture, sampler]);
                let value = self.read(Op::Lod, &float(2), from, [0; 3])?;
                let lane = if name.ends_with("Unclamped") { 1 } else { 0 };
                return Ok(Some(Value::single(Type::FLOAT, value.row().lane(lane))));
            }
            _ if name.starts_with("Gather") => {
                return self.gather_four(name, element, from, rest).map(Some);
            }
            _ => return Ok(None),
        };
        if rest.len() < extra.len() {
            return self.error("X3013", format!("'{name}': too few arguments"));
        }
        for (value, count) in rest.iter().zip(extra) {
            let count = if *count == 0 { slope } else { *count };
            from.push(self.point(value, Scalar::Float, count)?);
        }
        let offsets = self.offset(rest.get(extra.len()))?;
        if matches!(op, Op::SampleC | Op::SampleCLz) {
            return self.read(op, &Type::FLOAT, from, offsets).map(Some);
        }
        self.read(op, element, from, offsets).map(Some)
    }

    /// The four points around one.
    fn gather_four(
        &mut self,
        name: &str,
        element: &Type,
        mut from: Vec<Operand>,
        rest: &[Value],
    ) -> Result<Value> {
        let target = self.program.target;
        if (target.major, target.minor) < (4, 1) {
            return self.error("X3000", format!("'{name}' needs shader model 4.1"));
        }
        let what = name.trim_start_matches("Gather");
        let (is_compared, what) = match what.strip_prefix("Cmp") {
            Some(rest) => (true, rest),
            None => (false, what),
        };
        let lane = match what {
            "" | "Red" => 0,
            "Green" => 1,
            "Blue" => 2,
            "Alpha" => 3,
            _ => return self.error("X3018", format!("invalid subscript '{name}'")),
        };
        if let Some(sampler) = from.last_mut() {
            *sampler = sampler.lane(lane);
        }
        let mut rest = rest.iter();
        if is_compared {
            let Some(value) = rest.next() else {
                return self.error("X3013", format!("'{name}': too few arguments"));
            };
            from.push(self.point(value, Scalar::Float, 1)?);
        }
        let mut op = if is_compared {
            Op::Gather4C
        } else {
            Op::Gather4
        };
        let offset = rest.next();
        if rest.next().is_some() {
            let message = format!("'{name}' with four offsets is not supported by this compiler");
            return self.error("X3000", message);
        }
        let mut offsets = [0; 3];
        match offset {
            Some(value) if !value.is_known() => {
                if target.major < 5 {
                    return self.error("X3512", "texture access offsets must be literal numbers");
                }
                op = if is_compared {
                    Op::Gather4PoC
                } else {
                    Op::Gather4Po
                };
                let more = self.point(value, Scalar::Int, 2)?;
                from.insert(1, more);
            }
            offset => offsets = self.offset(offset)?,
        }
        let scalar = match element.numeric() {
            Some(numeric) if !is_compared => numeric.scalar,
            _ => Scalar::Float,
        };
        self.read(op, &Type::vector(scalar, 4), from, offsets)
    }

    /// `GetDimensions([level,] width, …)`.
    fn dimensions(
        &mut self,
        object: &Object,
        dimension: Dimension,
        texture: Operand,
        all: &[Expr],
    ) -> Result<Value> {
        let uint = Type::vector(Scalar::Uint, 4);
        let single = |lane: usize, value: &Value| Value::single(Type::UINT, value.row().lane(lane));
        if dimension == Dimension::Buffer {
            let value = self.read(Op::BufInfo, &Type::UINT, Vec::from([texture]), [0; 3])?;
            if let Some(one) = all.first() {
                self.give(one, value)?;
            }
            return Ok(Value::void());
        }
        let sizes = match dimension {
            Dimension::One => 1,
            Dimension::OneArray | Dimension::Two | Dimension::Cube | Dimension::TwoMany => 2,
            _ => 3,
        };
        let has_level = all.len() == sizes + 2 && !dimension.is_many() && !object.is_writable;
        let (level, outputs) = match has_level {
            true => {
                let value = self.value(&all[0])?;
                (self.point(&value, Scalar::Int, 1)?, &all[1..])
            }
            false => (Operand::bits(0), all),
        };
        let value = self.read(Op::ResInfo, &uint, Vec::from([level, texture]), [0; 3])?;
        // The layers of an array always go third.
        let places: &[usize] = match dimension {
            Dimension::OneArray => &[0, 2],
            _ => &[0, 1, 2],
        };
        for (index, one) in outputs.iter().enumerate() {
            let one_value = match index {
                index if index < sizes => single(places[index], &value),
                _ if dimension.is_many() => {
                    self.read(Op::SampleInfo, &Type::UINT, Vec::from([texture]), [0; 3])?
                }
                _ => single(3, &value),
            };
            self.give(one, one_value)?;
        }
        Ok(Value::void())
    }

    /// `object[index]`.
    pub fn object_element(&mut self, place: Place, object: &Object, index: Value) -> Result<Place> {
        let operand = self.load(&place)?.row();
        let mut result = Place {
            ty: object.element.as_ref().clone(),
            offset: 0,
            dynamic: None,
            extent: 0,
            chosen: None,
            lane: None,
            guard: None,
            is_const: !object.is_writable,
            root: Root::Structured {
                object: operand,
                index: Operand::bits(0),
            },
        };
        let index = self.snapshot(index);
        match object.kind {
            Kind::Structured(_) => {
                let index = self.point(&index, Scalar::Int, 1)?;
                result.root = Root::Structured {
                    object: operand,
                    index,
                };
            }
            Kind::Typed(dimension) => {
                let count = dimension.coordinates();
                let point = self.point(&index, Scalar::Int, count)?;
                let is_plain = object.is_writable || dimension == Dimension::Buffer;
                let at = if is_plain || dimension.is_many() {
                    point
                } else {
                    // Always from the largest level.
                    let zero = Operand::bits(0);
                    let lane = |lane: u8| point.lane(lane.min(count - 1) as usize);
                    self.gather(&[lane(0), lane(1), lane(2), zero])
                };
                result.root = Root::Typed {
                    object: operand,
                    at,
                };
            }
            _ => {
                return self.error(
                    "X3121",
                    "array, matrix, vector, or indexable object type expected",
                );
            }
        }
        Ok(result)
    }

    /// Reads the point of a [`Root::Typed`].
    pub fn load_point(&mut self, texture: Operand, at: Operand, numeric: Numeric) -> Result<Value> {
        let File::Resource(number) = texture.file else {
            return self.error("X3000", "a texture was expected");
        };
        let object = &self.program.resources[number as usize].object;
        let is_many = matches!(object.kind, Kind::Typed(dimension) if dimension.is_many());
        let ty = Type::Numeric(numeric);
        match (object.is_writable, is_many) {
            (true, _) => self.read(Op::LdUavTyped, &ty, Vec::from([at, texture]), [0; 3]),
            (_, true) => self.read(
                Op::LdMs,
                &ty,
                Vec::from([at, texture, Operand::bits(0)]),
                [0; 3],
            ),
            _ => self.read(Op::Ld, &ty, Vec::from([at, texture]), [0; 3]),
        }
    }

    fn structured(
        &mut self,
        object: &Object,
        value: Value,
        name: &str,
        all: &[Expr],
    ) -> Result<Option<Value>> {
        let operand = value.row();
        let place = self.place_of_value(value);
        match (name, all) {
            ("Load", [index, ..]) => {
                let index = self.value(index)?;
                let place = self.object_element(place, object, index)?;
                self.load(&place).map(Some)
            }
            ("GetDimensions", [count, rest @ ..]) => {
                let value = self.read(Op::BufInfo, &Type::UINT, Vec::from([operand]), [0; 3])?;
                self.give(count, value)?;
                if let Some(stride) = rest.first() {
                    let bytes = super::layout::size(&object.element, super::layout::Packing::Tight);
                    self.give(stride, Value::single(Type::UINT, Operand::bits(bytes)))?;
                }
                Ok(Some(Value::void()))
            }
            ("IncrementCounter", []) => Ok(Some(self.count(operand, true))),
            ("DecrementCounter", []) => Ok(Some(self.count(operand, false))),
            ("Append", [one]) => {
                let one = self.value(one)?;
                let one = self.cast(one, &object.element)?;
                let index = self.count(operand, true);
                let place = self.object_element(place, object, index)?;
                self.store(&place, one)?;
                Ok(Some(Value::void()))
            }
            ("Consume", []) => {
                let index = self.count(operand, false);
                let place = self.object_element(place, object, index)?;
                self.load(&place).map(Some)
            }
            _ => Ok(None),
        }
    }

    /// Moves the counter of a buffer and gives the place that corresponds.
    fn count(&mut self, operand: Operand, is_up: bool) -> Value {
        if let File::Resource(number) = operand.file {
            self.program.resources[number as usize].has_counter = true;
        }
        let register = self.fresh();
        let shared = Slot {
            row: operand.row,
            ..Slot::new(operand.file, 0)
        };
        let op = if is_up { Op::ImmAlloc } else { Op::ImmConsume };
        let to = Vec::from([Slot::temp(register, 1), shared]);
        self.push(Instruction::new(op, to, Vec::new()));
        Value::single(Type::UINT, Operand::temp(register).lane(0))
    }

    fn raw(&mut self, operand: Operand, name: &str, all: &[Expr]) -> Result<Option<Value>> {
        let count = match name.trim_start_matches(|letter: char| !letter.is_ascii_digit()) {
            "2" => 2,
            "3" => 3,
            "4" => 4,
            _ => 1,
        };
        if name == "GetDimensions" {
            let value = self.read(Op::BufInfo, &Type::UINT, Vec::from([operand]), [0; 3])?;
            if let Some(one) = all.first() {
                self.give(one, value)?;
            }
            return Ok(Some(Value::void()));
        }
        let [address, rest @ ..] = all else {
            return Ok(None);
        };
        let address = self.value(address)?;
        let address = self.snapshot(address);
        let address = self.point(&address, Scalar::Uint, 1)?;
        if let Some(what) = name.strip_prefix("Interlocked") {
            let place = Place {
                root: Root::Typed {
                    object: operand,
                    at: address,
                },
                ty: match rest.first() {
                    // Whether it is signed depends on what is compared.
                    Some(one) => {
                        let length = self.program.code.len();
                        let value = self.value(one)?;
                        self.program.code.truncate(length);
                        match value.ty.numeric() {
                            Some(Numeric {
                                scalar: Scalar::Int,
                                ..
                            }) => Type::INT,
                            _ => Type::UINT,
                        }
                    }
                    None => Type::UINT,
                },
                ..self.place_of_value(Value::void())
            };
            return self.atomic(what, place, rest).map(Some);
        }
        if name.starts_with("Load") {
            let ty = Type::vector(Scalar::Uint, count);
            return self
                .read(Op::LdRaw, &ty, Vec::from([address, operand]), [0; 3])
                .map(Some);
        }
        if name.starts_with("Store")
            && let Some(value) = rest.first()
        {
            let value = self.value(value)?;
            let row = match value.ty.numeric() {
                // The bits of a decimal are kept as they are.
                Some(Numeric {
                    scalar: Scalar::Float,
                    ..
                }) => {
                    let value = self.cast(value, &float(count))?;
                    self.convert(value.row(), Scalar::Float, Scalar::Uint, count)
                }
                _ => self.point(&value, Scalar::Uint, count)?,
            };
            let row = self.plain(row, count);
            let slot = Slot {
                row: operand.row,
                ..Slot::new(operand.file, (1 << count) - 1)
            };
            let from = Vec::from([address, row]);
            self.push(Instruction::new(Op::StoreRaw, Vec::from([slot]), from));
            return Ok(Some(Value::void()));
        }
        Ok(None)
    }

    /// What a geometry shader gives out.
    fn append(&mut self, operand: Operand, name: &str, all: &[Expr]) -> Result<Option<Value>> {
        let File::Stream(number) = operand.file else {
            return Ok(None);
        };
        let is_only = self.streams.len() == 1;
        let from = match is_only {
            true => Vec::new(),
            false => Vec::from([operand]),
        };
        match (name, all) {
            ("Append", [one]) => {
                let value = self.value(one)?;
                let (ty, exits) = self.streams[number as usize].clone();
                let value = self.cast(value, &ty)?;
                let value = self.straight(value);
                for exit in exits {
                    let row = self.part(&value, exit.part).place(exit.slot.mask);
                    let to = Vec::from([exit.slot]);
                    self.push(Instruction::new(Op::Mov, to, Vec::from([row])));
                }
                let op = if is_only { Op::Emit } else { Op::EmitStream };
                self.push(Instruction::new(op, Vec::new(), from));
                Ok(Some(Value::void()))
            }
            ("RestartStrip", []) => {
                let op = if is_only { Op::Cut } else { Op::CutStream };
                self.push(Instruction::new(op, Vec::new(), from));
                Ok(Some(Value::void()))
            }
            _ => Ok(None),
        }
    }

    // The textures of Direct3D 9.

    /// `tex2D`, `texCUBElod`… without the `tex`.
    pub fn old_sample(&mut self, name: &str, values: Vec<Value>) -> Result<Value> {
        let shapes = [
            ("1D", Dimension::One),
            ("2D", Dimension::Two),
            ("3D", Dimension::Three),
            ("CUBE", Dimension::Cube),
        ];
        let found = shapes
            .into_iter()
            .find_map(|(shape, dimension)| name.strip_prefix(shape).map(|how| (dimension, how)));
        let (Some((dimension, how)), [sampler, point, rest @ ..]) = (found, &values[..]) else {
            return self.error("X3004", format!("undeclared identifier 'tex{name}'"));
        };
        let is_sampler = matches!(
            &sampler.ty,
            Type::Object(Object {
                kind: Kind::Sampler(_),
                ..
            })
        );
        if !is_sampler {
            return self.error(
                "X3013",
                format!("'tex{name}': the first argument must be a sampler"),
            );
        }
        let sampler = sampler.row();
        let texture = match self.is_legacy() {
            true => sampler,
            false => self.texture_of(sampler, dimension),
        };
        let count = dimension.coordinates();
        let mut op = Op::Sample;
        let mut extra = Vec::new();
        let at = match how {
            "" | "grad" => {
                if let [across, down, ..] = rest {
                    op = Op::SampleD;
                    extra.push(self.point(across, Scalar::Float, count)?);
                    extra.push(self.point(down, Scalar::Float, count)?);
                }
                self.point(point, Scalar::Float, count)?
            }
            "lod" | "bias" | "proj" => {
                let whole = self.point(point, Scalar::Float, 4)?;
                let last = whole.lane(3);
                match how {
                    "proj" if self.is_legacy() => {
                        op = Op::SampleProjected;
                        whole
                    }
                    "proj" => {
                        let scalar = Scalar::Float;
                        self.binary_row(Binary::Divide, scalar, whole, last, count)
                    }
                    _ => {
                        op = if how == "lod" {
                            Op::SampleL
                        } else {
                            Op::SampleB
                        };
                        extra.push(last);
                        let lanes: Vec<u8> = (0..count).collect();
                        whole.choose(&lanes)
                    }
                }
            }
            _ => return self.error("X3004", format!("undeclared identifier 'tex{name}'")),
        };
        let mut from = Vec::from([at, texture, sampler]);
        from.extend(extra);
        self.read(op, &float(4), from, [0; 3])
    }

    /// The Direct3D 9 sampler for a texture and a sampler: one for each pair, with both names.
    fn joined(&mut self, sampler: Operand, texture: Operand, dimension: Dimension) -> Operand {
        let (File::Resource(one), File::Resource(other)) = (sampler.file, texture.file) else {
            return sampler;
        };
        let all = &mut self.program.resources;
        let name = |number: u32, row: u32| {
            let one = &all[number as usize];
            match one.sizes.is_empty() {
                true => one.name.clone(),
                false => format!("{}[{row}]", one.name),
            }
        };
        let name = format!("{}+{}", name(one, sampler.row), name(other, texture.row));
        let index = all
            .iter()
            .position(|one| one.name == name)
            .unwrap_or_else(|| {
                let mut pair = all[one as usize].clone();
                pair.object.kind = Kind::Sampler(Some(dimension));
                pair.sizes.clear();
                (pair.name, pair.count, pair.asked) = (name, 1, None);
                all.push(pair);
                all.len() - 1
            });
        Operand::new(File::Resource(index as u32))
    }

    /// The texture that goes with a Direct3D 9 sampler.
    fn texture_of(&mut self, sampler: Operand, dimension: Dimension) -> Operand {
        let File::Resource(number) = sampler.file else {
            return sampler;
        };
        let mut all = self.program.resources.iter();
        let found = all.position(|one| one.sampler == Some(number));
        let index = found.unwrap_or_else(|| {
            let from = self.program.resources[number as usize].clone();
            self.program.resources.push(Resource {
                object: Object {
                    kind: Kind::Typed(dimension),
                    is_writable: false,
                    element: Rc::new(float(4)),
                },
                sampler: Some(number),
                ..from
            });
            self.program.resources.len() - 1
        });
        Operand {
            file: File::Resource(index as u32),
            ..sampler
        }
        .choose(&[0, 1, 2, 3])
    }
}
