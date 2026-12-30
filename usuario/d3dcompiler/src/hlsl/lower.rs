//! From the tree to the instructions: declarations, statements and calls.
//!
//! Functions are written wherever they are called, as the bytecode asks for. In Direct3D 9 there are
//! no jumps: both sides of each `if` are done, every assignment says under which condition it
//! counts (the guard), and loops are repeated as many times as they turn.

use super::ast::*;
use super::code::*;
use super::layout::{self, Block, Member, Packing, Resource};
use super::rootsig::RootSignature;
use super::{At, Problem, Result, Stage, Target, flag};
use alloc::collections::{BTreeMap, BTreeSet};
use alloc::format;
use alloc::rc::Rc;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

/// Turns of a loop that are written one after another when nobody asks for it.
const SMALL_LOOP: usize = 8;
const MOST_TURNS: usize = 1024;
/// The bytecode does not hold more, and a loop inside another one could take all the memory.
const MOST_INSTRUCTIONS: usize = 400_000;

#[derive(Clone, Debug)]
pub enum Storage {
    /// It does not change: a constant, an input, a parameter that nobody writes to.
    Value(Value),
    /// Consecutive registers, one per row.
    Registers(u32),
    Array(u32),
    /// A member of a block, and the byte where it starts.
    Block(u32, u32),
    /// An array of `ConstantBuffer`.
    Blocks(u32),
    Shared(u32),
    /// A texture, a sampler, a buffer or an array of them.
    Resource(u32),
}

#[derive(Clone, Debug)]
pub struct Local {
    pub ty: Type,
    pub storage: Storage,
    /// The guard with which it was declared: with that same one, assignments always count.
    pub guard: Option<Operand>,
    pub is_const: bool,
}

/// A loop or a `switch` being written.
struct Around {
    is_switch: bool,
    /// With instructions that jump, or repeated.
    is_native: bool,
    step: Option<Expr>,
    /// The condition of a `do`, which is also looked at when continuing.
    check: Option<Expr>,
    broken: Operand,
    continued: Operand,
    has_return: bool,
}

/// A function being written.
struct Frame {
    function: Rc<Function>,
    is_entry: bool,
    /// Where the result is left when there are several `return`.
    result: Option<Local>,
    direct: Option<Value>,
    returned: Operand,
    guard: Option<Operand>,
    /// How many `if` and loops are open.
    nesting: usize,
    around: Vec<Around>,
    written: Rc<BTreeSet<String>>,
}

/// How a statement ends.
#[derive(Default)]
struct Flow {
    /// What comes next never runs.
    stops: bool,
    /// What comes next only runs if all these are zero.
    flags: Vec<Operand>,
}

impl Flow {
    fn join(&mut self, flags: Vec<Operand>) {
        for one in flags {
            if !self.flags.contains(&one) {
                self.flags.push(one);
            }
        }
    }
}

pub struct Lowerer<'a> {
    unit: &'a Unit,
    pub program: Program,
    pub flags: u32,
    /// Registers that are written more than once.
    is_mutable: Vec<bool>,
    globals: BTreeMap<String, Local>,
    scopes: Vec<BTreeMap<String, Local>>,
    pub guard: Option<Operand>,
    frames: Vec<Frame>,
    written: BTreeMap<*const Function, Rc<BTreeSet<String>>>,
    uneven: BTreeSet<String>,
    /// What to write in each output when finishing.
    pub exits: Vec<super::signature::Exit>,
    /// And in those of each stream, in a geometry shader.
    pub streams: Vec<(Type, Vec<super::signature::Exit>)>,
    pub at: At,
    /// What went wrong where an error could not be returned.
    pub failure: Option<Problem>,
}

pub fn lower(unit: &Unit, entry: &str, target: Target, flags: u32) -> Result<Program> {
    let found = unit.functions.iter().rev().find(|one| one.name == entry);
    let Some(function) = found else {
        let message = format!("'{entry}': entrypoint not found");
        return Err(Problem::new(At::default(), "X3501", message));
    };
    let mut lowerer = Lowerer {
        unit,
        program: Program {
            target,
            code: Vec::new(),
            temps: 0,
            arrays: Vec::new(),
            table: Vec::new(),
            inputs: Vec::new(),
            outputs: Vec::new(),
            blocks: Vec::new(),
            resources: Vec::new(),
            shared: Vec::new(),
            threads: [1; 3],
            geometry: None,
            is_early: false,
            root: None,
        },
        flags,
        is_mutable: Vec::new(),
        globals: BTreeMap::new(),
        scopes: Vec::new(),
        guard: None,
        frames: Vec::new(),
        written: BTreeMap::new(),
        uneven: uneven_names(unit),
        exits: Vec::new(),
        streams: Vec::new(),
        at: function.at,
        failure: None,
    };
    lowerer.declare_globals()?;
    lowerer.entry(function)?;
    if let Some(failure) = lowerer.failure.take() {
        return Err(failure);
    }
    Ok(lowerer.program)
}

/// Something found when going through the tree.
enum Item<'a> {
    Statement(&'a Statement),
    Expr(&'a Expr),
}

fn visit<'a>(list: &'a [Statement], see: &mut dyn FnMut(Item<'a>)) {
    for one in list {
        see(Item::Statement(one));
        match &one.kind {
            Action::Declare(all) => {
                let values = all.iter().filter_map(|one| one.value.as_ref());
                values.for_each(|value| visit_value(value, see));
            }
            Action::Do(value) => visit_value(value, see),
            Action::If {
                condition,
                then,
                otherwise,
                ..
            } => {
                visit_value(condition, see);
                visit(then, see);
                visit(otherwise, see);
            }
            Action::Loop {
                start,
                condition,
                step,
                body,
                ..
            } => {
                visit(start, see);
                condition
                    .iter()
                    .chain(step)
                    .for_each(|value| visit_value(value, see));
                visit(body, see);
            }
            Action::Switch { value, cases } => {
                visit_value(value, see);
                cases.iter().for_each(|(_, body)| visit(body, see));
            }
            Action::Return(value) => value.iter().for_each(|value| visit_value(value, see)),
            Action::Block(list) => visit(list, see),
            Action::Discard | Action::Break | Action::Continue => {}
        }
    }
}

fn visit_value<'a>(value: &'a Expr, see: &mut dyn FnMut(Item<'a>)) {
    see(Item::Expr(value));
    match &value.kind {
        Node::Int(_) | Node::Uint(_) | Node::Float(_) | Node::Bool(_) | Node::Name(_) => {}
        Node::Field(one, _) | Node::Cast(_, one) | Node::Unary(_, one) => visit_value(one, see),
        Node::Step { target, .. } => visit_value(target, see),
        Node::Index(one, other)
        | Node::Binary(_, one, other)
        | Node::Assign(_, one, other)
        | Node::Comma(one, other) => {
            visit_value(one, see);
            visit_value(other, see);
        }
        Node::Select(one, yes, no) => {
            [one, yes, no]
                .into_iter()
                .for_each(|one| visit_value(one, see));
        }
        Node::Call(_, all) | Node::Make(_, all) | Node::List(all) => {
            all.iter().for_each(|one| visit_value(one, see));
        }
        Node::Method(one, _, all) => {
            visit_value(one, see);
            all.iter().for_each(|one| visit_value(one, see));
        }
    }
}

const UNEVEN: &str = "NonUniformResourceIndex";

/// Does it have a `NonUniformResourceIndex`, or something in `names` that comes from one?
fn comes_from(value: &Expr, names: &BTreeSet<String>) -> bool {
    let mut found = false;
    visit_value(value, &mut |item| {
        found |= matches!(item, Item::Expr(Expr { kind: Node::Name(name) | Node::Call(name, _), .. })
            if names.contains(name));
    });
    found
}

/// `NonUniformResourceIndex`, and the variables and functions with a value that comes from it. They
/// are taken by name, without looking at where each one is: saying it of more than needed changes
/// nothing in the result.
fn uneven_names(unit: &Unit) -> BTreeSet<String> {
    let mut names = BTreeSet::from([UNEVEN.to_string()]);
    let mut is_mentioned = false;
    for one in &unit.functions {
        visit(&one.body, &mut |item| {
            is_mentioned |= matches!(item, Item::Expr(Expr { kind: Node::Call(name, _), .. })
                if name == UNEVEN);
        });
    }
    // Each turn goes one variable further.
    let mut before = 0;
    while is_mentioned && names.len() != before {
        before = names.len();
        for function in &unit.functions {
            visit(&function.body, &mut |item| match item {
                Item::Statement(Statement { kind, .. }) => match kind {
                    Action::Declare(all) => {
                        for one in all {
                            let value = one.value.as_ref();
                            if value.is_some_and(|value| comes_from(value, &names)) {
                                names.insert(one.name.clone());
                            }
                        }
                    }
                    Action::Return(Some(value)) if comes_from(value, &names) => {
                        names.insert(function.name.clone());
                    }
                    _ => {}
                },
                Item::Expr(Expr { kind, .. }) => match kind {
                    Node::Assign(_, target, value) if comes_from(value, &names) => {
                        names.extend(root(target).map(String::from));
                    }
                    Node::Call(name, given) => {
                        let called = unit.functions.iter().filter(|one| one.name == *name);
                        for (one, given) in called.flat_map(|one| one.parameters.iter().zip(given))
                        {
                            if comes_from(given, &names) {
                                names.insert(one.name.clone());
                            }
                            if one.qualifiers.is_out && names.contains(&one.name) {
                                names.extend(root(given).map(String::from));
                            }
                        }
                    }
                    _ => {}
                },
            });
        }
    }
    names
}

/// The variables that a `for` declares and that are still used after it are declared before it.
pub fn outlive(list: Vec<Statement>) -> Vec<Statement> {
    let mut result: Vec<Statement> = Vec::new();
    let mut rest = list.into_iter();
    while let Some(mut one) = rest.next() {
        if let Action::Loop { start, .. } = &mut one.kind
            && let [
                Statement {
                    at,
                    kind: Action::Declare(all),
                },
            ] = &start[..]
            && all.iter().any(|one| is_used(rest.as_slice(), &one.name))
        {
            let (at, all) = (*at, all.clone());
            let assign = |one: &Variable| {
                let target = Expr {
                    at,
                    kind: Node::Name(one.name.clone()),
                };
                let value = one.value.clone()?;
                let kind = Node::Assign(None, target.into(), value.into());
                Some(Statement {
                    at,
                    kind: Action::Do(Expr { at, kind }),
                })
            };
            *start = all.iter().filter_map(assign).collect();
            let bare = all.into_iter().map(|one| Variable { value: None, ..one });
            result.push(Statement {
                at,
                kind: Action::Declare(bare.collect()),
            });
        }
        result.push(one);
    }
    result
}

/// Is a variable used before being declared again?
fn is_used(list: &[Statement], name: &str) -> bool {
    let mut found = None;
    visit(list, &mut |item| {
        let is_use = match item {
            Item::Expr(value) => {
                matches!(&value.kind, Node::Name(used) if used == name).then_some(true)
            }
            Item::Statement(Statement {
                kind: Action::Declare(all),
                ..
            }) => all.iter().any(|one| one.name == name).then_some(false),
            _ => None,
        };
        found = found.or(is_use);
    });
    found == Some(true)
}

/// The variable to which something that is written belongs.
fn root(value: &Expr) -> Option<&str> {
    match &value.kind {
        Node::Name(name) => Some(name),
        Node::Field(one, _) | Node::Index(one, _) | Node::Cast(_, one) => root(one),
        _ => None,
    }
}

/// Does it always end by leaving?
fn leaves(list: &[Statement]) -> bool {
    list.iter().any(|one| match &one.kind {
        Action::Return(_) | Action::Break | Action::Continue => true,
        Action::Block(list) => leaves(list),
        Action::If {
            then, otherwise, ..
        } => leaves(then) && leaves(otherwise),
        _ => false,
    })
}

fn has_exit(list: &[Statement]) -> bool {
    let mut found = false;
    visit(list, &mut |item| {
        let Item::Statement(one) = item else {
            return;
        };
        found |= matches!(
            one.kind,
            Action::Return(_) | Action::Break | Action::Continue
        );
    });
    found
}

fn has_return(list: &[Statement]) -> bool {
    let mut found = false;
    visit(list, &mut |item| {
        found |= matches!(item, Item::Statement(one) if matches!(one.kind, Action::Return(_)));
    });
    found
}

impl Lowerer<'_> {
    pub fn is_legacy(&self) -> bool {
        self.program.target.is_legacy()
    }

    pub fn error<T>(&self, code: &'static str, message: impl Into<String>) -> Result<T> {
        Err(Problem::new(self.at, code, message))
    }

    /// Leaves an error for the end, where there is no way of returning it.
    pub fn fail(&mut self, code: &'static str, message: &str) {
        let at = self.at;
        self.failure
            .get_or_insert_with(|| Problem::new(at, code, message));
    }

    /// Could this change a variable that has already been read?
    pub fn may_change(&self, value: &Expr) -> bool {
        let mut found = false;
        visit_value(value, &mut |item| {
            let Item::Expr(one) = item else {
                return;
            };
            found |= match &one.kind {
                Node::Assign(..) | Node::Step { .. } => true,
                Node::Call(name, _) => {
                    self.unit.functions.iter().any(|one| one.name == *name)
                        || super::intrinsics::writes_arguments(name)
                }
                _ => false,
            };
        });
        found
    }

    /// Can it be another one in each vertex or pixel of the same group?
    pub fn is_uneven(&self, value: &Expr) -> bool {
        comes_from(value, &self.uneven)
    }

    // Registers and instructions.

    pub fn fresh(&mut self) -> u32 {
        self.is_mutable.push(false);
        self.program.temps += 1;
        self.program.temps - 1
    }

    pub fn is_mutable(&self, operand: &Operand) -> bool {
        match operand.file {
            File::Temp(register) => self.is_mutable[register as usize],
            File::Array(_) => true,
            _ => false,
        }
    }

    pub fn push(&mut self, instruction: Instruction) {
        self.program.code.push(instruction);
    }

    fn jump(&mut self, op: Op) {
        self.push(Instruction::new(op, Vec::new(), Vec::new()));
    }

    fn jump_if(&mut self, op: Op, condition: Operand, is_nonzero: bool) {
        let from = Vec::from([condition.lane(0)]);
        self.push(Instruction {
            is_nonzero,
            ..Instruction::new(op, Vec::new(), from)
        });
    }

    fn new_flag(&mut self) -> Operand {
        let register = self.fresh();
        self.is_mutable[register as usize] = true;
        let zero = Vec::from([Operand::bits(0)]);
        let to = Vec::from([Slot::temp(register, 1)]);
        self.push(Instruction::new(Op::Mov, to, zero));
        Operand::temp(register).lane(0)
    }

    fn raise(&mut self, flag: Operand) {
        let File::Temp(register) = flag.file else {
            return;
        };
        let truth = self.truth(true);
        self.write(Slot::temp(register, 1), truth, None);
    }

    /// Room for a variable.
    pub fn room(&mut self, ty: &Type) -> Storage {
        let rows = ty.rows();
        if ty.has_array() && !self.is_legacy() {
            self.program.arrays.push(rows);
            return Storage::Array(self.program.arrays.len() as u32 - 1);
        }
        let first = self.program.temps;
        for _ in 0..rows {
            let register = self.fresh();
            self.is_mutable[register as usize] = true;
            if self.is_legacy() {
                // Storing it only if something holds is made by mixing it with what there was.
                let zero = Vec::from([Operand::bits(0)]);
                self.push(Instruction::new(
                    Op::Mov,
                    Vec::from([Slot::temp(register, 15)]),
                    zero,
                ));
            }
        }
        Storage::Registers(first)
    }

    pub fn new_local(&mut self, ty: &Type) -> Local {
        Local {
            ty: ty.clone(),
            storage: self.room(ty),
            guard: self.guard,
            is_const: false,
        }
    }

    pub fn declare(&mut self, name: &str, local: Local) {
        if let Some(scope) = self.scopes.last_mut() {
            scope.insert(name.to_string(), local);
        }
    }

    pub fn find(&self, name: &str) -> Option<&Local> {
        let inner = self.scopes.iter().rev().find_map(|scope| scope.get(name));
        inner.or_else(|| self.globals.get(name))
    }

    // Outside functions.

    fn declare_globals(&mut self) -> Result {
        let mut written = BTreeSet::new();
        for function in &self.unit.functions {
            written.extend(self.writes(function).iter().cloned());
        }
        self.scopes.push(BTreeMap::new());
        self.program.blocks.push(new_block("$Globals", false));
        for global in &self.unit.globals {
            match global {
                Global::Buffer(buffer) => self.declare_block(buffer, &written)?,
                Global::Variable(one) => {
                    self.at = one.at;
                    self.declare_global(one, &written)?;
                }
            }
        }
        self.scopes.clear();
        Ok(())
    }

    fn declare_block(&mut self, buffer: &Buffer, written: &BTreeSet<String>) -> Result {
        let number = self.program.blocks.len() as u32;
        self.at = buffer.at;
        let mut block = new_block(&buffer.name, buffer.is_texture);
        ask(&mut block, buffer.register);
        self.program.blocks.push(block);
        for member in &buffer.members {
            self.at = member.at;
            if member.ty.has_object() {
                self.declare_object(member)?;
                continue;
            }
            if member.qualifiers.is_static {
                self.declare_global(member, written)?;
                continue;
            }
            self.add_member(number, member)?;
        }
        Ok(())
    }

    /// Adds a member to a block and gives it its name.
    pub fn add_member(&mut self, number: u32, one: &Variable) -> Result {
        let value = match &one.value {
            Some(value) => {
                let value = self.initial(value, &one.ty)?;
                Some(
                    value
                        .rows
                        .iter()
                        .filter_map(Operand::known)
                        .flatten()
                        .collect(),
                )
            }
            None => None,
        };
        let packing = self.block_packing();
        let block = &mut self.program.blocks[number as usize];
        let end = block.members.last();
        let end = end.map_or(0, |one| one.offset + layout::size(&one.ty, packing));
        // In Direct3D 9 the places are given out at the end, to those that are used.
        let asked = match one.register {
            _ if packing == Packing::Rows => None,
            Some(Register {
                class: 'c', index, ..
            }) => Some(index * 16),
            _ => one.offset.map(|offset| offset * 4),
        };
        let offset = asked.unwrap_or_else(|| layout::align(end, &one.ty, packing));
        block.members.push(Member {
            name: one.name.clone(),
            ty: one.ty.clone(),
            offset,
            is_used: false,
            value,
            register: one.register,
        });
        let local = Local {
            ty: one.ty.clone(),
            storage: Storage::Block(number, offset),
            guard: None,
            is_const: true,
        };
        self.globals.insert(one.name.clone(), local);
        Ok(())
    }

    fn declare_global(&mut self, one: &Variable, written: &BTreeSet<String>) -> Result {
        if one.ty.has_object() {
            // Another name for one that is already declared, or for one of an array.
            if let (true, Some(value)) = (one.qualifiers.is_static, &one.value) {
                let value = self.initial(value, &one.ty)?;
                return self.add_static(one, value, false);
            }
            return self.declare_object(one);
        }
        if one.qualifiers.is_shared {
            let (element, count) = match &one.ty {
                Type::Array(inner, count) => (inner.as_ref().clone(), *count),
                ty => (ty.clone(), 1),
            };
            let stride = layout::size(&element, Packing::Tight);
            self.program.shared.push(Shared { stride, count });
            let local = Local {
                ty: one.ty.clone(),
                storage: Storage::Shared(self.program.shared.len() as u32 - 1),
                guard: None,
                is_const: false,
            };
            self.globals.insert(one.name.clone(), local);
            return Ok(());
        }
        let is_compatible = self.flags & flag::COMPATIBLE != 0 || self.is_legacy();
        // `const` outside functions without `static` still belongs to the program that uses it.
        if !one.qualifiers.is_static {
            if one.value.is_some() && one.qualifiers.is_const && is_compatible {
                let value = self.initial(one.value.as_ref().unwrap_or(&ZERO), &one.ty)?;
                if value.is_known() {
                    return self.add_static(one, value, false);
                }
            }
            return self.add_member(0, one);
        }
        let value = match &one.value {
            Some(value) => self.initial(value, &one.ty)?,
            None => self.zero(&one.ty),
        };
        let is_written = !one.qualifiers.is_const && written.contains(&one.name);
        self.add_static(one, value, is_written)
    }

    fn add_static(&mut self, one: &Variable, value: Value, is_written: bool) -> Result {
        let mut local = Local {
            ty: one.ty.clone(),
            storage: Storage::Value(value.clone()),
            guard: None,
            is_const: one.qualifiers.is_const,
        };
        if is_written {
            local.storage = self.room(&one.ty);
            let place = self.place_of(&local);
            self.store(&place, value)?;
        }
        self.globals.insert(one.name.clone(), local);
        Ok(())
    }

    pub fn declare_object(&mut self, one: &Variable) -> Result {
        let (mut ty, mut sizes) = (one.ty.clone(), Vec::new());
        while let Type::Array(inner, size) = ty {
            sizes.push(size);
            ty = inner.as_ref().clone();
        }
        let Type::Object(object) = ty else {
            let message = "textures and samplers inside structures are not supported";
            return self.error("X3000", message);
        };
        // Only the outermost one can be left without a size.
        let is_endless = sizes.first() == Some(&0);
        if is_endless && self.program.target.has_ranges() && self.flags & flag::UNBOUNDED == 0 {
            let message = "unbounded size descriptor tables are disabled by default; they are \
                enabled with /enable_unbounded_descriptor_tables";
            return self.error("X3596", message);
        }
        if sizes.iter().skip(1).any(|size| *size == 0) {
            return self.error("X3000", "only the first dimension can be unbounded");
        }
        let count = sizes.iter().product();
        if let Kind::Constants { is_texture } = object.kind {
            let mut block = new_block(&one.name, is_texture);
            (block.count, block.is_template) = (count, true);
            return self.declare_constants(one, block, &object.element, !sizes.is_empty());
        }
        let resource = Resource {
            name: one.name.clone(),
            object,
            count,
            sizes,
            asked: one.register,
            register: 0,
            space: one.register.map_or(0, |one| one.space),
            id: 0,
            used: 0,
            is_coherent: one.qualifiers.is_coherent,
            has_counter: false,
            sampler: None,
        };
        let number = self.program.resources.len() as u32;
        self.program.resources.push(resource);
        let local = Local {
            ty: one.ty.clone(),
            storage: Storage::Resource(number),
            guard: None,
            is_const: true,
        };
        self.globals.insert(one.name.clone(), local);
        Ok(())
    }

    /// `ConstantBuffer<T>` and `TextureBuffer<T>`: a block with a single member, which has its name.
    fn declare_constants(
        &mut self,
        one: &Variable,
        mut block: Block,
        element: &Type,
        is_array: bool,
    ) -> Result {
        let number = self.program.blocks.len() as u32;
        let element = element.clone();
        ask(&mut block, one.register);
        self.program.blocks.push(block);
        let member = Variable {
            ty: element.clone(),
            register: None,
            value: None,
            ..one.clone()
        };
        self.add_member(number, &member)?;
        if is_array {
            let mut ty = &one.ty;
            let mut sizes = Vec::new();
            while let Type::Array(inner, size) = ty {
                sizes.push(*size);
                ty = inner;
            }
            let wrap = |ty, size| Type::Array(Rc::new(ty), size);
            let local = Local {
                ty: sizes.into_iter().rev().fold(element, wrap),
                storage: Storage::Blocks(number),
                guard: None,
                is_const: true,
            };
            self.globals.insert(one.name.clone(), local);
        }
        Ok(())
    }

    /// The names a function writes to.
    fn writes(&mut self, function: &Rc<Function>) -> Rc<BTreeSet<String>> {
        let key = Rc::as_ptr(function);
        if let Some(found) = self.written.get(&key) {
            return found.clone();
        }
        let mut names = BTreeSet::new();
        let unit = self.unit;
        visit(&function.body, &mut |item| {
            let Item::Expr(value) = item else {
                return;
            };
            let mut add = |value| names.extend(root(value).map(str::to_string));
            match &value.kind {
                Node::Assign(_, target, _) | Node::Step { target, .. } => add(target),
                Node::Method(_, _, all) => all.iter().for_each(add),
                Node::Call(name, all) => {
                    let mut is_known = false;
                    for one in unit.functions.iter().filter(|one| one.name == *name) {
                        is_known = true;
                        for (value, parameter) in all.iter().zip(&one.parameters) {
                            if parameter.qualifiers.is_out {
                                add(value);
                            }
                        }
                    }
                    if !is_known && super::intrinsics::writes_arguments(name) {
                        all.iter().for_each(add);
                    }
                }
                _ => {}
            }
        });
        let names = Rc::new(names);
        self.written.insert(key, names.clone());
        names
    }

    // The function that is asked for.

    fn entry(&mut self, function: &Rc<Function>) -> Result {
        for attribute in &function.attributes {
            let known = |index: usize| match attribute.values.get(index).map(|one| &one.kind) {
                Some(Node::Int(value) | Node::Uint(value)) => Some(*value),
                _ => None,
            };
            match &attribute.name.to_ascii_lowercase()[..] {
                "numthreads" => {
                    for index in 0..3 {
                        let value = attribute.values.get(index);
                        let value = value.and_then(|one| self.scopes_free_number(one));
                        self.program.threads[index] = value.unwrap_or(1);
                    }
                }
                "maxvertexcount" => self.geometry().most = known(0).unwrap_or(1),
                "instance" => self.geometry().instances = known(0).unwrap_or(1),
                "earlydepthstencil" => self.program.is_early = true,
                "rootsignature" => {
                    // What is not a text is only a warning for Microsoft's.
                    let Some((at, text)) = &attribute.text else {
                        continue;
                    };
                    self.at = *at;
                    if self.program.target.major < 5 {
                        let message = "RootSignature is allowed only for 5.0+ targets";
                        return self.error("X4615", message);
                    }
                    self.program.root = Some(RootSignature::parse(text, *at, false)?);
                }
                _ => {}
            }
        }
        if self.program.target.stage == Stage::Compute
            && !function
                .attributes
                .iter()
                .any(|one| one.name.eq_ignore_ascii_case("numthreads"))
        {
            return self.error("X3519", "compute shader must have a numthreads attribute");
        }
        self.scopes.push(BTreeMap::new());
        let written = self.writes(function);
        self.signature(function, &written)?;
        let returned = self.new_flag();
        let result = match function.result {
            Type::Void => None,
            _ => Some(self.new_local(&function.result)),
        };
        self.frames.push(Frame {
            function: function.clone(),
            is_entry: true,
            result,
            direct: None,
            returned,
            guard: None,
            nesting: 0,
            around: Vec::new(),
            written,
        });
        let flow = self.block(&function.body)?;
        if self.is_legacy() || !flow.stops {
            self.leave_entry()?;
        }
        self.frames.clear();
        Ok(())
    }

    pub fn geometry(&mut self) -> &mut Geometry {
        self.program.geometry.get_or_insert(Geometry {
            input: Primitive::Triangle,
            output: Topology::Triangle,
            most: 1,
            instances: 1,
        })
    }

    fn scopes_free_number(&mut self, value: &Expr) -> Option<u32> {
        match value.kind {
            Node::Int(value) | Node::Uint(value) => Some(value),
            _ => self.known_value(value).and_then(|value| value.number()),
        }
    }

    /// Leaves everything in the outputs.
    fn leave_entry(&mut self) -> Result {
        let guard = self.guard.take();
        let exits = core::mem::take(&mut self.exits);
        let result = match self.frames.last_mut() {
            Some(frame) => match frame.direct.take() {
                Some(value) => Some(value),
                None => {
                    let local = frame.result.clone();
                    match local {
                        Some(local) => {
                            let place = self.place_of(&local);
                            Some(self.load(&place)?)
                        }
                        None => None,
                    }
                }
            },
            None => None,
        };
        let result = result.map(|value| self.straight(value));
        for exit in &exits {
            let value = match &exit.local {
                Some(local) => {
                    let place = self.place_of(local);
                    let value = self.load(&place)?;
                    Some(self.straight(value))
                }
                None => result.clone(),
            };
            let Some(value) = value.filter(|value| !value.rows.is_empty()) else {
                continue;
            };
            let row = self.part(&value, exit.part);
            let to = Vec::from([exit.slot]);
            self.push(Instruction::new(
                Op::Mov,
                to,
                Vec::from([row.place(exit.slot.mask)]),
            ));
        }
        self.exits = exits;
        if !self.is_legacy() {
            self.jump(Op::Ret);
        }
        self.guard = guard;
        Ok(())
    }

    // Statements.

    fn frame(&mut self) -> &mut Frame {
        let last = self.frames.len() - 1;
        &mut self.frames[last]
    }

    fn scoped(&mut self, list: &[Statement]) -> Result<Flow> {
        self.scopes.push(BTreeMap::new());
        let flow = self.block(list);
        self.scopes.pop();
        flow
    }

    fn block(&mut self, list: &[Statement]) -> Result<Flow> {
        let mut total = Flow::default();
        for (index, one) in list.iter().enumerate() {
            if self.program.code.len() > MOST_INSTRUCTIONS {
                return self.error("X3511", "the program is too long");
            }
            self.at = one.at;
            let rest = &list[index + 1..];
            let (flow, is_all) = self.statement(one, rest)?;
            let may_skip = !flow.flags.is_empty();
            total.join(flow.flags);
            if flow.stops || is_all {
                total.stops = flow.stops;
                return Ok(total);
            }
            if may_skip
                && !rest.is_empty()
                && let Some(any) = self.any_flag(&total.flags)
            {
                let flow = self.unless(any, |this| this.block(rest))?;
                total.join(flow.flags);
                return Ok(total);
            }
        }
        Ok(total)
    }

    /// Does something only if a condition is false.
    fn unless(
        &mut self,
        condition: Operand,
        run: impl FnOnce(&mut Self) -> Result<Flow>,
    ) -> Result<Flow> {
        self.frame().nesting += 1;
        let flow = if self.is_legacy() {
            let opposite = self.opposite(condition, 1);
            self.guarded(opposite, run)?
        } else {
            self.jump_if(Op::If, condition, false);
            let flow = run(self)?;
            self.jump(Op::EndIf);
            flow
        };
        self.frame().nesting -= 1;
        Ok(flow)
    }

    /// Does something whose assignments only count if the condition is true.
    fn guarded<T>(
        &mut self,
        condition: Operand,
        run: impl FnOnce(&mut Self) -> Result<T>,
    ) -> Result<T> {
        let before = self.guard;
        self.guard = Some(match before {
            Some(guard) => self.both(guard, condition, 1),
            None => condition,
        });
        let result = run(self);
        self.guard = before;
        result
    }

    /// Writes a statement. The second result says whether what came next has also been written.
    fn statement(&mut self, one: &Statement, rest: &[Statement]) -> Result<(Flow, bool)> {
        let flow = match &one.kind {
            Action::Declare(all) => {
                for one in all {
                    self.at = one.at;
                    self.declare_local(one)?;
                }
                Flow::default()
            }
            Action::Do(value) => {
                self.value(value)?;
                Flow::default()
            }
            Action::Block(list) => self.scoped(list)?,
            Action::If {
                condition,
                then,
                otherwise,
                hint,
            } => return self.condition(condition, then, otherwise, *hint, rest),
            Action::Loop { .. } => self.repeat(one)?,
            Action::Switch { value, cases } => self.switch(value, cases)?,
            Action::Return(value) => self.leave(value.as_ref())?,
            Action::Discard => {
                let truth = self.truth(true);
                self.discard(truth);
                Flow::default()
            }
            Action::Break => self.leave_loop()?,
            Action::Continue => self.next_turn()?,
        };
        Ok((flow, false))
    }

    /// Stops painting this point if the condition is true.
    pub fn discard(&mut self, condition: Operand) {
        let condition = match self.guard {
            Some(guard) => self.both(guard, condition, 1),
            None => condition,
        };
        self.jump_if(Op::Discard, condition, true);
    }

    fn declare_local(&mut self, one: &Variable) -> Result {
        if one.ty.has_object() {
            let Some(value) = &one.value else {
                return self.error("X3000", "local objects need a value");
            };
            let value = self.value(value)?;
            let local = Local {
                ty: one.ty.clone(),
                storage: Storage::Value(value),
                guard: self.guard,
                is_const: true,
            };
            self.declare(&one.name, local);
            return Ok(());
        }
        let value = match &one.value {
            Some(value) => Some(self.initial(value, &one.ty)?),
            None => None,
        };
        if one.qualifiers.is_static && !one.qualifiers.is_const {
            return self.error("X3000", "static local variables are not supported");
        }
        let is_written = self.frame().written.contains(&one.name);
        if let Some(value) = &value
            && (!is_written || one.qualifiers.is_const)
        {
            let storage = Storage::Value(self.snapshot(value.clone()));
            let local = Local {
                ty: one.ty.clone(),
                storage,
                guard: self.guard,
                is_const: true,
            };
            self.declare(&one.name, local);
            return Ok(());
        }
        let local = self.new_local(&one.ty);
        // Without a value they are zero, instead of whatever the previous turn left.
        let value = match value {
            Some(value) => value,
            None if self.is_legacy() || self.frame().nesting > 0 => self.zero(&one.ty),
            None => {
                self.declare(&one.name, local);
                return Ok(());
            }
        };
        let place = self.place_of(&local);
        self.store(&place, value)?;
        self.declare(&one.name, local);
        Ok(())
    }

    fn condition(
        &mut self,
        condition: &Expr,
        then: &[Statement],
        otherwise: &[Statement],
        hint: Hint,
        rest: &[Statement],
    ) -> Result<(Flow, bool)> {
        let value = self.value(condition)?;
        let value = self.cast(value, &Type::BOOL)?;
        let condition = self.snapshot(value).row();
        if let Some(known) = condition.known() {
            let taken = if known[0] != 0 { then } else { otherwise };
            return Ok((self.scoped(taken)?, false));
        }
        let is_flat = self.is_legacy() || self.should_flatten(then, otherwise, hint);
        // When one side always leaves, what follows belongs to the other one.
        let (then_leaves, else_leaves) = (leaves(then), leaves(otherwise));
        let is_inside = self.frame().around.iter().any(|one| one.is_native);
        let needs_flags = self.is_legacy() || !self.frame().is_entry && !is_inside;
        let joins = needs_flags && !rest.is_empty() && then_leaves != else_leaves;
        self.frame().nesting += 1;
        let run = |this: &mut Self, list: &[Statement], is_joined: bool| {
            this.scopes.push(BTreeMap::new());
            let flow = this.block(list);
            this.scopes.pop();
            let mut flow = flow?;
            if is_joined && !flow.stops {
                let more = match this.any_flag(&flow.flags) {
                    None => this.block(rest)?,
                    Some(any) => this.unless(any, |this| this.block(rest))?,
                };
                flow.join(more.flags);
                flow.stops |= more.stops;
            }
            Ok(flow)
        };
        let (first, second);
        if is_flat {
            first = self.guarded(condition, |this| run(this, then, joins && else_leaves))?;
            let opposite = self.opposite(condition, 1);
            second = self.guarded(opposite, |this| run(this, otherwise, joins && then_leaves))?;
        } else {
            self.jump_if(Op::If, condition, true);
            first = run(self, then, joins && else_leaves)?;
            if !otherwise.is_empty() || joins && then_leaves {
                self.jump(Op::Else);
                second = run(self, otherwise, joins && then_leaves)?;
            } else {
                second = Flow::default();
            }
            self.jump(Op::EndIf);
        }
        self.frame().nesting -= 1;
        let mut flow = first;
        flow.stops &= second.stops;
        flow.join(second.flags);
        Ok((flow, joins))
    }

    /// Is it better to do both sides? Textures choose their level by comparing with the neighboring
    /// points, which might have gone the other way.
    fn should_flatten(&self, then: &[Statement], otherwise: &[Statement], hint: Hint) -> bool {
        if self.program.target.stage != Stage::Pixel || hint == Hint::Jump {
            return false;
        }
        let mut has_slope = hint == Hint::Flatten;
        let is_simple = [then, otherwise]
            .into_iter()
            .all(|list| !has_exit(list) && self.is_simple(list, &mut has_slope, 0));
        is_simple && has_slope
    }

    /// Does it only do things that can be undone by not assigning them?
    fn is_simple(&self, list: &[Statement], has_slope: &mut bool, depth: usize) -> bool {
        let mut is_simple = depth < 16;
        visit(list, &mut |item| match item {
            Item::Statement(one) => {
                is_simple &= !matches!(
                    one.kind,
                    Action::Loop { .. } | Action::Switch { .. } | Action::Discard
                );
            }
            Item::Expr(value) => match &value.kind {
                Node::Method(_, name, _) => {
                    const SLOPES: [&str; 5] = [
                        "Sample",
                        "SampleBias",
                        "SampleCmp",
                        "CalculateLevelOfDetail",
                        "CalculateLevelOfDetailUnclamped",
                    ];
                    const READS: [&str; 5] = ["Load", "Gather", "SampleL", "SampleG", "GetD"];
                    *has_slope |= SLOPES.contains(&&name[..]);
                    is_simple &= SLOPES.contains(&&name[..])
                        || name == "SampleCmpLevelZero"
                        || READS.iter().any(|start| name.starts_with(start));
                }
                Node::Assign(_, target, _) | Node::Step { target, .. } => {
                    let found = root(target).and_then(|name| self.find(name));
                    is_simple &= !matches!(
                        found,
                        Some(Local {
                            storage: Storage::Shared(_),
                            ..
                        })
                    ) && !matches!(found, Some(local) if local.ty.has_object());
                }
                Node::Call(name, _) => {
                    let mut is_known = false;
                    for one in self.unit.functions.iter().filter(|one| one.name == *name) {
                        is_known = true;
                        let last = one.body.len().saturating_sub(1);
                        is_simple &= !has_exit(&one.body[..last]);
                        is_simple &= self.is_simple(&one.body, has_slope, depth + 1);
                    }
                    if !is_known {
                        *has_slope |= super::intrinsics::has_slope(name);
                        is_simple &= !super::intrinsics::has_effect(name);
                    }
                }
                _ => {}
            },
        });
        is_simple
    }

    fn leave(&mut self, value: Option<&Expr>) -> Result<Flow> {
        let ty = self.frame().function.result.clone();
        let value = match (value, &ty) {
            (None, Type::Void) => None,
            (Some(value), Type::Void) => {
                self.value(value)?;
                None
            }
            (None, _) => return self.error("X3080", "function must return a value"),
            (Some(value), _) => {
                let value = self.value(value)?;
                let value = self.cast(value, &ty)?;
                Some(self.snapshot(value))
            }
        };
        let guard = self.guard;
        let is_legacy = self.is_legacy();
        let frame = self.frame();
        let is_native = frame.is_entry && !is_legacy;
        let is_last = frame.nesting == 0 && frame.guard == guard;
        let flow = Flow {
            stops: true,
            flags: Vec::new(),
        };
        if is_native || is_last {
            frame.direct = value;
            if is_native {
                self.leave_entry()?;
            }
            return Ok(flow);
        }
        if let (Some(value), Some(local)) = (value, frame.result.clone()) {
            let place = self.place_of(&local);
            self.store(&place, value)?;
        }
        let flag = self.frame().returned;
        self.raise(flag);
        // With real loops, leaving the closest one is the first step.
        let around = &mut self.frame().around;
        if around.iter().any(|one| one.is_native) {
            for one in around.iter_mut() {
                one.has_return = true;
            }
            self.jump(Op::Break);
            return Ok(flow);
        }
        Ok(Flow {
            stops: true,
            flags: Vec::from([flag]),
        })
    }

    fn leave_loop(&mut self) -> Result<Flow> {
        let Some(around) = self.frame().around.last() else {
            return self.error("X3000", "break must be inside a loop or a switch");
        };
        let (is_native, flag) = (around.is_native, around.broken);
        if is_native {
            self.jump(Op::Break);
            return Ok(Flow {
                stops: true,
                flags: Vec::new(),
            });
        }
        self.raise(flag);
        Ok(Flow {
            stops: true,
            flags: Vec::from([flag]),
        })
    }

    fn next_turn(&mut self) -> Result<Flow> {
        let around = self.frame().around.iter().rev().find(|one| !one.is_switch);
        let Some(around) = around else {
            return self.error("X3000", "continue must be inside a loop");
        };
        let (is_native, flag) = (around.is_native, around.continued);
        let (step, check) = (around.step.clone(), around.check.clone());
        if is_native {
            self.end_turn(step.as_ref(), check.as_ref())?;
            self.jump(Op::Continue);
            return Ok(Flow {
                stops: true,
                flags: Vec::new(),
            });
        }
        self.raise(flag);
        Ok(Flow {
            stops: true,
            flags: Vec::from([flag]),
        })
    }

    /// What a loop does between one turn and the next.
    fn end_turn(&mut self, step: Option<&Expr>, check: Option<&Expr>) -> Result {
        if let Some(step) = step {
            self.value(step)?;
        }
        if let Some(check) = check {
            let value = self.value(check)?;
            let condition = self.cast(value, &Type::BOOL)?.row();
            self.jump_if(Op::BreakIf, condition, false);
        }
        Ok(())
    }

    fn repeat(&mut self, one: &Statement) -> Result<Flow> {
        self.scopes.push(BTreeMap::new());
        let flow = match self.turns(one)? {
            Some((name, turns)) => self.unrolled(one, &name, &turns),
            None if self.program.target.major == 3 => self.legacy_loop(one),
            None if self.is_legacy() => self.error(
                "X3511",
                "unable to unroll loop: its number of turns must be known when compiling",
            ),
            None => self.native_loop(one),
        };
        self.scopes.pop();
        flow
    }

    /// If the turns are known and it suits to write them one after another, the variable of the loop
    /// and its value in each one.
    fn turns(&mut self, one: &Statement) -> Result<Option<(String, Vec<Value>)>> {
        let Action::Loop {
            start,
            condition: Some(condition),
            step: Some(step),
            body,
            is_checked_after: false,
            hint,
        } = &one.kind
        else {
            return Ok(None);
        };
        let (name, first) = match &start[..] {
            [
                Statement {
                    kind: Action::Declare(all),
                    ..
                },
            ] => match &all[..] {
                [
                    Variable {
                        name,
                        ty,
                        value: Some(value),
                        ..
                    },
                ] => (name.clone(), (ty.clone(), value)),
                _ => return Ok(None),
            },
            [
                Statement {
                    kind:
                        Action::Do(Expr {
                            kind: Node::Assign(None, target, value),
                            ..
                        }),
                    ..
                },
            ] => {
                let Node::Name(name) = &target.kind else {
                    return Ok(None);
                };
                match self.find(name) {
                    Some(local) => (name.clone(), (local.ty.clone(), &**value)),
                    None => return Ok(None),
                }
            }
            _ => return Ok(None),
        };
        // The body cannot change it.
        let mut is_changed = false;
        visit(body, &mut |item| {
            if let Item::Expr(value) = item {
                is_changed |= match &value.kind {
                    Node::Assign(_, target, _) | Node::Step { target, .. } => {
                        root(target) == Some(&name)
                    }
                    Node::Call(called, all) => {
                        let gives = |index: usize| {
                            let mut same = self.unit.functions.iter();
                            same.any(|one| {
                                one.name == *called
                                    && one
                                        .parameters
                                        .get(index)
                                        .is_some_and(|parameter| parameter.qualifiers.is_out)
                            }) || super::intrinsics::writes_arguments(called)
                        };
                        let mut all = all.iter().enumerate();
                        all.any(|(index, value)| root(value) == Some(&name) && gives(index))
                    }
                    _ => false,
                };
            }
        });
        let is_legacy = self.is_legacy();
        let is_asked = matches!(hint, Hint::Unroll(_));
        if is_changed || !is_legacy && (*hint == Hint::Jump || has_own_exit(body)) {
            return Ok(None);
        }
        let (ty, value) = first;
        let Some(mut value) = self.known_value(value) else {
            return Ok(None);
        };
        value = self.cast(value, &ty)?;
        let most = match hint {
            Hint::Unroll(Some(most)) => *most as usize,
            _ => MOST_TURNS,
        };
        let mut turns = Vec::new();
        self.scopes.push(BTreeMap::new());
        let result = loop {
            let local = Local {
                ty: ty.clone(),
                storage: Storage::Value(value.clone()),
                guard: None,
                is_const: false,
            };
            self.declare(&name, local);
            let Some(goes_on) = self.known_value(condition).and_then(|value| value.number()) else {
                break None;
            };
            if goes_on == 0 || turns.len() == most && matches!(hint, Hint::Unroll(Some(_))) {
                break Some(());
            }
            if turns.len() >= most {
                break None;
            }
            turns.push(value.clone());
            let Some(next) = self.stepped(&name, step, &ty)? else {
                break None;
            };
            value = next;
        };
        self.scopes.pop();
        if result.is_none() {
            return Ok(None);
        }
        // The last value also counts, if someone looks at it afterwards.
        let is_small = turns.len() <= SMALL_LOOP && self.weight(body) * turns.len() <= 256;
        let suits = is_legacy || is_asked || is_small || self.chooses_objects(body, &name);
        turns.push(value);
        Ok(suits.then_some((name, turns)))
    }

    /// The value of the variable of a loop after its step.
    fn stepped(&mut self, name: &str, step: &Expr, ty: &Type) -> Result<Option<Value>> {
        let is_it = |target: &Expr| matches!(&target.kind, Node::Name(found) if found == name);
        let value = match &step.kind {
            Node::Step { target, is_up, .. } if is_it(target) => {
                let kind = Node::Binary(
                    if *is_up {
                        Binary::Add
                    } else {
                        Binary::Subtract
                    },
                    target.clone(),
                    alloc::boxed::Box::new(Expr {
                        at: step.at,
                        kind: Node::Int(1),
                    }),
                );
                self.known_value(&Expr { at: step.at, kind })
            }
            Node::Assign(None, target, value) if is_it(target) => self.known_value(value),
            Node::Assign(Some(sign), target, value) if is_it(target) => {
                let kind = Node::Binary(*sign, target.clone(), value.clone());
                self.known_value(&Expr { at: step.at, kind })
            }
            _ => None,
        };
        value.map(|value| self.cast(value, ty)).transpose()
    }

    /// Roughly how much a piece of code does.
    fn weight(&self, list: &[Statement]) -> usize {
        let mut weight = 0;
        visit(list, &mut |item| {
            weight += match item {
                Item::Expr(value) => match &value.kind {
                    Node::Call(name, _)
                        if self.unit.functions.iter().any(|one| one.name == *name) =>
                    {
                        20
                    }
                    Node::Binary(..) | Node::Call(..) | Node::Method(..) | Node::Select(..) => 1,
                    _ => 0,
                },
                Item::Statement(one) => match &one.kind {
                    Action::Loop { .. } => 40,
                    _ => 0,
                },
            };
        });
        weight
    }

    /// Does the variable choose a texture? The bytecode needs to know which one.
    fn chooses_objects(&self, body: &[Statement], name: &str) -> bool {
        if self.program.target.has_ranges() {
            return false;
        }
        let mut found = false;
        visit(body, &mut |item| {
            if let Item::Expr(Expr {
                kind: Node::Index(one, index),
                ..
            }) = item
            {
                let ty = root(one)
                    .and_then(|name| self.find(name))
                    .map(|local| &local.ty);
                let is_objects = matches!(ty, Some(ty @ Type::Array(..)) if ty.has_object());
                let mut uses = false;
                visit_value(index, &mut |item| {
                    uses |= matches!(item, Item::Expr(one)
                        if matches!(&one.kind, Node::Name(found) if found == name));
                });
                found |= is_objects && uses;
            }
        });
        found
    }

    /// The value of something if it can be known without running.
    pub fn known_value(&mut self, value: &Expr) -> Option<Value> {
        // Functions are not tried: they would have to be undone halfway.
        let mut has_call = false;
        visit_value(value, &mut |item| {
            has_call |= matches!(item, Item::Expr(Expr { kind: Node::Call(name, _), .. })
                if self.unit.functions.iter().any(|one| one.name == *name));
        });
        if has_call {
            return None;
        }
        let (length, at) = (self.program.code.len(), self.at);
        let found = self.value(value);
        let is_known =
            self.program.code.len() == length && found.as_ref().is_ok_and(|value| value.is_known());
        self.program.code.truncate(length);
        self.at = at;
        found.ok().filter(|_| is_known)
    }

    fn unrolled(&mut self, one: &Statement, name: &str, turns: &[Value]) -> Result<Flow> {
        let Action::Loop { start, body, .. } = &one.kind else {
            return Ok(Flow::default());
        };
        // If the variable is from outside, it has to follow the turns.
        let outer = match &start[..] {
            [
                Statement {
                    kind: Action::Do(_),
                    ..
                },
            ] => self.find(name).cloned(),
            _ => None,
        };
        let outer = outer.filter(|one| !matches!(one.storage, Storage::Value(_)));
        let outer = outer.map(|local| self.place_of(&local));
        let (broken, before) = (self.new_flag(), self.guard);
        let mut total = Flow::default();
        self.frame().nesting += 1;
        let count = turns.len().saturating_sub(1);
        for (turn, value) in turns.iter().enumerate() {
            if let Some(place) = &outer {
                self.store(place, value.clone())?;
            }
            if turn == count {
                break;
            }
            let continued = self.new_flag();
            self.frame().around.push(Around {
                is_switch: false,
                is_native: false,
                step: None,
                check: None,
                broken,
                continued,
                has_return: false,
            });
            let local = Local {
                ty: value.ty.clone(),
                storage: Storage::Value(value.clone()),
                guard: self.guard,
                is_const: true,
            };
            self.declare(name, local);
            let flow = self.scoped(body)?;
            self.frame().around.pop();
            let mut flags = flow.flags;
            flags.retain(|one| *one != continued);
            if let Some(any) = self.any_flag(&flags) {
                let opposite = self.opposite(any, 1);
                self.guard = Some(match self.guard {
                    Some(guard) => self.both(guard, opposite, 1),
                    None => opposite,
                });
            }
            total.join(flags);
        }
        self.guard = before;
        self.frame().nesting -= 1;
        total.flags.retain(|one| *one != broken);
        Ok(total)
    }

    fn any_flag(&mut self, flags: &[Operand]) -> Option<Operand> {
        let (first, rest) = flags.split_first()?;
        Some(
            rest.iter()
                .fold(*first, |any, flag| self.either(any, *flag, 1)),
        )
    }

    fn native_loop(&mut self, one: &Statement) -> Result<Flow> {
        let Action::Loop {
            start,
            condition,
            step,
            body,
            is_checked_after,
            ..
        } = &one.kind
        else {
            return Ok(Flow::default());
        };
        self.block(start)?;
        let check = condition.as_ref().filter(|_| *is_checked_after);
        self.jump(Op::Loop);
        self.frame().nesting += 1;
        let none = Operand::bits(0);
        self.frame().around.push(Around {
            is_switch: false,
            is_native: true,
            step: step.clone(),
            check: check.cloned(),
            broken: none,
            continued: none,
            has_return: false,
        });
        if let Some(condition) = condition.as_ref().filter(|_| !*is_checked_after) {
            self.end_turn(None, Some(condition))?;
        }
        let flow = self.scoped(body)?;
        if !flow.stops {
            self.end_turn(step.as_ref(), check)?;
        }
        self.jump(Op::EndLoop);
        Ok(self.after_native())
    }

    /// In shader model 3 loops do exist, but what is inside them is still without jumps, as in the
    /// turns written one after another.
    fn legacy_loop(&mut self, one: &Statement) -> Result<Flow> {
        let Action::Loop {
            start,
            condition,
            step,
            body,
            is_checked_after,
            ..
        } = &one.kind
        else {
            return Ok(Flow::default());
        };
        self.block(start)?;
        let (broken, before) = (self.new_flag(), self.guard);
        self.jump(Op::Loop);
        if let Some(guard) = before {
            self.jump_if(Op::BreakIf, guard, false);
        }
        // Inside, what surrounds the loop is already true.
        self.guard = None;
        self.frame().nesting += 1;
        if !is_checked_after {
            self.end_turn(None, condition.as_ref())?;
        }
        let continued = self.new_flag();
        self.frame().around.push(Around {
            is_switch: false,
            is_native: false,
            step: None,
            check: None,
            broken,
            continued,
            has_return: false,
        });
        let mut flags = self.scoped(body)?.flags;
        self.frame().around.pop();
        flags.retain(|one| *one != continued);
        self.guard = None;
        for flag in &flags {
            self.jump_if(Op::BreakIf, *flag, true);
        }
        let check = condition.as_ref().filter(|_| *is_checked_after);
        self.end_turn(step.as_ref(), check)?;
        self.jump(Op::EndLoop);
        self.guard = before;
        self.frame().nesting -= 1;
        flags.retain(|one| *one != broken);
        Ok(Flow {
            stops: false,
            flags,
        })
    }

    /// After a loop or a `switch` from inside which it may have been returned.
    fn after_native(&mut self) -> Flow {
        let frame = self.frame();
        frame.nesting -= 1;
        let has_return = frame.around.pop().is_some_and(|one| one.has_return);
        let flag = frame.returned;
        if !has_return || frame.is_entry {
            return Flow::default();
        }
        if frame.around.iter().any(|one| one.is_native) {
            self.jump_if(Op::BreakIf, flag, true);
            return Flow::default();
        }
        Flow {
            stops: false,
            flags: Vec::from([flag]),
        }
    }

    fn switch(
        &mut self,
        value: &Expr,
        cases: &[(Vec<Option<Expr>>, Vec<Statement>)],
    ) -> Result<Flow> {
        let value = self.value(value)?;
        let value = self.cast(value, &Type::INT)?;
        let value = self.snapshot(value).row();
        let mut labels = Vec::new();
        for (list, _) in cases {
            let mut known = Vec::new();
            for label in list.iter().flatten() {
                self.at = label.at;
                let Some(value) = self.known_value(label) else {
                    return self.error("X3524", "case expressions must be literal numbers");
                };
                known.push(self.cast(value, &Type::INT)?.row());
            }
            labels.push(known);
        }
        let is_native = !self.is_legacy();
        let broken = match is_native {
            true => Operand::bits(0),
            false => self.new_flag(),
        };
        let around = Around {
            is_switch: true,
            is_native,
            step: None,
            check: None,
            broken,
            continued: Operand::bits(0),
            has_return: false,
        };
        self.frame().nesting += 1;
        self.frame().around.push(around);
        if is_native {
            self.push(Instruction::new(
                Op::Switch,
                Vec::new(),
                Vec::from([value.lane(0)]),
            ));
            for ((list, body), known) in cases.iter().zip(labels) {
                for label in known {
                    self.push(Instruction::new(
                        Op::Case,
                        Vec::new(),
                        Vec::from([label.lane(0)]),
                    ));
                }
                if list.iter().any(Option::is_none) {
                    self.jump(Op::Default);
                }
                if !self.scoped(body)?.stops {
                    self.jump(Op::Break);
                }
            }
            self.jump(Op::EndSwitch);
            return Ok(self.after_native());
        }
        let mut chosen = Vec::new();
        let mut any = self.truth(false);
        for known in labels {
            let mut is_it = self.truth(false);
            for label in known {
                let same = self.compare(Binary::Equal, Scalar::Int, value, label, 1);
                is_it = self.either(is_it, same, 1);
            }
            any = self.either(any, is_it, 1);
            chosen.push(is_it);
        }
        let mut total = Flow::default();
        for ((list, body), mut is_it) in cases.iter().zip(chosen) {
            if list.iter().any(Option::is_none) {
                let none = self.opposite(any, 1);
                is_it = self.either(is_it, none, 1);
            }
            let flow = self.guarded(is_it, |this| this.scoped(body))?;
            total.join(flow.flags);
        }
        total.flags.retain(|one| *one != broken);
        let frame = self.frame();
        frame.nesting -= 1;
        frame.around.pop();
        Ok(total)
    }

    // Calls.

    /// The function that best fits the arguments.
    fn choose(&mut self, name: &str, all: &[Value]) -> Result<Option<Rc<Function>>> {
        let mut best: Option<(u32, Rc<Function>)> = None;
        let mut is_known = false;
        for one in self
            .unit
            .functions
            .iter()
            .rev()
            .filter(|one| one.name == name)
        {
            is_known = true;
            let fits = one.parameters.len() >= all.len()
                && one.parameters[all.len()..]
                    .iter()
                    .all(|one| one.value.is_some());
            if !fits {
                continue;
            }
            let costs = one
                .parameters
                .iter()
                .zip(all)
                .map(|(to, from)| cost(&from.ty, &to.ty));
            let Some(cost) = costs.sum::<Option<u32>>() else {
                continue;
            };
            if best.as_ref().is_none_or(|(least, _)| cost < *least) {
                best = Some((cost, one.clone()));
            }
        }
        match best {
            Some((_, function)) => Ok(Some(function)),
            None if is_known => self.error(
                "X3013",
                format!("'{name}': no matching function for those parameters"),
            ),
            None => Ok(None),
        }
    }

    /// Calls a function of the text, if there is one with that name.
    pub fn call(&mut self, name: &str, all: &[Expr]) -> Result<Option<Value>> {
        if !self.unit.functions.iter().any(|one| one.name == name) {
            return Ok(None);
        }
        let at = self.at;
        let mut places = Vec::new();
        let mut values = Vec::new();
        for (index, one) in all.iter().enumerate() {
            let mut same = self.unit.functions.iter().filter(|one| one.name == name);
            let is_out = same.any(|one| {
                one.parameters
                    .get(index)
                    .is_some_and(|one| one.qualifiers.is_out)
            });
            let place = match is_out {
                true => Some(self.place(one)?),
                false => None,
            };
            let value = match &place {
                Some(place) => self.load(place)?,
                None => self.value(one)?,
            };
            places.push(place);
            // A later argument could change it.
            values.push(self.snapshot(value));
        }
        self.at = at;
        let Some(function) = self.choose(name, &values)? else {
            return Ok(None);
        };
        if self
            .frames
            .iter()
            .any(|one| Rc::ptr_eq(&one.function, &function))
        {
            return self.error(
                "X3500",
                format!("'{name}': recursive functions not allowed"),
            );
        }
        let written = self.writes(&function);
        let mut scope = BTreeMap::new();
        let mut given = Vec::new();
        let mut values = values.into_iter();
        let mut places = places.into_iter();
        for parameter in &function.parameters {
            let value = match (values.next(), &parameter.value) {
                (Some(value), _) => value,
                (None, Some(value)) => self.initial(value, &parameter.ty)?,
                (None, None) => break,
            };
            let place = places.next().flatten();
            let is_out = parameter.qualifiers.is_out;
            let local =
                if parameter.ty.has_object() || !is_out && !written.contains(&parameter.name) {
                    let value = match parameter.ty.has_object() {
                        true => value,
                        false => self.cast(value, &parameter.ty)?,
                    };
                    Local {
                        ty: value.ty.clone(),
                        storage: Storage::Value(value),
                        guard: self.guard,
                        is_const: true,
                    }
                } else {
                    let local = self.new_local(&parameter.ty);
                    let inner = self.place_of(&local);
                    let value = match parameter.qualifiers.is_in {
                        true => self.cast(value, &parameter.ty)?,
                        false => self.zero(&parameter.ty),
                    };
                    self.store(&inner, value)?;
                    if let Some(place) = place.filter(|_| is_out) {
                        given.push((local.clone(), place));
                    }
                    local
                };
            scope.insert(parameter.name.clone(), local);
        }
        let returned = self.new_flag();
        let result = match function.result {
            Type::Void => None,
            _ => Some(self.new_local(&function.result)),
        };
        let outer = core::mem::replace(&mut self.scopes, Vec::from([scope]));
        self.frames.push(Frame {
            function: function.clone(),
            is_entry: false,
            result,
            direct: None,
            returned,
            guard: self.guard,
            nesting: 0,
            around: Vec::new(),
            written,
        });
        self.block(&function.body)?;
        self.scopes = outer;
        self.at = at;
        let Some(frame) = self.frames.pop() else {
            return Ok(None);
        };
        let value = match (frame.direct, frame.result) {
            (Some(value), _) => value,
            (None, Some(local)) => {
                let place = self.place_of(&local);
                let value = self.load(&place)?;
                self.snapshot(value)
            }
            (None, None) => Value::void(),
        };
        for (local, place) in given {
            let inner = self.place_of(&local);
            let value = self.load(&inner)?;
            let value = self.cast(value, &place.ty)?;
            self.store(&place, value)?;
        }
        Ok(Some(value))
    }
}

/// Marks what is used and gives it its registers.
pub fn finish(program: &mut Program) -> Result {
    let packing = match program.target.is_legacy() {
        true => Packing::Rows,
        false => Packing::Registers,
    };
    for instruction in &program.code {
        let to = instruction
            .to
            .iter()
            .map(|slot| (slot.file, slot.row, slot.dynamic.is_some(), 0));
        let from = instruction.from.iter().map(|one| {
            (
                one.file,
                one.row,
                one.indices().next().is_some(),
                super::clean::lanes_read(instruction, one),
            )
        });
        for (file, row, is_dynamic, lanes) in to.chain(from) {
            match file {
                File::Block(number) => {
                    let block = &mut program.blocks[number as usize];
                    block.is_used = true;
                    block.is_dynamic |= is_dynamic;
                    for member in &mut block.members {
                        let end = member.offset + layout::size(&member.ty, packing);
                        let mut read = (0..4).filter(|lane| lanes & 1 << lane != 0);
                        member.is_used |= read.any(|lane| {
                            let at = row * 16 + lane * 4;
                            member.offset <= at && at < end
                        });
                    }
                }
                File::Resource(number) => {
                    program.resources[number as usize].used |= 1 << row.min(127);
                }
                _ => {}
            }
        }
    }
    let first = match program.target.stage {
        Stage::Pixel => {
            let targets = program.outputs.iter().filter_map(|one| one.register);
            targets.max().map_or(0, |last| last + 1)
        }
        _ => 0,
    };
    layout::assign(
        &mut program.blocks,
        &mut program.resources,
        first,
        program.target,
    )?;
    let ordered = program.resources.iter();
    let mut ordered = ordered.filter(|one| one.is_used() && one.object.is_ordered);
    if (program.target.stage, program.target.major) != (Stage::Pixel, 5) && ordered.next().is_some()
    {
        let message = "RasterizerOrdered objects are only allowed in 5.0+ pixel shaders";
        return Err(Problem::new(Default::default(), "X4611", message));
    }
    match &program.root {
        Some(root) => root.verify(program),
        None => Ok(()),
    }
}

/// The place a block asks for.
fn ask(block: &mut Block, register: Option<Register>) {
    if let Some(one) = register.filter(|one| one.class != 'c') {
        (block.asked, block.space) = (Some(one.index), one.space);
    }
}

const ZERO: Expr = Expr {
    at: At {
        file: 0,
        line: 0,
        column: 0,
    },
    kind: Node::Int(0),
};

pub fn new_block(name: &str, is_texture: bool) -> Block {
    Block {
        name: name.to_string(),
        is_texture,
        members: Vec::new(),
        asked: None,
        register: 0,
        space: 0,
        count: 1,
        is_template: false,
        id: 0,
        is_used: false,
        is_dynamic: false,
    }
}

/// Does it leave the loop it belongs to, or its function?
fn has_own_exit(list: &[Statement]) -> bool {
    has_return(list)
        || list.iter().any(|one| match &one.kind {
            Action::Break | Action::Continue => true,
            Action::If {
                then, otherwise, ..
            } => has_own_exit(then) || has_own_exit(otherwise),
            Action::Block(list) => has_own_exit(list),
            // `continue` crosses a `switch`; `break` does not.
            Action::Switch { cases, .. } => cases.iter().any(|(_, body)| {
                let mut found = false;
                visit(body, &mut |item| {
                    found |= matches!(item, Item::Statement(one)
                        if matches!(one.kind, Action::Continue));
                });
                found
            }),
            _ => false,
        })
}

/// How much is lost by passing one type as another one; `None` if it cannot be.
fn cost(from: &Type, to: &Type) -> Option<u32> {
    let (Type::Numeric(one), Type::Numeric(other)) = (from, to) else {
        return match (from, to) {
            (Type::Object(one), Type::Object(other)) => {
                (one.kind == other.kind || matches!(one.kind, Kind::Sampler(_))).then_some(0)
            }
            (Type::Array(one, count), Type::Array(other, size)) => {
                if count == size {
                    cost(one, other)
                } else {
                    None
                }
            }
            _ => (from == to || from.count() == to.count() && from.count() > 0).then_some(1),
        };
    };
    let scalar = match (one.scalar, other.scalar) {
        (one, other) if one == other => 0,
        (Scalar::Int, Scalar::Uint) | (Scalar::Uint, Scalar::Int) => 1,
        (_, Scalar::Float) => 2,
        (Scalar::Bool, _) => 2,
        _ => 3,
    };
    let shape = if one.rows == other.rows && one.columns == other.columns {
        0
    } else if one.count() == 1 {
        8
    } else if one.count() == other.count() {
        16
    } else if one.rows >= other.rows && one.columns >= other.columns {
        32
    } else {
        return None;
    };
    Some(scalar + shape)
}
