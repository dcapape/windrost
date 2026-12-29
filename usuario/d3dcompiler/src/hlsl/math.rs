//! Expressions: operators, conversions, and what can be calculated while compiling.
//!
//! In Direct3D 9 there are only decimal numbers: integers are decimals without a fraction, and
//! conditions are 0 and 1. In Direct3D 10, a true condition has all its bits set.

use super::Result;
use super::ast::*;
use super::code::*;
use super::lower::Lowerer;
use alloc::format;
use alloc::vec::Vec;

/// The kind of numbers of each row of a type, and how many there are.
fn row_types(ty: &Type, list: &mut Vec<(Scalar, u8)>) {
    match ty {
        Type::Void | Type::Object(_) => {}
        Type::Numeric(numeric) => {
            list.extend((0..numeric.rows).map(|_| (numeric.scalar, numeric.columns)));
        }
        Type::Struct(one) => one
            .fields
            .iter()
            .for_each(|field| row_types(&field.ty, list)),
        Type::Array(inner, count) => (0..*count).for_each(|_| row_types(inner, list)),
    }
}

impl Lowerer<'_> {
    /// Calculates something of `width` lanes in a new register, or right now if everything is known.
    pub fn op(&mut self, op: Op, width: u8, from: &[Operand]) -> Operand {
        if let Some(values) = fold(op, from, self.is_legacy()) {
            return Operand::new(File::Immediate(values));
        }
        let mut from = from.to_vec();
        if !op.takes_floats() {
            for one in &mut from {
                *one = self.plain(*one, width);
            }
        }
        self.op_as_is(op, width, from)
    }

    fn op_as_is(&mut self, op: Op, width: u8, from: Vec<Operand>) -> Operand {
        let register = self.fresh();
        let slot = Slot::temp(register, (1 << width) - 1);
        let to = match op {
            // The high part of a multiplication, which is not used.
            Op::IMul => Vec::from([Slot::new(File::Null, 0), slot]),
            _ => Vec::from([slot]),
        };
        self.push(Instruction::new(op, to, from));
        let lanes: [u8; 4] = core::array::from_fn(|lane| (lane as u8).min(width - 1));
        Operand::temp(register).choose(&lanes)
    }

    /// The two results of `sincos` or of an unsigned division.
    pub fn pair(&mut self, op: Op, width: u8, from: &[Operand]) -> (Operand, Operand) {
        let (first, second) = (self.fresh(), self.fresh());
        let mask = (1 << width) - 1;
        let to = Vec::from([Slot::temp(first, mask), Slot::temp(second, mask)]);
        self.push(Instruction::new(op, to, from.to_vec()));
        let lanes: [u8; 4] = core::array::from_fn(|lane| (lane as u8).min(width - 1));
        (
            Operand::temp(first).choose(&lanes),
            Operand::temp(second).choose(&lanes),
        )
    }

    /// Between 0 and 1.
    pub fn saturate(&mut self, value: Operand, width: u8) -> Operand {
        if let Some(values) = value.known() {
            let limit = |bits| f32::from_bits(bits).max(0.0).min(1.0).to_bits();
            return Operand::new(File::Immediate(values.map(limit)));
        }
        let copy = self.copy(value, width);
        if let Some(last) = self.program.code.last_mut() {
            last.is_saturated = true;
        }
        copy
    }

    // Conditions.

    pub fn truth(&self, value: bool) -> Operand {
        match (value, self.is_legacy()) {
            (false, _) => Operand::bits(0),
            (true, false) => Operand::bits(!0),
            (true, true) => Operand::float(1.0),
        }
    }

    pub fn both(&mut self, one: Operand, other: Operand, width: u8) -> Operand {
        for (one, other) in [(one, other), (other, one)] {
            if let Some(known) = one.known()
                && known[..width as usize]
                    .iter()
                    .all(|value| *value == known[0])
            {
                return if known[0] == 0 { one } else { other };
            }
        }
        let op = if self.is_legacy() { Op::Mul } else { Op::And };
        self.op(op, width, &[one, other])
    }

    pub fn either(&mut self, one: Operand, other: Operand, width: u8) -> Operand {
        for (one, other) in [(one, other), (other, one)] {
            if let Some(known) = one.known()
                && known[..width as usize]
                    .iter()
                    .all(|value| *value == known[0])
            {
                return if known[0] == 0 { other } else { one };
            }
        }
        let op = if self.is_legacy() { Op::Max } else { Op::Or };
        self.op(op, width, &[one, other])
    }

    pub fn opposite(&mut self, one: Operand, width: u8) -> Operand {
        match self.is_legacy() {
            true => self.op(Op::Add, width, &[Operand::float(1.0), one.negate()]),
            false => self.op(Op::Not, width, &[one]),
        }
    }

    pub fn compare(
        &mut self,
        sign: Binary,
        scalar: Scalar,
        one: Operand,
        other: Operand,
        width: u8,
    ) -> Operand {
        // Only "less" and "greater or equal" exist.
        let (sign, one, other) = match sign {
            Binary::Greater => (Binary::Less, other, one),
            Binary::LessEqual => (Binary::GreaterEqual, other, one),
            sign => (sign, one, other),
        };
        let scalar = if self.is_legacy() {
            Scalar::Float
        } else {
            scalar
        };
        let op = match (sign, scalar) {
            (Binary::Less, Scalar::Float) => Op::Lt,
            (Binary::Less, Scalar::Int) => Op::ILt,
            (Binary::Less, _) => Op::ULt,
            (Binary::GreaterEqual, Scalar::Float) => Op::Ge,
            (Binary::GreaterEqual, Scalar::Int) => Op::IGe,
            (Binary::GreaterEqual, _) => Op::UGe,
            (Binary::Equal, Scalar::Float) => Op::Eq,
            (Binary::Equal, _) => Op::IEq,
            (_, Scalar::Float) => Op::Ne,
            _ => Op::INe,
        };
        self.op(op, width, &[one, other])
    }

    pub fn select(&mut self, condition: Operand, yes: Operand, no: Operand, width: u8) -> Operand {
        if let Some(known) = condition.known()
            && known[..width as usize]
                .iter()
                .all(|value| (*value != 0) == (known[0] != 0))
        {
            return if known[0] != 0 { yes } else { no };
        }
        if yes == no {
            return yes;
        }
        self.op(Op::Movc, width, &[condition, yes, no])
    }

    // Arithmetic.

    /// An operation between two rows of the same kind of numbers.
    pub fn binary_row(
        &mut self,
        sign: Binary,
        scalar: Scalar,
        one: Operand,
        other: Operand,
        width: u8,
    ) -> Operand {
        use Binary::*;
        let is_float = scalar == Scalar::Float;
        if self.is_legacy() && !is_float {
            return self.legacy_integer(sign, one, other, width);
        }
        let is = |operand: Operand, value: u32| {
            operand
                .known()
                .is_some_and(|known| known.iter().all(|one| *one == value))
        };
        let unit = if is_float { 1f32.to_bits() } else { 1 };
        match sign {
            Add if is(other, 0) => one,
            Add if is(one, 0) => other,
            Subtract if is(other, 0) => one,
            Multiply | Divide if is(other, unit) => one,
            Multiply if is(one, unit) => other,
            Add if is_float => self.op(Op::Add, width, &[one, other]),
            Add => self.op(Op::IAdd, width, &[one, other]),
            Subtract if is_float => self.op(Op::Add, width, &[one, other.negate()]),
            Subtract => {
                if let Some(known) = other.known() {
                    let known = known.map(u32::wrapping_neg);
                    let other = Operand::new(File::Immediate(known));
                    return self.op(Op::IAdd, width, &[one, other]);
                }
                // The sign of an integer is changed by the instruction itself.
                let one = self.plain(one, width);
                let mut other = self.plain(other, width);
                other.is_negative = true;
                self.op_as_is(Op::IAdd, width, Vec::from([one, other]))
            }
            Multiply if is_float => self.op(Op::Mul, width, &[one, other]),
            Multiply => self.op(Op::IMul, width, &[one, other]),
            Divide if is_float => self.op(Op::Div, width, &[one, other]),
            Remainder if is_float => self.float_remainder(one, other, width),
            Divide | Remainder => self.divide(sign, scalar, one, other, width),
            Less | LessEqual | Greater | GreaterEqual | Equal | NotEqual => {
                self.compare(sign, scalar, one, other, width)
            }
            Both => self.both(one, other, width),
            Either => self.either(one, other, width),
            And => self.op(Op::And, width, &[one, other]),
            Or => self.op(Op::Or, width, &[one, other]),
            Xor => self.op(Op::Xor, width, &[one, other]),
            ShiftLeft => self.op(Op::IShl, width, &[one, other]),
            ShiftRight if scalar == Scalar::Int => self.op(Op::IShr, width, &[one, other]),
            ShiftRight => self.op(Op::UShr, width, &[one, other]),
        }
    }

    /// With the sign of the dividend, as in C.
    pub fn float_remainder(&mut self, one: Operand, other: Operand, width: u8) -> Operand {
        if let (Some(from), Some(by)) = (one.known(), other.known()) {
            // Exact: rounded, a whole number could fall short of itself.
            let lanes = [0, 1, 2, 3].map(|lane| {
                libm::fmodf(f32::from_bits(from[lane]), f32::from_bits(by[lane])).to_bits()
            });
            return Operand::new(File::Immediate(lanes));
        }
        let ratio = self.op(Op::Div, width, &[one, other]);
        let is_positive = self.op(Op::Ge, width, &[ratio, ratio.negate()]);
        let rest = self.op(Op::Frc, width, &[ratio.absolute()]);
        let rest = self.select(is_positive, rest, rest.negate(), width);
        self.op(Op::Mul, width, &[rest, other])
    }

    /// Integer division. The instruction only divides without sign.
    fn divide(
        &mut self,
        sign: Binary,
        scalar: Scalar,
        one: Operand,
        other: Operand,
        width: u8,
    ) -> Operand {
        let is_ratio = sign == Binary::Divide;
        if let (Some(left), Some(right)) = (one.known(), other.known()) {
            let calculate = |lane: usize| {
                let (left, right) = (left[lane], right[lane]);
                let (is_signed, a, b) = (scalar == Scalar::Int, left as i32, right as i32);
                match (is_signed, is_ratio) {
                    _ if right == 0 => !0,
                    (true, true) => a.wrapping_div(b) as u32,
                    (true, false) => a.wrapping_rem(b) as u32,
                    (false, true) => left / right,
                    (false, false) => left % right,
                }
            };
            return Operand::new(File::Immediate(core::array::from_fn(calculate)));
        }
        let choose = |(ratio, rest): (Operand, Operand)| if is_ratio { ratio } else { rest };
        let (one, other) = (self.plain(one, width), self.plain(other, width));
        if scalar != Scalar::Int {
            return choose(self.pair(Op::UDiv, width, &[one, other]));
        }
        let size = |this: &mut Self, value: Operand| {
            let opposite = this.op(Op::INeg, width, &[value]);
            this.op(Op::IMax, width, &[value, opposite])
        };
        let (left, right) = (size(self, one), size(self, other));
        let result = choose(self.pair(Op::UDiv, width, &[left, right]));
        let signs = match is_ratio {
            true => self.op(Op::Xor, width, &[one, other]),
            false => one,
        };
        let is_negative = self.compare(Binary::Less, Scalar::Int, signs, Operand::bits(0), width);
        let opposite = self.op(Op::INeg, width, &[result]);
        self.select(is_negative, opposite, result, width)
    }

    /// Integers that are really decimals.
    fn legacy_integer(&mut self, sign: Binary, one: Operand, other: Operand, width: u8) -> Operand {
        use Binary::*;
        let float = Scalar::Float;
        match sign {
            Divide => {
                let ratio = self.binary_row(Divide, float, one, other, width);
                self.op(Op::RoundZ, width, &[ratio])
            }
            Remainder => {
                let ratio = self.legacy_integer(Divide, one, other, width);
                let whole = self.op(Op::Mul, width, &[ratio, other]);
                self.op(Op::Add, width, &[one, whole.negate()])
            }
            ShiftLeft | ShiftRight if other.known().is_some() => {
                let known = other.known().unwrap_or_default();
                let power = known.map(|bits| {
                    let shift = f32::from_bits(bits) as i32;
                    let shift = if sign == ShiftLeft { shift } else { -shift };
                    libm::exp2f(shift as f32).to_bits()
                });
                let moved = self.op(Op::Mul, width, &[one, Operand::new(File::Immediate(power))]);
                self.op(Op::RoundNi, width, &[moved])
            }
            And | Or | Xor | ShiftLeft | ShiftRight => {
                self.fail("X3535", "Bitwise operations not supported on target");
                one
            }
            sign => self.binary_row(sign, float, one, other, width),
        }
    }

    pub fn binary(&mut self, sign: Binary, left: Value, right: Value) -> Result<Value> {
        use Binary::*;
        let (Some(one), Some(other)) = (left.ty.numeric(), right.ty.numeric()) else {
            return self.error("X3022", "scalar, vector, or matrix expected");
        };
        let is_comparison = matches!(
            sign,
            Less | LessEqual | Greater | GreaterEqual | Equal | NotEqual
        );
        let is_shift = matches!(sign, ShiftLeft | ShiftRight);
        let is_bitwise = is_shift || matches!(sign, And | Or | Xor);
        let mut scalar = one.scalar.max(other.scalar);
        if is_bitwise && scalar == Scalar::Float {
            return self.error("X3082", "int or unsigned int type required");
        }
        if is_shift {
            scalar = one.scalar;
        }
        if matches!(sign, Both | Either) {
            scalar = Scalar::Bool;
        } else if scalar == Scalar::Bool && !(is_bitwise && !is_shift) {
            scalar = Scalar::Int;
        }
        let Some(shape) = join(one, other) else {
            let message = format!(
                "type mismatch between {} and {}",
                left.ty.name(),
                right.ty.name()
            );
            return self.error("X3020", message);
        };
        let shape = shape.with(scalar);
        let result = match is_comparison {
            true => shape.with(Scalar::Bool),
            false => shape,
        };
        // Two matrices stored by columns are operated on by columns.
        let is_whole =
            |numeric: Numeric| numeric.rows == shape.rows && numeric.columns == shape.columns;
        let by_columns = (left.is_transposed || right.is_transposed)
            && (left.is_transposed && is_whole(one) || one.count() == 1)
            && (right.is_transposed && is_whole(other) || other.count() == 1);
        let (rows, width) = match by_columns {
            true => (shape.columns, shape.rows),
            false => (shape.rows, shape.columns),
        };
        let mut sides = Vec::new();
        for (value, numeric) in [(left, one), (right, other)] {
            if by_columns {
                let count = rows as usize;
                let list: Vec<Operand> = match value.is_transposed {
                    true => value.rows,
                    false => core::iter::repeat_n(value.row().lane(0), count).collect(),
                };
                let mut done = Vec::new();
                for row in list {
                    done.push(self.convert(row, numeric.scalar, scalar, width));
                }
                sides.push(done);
            } else {
                let value = self.cast(value, &Type::Numeric(shape))?;
                sides.push(self.straight(value).rows);
            }
        }
        let mut rows = Vec::new();
        for (one, other) in sides[0].iter().zip(&sides[1]) {
            rows.push(self.binary_row(sign, scalar, *one, *other, width));
        }
        Ok(Value {
            ty: Type::Numeric(result),
            rows,
            is_transposed: by_columns,
        })
    }

    fn unary(&mut self, sign: Unary, value: Value) -> Result<Value> {
        let Some(numeric) = value.ty.numeric() else {
            return self.error("X3022", "scalar, vector, or matrix expected");
        };
        let value = match (sign, numeric.scalar) {
            (Unary::Not, _) => self.cast(value, &Type::Numeric(numeric.with(Scalar::Bool)))?,
            (_, Scalar::Bool) => self.cast(value, &Type::Numeric(numeric.with(Scalar::Int)))?,
            (Unary::Complement, Scalar::Float) => {
                return self.error("X3082", "int or unsigned int type required");
            }
            _ => value,
        };
        let is_float = numeric.scalar == Scalar::Float || self.is_legacy();
        let width = value.width();
        let mut result = value.clone();
        for row in &mut result.rows {
            *row = match sign {
                Unary::Plus => *row,
                Unary::Minus if is_float => row.negate(),
                Unary::Minus => self.op(Op::INeg, width, &[*row]),
                Unary::Not => self.opposite(*row, width),
                Unary::Complement if self.is_legacy() => {
                    self.fail("X3535", "Bitwise operations not supported on target");
                    *row
                }
                Unary::Complement => self.op(Op::Not, width, &[*row]),
            };
        }
        Ok(result)
    }

    // Conversions.

    pub fn convert(&mut self, row: Operand, from: Scalar, to: Scalar, width: u8) -> Operand {
        use Scalar::*;
        if from == to {
            return row;
        }
        if self.is_legacy() {
            return match (from, to) {
                (_, Bool) => self.op(Op::Ne, width, &[row, Operand::bits(0)]),
                (Float, _) => self.op(Op::RoundZ, width, &[row]),
                _ => row,
            };
        }
        match (from, to) {
            (Float, Bool) => self.op(Op::Ne, width, &[row, Operand::bits(0)]),
            (_, Bool) => self.op(Op::INe, width, &[row, Operand::bits(0)]),
            (Bool, Float) => self.op(Op::And, width, &[row, Operand::float(1.0)]),
            (Bool, _) => self.op(Op::And, width, &[row, Operand::bits(1)]),
            (Float, Int) => self.op(Op::FtoI, width, &[row]),
            (Float, Uint) => self.op(Op::FtoU, width, &[row]),
            (Int, Float) => self.op(Op::ItoF, width, &[row]),
            (Uint, Float) => self.op(Op::UtoF, width, &[row]),
            _ => row,
        }
    }

    pub fn cast(&mut self, value: Value, ty: &Type) -> Result<Value> {
        if value.ty == *ty {
            return Ok(value);
        }
        let bad = |this: &Self, value: &Value| {
            let message = format!(
                "cannot convert from '{}' to '{}'",
                value.ty.name(),
                ty.name()
            );
            this.error("X3017", message)
        };
        let (Type::Numeric(from), Type::Numeric(to)) = (&value.ty, ty) else {
            if matches!((&value.ty, ty), (Type::Object(_), Type::Object(_))) {
                return Ok(value);
            }
            if value.ty.has_object() || ty.has_object() || *ty == Type::Void {
                return bad(self, &value);
            }
            let numbers = self.numbers(value.clone());
            let numbers = match numbers.len() {
                // `(Thing)0`.
                1 => core::iter::repeat_n(numbers[0], ty.count()).collect(),
                count if count >= ty.count() => numbers,
                _ => return bad(self, &value),
            };
            return Ok(self.build(ty, &numbers));
        };
        let (from, to) = (*from, *to);
        let is_same = from.rows == to.rows && from.columns == to.columns;
        if is_same {
            let width = value.width();
            let mut rows = Vec::new();
            for row in value.rows {
                rows.push(self.convert(row, from.scalar, to.scalar, width));
            }
            return Ok(Value {
                ty: ty.clone(),
                rows,
                is_transposed: value.is_transposed,
            });
        }
        if from.count() == 1 {
            let row = self
                .convert(value.row().lane(0), from.scalar, to.scalar, 1)
                .lane(0);
            let rows = core::iter::repeat_n(row, to.rows as usize).collect();
            return Ok(Value::new(ty.clone(), rows));
        }
        let is_matrix = from.shape == Shape::Matrix || to.shape == Shape::Matrix;
        if is_matrix && from.count() == to.count() {
            let numbers = self.numbers(value);
            return Ok(self.build(ty, &numbers));
        }
        if from.rows < to.rows || from.columns < to.columns {
            return bad(self, &value);
        }
        // What does not fit is lost.
        let value = self.straight(value);
        let lanes: Vec<u8> = (0..to.columns).collect();
        let mut rows = Vec::new();
        for row in &value.rows[..to.rows as usize] {
            rows.push(self.convert(row.choose(&lanes), from.scalar, to.scalar, to.columns));
        }
        Ok(Value::new(ty.clone(), rows))
    }

    /// Each number of a value, in order.
    pub fn numbers(&mut self, value: Value) -> Vec<(Operand, Scalar)> {
        let value = self.straight(value);
        let mut types = Vec::new();
        row_types(&value.ty, &mut types);
        let mut all = Vec::new();
        for (row, (scalar, columns)) in value.rows.iter().zip(types) {
            all.extend((0..columns).map(|lane| (row.lane(lane as usize), scalar)));
        }
        all
    }

    /// A value from its numbers.
    pub fn build(&mut self, ty: &Type, numbers: &[(Operand, Scalar)]) -> Value {
        let mut types = Vec::new();
        row_types(ty, &mut types);
        let mut rows = Vec::new();
        let mut next = 0;
        for (scalar, columns) in types {
            let some = &numbers[next..next + columns as usize];
            next += columns as usize;
            let mut lanes: Vec<Operand> = some.iter().map(|(lane, _)| *lane).collect();
            let from = some[0].1;
            if some.iter().all(|(_, one)| *one == from) {
                let row = self.gather(&lanes);
                rows.push(self.convert(row, from, scalar, columns));
                continue;
            }
            for (lane, (_, from)) in lanes.iter_mut().zip(some) {
                *lane = self.convert(*lane, *from, scalar, 1).lane(0);
            }
            rows.push(self.gather(&lanes));
        }
        Value::new(ty.clone(), rows)
    }

    pub fn zero(&mut self, ty: &Type) -> Value {
        let rows = core::iter::repeat_n(Operand::bits(0), ty.rows() as usize);
        Value::new(ty.clone(), rows.collect())
    }

    /// What a variable starts with, which may be a list.
    pub fn initial(&mut self, one: &Expr, ty: &Type) -> Result<Value> {
        let Node::List(_) = &one.kind else {
            let value = self.value(one)?;
            self.at = one.at;
            return self.cast(value, ty);
        };
        let mut numbers = Vec::new();
        self.flatten(one, &mut numbers)?;
        self.at = one.at;
        if numbers.len() != ty.count() {
            let message = format!(
                "initializer does not match type: {} numbers for '{}'",
                numbers.len(),
                ty.name()
            );
            return self.error("X3037", message);
        }
        Ok(self.build(ty, &numbers))
    }

    fn flatten(&mut self, one: &Expr, all: &mut Vec<(Operand, Scalar)>) -> Result {
        if let Node::List(items) = &one.kind {
            return items.iter().try_for_each(|one| self.flatten(one, all));
        }
        let value = self.value(one)?;
        all.extend(self.numbers(value));
        Ok(())
    }

    // Expressions.

    pub fn value(&mut self, one: &Expr) -> Result<Value> {
        self.at = one.at;
        let known = |ty: Type, bits: u32| Ok(Value::single(ty, Operand::bits(bits)));
        match &one.kind {
            Node::Int(value) => Ok(Value::single(Type::INT, self.integer(*value))),
            Node::Uint(value) => Ok(Value::single(Type::UINT, self.integer(*value))),
            Node::Float(value) => known(Type::FLOAT, value.to_bits()),
            Node::Bool(value) => Ok(Value::single(Type::BOOL, self.truth(*value))),
            Node::Name(_) | Node::Field(..) | Node::Index(..) => {
                let place = self.place(one)?;
                self.load(&place)
            }
            Node::Call(name, all) => {
                if let Some(value) = self.call(name, all)? {
                    return Ok(value);
                }
                self.at = one.at;
                match self.intrinsic(name, all)? {
                    Some(value) => Ok(value),
                    None => self.error("X3004", format!("undeclared identifier '{name}'")),
                }
            }
            Node::Make(ty, all) => {
                let mut numbers = Vec::new();
                for one in all {
                    let value = self.value(one)?;
                    let value = match (value.ty.numeric(), ty) {
                        // Converted together, instead of one by one.
                        (Some(from), Type::Numeric(to)) => {
                            let ty = Type::Numeric(from.with(to.scalar));
                            self.cast(value, &ty)?
                        }
                        _ => value,
                    };
                    let value = match all.len() > 1 {
                        true => self.snapshot(value),
                        false => value,
                    };
                    numbers.extend(self.numbers(value));
                }
                self.at = one.at;
                match numbers.len() {
                    1 => numbers = core::iter::repeat_n(numbers[0], ty.count()).collect(),
                    count if count == ty.count() => {}
                    _ => {
                        return self.error(
                            "X3014",
                            "incorrect number of arguments to numeric-type constructor",
                        );
                    }
                }
                Ok(self.build(ty, &numbers))
            }
            Node::Method(inner, name, all) => {
                let object = self.value(inner)?;
                self.at = one.at;
                self.method(object, name, all)
            }
            Node::Cast(ty, inner) => {
                let value = self.value(inner)?;
                self.at = one.at;
                self.cast(value, ty)
            }
            Node::Unary(sign, inner) => {
                let value = self.value(inner)?;
                self.at = one.at;
                self.unary(*sign, value)
            }
            Node::Binary(sign, left, right) => {
                let mut value = self.value(left)?;
                if self.may_change(right) {
                    value = self.snapshot(value);
                }
                let other = self.value(right)?;
                self.at = one.at;
                self.binary(*sign, value, other)
            }
            Node::Select(condition, yes, no) => self.choice(condition, yes, no),
            Node::Assign(sign, target, value) => {
                let value = match sign {
                    None => {
                        // Lists take their type from where they are assigned.
                        let value = match &value.kind {
                            Node::List(_) => {
                                let place = self.place(target)?;
                                self.initial(value, &place.ty)?
                            }
                            _ => self.value(value)?,
                        };
                        let place = self.place(target)?;
                        let value = self.cast(value, &place.ty)?;
                        self.store(&place, value.clone())?;
                        value
                    }
                    Some(sign) => {
                        let other = self.value(value)?;
                        let place = self.place(target)?;
                        let before = self.load(&place)?;
                        let value = self.binary(*sign, before, other)?;
                        let value = self.cast(value, &place.ty)?;
                        self.store(&place, value.clone())?;
                        value
                    }
                };
                Ok(value)
            }
            Node::Step {
                target,
                is_up,
                is_after,
            } => {
                let place = self.place(target)?;
                let before = self.load(&place)?;
                let before = self.snapshot(before);
                let sign = if *is_up {
                    Binary::Add
                } else {
                    Binary::Subtract
                };
                let unit = Value::single(Type::INT, self.integer(1));
                let after = self.binary(sign, before.clone(), unit)?;
                let after = self.cast(after, &place.ty)?;
                self.store(&place, after.clone())?;
                Ok(if *is_after { before } else { after })
            }
            Node::List(_) => {
                let mut numbers = Vec::new();
                self.flatten(one, &mut numbers)?;
                let ty = Type::Array(alloc::rc::Rc::new(Type::FLOAT), numbers.len() as u32);
                Ok(self.build(&ty, &numbers))
            }
            Node::Comma(first, second) => {
                self.value(first)?;
                self.value(second)
            }
        }
    }

    fn choice(&mut self, condition: &Expr, yes: &Expr, no: &Expr) -> Result<Value> {
        let at = self.at;
        let mut test = self.value(condition)?;
        if self.may_change(yes) || self.may_change(no) {
            test = self.snapshot(test);
        }
        let mut one = self.value(yes)?;
        if self.may_change(no) {
            one = self.snapshot(one);
        }
        let other = self.value(no)?;
        self.at = at;
        let Some(numeric) = test.ty.numeric() else {
            return self.error("X3020", "a condition must be numeric");
        };
        let test = self.cast(test, &Type::Numeric(numeric.with(Scalar::Bool)))?;
        let (Some(left), Some(right)) = (one.ty.numeric(), other.ty.numeric()) else {
            // Structures and objects, whole.
            if one.ty != other.ty {
                return self.error("X3020", "type mismatch between conditional values");
            }
            if let Some(known) = test.number() {
                return Ok(if known != 0 { one } else { other });
            }
            if one.ty.has_object() {
                return self.error("X3020", "objects cannot be chosen when running");
            }
            let mut rows = Vec::new();
            for (yes, no) in one.rows.iter().zip(&other.rows) {
                rows.push(self.select(test.row().lane(0), *yes, *no, 4));
            }
            return Ok(Value::new(one.ty, rows));
        };
        let Some(shape) = join(left, right) else {
            return self.error("X3020", "type mismatch between conditional values");
        };
        let shape = match numeric.count() {
            1 => shape,
            _ => match join(shape, numeric) {
                Some(shape) => shape,
                None => {
                    return self.error("X3020", "dimension of conditional does not match value");
                }
            },
        };
        let ty = Type::Numeric(shape.with(left.scalar.max(right.scalar)));
        let one = self.cast(one, &ty)?;
        let one = self.straight(one);
        let other = self.cast(other, &ty)?;
        let other = self.straight(other);
        let test = self.cast(test, &Type::Numeric(shape.with(Scalar::Bool)))?;
        let test = self.straight(test);
        let mut rows = Vec::new();
        for (row, (yes, no)) in one.rows.iter().zip(&other.rows).enumerate() {
            rows.push(self.select(test.rows[row], *yes, *no, shape.columns));
        }
        Ok(Value::new(ty, rows))
    }
}

/// The shape of what comes out of operating with two others.
pub fn join(one: Numeric, other: Numeric) -> Option<Numeric> {
    if one.count() == 1 && (one.shape == Shape::Scalar || other.count() > 1) {
        return Some(other);
    }
    if other.count() == 1 {
        return Some(one);
    }
    match (one.shape, other.shape) {
        (Shape::Matrix, Shape::Matrix) => Some(Numeric {
            rows: one.rows.min(other.rows),
            columns: one.columns.min(other.columns),
            ..one
        }),
        (Shape::Matrix, _) => (one.count() == other.count()).then_some(other),
        (_, Shape::Matrix) => (one.count() == other.count()).then_some(one),
        _ => Some(Numeric::vector(one.scalar, one.columns.min(other.columns))),
    }
}

/// The result of an instruction whose operands are all known.
pub fn fold(op: Op, from: &[Operand], is_legacy: bool) -> Option<[u32; 4]> {
    let mut known = [[0; 4]; 3];
    for (slot, one) in known.iter_mut().zip(from) {
        *slot = one.known()?;
    }
    if from.len() > 3 {
        return None;
    }
    let truth = |value: bool| match (value, is_legacy) {
        (false, _) => 0,
        (true, false) => !0,
        (true, true) => 1f32.to_bits(),
    };
    let dot = |count: usize| {
        let lanes = 0..count;
        let products =
            lanes.map(|lane| f32::from_bits(known[0][lane]) * f32::from_bits(known[1][lane]));
        Some([products.sum::<f32>().to_bits(); 4])
    };
    match op {
        Op::Dp2 => return dot(2),
        Op::Dp3 => return dot(3),
        Op::Dp4 => return dot(4),
        _ => {}
    }
    let mut result = [0; 4];
    for (lane, slot) in result.iter_mut().enumerate() {
        let [a, b, c] = known.map(|one| one[lane]);
        let [x, y, z] = [a, b, c].map(f32::from_bits);
        let (i, j) = (a as i32, b as i32);
        *slot = match op {
            Op::Mov => a,
            Op::Add => (x + y).to_bits(),
            Op::Mul => (x * y).to_bits(),
            Op::Mad => (x * y + z).to_bits(),
            Op::Div => (x / y).to_bits(),
            Op::Min => x.min(y).to_bits(),
            Op::Max => x.max(y).to_bits(),
            Op::Lt => truth(x < y),
            Op::Ge => truth(x >= y),
            Op::Eq => truth(x == y),
            Op::Ne => truth(x != y),
            Op::Frc => (x - libm::floorf(x)).to_bits(),
            Op::RoundNi => libm::floorf(x).to_bits(),
            Op::RoundPi => libm::ceilf(x).to_bits(),
            Op::RoundZ => libm::truncf(x).to_bits(),
            Op::RoundNe => libm::rintf(x).to_bits(),
            Op::Exp => libm::exp2f(x).to_bits(),
            // In Direct3D 9 the sign is not looked at.
            Op::Log if is_legacy => libm::log2f(x.abs()).to_bits(),
            Op::Log => libm::log2f(x).to_bits(),
            Op::Sqrt => libm::sqrtf(x).to_bits(),
            Op::Rsq if is_legacy => (1.0 / libm::sqrtf(x.abs())).to_bits(),
            Op::Rsq => (1.0 / libm::sqrtf(x)).to_bits(),
            Op::Rcp => (1.0 / x).to_bits(),
            Op::Movc => {
                if a != 0 {
                    b
                } else {
                    c
                }
            }
            Op::And => a & b,
            Op::Or => a | b,
            Op::Xor => a ^ b,
            Op::Not => !a,
            Op::IAdd => a.wrapping_add(b),
            Op::IMul => a.wrapping_mul(b),
            Op::INeg => a.wrapping_neg(),
            Op::IEq => truth(a == b),
            Op::INe => truth(a != b),
            Op::ILt => truth(i < j),
            Op::IGe => truth(i >= j),
            Op::ULt => truth(a < b),
            Op::UGe => truth(a >= b),
            Op::IMax => i.max(j) as u32,
            Op::IMin => i.min(j) as u32,
            Op::UMax => a.max(b),
            Op::UMin => a.min(b),
            Op::IShl => a.wrapping_shl(b),
            Op::IShr => i.wrapping_shr(b) as u32,
            Op::UShr => a.wrapping_shr(b),
            Op::ItoF => (i as f32).to_bits(),
            Op::UtoF => (a as f32).to_bits(),
            Op::FtoI => x as i32 as u32,
            Op::FtoU => x as u32,
            _ => return None,
        };
    }
    Some(result)
}
