//! Takes away the instructions that are not needed and shares out the registers.

use super::code::*;
use alloc::collections::BTreeMap;
use alloc::vec;
use alloc::vec::Vec;

pub fn clean(program: &mut Program) {
    loosen_arrays(program);
    for _ in 0..4 {
        forward(program);
        simplify(program);
        shorten(program);
        sweep(program);
        settle(program);
    }
    share(program);
    program.code.retain(|one| !is_idle(one));
    count_uses(program);
}

/// Arrays whose rows are always known are plain registers.
fn loosen_arrays(program: &mut Program) {
    let mut is_dynamic = vec![false; program.arrays.len()];
    each_place(&mut program.code, |file, _, dynamic| {
        if let File::Array(number) = *file {
            is_dynamic[number as usize] |= dynamic.is_some();
        }
    });
    let mut firsts = Vec::new();
    let mut kept = Vec::new();
    for (rows, is_dynamic) in program.arrays.iter().zip(is_dynamic) {
        if is_dynamic {
            firsts.push(Err(kept.len() as u32));
            kept.push(*rows);
        } else {
            firsts.push(Ok(program.temps));
            program.temps += rows;
        }
    }
    each_place(&mut program.code, |file, row, _| {
        if let File::Array(number) = *file {
            match firsts[number as usize] {
                Ok(first) => {
                    *file = File::Temp(first + *row);
                    *row = 0;
                }
                Err(number) => *file = File::Array(number),
            }
        }
    });
    program.arrays = kept;
}

fn each_place(
    code: &mut [Instruction],
    mut see: impl FnMut(&mut File, &mut u32, Option<(u32, u8)>),
) {
    for one in code {
        for slot in &mut one.to {
            see(&mut slot.file, &mut slot.row, slot.dynamic);
        }
        for from in &mut one.from {
            see(&mut from.file, &mut from.row, from.dynamic);
        }
    }
}

/// The lanes of an operand that an instruction looks at.
pub fn lanes_read(one: &Instruction, from: &Operand) -> u8 {
    let reads = one.reads();
    (0..4)
        .filter(|lane| reads & 1 << lane != 0)
        .fold(0, |all, lane| all | 1 << from.lanes[lane])
}

/// What is known to be in a lane of a register: a copy of another place.
type Copies = BTreeMap<(u32, u8), Operand>;

fn forget(copies: &mut Copies, register: u32, mask: u8) {
    copies.retain(|(owner, lane), from| {
        let is_owner = *owner == register && mask & 1 << lane != 0;
        let is_source = from.file == File::Temp(register) && mask & 1 << from.lanes[0] != 0;
        let is_index = matches!(from.dynamic, Some((index, lane))
            if index == register && mask & 1 << lane != 0);
        !is_owner && !is_source && !is_index
    });
}

fn forget_written(copies: &mut Copies, code: &[Instruction]) {
    let mut masks = BTreeMap::new();
    let mut arrays = Vec::new();
    for slot in code.iter().flat_map(|one| &one.to) {
        match slot.file {
            File::Temp(register) => *masks.entry(register).or_insert(0u8) |= slot.mask,
            File::Array(number) if !arrays.contains(&number) => arrays.push(number),
            _ => {}
        }
    }
    let touches = |register: u32, lane: u8| {
        masks
            .get(&register)
            .is_some_and(|mask| mask & 1 << lane != 0)
    };
    copies.retain(|(owner, lane), from| {
        !touches(*owner, *lane)
            && !matches!(from.file, File::Temp(register) if touches(register, from.lanes[0]))
            && !matches!(from.file, File::Array(number) if arrays.contains(&number))
            && from
                .dynamic
                .is_none_or(|(register, lane)| !touches(register, lane))
    });
}

/// Where the block that opens at each place ends.
fn ends(code: &[Instruction]) -> Vec<usize> {
    let mut ends = vec![0; code.len()];
    let mut open = Vec::new();
    for (index, one) in code.iter().enumerate() {
        match one.op {
            Op::If | Op::Loop | Op::Switch => open.push(index),
            Op::EndIf | Op::EndLoop | Op::EndSwitch => {
                if let Some(start) = open.pop() {
                    ends[start] = index;
                }
            }
            _ => {}
        }
    }
    ends
}

/// Whoever reads a copy reads the original.
fn forward(program: &mut Program) {
    let ends = ends(&program.code);
    let mut copies = Copies::new();
    let mut open: Vec<(usize, Copies)> = Vec::new();
    for index in 0..program.code.len() {
        match program.code[index].op {
            Op::Loop => {
                // On coming back, everything the loop writes may have changed.
                forget_written(&mut copies, &program.code[index..ends[index]]);
                open.push((index, copies.clone()));
            }
            Op::If | Op::Switch => {
                rewrite(&mut program.code[index], &copies);
                open.push((index, copies.clone()));
            }
            Op::Else | Op::Case | Op::Default => {
                if let Some((start, before)) = open.last() {
                    copies = before.clone();
                    if program.code[index].op != Op::Else {
                        // One case may fall into the next one.
                        forget_written(&mut copies, &program.code[*start..index]);
                    }
                }
            }
            Op::EndIf | Op::EndLoop | Op::EndSwitch => {
                if let Some((start, before)) = open.pop() {
                    copies = before;
                    forget_written(&mut copies, &program.code[start..index]);
                }
            }
            _ => {
                rewrite(&mut program.code[index], &copies);
                learn(&program.code[index], &mut copies);
            }
        }
    }
}

fn learn(one: &Instruction, copies: &mut Copies) {
    for slot in &one.to {
        match slot.file {
            File::Temp(register) => forget(copies, register, slot.mask),
            File::Array(number) => copies.retain(|_, from| from.file != File::Array(number)),
            _ => {}
        }
    }
    let ([slot], [from]) = (&one.to[..], &one.from[..]) else {
        return;
    };
    let File::Temp(register) = slot.file else {
        return;
    };
    if one.op != Op::Mov || one.is_saturated {
        return;
    }
    for lane in (0..4).filter(|lane| slot.mask & 1 << lane != 0) {
        let source = from.lane(lane as usize);
        let changes_itself = |register: u32, lane: u8| {
            slot.file == File::Temp(register) && slot.mask & 1 << lane != 0
        };
        let is_lost = matches!(source.file, File::Temp(register) if changes_itself(register, source.lanes[0]))
            || source
                .dynamic
                .is_some_and(|(register, lane)| changes_itself(register, lane));
        if !is_lost {
            copies.insert((register, lane), source);
        }
    }
}

fn rewrite(one: &mut Instruction, copies: &Copies) {
    let reads = one.reads();
    let (op, count) = (one.op, one.from.len());
    for slot in &mut one.to {
        slot.dynamic = slot.dynamic.map(|index| follow(index, copies));
    }
    for (number, from) in one.from.iter_mut().enumerate() {
        from.dynamic = from.dynamic.map(|index| follow(index, copies));
        let File::Temp(register) = from.file else {
            continue;
        };
        // All the lanes it looks at have to come from the same place.
        let mut origin: Option<Operand> = None;
        let mut lanes = [0; 4];
        let mut values = [0; 4];
        let mut is_whole = true;
        for lane in (0..4).filter(|lane| reads & 1 << lane != 0) {
            let Some(found) = copies.get(&(register, from.lanes[lane])) else {
                is_whole = false;
                break;
            };
            let known = found.known();
            let is_same = origin.is_none_or(|before| {
                before.known().is_some() && known.is_some()
                    || before.is_same_place(found)
                        && before.is_negative == found.is_negative
                        && before.is_absolute == found.is_absolute
            });
            if !is_same {
                is_whole = false;
                break;
            }
            origin = Some(*found);
            lanes[lane] = found.lanes[0];
            values[lane] = known.map_or(0, |values| values[0]);
        }
        let (true, Some(origin)) = (is_whole, origin) else {
            continue;
        };
        let mut result = match origin.known() {
            Some(_) => Operand::new(File::Immediate(values)),
            None => {
                // The lanes that are not looked at repeat one that is.
                let first = reads.trailing_zeros() as usize & 3;
                let pick = |lane: usize| lanes[if reads & 1 << lane != 0 { lane } else { first }];
                Operand {
                    lanes: core::array::from_fn(pick),
                    ..origin
                }
            }
        };
        let has_sign = result.has_modifier() || from.has_modifier();
        let takes_sign = op.takes_floats() || op == Op::Movc && number > 0;
        if from.is_absolute {
            result = result.absolute();
        }
        if from.is_negative {
            result = match (takes_sign, result.known()) {
                // The sign of an integer is not a bit.
                (false, Some(known)) => Operand::new(File::Immediate(known.map(u32::wrapping_neg))),
                _ => result.negate(),
            };
        }
        if has_sign && !takes_sign && !(op == Op::IAdd && !origin.has_modifier()) {
            continue;
        }
        // Addresses and instructions with resources only take what they understand.
        if !is_allowed(op, number, count, &result) {
            continue;
        }
        *from = result;
    }
}

fn is_allowed(op: Op, number: usize, _count: usize, from: &Operand) -> bool {
    match from.file {
        // The counters of arrays are read one at a time.
        File::Array(_) => op.is_lanewise() && op != Op::Movc,
        File::Immediate(_) => !matches!(op, Op::DerivX | Op::DerivY),
        _ => number < 8,
    }
}

fn follow(index: (u32, u8), copies: &Copies) -> (u32, u8) {
    match copies.get(&index) {
        Some(from) if from.dynamic.is_none() && !from.has_modifier() => match from.file {
            File::Temp(register) => (register, from.lanes[0]),
            _ => index,
        },
        _ => index,
    }
}

/// What is needed at a point of the program: which lanes of each register.
type Needs = Vec<u8>;

/// Goes backwards through the program finding out which results someone reads.
struct Backwards<'a> {
    code: &'a [Instruction],
    ends: Vec<usize>,
    /// The arrays that are read somewhere.
    arrays: Vec<bool>,
    /// The lanes that are needed of what each instruction writes, all its results together.
    wanted: Vec<u8>,
}

impl Backwards<'_> {
    /// From `end` back to `start`. `out` is what is needed on leaving the closest loop or
    /// `switch`, and `next`, on going to the next turn.
    fn go(
        &mut self,
        start: usize,
        end: usize,
        mut needs: Needs,
        out: &Needs,
        next: &Needs,
    ) -> Needs {
        let mut starts = Vec::new();
        // The blocks of this level, from their end.
        let mut index = start;
        while index < end {
            starts.push(index);
            index = match self.code[index].op {
                Op::If | Op::Loop | Op::Switch => self.ends[index] + 1,
                _ => index + 1,
            };
        }
        for index in starts.into_iter().rev() {
            let last = self.ends[index];
            match self.code[index].op {
                Op::If => {
                    let otherwise = self.marks(index, &[Op::Else]).first().copied();
                    let mut both = match otherwise {
                        Some(half) => self.go(half + 1, last, needs.clone(), out, next),
                        None => needs.clone(),
                    };
                    let then = self.go(index + 1, otherwise.unwrap_or(last), needs, out, next);
                    join(&mut both, &then);
                    needs = both;
                    self.read(index, &mut needs);
                }
                Op::Switch => {
                    let marks = self.marks(index, &[Op::Case, Op::Default]);
                    let mut total = needs.clone();
                    let mut below = needs.clone();
                    for (number, mark) in marks.iter().enumerate().rev() {
                        let end = marks.get(number + 1).copied().unwrap_or(last);
                        below = self.go(mark + 1, end, below, &needs, next);
                        join(&mut total, &below);
                    }
                    needs = total;
                    self.read(index, &mut needs);
                }
                Op::Loop => {
                    let mut head = needs.clone();
                    loop {
                        let turn = self.go(index + 1, last, head.clone(), &needs, &head);
                        let before = head.clone();
                        join(&mut head, &turn);
                        if head == before {
                            break;
                        }
                    }
                    needs = head;
                }
                Op::Break => needs = out.clone(),
                Op::BreakIf => {
                    join(&mut needs, out);
                    self.read(index, &mut needs);
                }
                Op::Continue => needs = next.clone(),
                Op::Ret => needs.fill(0),
                _ => self.step(index, &mut needs),
            }
        }
        needs
    }

    /// The places of the block that opens in `start` where one of these words is, without entering
    /// the blocks inside it.
    fn marks(&self, start: usize, ops: &[Op]) -> Vec<usize> {
        let mut found = Vec::new();
        let mut index = start + 1;
        while index < self.ends[start] {
            let op = self.code[index].op;
            if ops.contains(&op) {
                found.push(index);
            }
            index = match op {
                Op::If | Op::Loop | Op::Switch => self.ends[index] + 1,
                _ => index + 1,
            };
        }
        found
    }

    fn step(&mut self, index: usize, needs: &mut Needs) {
        let one = &self.code[index];
        let mut wanted = 0;
        for slot in &one.to {
            wanted |= match slot.file {
                File::Temp(register) => slot.mask & needs[register as usize],
                File::Array(number) if !self.arrays[number as usize] => 0,
                File::Null => 0,
                _ => slot.mask,
            };
        }
        if wanted == 0 && !one.op.has_effect() {
            return;
        }
        self.wanted[index] |= wanted;
        for slot in &one.to {
            if let File::Temp(register) = slot.file {
                needs[register as usize] &= !slot.mask;
            }
        }
        self.read(index, needs);
    }

    fn read(&mut self, index: usize, needs: &mut Needs) {
        let one = &self.code[index];
        let is_partial = one.op.is_lanewise() && !one.op.has_effect();
        let reads = match is_partial {
            true => self.wanted[index],
            false => one.reads(),
        };
        for (register, lane) in one.to.iter().filter_map(|slot| slot.dynamic) {
            needs[register as usize] |= 1 << lane;
        }
        for from in &one.from {
            if let Some((register, lane)) = from.dynamic {
                needs[register as usize] |= 1 << lane;
            }
            if let File::Temp(register) = from.file {
                let lanes = (0..4).filter(|lane| reads & 1 << lane != 0);
                lanes.for_each(|lane| needs[register as usize] |= 1 << from.lanes[lane]);
            }
        }
    }
}

fn join(one: &mut Needs, other: &Needs) {
    one.iter_mut()
        .zip(other)
        .for_each(|(one, other)| *one |= other);
}

/// Removes what nobody reads.
pub fn sweep(program: &mut Program) {
    loop {
        let mut arrays = vec![false; program.arrays.len()];
        for from in program.code.iter().flat_map(|one| &one.from) {
            if let File::Array(number) = from.file {
                arrays[number as usize] = true;
            }
        }
        let nothing = vec![0; program.temps as usize];
        let count = program.code.len();
        let mut backwards = Backwards {
            code: &program.code,
            ends: ends(&program.code),
            arrays,
            wanted: vec![0; count],
        };
        backwards.go(0, count, nothing.clone(), &nothing, &nothing);
        let wanted = backwards.wanted;
        let mut index = 0;
        let mut has_changed = false;
        program.code.retain_mut(|one| {
            let wanted = wanted[index];
            index += 1;
            if one.op.has_effect() {
                return true;
            }
            if wanted == 0 {
                has_changed = true;
                return false;
            }
            let is_dot = matches!(one.op, Op::Dp2 | Op::Dp3 | Op::Dp4);
            if one.op.is_lanewise() || is_dot {
                for slot in &mut one.to {
                    slot.mask &= wanted;
                }
            }
            true
        });
        // The results that nobody wants of those that give two are not worth a second look: they
        // are only calculated.
        program.code.retain(|one| !is_idle(one));
        if !has_changed {
            return;
        }
    }
}

/// Does it copy something to itself?
fn is_idle(one: &Instruction) -> bool {
    let (Op::Mov, [slot], [from]) = (one.op, &one.to[..], &one.from[..]) else {
        return false;
    };
    let mut lanes = (0..4).filter(|lane| slot.mask & 1 << lane != 0);
    slot.file == from.file
        && matches!(slot.file, File::Temp(_))
        && !from.has_modifier()
        && !one.is_saturated
        && lanes.all(|lane| from.lanes[lane] == lane as u8)
}

/// Sums with zero, products by one and what is already known.
fn simplify(program: &mut Program) {
    let is_legacy = program.target.is_legacy();
    for one in &mut program.code {
        let [slot] = one.to[..] else {
            continue;
        };
        let is_simple = one.op.is_lanewise() || matches!(one.op, Op::Dp2 | Op::Dp3 | Op::Dp4);
        if !is_simple || one.op == Op::Mov || one.is_saturated {
            continue;
        }
        if let Some(values) = super::math::fold(one.op, &one.from, is_legacy) {
            (one.op, one.from) = (Op::Mov, Vec::from([Operand::new(File::Immediate(values))]));
            continue;
        }
        let is_all = |from: &Operand, value: u32| {
            let lanes = (0..4).filter(|lane| slot.mask & 1 << lane != 0);
            from.known()
                .is_some_and(|known| lanes.clone().all(|lane| known[lane] == value))
        };
        const ONE: u32 = 1f32.to_bits();
        const MINUS: u32 = (-1f32).to_bits();
        let zero = |from: &Operand| is_all(from, 0) || is_all(from, 1 << 31);
        // The other factor, if there is one that only changes the sign.
        let factor = |from: &[Operand]| {
            for (index, other) in [(0, 1), (1, 0)] {
                if is_all(&from[index], ONE) {
                    return Some(from[other]);
                }
                if is_all(&from[index], MINUS) {
                    return Some(from[other].negate());
                }
            }
            None
        };
        let from = one.from.clone();
        match one.op {
            Op::Add if zero(&from[0]) => (one.op, one.from) = (Op::Mov, Vec::from([from[1]])),
            Op::Add if zero(&from[1]) => (one.op, one.from) = (Op::Mov, Vec::from([from[0]])),
            Op::IAdd if is_all(&from[0], 0) && !from[1].has_modifier() => {
                (one.op, one.from) = (Op::Mov, Vec::from([from[1]]));
            }
            Op::IAdd if is_all(&from[1], 0) && !from[0].has_modifier() => {
                (one.op, one.from) = (Op::Mov, Vec::from([from[0]]));
            }
            Op::Mul | Op::Mad if zero(&from[0]) || zero(&from[1]) => {
                let rest = from.get(2).copied().unwrap_or(Operand::bits(0));
                (one.op, one.from) = (Op::Mov, Vec::from([rest]));
            }
            Op::Mul => {
                if let Some(other) = factor(&from) {
                    (one.op, one.from) = (Op::Mov, Vec::from([other]));
                }
            }
            Op::Mad => {
                if let Some(other) = factor(&from) {
                    (one.op, one.from) = (Op::Add, Vec::from([other, from[2]]));
                } else if zero(&from[2]) {
                    (one.op, one.from) = (Op::Mul, Vec::from([from[0], from[1]]));
                }
            }
            Op::Movc => {
                let lanes = (0..4).filter(|lane| slot.mask & 1 << lane != 0);
                let Some(known) = from[0].known() else {
                    continue;
                };
                if lanes.clone().all(|lane| known[lane] != 0) {
                    (one.op, one.from) = (Op::Mov, Vec::from([from[1]]));
                } else if lanes.clone().all(|lane| known[lane] == 0) {
                    (one.op, one.from) = (Op::Mov, Vec::from([from[2]]));
                }
            }
            _ => {}
        }
    }
}

/// Conditions with nothing inside, or with only a `discard`.
fn shorten(program: &mut Program) {
    let code = &mut program.code;
    let mut index = code.len();
    while index > 0 {
        index -= 1;
        if code[index].op != Op::If {
            continue;
        }
        let ops = |count: usize| code.get(index + count).map(|one| one.op);
        match (ops(1), ops(2), ops(3)) {
            (Some(Op::Else), Some(Op::EndIf), _) => drop(code.drain(index..index + 3)),
            (Some(Op::EndIf), ..) => drop(code.drain(index..index + 2)),
            (Some(Op::Else), ..) => {
                code[index].is_nonzero = !code[index].is_nonzero;
                code.remove(index + 1);
            }
            (Some(Op::Discard), Some(Op::EndIf), _) => {
                let known = code[index + 1].from[0].known();
                if known.is_some_and(|known| (known[0] != 0) == code[index + 1].is_nonzero) {
                    code[index].op = Op::Discard;
                    code.drain(index + 1..index + 3);
                }
            }
            (_, Some(Op::Else), Some(Op::EndIf)) => drop(code.remove(index + 2)),
            _ => {}
        }
    }
}

/// What is only calculated to be copied is calculated where it goes.
fn settle(program: &mut Program) {
    let is_legacy = program.target.is_legacy();
    let count = program.temps as usize;
    let (mut writes, mut reads) = (vec![0u32; count], vec![0u32; count]);
    for one in &program.code {
        for slot in &one.to {
            if let File::Temp(register) = slot.file {
                writes[register as usize] += 1;
            }
            if let Some((register, _)) = slot.dynamic {
                reads[register as usize] += 2;
            }
        }
        for from in &one.from {
            if let File::Temp(register) = from.file {
                reads[register as usize] += 1;
            }
            if let Some((register, _)) = from.dynamic {
                reads[register as usize] += 2;
            }
        }
    }
    let mut index = 0;
    while index < program.code.len() {
        if let Some((start, result)) = settled(program, index, &writes, &reads, is_legacy) {
            program.code[start] = result;
            program.code.remove(index);
        } else {
            index += 1;
        }
    }
}

/// Where what a copy carries is calculated, and how to leave it in its place directly.
fn settled(
    program: &Program,
    index: usize,
    writes: &[u32],
    reads: &[u32],
    is_legacy: bool,
) -> Option<(usize, Instruction)> {
    let copy = &program.code[index];
    let (Op::Mov, [to], [from]) = (copy.op, &copy.to[..], &copy.from[..]) else {
        return None;
    };
    let File::Temp(register) = from.file else {
        return None;
    };
    let is_once = writes[register as usize] == 1 && reads[register as usize] == 1;
    let is_reachable = match to.file {
        File::Temp(_) => true,
        // An output cannot be read afterwards, and nobody does.
        File::Output(_) => !is_legacy,
        _ => false,
    };
    if !is_once || !is_reachable || to.dynamic.is_some() || from.has_modifier() {
        return None;
    }
    let mut start = index;
    let maker = loop {
        start = start.checked_sub(1)?;
        let one = &program.code[start];
        if one.to.iter().any(|slot| slot.file == from.file) {
            break one;
        }
        let touches = one.to.iter().any(|slot| slot.file == to.file)
            || one.from.iter().any(|other| other.file == to.file)
            || matches!(to.file, File::Temp(register)
                if one.from.iter().any(|other| other.dynamic.is_some_and(|of| of.0 == register))
                    || one.to.iter().any(|slot| slot.dynamic.is_some_and(|of| of.0 == register)));
        if one.op.is_jump() || one.op == Op::Emit || one.op == Op::EmitStream || touches {
            return None;
        }
    };
    if copy.is_saturated && (is_legacy || !maker.op.gives_floats()) {
        return None;
    }
    // From which lane each one comes.
    let lanes: Vec<(usize, usize)> = (0..4usize)
        .filter(|lane| to.mask & 1 << lane != 0)
        .map(|lane| (lane, from.lanes[lane] as usize))
        .collect();
    let mut result = maker.clone();
    result.is_saturated |= copy.is_saturated;
    let is_dot = matches!(maker.op, Op::Dp2 | Op::Dp3 | Op::Dp4);
    if maker.op.is_lanewise() {
        if maker.to.len() != 1
            && maker
                .to
                .iter()
                .any(|slot| matches!(slot.file, File::Temp(_)) && slot.file != from.file)
        {
            return None;
        }
        for source in &mut result.from {
            let before = source.lanes;
            let first = before[lanes[0].1];
            source.lanes = [first; 4];
            lanes
                .iter()
                .for_each(|(lane, old)| source.lanes[*lane] = before[*old]);
        }
    } else if !is_dot && lanes.iter().any(|(lane, old)| lane != old) {
        return None;
    }
    for slot in &mut result.to {
        if slot.file == from.file {
            *slot = *to;
        }
    }
    Some((start, result))
}

/// Gives each register a real one, which is used again when what it had is no longer needed.
fn share(program: &mut Program) {
    let ends = ends(&program.code);
    let count = program.temps as usize;
    let (mut first, mut last) = (vec![usize::MAX; count], vec![0; count]);
    // The loops that are open at each point.
    let mut loops: Vec<usize> = Vec::new();
    let mut touched: Vec<(usize, usize, Vec<usize>, bool)> = Vec::new();
    for (index, one) in program.code.iter().enumerate() {
        match one.op {
            Op::Loop => loops.push(index),
            Op::EndLoop => {
                loops.pop();
            }
            _ => {}
        }
        let mut touch = |register: u32, is_read: bool| {
            touched.push((register as usize, index, loops.clone(), is_read));
        };
        for from in &one.from {
            if let File::Temp(register) = from.file {
                touch(register, true);
            }
            if let Some((register, _)) = from.dynamic {
                touch(register, true);
            }
        }
        for slot in &one.to {
            if let File::Temp(register) = slot.file {
                touch(register, false);
            }
            if let Some((register, _)) = slot.dynamic {
                touch(register, true);
            }
        }
    }
    for (register, index, _, _) in &touched {
        first[*register] = first[*register].min(*index);
        last[*register] = last[*register].max(*index);
    }
    // In a loop, what comes from outside, or from the previous turn, lasts for the whole loop.
    loop {
        let mut has_changed = false;
        for (register, index, loops, is_read) in &touched {
            for start in loops {
                let end = ends[*start];
                let is_from_outside = first[*register] < *start || last[*register] > end;
                let is_from_before = *is_read && first[*register] == *index;
                if is_from_outside || is_from_before {
                    let (from, to) = (first[*register].min(*start), last[*register].max(end));
                    has_changed |= from != first[*register] || to != last[*register];
                    (first[*register], last[*register]) = (from, to);
                }
            }
        }
        if !has_changed {
            break;
        }
    }
    // A register written only under a condition and read afterwards in the same turn could also
    // come from the previous one.
    let conditional = conditional_starts(&program.code, count);
    for (register, index, loops, _) in &touched {
        if conditional[*register]
            && let Some(start) = loops.first()
            && *index >= *start
        {
            first[*register] = first[*register].min(*start);
            last[*register] = last[*register].max(ends[*start]);
        }
    }
    let mut order: Vec<usize> = (0..count).filter(|one| first[*one] != usize::MAX).collect();
    order.sort_by_key(|one| first[*one]);
    let mut real = vec![0u32; count];
    // Until when each real one is taken.
    let mut taken: Vec<usize> = Vec::new();
    for one in order {
        let free = taken.iter().position(|until| *until <= first[one]);
        let slot = free.unwrap_or_else(|| {
            taken.push(0);
            taken.len() - 1
        });
        taken[slot] = last[one].max(first[one] + 1);
        real[one] = slot as u32;
    }
    for one in &mut program.code {
        for slot in &mut one.to {
            if let File::Temp(register) = &mut slot.file {
                *register = real[*register as usize];
            }
            if let Some((register, _)) = &mut slot.dynamic {
                *register = real[*register as usize];
            }
        }
        for from in &mut one.from {
            if let File::Temp(register) = &mut from.file {
                *register = real[*register as usize];
            }
            if let Some((register, _)) = &mut from.dynamic {
                *register = real[*register as usize];
            }
        }
    }
    program.temps = taken.len() as u32;
}

/// Registers whose first write is deeper than some of their reads.
fn conditional_starts(code: &[Instruction], count: usize) -> Vec<bool> {
    let mut depth = 0i32;
    let mut start = vec![i32::MAX; count];
    let mut result = vec![false; count];
    for one in code {
        match one.op {
            Op::EndIf | Op::EndSwitch | Op::EndLoop => depth -= 1,
            _ => {}
        }
        for from in &one.from {
            if let File::Temp(register) = from.file {
                result[register as usize] |= start[register as usize] > depth;
            }
        }
        for slot in &one.to {
            if let File::Temp(register) = slot.file {
                let start = &mut start[register as usize];
                if *start == i32::MAX {
                    *start = depth;
                }
            }
        }
        if matches!(one.op, Op::If | Op::Switch | Op::Loop) {
            depth += 1;
        }
    }
    result
}

/// Notes which lanes of what comes in and goes out are really used.
fn count_uses(program: &mut Program) {
    for one in &program.code {
        for from in &one.from {
            let read = lanes_read(one, from);
            for element in &mut program.inputs {
                let is_it = match (element.special, from.file) {
                    (Some(special), File::Special(other)) => special == other,
                    (None, File::Input(register) | File::Vertex(register)) => {
                        element.register == Some(register)
                    }
                    _ => false,
                };
                if is_it {
                    element.used |= element.mask & read;
                }
            }
        }
        for slot in &one.to {
            for element in &mut program.outputs {
                let is_it = match (element.special, slot.file) {
                    (Some(special), File::Special(other)) => special == other,
                    (None, File::Output(register)) => element.register == Some(register),
                    _ => false,
                };
                if is_it {
                    element.used |= element.mask & slot.mask;
                }
            }
        }
    }
}
