//! The functions that HLSL already has.

use super::ast::*;
use super::code::*;
use super::lower::Lowerer;
use super::places::{Place, Root};
use super::{Result, Stage};
use alloc::format;
use alloc::string::ToString;
use alloc::vec::Vec;
use core::f32::consts::{FRAC_PI_2, LN_2, LOG2_E, LOG10_2, PI};

/// Those that leave something in their arguments.
pub fn writes_arguments(name: &str) -> bool {
    matches!(name, "modf" | "frexp" | "sincos") || name.starts_with("Interlocked")
}

/// Those that compare with the neighboring points.
pub fn has_slope(name: &str) -> bool {
    matches!(name, "fwidth") || name.starts_with("dd") || name.starts_with("tex")
}

/// Those that cannot be undone.
pub fn has_effect(name: &str) -> bool {
    name.starts_with("Interlocked") || name.contains("Barrier") || name == "clip"
}

const fn float(columns: u8) -> Type {
    Type::vector(Scalar::Float, columns)
}

impl Lowerer<'_> {
    /// `None` if there is none with that name.
    pub fn intrinsic(&mut self, name: &str, all: &[Expr]) -> Result<Option<Value>> {
        if let Some(value) = self.with_results(name, all)? {
            return Ok(Some(value));
        }
        if name.ends_with("Barrier") || name.ends_with("BarrierWithGroupSync") {
            return self.barrier(name).map(Some);
        }
        let mut values = Vec::new();
        for one in all {
            let value = self.value(one)?;
            values.push(match all.len() > 1 {
                true => self.snapshot(value),
                false => value,
            });
        }
        if let Some(rest) = name.strip_prefix("tex") {
            return self.old_sample(rest, values).map(Some);
        }
        let result = match &values[..] {
            [] => None,
            [one] => self.of_one(name, one.clone())?,
            [one, other] => self.of_two(name, one.clone(), other.clone())?,
            [one, other, third] => {
                self.of_three(name, one.clone(), other.clone(), third.clone())?
            }
            _ => None,
        };
        const KNOWN: [&str; 12] = [
            "abs",
            "clamp",
            "dot",
            "lerp",
            "max",
            "min",
            "mul",
            "normalize",
            "pow",
            "saturate",
            "smoothstep",
            "step",
        ];
        if result.is_none() && KNOWN.contains(&name) {
            return self.error(
                "X3013",
                format!("'{name}': no matching {}-parameter function", all.len()),
            );
        }
        Ok(result)
    }

    /// Does something with each row.
    fn each(
        &mut self,
        value: Value,
        mut run: impl FnMut(&mut Self, Operand, u8) -> Operand,
    ) -> Value {
        let width = value.width();
        let mut result = value.clone();
        for row in &mut result.rows {
            *row = run(self, *row, width);
        }
        result
    }

    /// The same with several values of the same type.
    fn together(
        &mut self,
        values: Vec<Value>,
        only: Option<Scalar>,
        mut run: impl FnMut(&mut Self, &[Operand], Scalar, u8) -> Operand,
    ) -> Result<Value> {
        let (values, numeric) = self.unify(values, only)?;
        let mut rows = Vec::new();
        for row in 0..numeric.rows as usize {
            let list: Vec<Operand> = values.iter().map(|value| value.rows[row]).collect();
            rows.push(run(self, &list, numeric.scalar, numeric.columns));
        }
        Ok(Value::new(Type::Numeric(numeric), rows))
    }

    fn unify(&mut self, values: Vec<Value>, only: Option<Scalar>) -> Result<(Vec<Value>, Numeric)> {
        let mut shape: Option<Numeric> = None;
        let mut scalar = Scalar::Int;
        for value in &values {
            let Some(numeric) = value.ty.numeric() else {
                return self.error("X3013", "numeric arguments expected");
            };
            scalar = scalar.max(numeric.scalar);
            shape = match shape {
                None => Some(numeric),
                Some(before) => super::math::join(before, numeric),
            };
            if shape.is_none() {
                return self.error("X3013", "the arguments do not have the same dimensions");
            }
        }
        let shape = shape.unwrap_or(Numeric::vector(Scalar::Float, 1));
        let numeric = shape.with(only.unwrap_or(scalar));
        let mut done = Vec::new();
        for value in values {
            let value = self.cast(value, &Type::Numeric(numeric))?;
            done.push(self.straight(value));
        }
        Ok((done, numeric))
    }

    fn floats(&mut self, value: Value) -> Result<Value> {
        match value.ty.numeric() {
            Some(numeric) => {
                let ty = Type::Numeric(numeric.with(Scalar::Float));
                self.cast(value, &ty)
            }
            None => self.error("X3013", "numeric arguments expected"),
        }
    }

    // Small sums that are repeated.

    fn add(&mut self, one: Operand, other: Operand, width: u8) -> Operand {
        self.binary_row(Binary::Add, Scalar::Float, one, other, width)
    }

    fn times(&mut self, one: Operand, other: Operand, width: u8) -> Operand {
        self.binary_row(Binary::Multiply, Scalar::Float, one, other, width)
    }

    fn scaled(&mut self, one: Operand, factor: f32, width: u8) -> Operand {
        self.times(one, Operand::float(factor), width)
    }

    fn mad(&mut self, one: Operand, other: Operand, third: Operand, width: u8) -> Operand {
        self.op(Op::Mad, width, &[one, other, third])
    }

    /// `((a·x + b)·x + c)·x + …`.
    fn polynomial(&mut self, x: Operand, factors: &[f32], width: u8) -> Operand {
        let mut result = Operand::float(factors[0]);
        for factor in &factors[1..] {
            result = self.mad(result, x, Operand::float(*factor), width);
        }
        result
    }

    pub fn dot(&mut self, one: Operand, other: Operand, scalar: Scalar, width: u8) -> Operand {
        if scalar != Scalar::Float && !self.is_legacy() || width == 1 {
            let products = self.binary_row(Binary::Multiply, scalar, one, other, width);
            let mut total = products.lane(0);
            for lane in 1..width as usize {
                total = self.binary_row(Binary::Add, scalar, total, products.lane(lane), 1);
            }
            return total.lane(0);
        }
        let op = match width {
            2 => Op::Dp2,
            3 => Op::Dp3,
            _ => Op::Dp4,
        };
        self.op(op, 1, &[one, other]).lane(0)
    }

    fn normalized(&mut self, one: Operand, width: u8) -> Operand {
        let square = self.dot(one, one, Scalar::Float, width);
        let scale = self.op(Op::Rsq, 1, &[square]).lane(0);
        self.times(one, scale, width)
    }

    fn power(&mut self, one: Operand, other: Operand, width: u8) -> Operand {
        let logarithm = self.op(Op::Log, width, &[one]);
        let product = self.times(logarithm, other, width);
        self.op(Op::Exp, width, &[product])
    }

    fn positive_arccosine(&mut self, size: Operand, width: u8) -> Operand {
        let factors = [-0.018_729_3, 0.074_261, -0.212_114_4, 1.570_728_8];
        let curve = self.polynomial(size, &factors, width);
        let rest = self.add(Operand::float(1.0), size.negate(), width);
        let root = self.op(Op::Sqrt, width, &[rest]);
        self.times(curve, root, width)
    }

    /// The arctangent of a ratio between 0 and 1.
    fn small_arctangent(&mut self, ratio: Operand, width: u8) -> Operand {
        let square = self.times(ratio, ratio, width);
        let factors = [0.020_835_1, -0.085_133, 0.180_141, -0.330_299_5, 0.999_866];
        let curve = self.polynomial(square, &factors, width);
        self.times(curve, ratio, width)
    }

    fn arctangent(&mut self, y: Operand, x: Option<Operand>, width: u8) -> Operand {
        let zero = Operand::bits(0);
        let one = Operand::float(1.0);
        let (height, base) = (y.absolute(), x.map_or(one, Operand::absolute));
        let least = self.op(Op::Min, width, &[height, base]);
        let most = self.op(Op::Max, width, &[height, base]);
        let ratio = self.op(Op::Div, width, &[least, most]);
        let angle = self.small_arctangent(ratio, width);
        let is_steep = self.compare(Binary::Less, Scalar::Float, base, height, width);
        let other = self.add(Operand::float(FRAC_PI_2), angle.negate(), width);
        let mut angle = self.select(is_steep, other, angle, width);
        if let Some(x) = x {
            let is_behind = self.compare(Binary::Less, Scalar::Float, x, zero, width);
            let other = self.add(Operand::float(PI), angle.negate(), width);
            angle = self.select(is_behind, other, angle, width);
        }
        let is_below = self.compare(Binary::Less, Scalar::Float, y, zero, width);
        self.select(is_below, angle.negate(), angle, width)
    }

    fn of_one(&mut self, name: &str, value: Value) -> Result<Option<Value>> {
        let Some(numeric) = value.ty.numeric() else {
            return Ok(None);
        };
        let is_float = numeric.scalar == Scalar::Float || self.is_legacy();
        let simple = match name {
            "ceil" => Some(Op::RoundPi),
            "floor" => Some(Op::RoundNi),
            "round" => Some(Op::RoundNe),
            "trunc" => Some(Op::RoundZ),
            "frac" => Some(Op::Frc),
            "exp2" => Some(Op::Exp),
            "log2" => Some(Op::Log),
            "sqrt" => Some(Op::Sqrt),
            "rsqrt" => Some(Op::Rsq),
            "ddx" => Some(Op::DerivX),
            "ddy" => Some(Op::DerivY),
            "ddx_coarse" => Some(Op::DerivXCoarse),
            "ddx_fine" => Some(Op::DerivXFine),
            "ddy_coarse" => Some(Op::DerivYCoarse),
            "ddy_fine" => Some(Op::DerivYFine),
            _ => None,
        };
        if let Some(op) = simple {
            let value = self.floats(value)?;
            return Ok(Some(
                self.each(value, |this, row, width| this.op(op, width, &[row])),
            ));
        }
        let bits = match name {
            "countbits" => Some(Op::CountBits),
            "reversebits" => Some(Op::BfRev),
            "firstbitlow" => Some(Op::FirstBitLo),
            "f16tof32" => Some(Op::F16toF32),
            "f32tof16" => Some(Op::F32toF16),
            _ => None,
        };
        if let Some(op) = bits {
            if self.is_legacy() {
                return self.error("X3000", format!("'{name}' needs shader model 4"));
            }
            let is_new = self.program.target.major >= 5;
            let (from, to) = match op {
                Op::F16toF32 => (Scalar::Uint, Scalar::Float),
                Op::F32toF16 => (Scalar::Float, Scalar::Uint),
                _ => (Scalar::Uint, Scalar::Uint),
            };
            let value = self.cast(value, &Type::Numeric(numeric.with(from)))?;
            let mut value = self.each(value, |this, row, width| match is_new {
                true => this.op(op, width, &[row]),
                false => this.bits_by_hand(op, row, width),
            });
            value.ty = Type::Numeric(numeric.with(to));
            return Ok(Some(value));
        }
        let exact: Option<fn(f32) -> f32> = match name {
            "acos" => Some(libm::acosf),
            "asin" => Some(libm::asinf),
            "atan" => Some(libm::atanf),
            "tanh" => Some(libm::tanhf),
            _ => None,
        };
        // What is known does not need any approximation.
        if let Some(run) = exact.filter(|_| value.rows.iter().all(|row| row.known().is_some())) {
            let value = self.floats(value)?;
            return Ok(Some(self.each(value, |_, row, _| {
                let known = row.known().unwrap_or_default();
                let result = known.map(|one| run(f32::from_bits(one)).to_bits());
                Operand::new(File::Immediate(result))
            })));
        }
        let retyped = |value: Value, scalar| Value {
            ty: Type::Numeric(numeric.with(scalar)),
            ..value
        };
        let zero = Operand::bits(0);
        Ok(Some(match name {
            "abs" if is_float => self.each(value, |_, row, _| row.absolute()),
            "abs" if numeric.scalar != Scalar::Int => value,
            "abs" => self.each(value, |this, row, width| {
                let opposite = this.op(Op::INeg, width, &[row]);
                this.op(Op::IMax, width, &[row, opposite])
            }),
            "sign" => {
                let scalar = if is_float {
                    Scalar::Float
                } else {
                    numeric.scalar
                };
                let value = self.each(value, |this, row, width| {
                    let above = this.compare(Binary::Less, scalar, zero, row, width);
                    let below = this.compare(Binary::Less, scalar, row, zero, width);
                    if this.is_legacy() {
                        return this.add(above, below.negate(), width);
                    }
                    // A true condition is also −1.
                    this.binary_row(Binary::Subtract, Scalar::Int, below, above, width)
                });
                retyped(value, Scalar::Int)
            }
            // It is said of the place where it is used: see `is_uneven`.
            "NonUniformResourceIndex" if self.program.target.has_ranges() => value,
            "saturate" => {
                let value = self.floats(value)?;
                self.each(value, Self::saturate)
            }
            "rcp" => {
                let value = self.floats(value)?;
                let is_new = self.program.target.major != 4;
                self.each(value, |this, row, width| match is_new {
                    true => this.op(Op::Rcp, width, &[row]),
                    false => this.op(Op::Div, width, &[Operand::float(1.0), row]),
                })
            }
            "exp" | "log" | "log10" | "degrees" | "radians" => {
                let value = self.floats(value)?;
                self.each(value, |this, row, width| match name {
                    "exp" => {
                        let power = this.scaled(row, LOG2_E, width);
                        this.op(Op::Exp, width, &[power])
                    }
                    "degrees" => this.scaled(row, 180.0 / PI, width),
                    "radians" => this.scaled(row, PI / 180.0, width),
                    name => {
                        let logarithm = this.op(Op::Log, width, &[row]);
                        let base = if name == "log" { LN_2 } else { LOG10_2 };
                        this.scaled(logarithm, base, width)
                    }
                })
            }
            "sin" | "cos" | "tan" => {
                let value = self.floats(value)?;
                self.each(value, |this, row, width| {
                    let (sine, cosine) = this.sine(row, width);
                    match name {
                        "sin" => sine,
                        "cos" => cosine,
                        _ => this.op(Op::Div, width, &[sine, cosine]),
                    }
                })
            }
            "sinh" | "cosh" | "tanh" => {
                let value = self.floats(value)?;
                self.each(value, |this, row, width| {
                    let power = this.scaled(row, LOG2_E, width);
                    let above = this.op(Op::Exp, width, &[power]);
                    let below = this.op(Op::Exp, width, &[power.negate()]);
                    let sum = this.add(above, below, width);
                    let difference = this.add(above, below.negate(), width);
                    match name {
                        "sinh" => this.scaled(difference, 0.5, width),
                        "cosh" => this.scaled(sum, 0.5, width),
                        _ => this.op(Op::Div, width, &[difference, sum]),
                    }
                })
            }
            "acos" | "asin" => {
                let value = self.floats(value)?;
                self.each(value, |this, row, width| {
                    let angle = this.positive_arccosine(row.absolute(), width);
                    let is_negative = this.compare(Binary::Less, Scalar::Float, row, zero, width);
                    if name == "acos" {
                        let other = this.add(Operand::float(PI), angle.negate(), width);
                        return this.select(is_negative, other, angle, width);
                    }
                    let angle = this.add(Operand::float(FRAC_PI_2), angle.negate(), width);
                    this.select(is_negative, angle.negate(), angle, width)
                })
            }
            "atan" => {
                let value = self.floats(value)?;
                self.each(value, |this, row, width| this.arctangent(row, None, width))
            }
            "fwidth" => {
                let value = self.floats(value)?;
                self.each(value, |this, row, width| {
                    let across = this.op(Op::DerivX, width, &[row]);
                    let down = this.op(Op::DerivY, width, &[row]);
                    this.add(across.absolute(), down.absolute(), width)
                })
            }
            "isnan" => {
                let value = self.floats(value)?;
                let value = self.each(value, |this, row, width| {
                    this.compare(Binary::NotEqual, Scalar::Float, row, row, width)
                });
                retyped(value, Scalar::Bool)
            }
            "isinf" | "isfinite" => {
                let value = self.floats(value)?;
                let infinite = Operand::float(f32::INFINITY);
                let sign = if name == "isinf" {
                    Binary::Equal
                } else {
                    Binary::Less
                };
                let value = self.each(value, |this, row, width| {
                    this.compare(sign, Scalar::Float, row.absolute(), infinite, width)
                });
                retyped(value, Scalar::Bool)
            }
            "asfloat" => retyped(value, Scalar::Float),
            "asint" | "asuint" => {
                // The change of sign has to be done before losing sight of the fact that it is a
                // decimal.
                let value = self.each(value, |this, row, width| this.plain(row, width));
                retyped(
                    value,
                    if name == "asint" {
                        Scalar::Int
                    } else {
                        Scalar::Uint
                    },
                )
            }
            "firstbithigh" => {
                if self.is_legacy() {
                    return self.error("X3000", "'firstbithigh' needs shader model 4");
                }
                let is_new = self.program.target.major >= 5;
                let is_signed = numeric.scalar == Scalar::Int;
                let op = if is_signed {
                    Op::FirstBitShi
                } else {
                    Op::FirstBitHi
                };
                // The instruction counts from the top.
                let value = self.each(value, |this, row, width| {
                    if !is_new {
                        return this.highest_bit(row, is_signed, width);
                    }
                    let found = this.op(op, width, &[row]);
                    let none = Operand::bits(!0);
                    let is_none = this.compare(Binary::Equal, Scalar::Int, found, none, width);
                    let top = Operand::bits(31);
                    let place = this.binary_row(Binary::Subtract, Scalar::Int, top, found, width);
                    this.select(is_none, none, place, width)
                });
                retyped(value, Scalar::Uint)
            }
            "all" | "any" => {
                let value = self.cast(value, &Type::Numeric(numeric.with(Scalar::Bool)))?;
                let numbers = self.numbers(value);
                let mut result = numbers[0].0;
                for (one, _) in &numbers[1..] {
                    result = match name {
                        "all" => self.both(result, *one, 1),
                        _ => self.either(result, *one, 1),
                    };
                }
                Value::single(Type::BOOL, result.lane(0))
            }
            "length" => {
                let value = self.floats(value)?;
                let square = self.dot(value.row(), value.row(), Scalar::Float, value.width());
                let row = self.op(Op::Sqrt, 1, &[square]);
                Value::single(Type::FLOAT, row)
            }
            "normalize" => {
                let value = self.floats(value)?;
                self.each(value, Self::normalized)
            }
            "transpose" => {
                let ty = Type::Numeric(Numeric {
                    is_row_major: numeric.is_row_major,
                    ..Numeric::matrix(numeric.scalar, numeric.columns, numeric.rows)
                });
                Value {
                    ty,
                    is_transposed: !value.is_transposed,
                    ..value
                }
            }
            "determinant" => {
                let value = self.floats(value)?;
                let value = self.straight(value);
                let row = self.determinant(&value.rows);
                Value::single(Type::FLOAT, row)
            }
            "clip" => {
                let value = self.floats(value)?;
                let value = self.each(value, |this, row, width| {
                    this.compare(Binary::Less, Scalar::Float, row, zero, width)
                });
                let numbers = self.numbers(retyped(value, Scalar::Bool));
                let mut any = numbers[0].0;
                for (one, _) in &numbers[1..] {
                    any = self.either(any, *one, 1);
                }
                self.discard(any);
                Value::void()
            }
            "D3DCOLORtoUBYTE4" => {
                let value = self.cast(value, &float(4))?;
                let row = self.scaled(value.row().choose(&[2, 1, 0, 3]), 255.001_95, 4);
                let row = self.convert(row, Scalar::Float, Scalar::Int, 4);
                Value::single(Type::vector(Scalar::Int, 4), row)
            }
            _ => return Ok(None),
        }))
    }

    // In Direct3D 10 there were no instructions for this.

    fn mix(&mut self, sign: Binary, one: Operand, other: u32, width: u8) -> Operand {
        self.binary_row(sign, Scalar::Uint, one, Operand::bits(other), width)
    }

    fn bits_by_hand(&mut self, op: Op, row: Operand, width: u8) -> Operand {
        use Binary::*;
        let uint = Scalar::Uint;
        match op {
            Op::CountBits => {
                let half = self.mix(ShiftRight, row, 1, width);
                let half = self.mix(And, half, 0x5555_5555, width);
                let pairs = self.binary_row(Subtract, uint, row, half, width);
                let above = self.mix(ShiftRight, pairs, 2, width);
                let above = self.mix(And, above, 0x3333_3333, width);
                let below = self.mix(And, pairs, 0x3333_3333, width);
                let fours = self.binary_row(Add, uint, above, below, width);
                let above = self.mix(ShiftRight, fours, 4, width);
                let sum = self.binary_row(Add, uint, above, fours, width);
                let bytes = self.mix(And, sum, 0x0F0F_0F0F, width);
                let total = self.mix(Multiply, bytes, 0x0101_0101, width);
                self.mix(ShiftRight, total, 24, width)
            }
            Op::BfRev => {
                let mut result = row;
                for (shift, mask) in [
                    (1, 0x5555_5555),
                    (2, 0x3333_3333),
                    (4, 0x0F0F_0F0F),
                    (8, 0x00FF_00FF),
                    (16, 0x0000_FFFF),
                ] {
                    let above = self.mix(ShiftRight, result, shift, width);
                    let above = self.mix(And, above, mask, width);
                    let below = self.mix(And, result, mask, width);
                    let below = self.mix(ShiftLeft, below, shift, width);
                    result = self.binary_row(Or, uint, above, below, width);
                }
                result
            }
            Op::FirstBitLo => {
                // The ones that are below the first one.
                let opposite = self.op(Op::INeg, width, &[row]);
                let lowest = self.binary_row(And, uint, row, opposite, width);
                let below = self.mix(Subtract, lowest, 1, width);
                let count = self.bits_by_hand(Op::CountBits, below, width);
                let zero = Operand::bits(0);
                let is_none = self.compare(Equal, uint, row, zero, width);
                self.select(is_none, Operand::bits(!0), count, width)
            }
            Op::F16toF32 => {
                let size = self.mix(And, row, 0x7FFF, width);
                let sign = self.mix(And, row, 0x8000, width);
                let sign = self.mix(ShiftLeft, sign, 16, width);
                let shifted = self.mix(ShiftLeft, size, 13, width);
                let normal = self.mix(Add, shifted, 0x3800_0000, width);
                let endless = self.mix(Or, shifted, 0x7F80_0000, width);
                let small = self.convert(size, uint, Scalar::Float, width);
                let small = self.scaled(small, f32::from_bits(0x3380_0000), width);
                let limit = Operand::bits(0x7C00);
                let is_endless = self.compare(GreaterEqual, uint, size, limit, width);
                let result = self.select(is_endless, endless, normal, width);
                let limit = Operand::bits(0x0400);
                let is_small = self.compare(Less, uint, size, limit, width);
                let result = self.select(is_small, small, result, width);
                self.binary_row(Or, uint, result, sign, width)
            }
            _ => {
                let row = self.plain(row, width);
                let size = self.mix(And, row, 0x7FFF_FFFF, width);
                let sign = self.mix(ShiftRight, row, 16, width);
                let sign = self.mix(And, sign, 0x8000, width);
                let normal = self.mix(Subtract, size, 0x3800_0000, width);
                let normal = self.mix(ShiftRight, normal, 13, width);
                // Those too small to have an exponent.
                let small = self.scaled(size, f32::from_bits(0x4B80_0000), width);
                let small = self.convert(small, Scalar::Float, uint, width);
                let limit = Operand::bits(0x3880_0000);
                let is_small = self.compare(Less, uint, size, limit, width);
                let result = self.select(is_small, small, normal, width);
                let limit = Operand::bits(0x4780_0000);
                let is_big = self.compare(GreaterEqual, uint, size, limit, width);
                let result = self.select(is_big, Operand::bits(0x7BFF), result, width);
                let limit = Operand::bits(0x7F80_0000);
                let is_endless = self.compare(GreaterEqual, uint, size, limit, width);
                let result = self.select(is_endless, Operand::bits(0x7C00), result, width);
                self.binary_row(Or, uint, result, sign, width)
            }
        }
    }

    fn highest_bit(&mut self, row: Operand, is_signed: bool, width: u8) -> Operand {
        let mut row = row;
        if is_signed {
            // Of a negative number, the first bit that is not like the sign.
            let sign = self.binary_row(
                Binary::ShiftRight,
                Scalar::Int,
                row,
                Operand::bits(31),
                width,
            );
            row = self.binary_row(Binary::Xor, Scalar::Uint, row, sign, width);
        }
        // With all the bits below set, they only have to be counted.
        for shift in [1, 2, 4, 8, 16] {
            let below = self.mix(Binary::ShiftRight, row, shift, width);
            row = self.binary_row(Binary::Or, Scalar::Uint, row, below, width);
        }
        let count = self.bits_by_hand(Op::CountBits, row, width);
        self.mix(Binary::Subtract, count, 1, width)
    }

    pub fn sine(&mut self, row: Operand, width: u8) -> (Operand, Operand) {
        if let Some(known) = row.known() {
            let of = |run: fn(f32) -> f32| {
                Operand::new(File::Immediate(
                    known.map(|one| run(f32::from_bits(one)).to_bits()),
                ))
            };
            return (of(libm::sinf), of(libm::cosf));
        }
        self.pair(Op::SinCos, width, &[row])
    }

    fn determinant(&mut self, rows: &[Operand]) -> Operand {
        let size = rows.len() as u8;
        if size == 1 {
            return rows[0].lane(0);
        }
        if size == 2 {
            let one = self.times(rows[0].lane(0), rows[1].lane(1), 1);
            let other = self.times(rows[0].lane(1), rows[1].lane(0), 1);
            return self.add(one, other.negate(), 1);
        }
        // By the first row, with the determinants that are left.
        let mut total = Operand::bits(0);
        for column in 0..size {
            let rest: Vec<u8> = (0..size).filter(|one| *one != column).collect();
            let smaller: Vec<Operand> = rows[1..].iter().map(|row| row.choose(&rest)).collect();
            let inner = self.determinant(&smaller);
            let part = self.times(rows[0].lane(column as usize), inner, 1);
            let part = if column % 2 == 0 { part } else { part.negate() };
            total = self.add(total, part, 1);
        }
        total
    }

    fn of_two(&mut self, name: &str, one: Value, other: Value) -> Result<Option<Value>> {
        let only = Some(Scalar::Float);
        let both = Vec::from([one.clone(), other.clone()]);
        Ok(Some(match name {
            "mul" => self.product(one, other)?,
            "max" | "min" => self.together(both, None, |this, list, scalar, width| {
                let op = match (name == "max", scalar) {
                    _ if this.is_legacy() && name == "max" => Op::Max,
                    _ if this.is_legacy() => Op::Min,
                    (true, Scalar::Float) => Op::Max,
                    (true, Scalar::Uint) => Op::UMax,
                    (true, _) => Op::IMax,
                    (false, Scalar::Float) => Op::Min,
                    (false, Scalar::Uint) => Op::UMin,
                    (false, _) => Op::IMin,
                };
                this.op(op, width, list)
            })?,
            "pow" => self.together(both, only, |this, list, _, width| {
                this.power(list[0], list[1], width)
            })?,
            "fmod" => self.together(both, only, |this, list, _, width| {
                this.float_remainder(list[0], list[1], width)
            })?,
            "step" => {
                let value = self.together(both, only, |this, list, _, width| {
                    this.compare(Binary::GreaterEqual, Scalar::Float, list[1], list[0], width)
                })?;
                let numeric = value
                    .ty
                    .numeric()
                    .unwrap_or(Numeric::vector(Scalar::Float, 1));
                let ty = Type::Numeric(numeric.with(Scalar::Bool));
                self.floats(Value { ty, ..value })?
            }
            "atan2" => self.together(both, only, |this, list, _, width| {
                this.arctangent(list[0], Some(list[1]), width)
            })?,
            "ldexp" => self.together(both, only, |this, list, _, width| {
                let power = this.op(Op::Exp, width, &[list[1]]);
                this.times(list[0], power, width)
            })?,
            "dot" => {
                let (values, numeric) = self.unify(both, None)?;
                let (one, other) = (values[0].row(), values[1].row());
                let row = self.dot(one, other, numeric.scalar, numeric.columns);
                Value::single(Type::vector(numeric.scalar, 1), row)
            }
            "distance" => {
                let (values, numeric) = self.unify(both, only)?;
                let width = numeric.columns;
                let gap = self.add(values[0].row(), values[1].row().negate(), width);
                let square = self.dot(gap, gap, Scalar::Float, width);
                let row = self.op(Op::Sqrt, 1, &[square]);
                Value::single(Type::FLOAT, row)
            }
            "cross" => {
                let one = self.cast(one, &float(3))?.row();
                let other = self.cast(other, &float(3))?.row();
                let (first, second) = (one.choose(&[2, 0, 1]), other.choose(&[1, 2, 0]));
                let part = self.times(first, second, 3);
                let (first, second) = (one.choose(&[1, 2, 0]), other.choose(&[2, 0, 1]));
                let row = self.mad(first, second, part.negate(), 3);
                Value::single(float(3), row)
            }
            "reflect" => {
                let (values, numeric) = self.unify(both, only)?;
                let (ray, normal, width) = (values[0].row(), values[1].row(), numeric.columns);
                let depth = self.dot(ray, normal, Scalar::Float, width);
                let twice = self.add(depth, depth, 1).lane(0);
                let row = self.mad(normal, twice.negate(), ray, width);
                Value::single(float(width), row)
            }
            "dst" => {
                let one = self.cast(one, &float(4))?.row();
                let other = self.cast(other, &float(4))?.row();
                let y = self.times(one.lane(1), other.lane(1), 1);
                let row =
                    self.gather(&[Operand::float(1.0), y.lane(0), one.lane(2), other.lane(3)]);
                Value::single(float(4), row)
            }
            _ => return Ok(None),
        }))
    }

    fn of_three(
        &mut self,
        name: &str,
        one: Value,
        other: Value,
        third: Value,
    ) -> Result<Option<Value>> {
        let only = Some(Scalar::Float);
        let all = Vec::from([one.clone(), other.clone(), third.clone()]);
        Ok(Some(match name {
            "clamp" => {
                let Some(value) = self.of_two("max", one, other)? else {
                    return Ok(None);
                };
                return self.of_two("min", value, third);
            }
            "lerp" => self.together(all, only, |this, list, _, width| {
                let gap = this.add(list[1], list[0].negate(), width);
                this.mad(list[2], gap, list[0], width)
            })?,
            "mad" => self.together(all, None, |this, list, scalar, width| {
                match scalar == Scalar::Float || this.is_legacy() {
                    true => this.op(Op::Mad, width, list),
                    false => this.op(Op::IMad, width, list),
                }
            })?,
            "smoothstep" => self.together(all, only, |this, list, _, width| {
                let gap = this.add(list[1], list[0].negate(), width);
                let done = this.add(list[2], list[0].negate(), width);
                let ratio = this.op(Op::Div, width, &[done, gap]);
                let ratio = this.saturate(ratio, width);
                let square = this.times(ratio, ratio, width);
                let curve = this.mad(ratio, Operand::float(-2.0), Operand::float(3.0), width);
                this.times(square, curve, width)
            })?,
            "faceforward" => {
                let (values, numeric) = self.unify(all, only)?;
                let width = numeric.columns;
                let depth = self.dot(values[1].row(), values[2].row(), Scalar::Float, width);
                let zero = Operand::bits(0);
                let is_front = self.compare(Binary::Less, Scalar::Float, depth, zero, 1);
                let normal = values[0].row();
                let row = self.select(is_front.lane(0), normal, normal.negate(), width);
                Value::single(float(width), row)
            }
            "refract" => {
                let ratio = self.cast(third, &Type::FLOAT)?.row().lane(0);
                let (values, numeric) = self.unify(Vec::from([one, other]), only)?;
                let (ray, normal, width) = (values[0].row(), values[1].row(), numeric.columns);
                let depth = self.dot(ray, normal, Scalar::Float, width);
                // k = 1 − ratio²·(1 − depth²)
                let square = self.times(depth, depth, 1);
                let rest = self.add(Operand::float(1.0), square.negate(), 1);
                let both = self.times(ratio, ratio, 1);
                let part = self.times(both, rest, 1);
                let inside = self.add(Operand::float(1.0), part.negate(), 1).lane(0);
                let root = self.op(Op::Sqrt, 1, &[inside]);
                let factor = self.mad(ratio, depth, root, 1).lane(0);
                let start = self.times(ray, ratio, width);
                let bent = self.mad(normal, factor.negate(), start, width);
                let zero = Operand::bits(0);
                let is_lost = self.compare(Binary::Less, Scalar::Float, inside, zero, 1);
                let row = self.select(is_lost.lane(0), zero, bent, width);
                Value::single(float(width), row)
            }
            "lit" => {
                let light = self.cast(one, &Type::FLOAT)?.row().lane(0);
                let shine = self.cast(other, &Type::FLOAT)?.row().lane(0);
                let power = self.cast(third, &Type::FLOAT)?.row().lane(0);
                let zero = Operand::bits(0);
                let diffuse = self.op(Op::Max, 1, &[light, zero]).lane(0);
                let least = self.op(Op::Min, 1, &[light, shine]).lane(0);
                // The instruction of Direct3D 9 also leaves zero without light.
                let sign = if self.is_legacy() {
                    Binary::LessEqual
                } else {
                    Binary::Less
                };
                let is_dark = self.compare(sign, Scalar::Float, least, zero, 1);
                let specular = self.power(shine, power, 1);
                let specular = self.select(is_dark, zero, specular, 1).lane(0);
                let unit = Operand::float(1.0);
                let row = self.gather(&[unit, diffuse, specular, unit]);
                Value::single(float(4), row)
            }
            _ => return Ok(None),
        }))
    }

    /// `mul`: matrices and vectors, by rows or by columns, whichever they come in.
    fn product(&mut self, one: Value, other: Value) -> Result<Value> {
        let (Some(left), Some(right)) = (one.ty.numeric(), other.ty.numeric()) else {
            return self.error("X3013", "'mul': numeric arguments expected");
        };
        if left.shape == Shape::Scalar || right.shape == Shape::Scalar {
            return self.binary(Binary::Multiply, one, other);
        }
        let scalar = left.scalar.max(right.scalar).max(Scalar::Int);
        let one = self.cast(one, &Type::Numeric(left.with(scalar)))?;
        let other = self.cast(other, &Type::Numeric(right.with(scalar)))?;
        // The sum of each operand multiplied by a lane of the other one.
        let mix = |this: &mut Self, list: &[Operand], by: Operand, count: usize, width: u8| {
            let mut total: Option<Operand> = None;
            for (lane, row) in list[..count].iter().enumerate() {
                let factor = by.lane(lane);
                total = Some(match total {
                    None => this.binary_row(Binary::Multiply, scalar, *row, factor, width),
                    Some(total) if scalar == Scalar::Float || this.is_legacy() => {
                        this.mad(*row, factor, total, width)
                    }
                    Some(total) => this.op(Op::IMad, width, &[*row, factor, total]),
                });
            }
            total.unwrap_or(Operand::bits(0))
        };
        Ok(match (left.shape, right.shape) {
            (Shape::Vector, Shape::Vector) => {
                let width = left.columns.min(right.columns);
                let row = self.dot(one.row(), other.row(), scalar, width);
                Value::single(Type::vector(scalar, 1), row)
            }
            (Shape::Vector, _) => {
                let common = left.columns.min(right.rows);
                let row = if other.is_transposed {
                    let mut lanes = Vec::new();
                    for column in &other.rows {
                        lanes.push(self.dot(one.row(), *column, scalar, common));
                    }
                    self.gather(&lanes)
                } else {
                    mix(self, &other.rows, one.row(), common as usize, right.columns)
                };
                Value::single(Type::vector(scalar, right.columns), row)
            }
            (_, Shape::Vector) => {
                let common = left.columns.min(right.columns);
                let row = if one.is_transposed {
                    mix(self, &one.rows, other.row(), common as usize, left.rows)
                } else {
                    let mut lanes = Vec::new();
                    for row in &one.rows {
                        lanes.push(self.dot(*row, other.row(), scalar, common));
                    }
                    self.gather(&lanes)
                };
                Value::single(Type::vector(scalar, left.rows), row)
            }
            _ => {
                let common = left.columns.min(right.rows) as usize;
                let ty = Type::Numeric(Numeric {
                    is_row_major: left.is_row_major,
                    ..Numeric::matrix(scalar, left.rows, right.columns)
                });
                if one.is_transposed && other.is_transposed {
                    let mut rows = Vec::new();
                    for column in &other.rows {
                        rows.push(mix(self, &one.rows, *column, common, left.rows));
                    }
                    return Ok(Value {
                        ty,
                        rows,
                        is_transposed: true,
                    });
                }
                let one = self.straight(one);
                let mut rows = Vec::new();
                for row in &one.rows {
                    if other.is_transposed {
                        let mut lanes = Vec::new();
                        for column in &other.rows {
                            lanes.push(self.dot(*row, *column, scalar, common as u8));
                        }
                        rows.push(self.gather(&lanes));
                    } else {
                        rows.push(mix(self, &other.rows, *row, common, right.columns));
                    }
                }
                Value::new(ty, rows)
            }
        })
    }

    // Those that leave results in their arguments.

    fn with_results(&mut self, name: &str, all: &[Expr]) -> Result<Option<Value>> {
        if let Some(what) = name.strip_prefix("Interlocked")
            && let [target, rest @ ..] = all
        {
            let place = self.place(target)?;
            return self.atomic(what, place, rest).map(Some);
        }
        match (name, all) {
            ("sincos", [angle, sine, cosine]) => {
                let value = self.value(angle)?;
                let value = self.floats(value)?;
                let (mut first, mut second) = (value.clone(), value.clone());
                for (index, row) in value.rows.iter().enumerate() {
                    let found = self.sine(*row, value.width());
                    (first.rows[index], second.rows[index]) = found;
                }
                self.give(sine, first)?;
                self.give(cosine, second)?;
                Ok(Some(Value::void()))
            }
            ("modf", [value, whole]) => {
                let value = self.value(value)?;
                let value = self.floats(value)?;
                let value = self.snapshot(value);
                let round = |this: &mut Self, row, width| this.op(Op::RoundZ, width, &[row]);
                let integer = self.each(value.clone(), round);
                let rest = self.binary(Binary::Subtract, value, integer.clone())?;
                self.give(whole, integer)?;
                Ok(Some(rest))
            }
            ("frexp", [value, exponent]) => {
                let value = self.value(value)?;
                let value = self.floats(value)?;
                let value = self.snapshot(value);
                let mut power = value.clone();
                let mut mantissa = value.clone();
                for (index, row) in value.rows.iter().enumerate() {
                    let width = value.width();
                    let zero = Operand::bits(0);
                    let logarithm = self.op(Op::Log, width, &[row.absolute()]);
                    let floor = self.op(Op::RoundNi, width, &[logarithm]);
                    let above = self.add(floor, Operand::float(1.0), width);
                    let is_zero = self.compare(Binary::Equal, Scalar::Float, *row, zero, width);
                    let above = self.select(is_zero, zero, above, width);
                    let scale = self.op(Op::Exp, width, &[above.negate()]);
                    mantissa.rows[index] = self.times(*row, scale, width);
                    power.rows[index] = above;
                }
                self.give(exponent, power)?;
                Ok(Some(mantissa))
            }
            _ => Ok(None),
        }
    }

    /// Leaves a value in an argument.
    pub fn give(&mut self, target: &Expr, value: Value) -> Result {
        let place = self.place(target)?;
        let value = self.cast(value, &place.ty)?;
        self.store(&place, value)
    }

    /// `InterlockedAdd` and the like, on something that several threads share.
    pub fn atomic(&mut self, what: &str, place: Place, rest: &[Expr]) -> Result<Value> {
        let is_signed = place.ty == Type::INT;
        let ops = match what {
            "Add" => (Some(Op::AtomicIAdd), Op::ImmIAdd),
            "And" => (Some(Op::AtomicAnd), Op::ImmAnd),
            "Or" => (Some(Op::AtomicOr), Op::ImmOr),
            "Xor" => (Some(Op::AtomicXor), Op::ImmXor),
            "Max" if is_signed => (Some(Op::AtomicIMax), Op::ImmIMax),
            "Max" => (Some(Op::AtomicUMax), Op::ImmUMax),
            "Min" if is_signed => (Some(Op::AtomicIMin), Op::ImmIMin),
            "Min" => (Some(Op::AtomicUMin), Op::ImmUMin),
            "Exchange" => (None, Op::ImmExch),
            "CompareExchange" => (None, Op::ImmCmpExch),
            "CompareStore" => (Some(Op::AtomicCmpStore), Op::ImmCmpExch),
            _ => {
                return self.error(
                    "X3004",
                    format!("undeclared identifier 'Interlocked{what}'"),
                );
            }
        };
        let (object, address) = match &place.root {
            Root::Typed { object, at } => (*object, *at),
            Root::Structured { object, index } => {
                let (object, index) = (*object, *index);
                let offset = self.byte_offset(&place, 0);
                (object, self.gather(&[index.lane(0), offset.lane(0)]))
            }
            _ => {
                let message = "interlocked targets must be groupshared or UAV elements";
                return self.error("X3000", message.to_string());
            }
        };
        let count = if what.starts_with("Compare") { 2 } else { 1 };
        if rest.len() < count {
            return self.error("X3013", format!("'Interlocked{what}': too few arguments"));
        }
        let mut from = Vec::from([address]);
        for one in &rest[..count] {
            let value = self.value(one)?;
            let row = self.cast(value, &place.ty)?.row().lane(0);
            let row = self.plain(row, 1);
            from.push(row);
        }
        let shared = Slot::of(&object, 0);
        match (rest.get(count), ops) {
            (None, (Some(op), _)) => {
                self.push(Instruction::new(op, Vec::from([shared]), from));
            }
            (original, (_, op)) => {
                let register = self.fresh();
                let to = Vec::from([Slot::temp(register, 1), shared]);
                self.push(Instruction::new(op, to, from));
                if let Some(original) = original {
                    let value = Operand::temp(register).lane(0);
                    self.give(original, Value::single(place.ty.clone(), value))?;
                }
            }
        }
        Ok(Value::void())
    }

    fn barrier(&mut self, name: &str) -> Result<Value> {
        if self.program.target.stage != Stage::Compute && !name.starts_with("DeviceMemory") {
            return self.error("X3000", format!("'{name}' is only for compute shaders"));
        }
        // Threads, memory of the group, and that of everyone.
        let mut wait = match name {
            _ if name.starts_with("Group") => 0b0010,
            _ if name.starts_with("Device") => 0b1000,
            _ => 0b1010,
        };
        if name.ends_with("Sync") {
            wait |= 0b0001;
        }
        self.push(Instruction {
            offsets: [wait, 0, 0],
            ..Instruction::new(Op::Sync, Vec::new(), Vec::new())
        });
        Ok(Value::void())
    }
}
