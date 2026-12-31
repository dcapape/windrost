//! Runs the program.

use std::cell::RefCell;
use std::cmp::Ordering;
use std::collections::HashMap;
use std::rc::Rc;

use super::array::Array;
use super::files::{Ending, Files, Reader, Record};
use super::parse::{
    Compare, Expr, Kind, Op, Output, Pattern as When, Place, Program, Source, Stmt, Var,
};
use super::value::{self, Value};
use super::{assignment, format, lex};
use crate::pattern::Pattern;

/// The variables with a meaning, in the order of the following constants.
pub const SPECIAL: &[&str] = &[
    "NF",
    "NR",
    "FNR",
    "FS",
    "OFS",
    "ORS",
    "RS",
    "SUBSEP",
    "CONVFMT",
    "OFMT",
    "RSTART",
    "RLENGTH",
    "FILENAME",
    "ENVIRON",
    "ARGC",
    "ARGV",
    "IGNORECASE",
    "RT",
    "PROCINFO",
    "FPAT",
    "FIELDWIDTHS",
    "ERRNO",
];
const NF: usize = 0;
const NR: usize = 1;
const FNR: usize = 2;
const FS: usize = 3;
const OFS: usize = 4;
const ORS: usize = 5;
const RS: usize = 6;
const SUBSEP: usize = 7;
const CONVFMT: usize = 8;
const OFMT: usize = 9;
pub const RSTART: usize = 10;
pub const RLENGTH: usize = 11;
const FILENAME: usize = 12;
const ENVIRON: usize = 13;
const ARGC: usize = 14;
const ARGV: usize = 15;
const IGNORECASE: usize = 16;
const RT: usize = 17;
const PROCINFO: usize = 18;
pub const FPAT: usize = 19;
const FIELDWIDTHS: usize = 20;
const ERRNO: usize = 21;

pub type Shared = Rc<RefCell<Array>>;

/// What a variable holds. Until it is used, it is not known whether it is an array.
#[derive(Clone, Debug)]
enum Cell {
    Value(Value),
    Array(Shared),
}

/// What takes out of where it is, even from inside an expression.
pub enum Stop {
    Error(String),
    Exit,
    Next,
    NextFile,
}

impl From<String> for Stop {
    fn from(error: String) -> Self {
        Self::Error(error)
    }
}

impl From<&str> for Stop {
    fn from(error: &str) -> Self {
        Self::Error(error.into())
    }
}

pub type Result<T = Value> = std::result::Result<T, Stop>;

enum Flow {
    Normal,
    Break,
    Continue,
    Return(Value),
}

/// How the records are separated into fields.
enum Separator {
    Blanks,
    Char(char),
    Every,
    Pattern(Rc<Pattern>),
    /// The fields are what matches, and not what is between.
    Fields(Rc<Pattern>),
    /// What is skipped before each one, and what it takes.
    Widths(Vec<(usize, usize)>),
}

pub struct State<'a> {
    program: &'a Program,
    globals: Vec<Cell>,
    locals: Vec<Cell>,
    /// Where those of the current function start.
    frame: usize,
    depth: usize,
    record: Rc<str>,
    /// The program has given it text, which is not a number even if it looks like one.
    is_text: bool,
    /// The fields, from `$1`. They are not separated until someone asks for one.
    fields: Vec<Value>,
    is_split: bool,
    /// A field has changed, and the record has to be joined again.
    is_stale: bool,
    separator: Separator,
    ending: Ending,
    ranges: Vec<bool>,
    pub files: Files,
    main: Option<Reader>,
    next_arg: usize,
    has_file: bool,
    is_over: bool,
    exit: i32,
    patterns: HashMap<Rc<str>, Rc<Pattern>>,
    ignore_case: bool,
    pub random: u64,
    pub seed: f64,
}

const MOST_CALLS: usize = 50_000;

impl<'a> State<'a> {
    pub fn new(program: &'a Program, operands: &[String]) -> Self {
        let mut state = Self {
            program,
            globals: vec![Cell::Value(Value::Nothing); program.globals.len()],
            locals: vec![],
            frame: 0,
            depth: 0,
            record: "".into(),
            is_text: false,
            fields: vec![],
            is_split: true,
            is_stale: false,
            separator: Separator::Blanks,
            ending: Ending::Char(b'\n'),
            ranges: vec![false; program.ranges],
            files: Files::new(),
            main: None,
            next_arg: 1,
            has_file: false,
            is_over: false,
            exit: 0,
            patterns: HashMap::new(),
            ignore_case: false,
            random: 0x2545_F491_4F6C_DD1D,
            seed: 0.0,
        };
        for (index, text) in [
            (FS, " "),
            (OFS, " "),
            (ORS, "\n"),
            (RS, "\n"),
            (SUBSEP, "\x1C"),
            (CONVFMT, "%.6g"),
            (OFMT, "%.6g"),
            (FPAT, r"[^[:space:]]+"),
        ] {
            state.globals[index] = Cell::Value(Value::text(text));
        }
        for index in [NF, NR, FNR, RSTART, IGNORECASE] {
            state.globals[index] = Cell::Value(Value::Number(0.0));
        }
        state.globals[RLENGTH] = Cell::Value(Value::Number(-1.0));
        state.globals[ARGC] = Cell::Value(Value::Number(operands.len() as f64 + 1.0));
        let mut arguments = Array::default();
        arguments.set("0", Value::text("awk"));
        for (index, operand) in operands.iter().enumerate() {
            arguments.set(&(index + 1).to_string(), Value::read(operand));
        }
        let mut environment = Array::default();
        for (name, value) in std::env::vars_os() {
            let value = Value::read(&value.to_string_lossy());
            environment.set(&name.to_string_lossy(), value);
        }
        let mut process = Array::default();
        process.set("pid", Value::Number(std::process::id().into()));
        process.set("version", Value::text(env!("CARGO_PKG_VERSION")));
        process.set(
            "platform",
            Value::text(if cfg!(windows) { "mingw" } else { "posix" }),
        );
        for (index, array) in [
            (ARGV, arguments),
            (ENVIRON, environment),
            (PROCINFO, process),
        ] {
            state.globals[index] = Cell::Array(Rc::new(RefCell::new(array)));
        }
        state
    }

    /// Those of `-v` and the ones that are among the files.
    pub fn assign(&mut self, name: &str, value: Value) {
        // One that the program does not use does not matter.
        if let Some(index) = self
            .program
            .globals
            .iter()
            .position(|global| global == name)
            && let Err(Stop::Error(error)) = self.set_var(Var::Global(index), value)
        {
            eprintln!("awk: {error}");
        }
    }

    pub fn run(&mut self) -> i32 {
        let program = self.program;
        let mut result = self.blocks(&program.begin);
        if result.is_ok() && !(program.rules.is_empty() && program.end.is_empty()) {
            result = self.records();
        }
        if let Err(Stop::Error(error)) = result {
            return self.fail(&error);
        }
        // `exit` still goes through `END`, unless it is already there.
        if let Err(Stop::Error(error)) = self.blocks(&program.end) {
            return self.fail(&error);
        }
        self.files.close_all();
        self.exit
    }

    fn fail(&mut self, error: &str) -> i32 {
        self.files.close_all();
        let file = self.text(FILENAME);
        let records = self.number(NR);
        let place = match records > 0.0 {
            true => format!("(FILENAME={file} FNR={}) ", self.number(FNR)),
            false => String::new(),
        };
        eprintln!("awk: {place}fatal: {error}");
        2
    }

    fn blocks(&mut self, blocks: &'a [Vec<Stmt>]) -> Result<()> {
        for block in blocks {
            self.block(block)?;
        }
        Ok(())
    }

    fn records(&mut self) -> Result<()> {
        while let Some(record) = self.main_record()? {
            self.set_record(&record);
            match self.rules() {
                Ok(()) | Err(Stop::Next) => {}
                Err(Stop::NextFile) => self.main = None,
                Err(stop) => return Err(stop),
            }
        }
        Ok(())
    }

    fn rules(&mut self) -> Result<()> {
        for (pattern, body) in &self.program.rules {
            let matches = match pattern {
                When::Always => true,
                When::When(condition) => self.is_true(condition)?,
                When::Range(first, last, index) => {
                    let is_inside = self.ranges[*index] || self.is_true(first)?;
                    self.ranges[*index] = is_inside && !self.is_true(last)?;
                    is_inside
                }
            };
            if !matches {
                continue;
            }
            match body {
                Some(body) => {
                    self.block(body)?;
                }
                None => {
                    let mut line = value::encode(&self.record()).into_owned();
                    line.extend_from_slice(&value::encode(&self.text(ORS)));
                    self.files.print(&line)?;
                }
            }
        }
        Ok(())
    }

    /// The next one of the files of the command line, or of the input if there are none.
    fn main_record(&mut self) -> Result<Option<Record>> {
        loop {
            if let Some(reader) = &mut self.main {
                let ending = self.ending.clone();
                match reader.record(&ending) {
                    Err(error) => {
                        let name = self.text(FILENAME);
                        return Err(
                            format!("cannot read '{name}': {}", crate::reason(&error)).into()
                        );
                    }
                    Ok(Some(record)) => {
                        self.count(NR);
                        self.count(FNR);
                        return Ok(Some(record));
                    }
                    Ok(None) => self.main = None,
                }
            }
            if self.is_over {
                return Ok(None);
            }
            let Some(name) = self.next_file()? else {
                self.is_over = true;
                if self.has_file {
                    return Ok(None);
                }
                self.main = Some(Reader::open("-").map_err(|error| error.to_string())?);
                continue;
            };
            self.has_file = true;
            self.globals[FNR] = Cell::Value(Value::Number(0.0));
            self.globals[FILENAME] = Cell::Value(Value::text(&name));
            match Reader::open(&name) {
                Ok(reader) => self.main = Some(reader),
                Err(error) => {
                    eprintln!(
                        "awk: warning: cannot open file '{name}' for reading: {}",
                        crate::reason(&error)
                    );
                    self.exit = 2;
                }
            }
        }
    }

    fn next_file(&mut self) -> Result<Option<String>> {
        while (self.next_arg as f64) < self.number(ARGC) {
            let key = self.next_arg.to_string();
            self.next_arg += 1;
            let value = self.array(Var::Global(ARGV))?.borrow().peek(&key).cloned();
            let Some(value) = value else {
                continue;
            };
            let text = self.string(&value);
            match assignment(&text) {
                Some((name, value)) => self.assign(name, Value::read(&lex::unescape(value))),
                None if text.is_empty() => {}
                None => return Ok(Some(text.as_ref().into())),
            }
        }
        Ok(None)
    }

    fn count(&mut self, index: usize) {
        self.globals[index] = Cell::Value(Value::Number(self.number(index) + 1.0));
    }

    fn global(&self, index: usize) -> &Value {
        match &self.globals[index] {
            Cell::Value(value) => value,
            Cell::Array(_) => &Value::Nothing,
        }
    }

    fn number(&self, index: usize) -> f64 {
        self.global(index).number()
    }

    pub fn text(&self, index: usize) -> Rc<str> {
        match self.global(index) {
            Value::Text(text) => text.clone(),
            value => value.string("%.6g"),
        }
    }

    pub fn string(&self, value: &Value) -> Rc<str> {
        match value {
            Value::Number(number) if number.fract() != 0.0 => value.string(&self.text(CONVFMT)),
            _ => value.string("%.6g"),
        }
    }

    fn set_record(&mut self, (record, end): &Record) {
        self.set_text(&value::decode(record));
        self.globals[RT] = Cell::Value(Value::text(&value::decode(end)));
    }

    pub fn set_text(&mut self, text: &str) {
        self.record = text.into();
        self.is_text = false;
        self.is_split = false;
        self.is_stale = false;
    }

    /// `$0`.
    pub fn record(&mut self) -> Rc<str> {
        if self.is_stale {
            let separator = self.text(OFS);
            let fields: Vec<_> = self.fields.iter().map(|field| self.string(field)).collect();
            self.record = fields.join(separator.as_ref()).into();
            self.is_stale = false;
            self.is_text = false;
        }
        self.record.clone()
    }

    fn split_record(&mut self) {
        if self.is_split {
            return;
        }
        self.is_split = true;
        let record = self.record.clone();
        let mut fields = std::mem::take(&mut self.fields);
        fields.clear();
        let is_paragraph = matches!(self.ending, Ending::Paragraph);
        split(&record, &self.separator, is_paragraph, |field, _| {
            fields.push(Value::read(field))
        });
        self.fields = fields;
        self.globals[NF] = Cell::Value(Value::Number(self.fields.len() as f64));
    }

    fn field(&mut self, index: f64) -> Result {
        if index < 0.0 {
            return Err(format!("attempt to access field {index}").into());
        }
        let index = index as usize;
        if index == 0 {
            let record = self.record();
            return Ok(if self.is_text {
                Value::Text(record)
            } else {
                Value::read(&record)
            });
        }
        self.split_record();
        Ok(self
            .fields
            .get(index - 1)
            .cloned()
            .unwrap_or_else(|| Value::text("")))
    }

    fn set_field(&mut self, index: f64, value: Value) -> Result<()> {
        if !(0.0..1e7).contains(&index) {
            return Err(format!("attempt to access field {index}").into());
        }
        let index = index as usize;
        if index == 0 {
            let text = self.string(&value);
            self.set_text(&text);
            self.is_text = value.is_text();
            return Ok(());
        }
        self.split_record();
        if index > self.fields.len() {
            self.fields.resize(index, Value::text(""));
            self.globals[NF] = Cell::Value(Value::Number(index as f64));
        }
        // It keeps being compared as what it was, but is written as text.
        self.fields[index - 1] = match value {
            Value::Number(number) => Value::Both(self.string(&value), number),
            value => value,
        };
        self.is_stale = true;
        Ok(())
    }

    fn get_var(&mut self, var: Var) -> Result {
        if var == Var::Global(NF) {
            self.split_record();
        }
        match self.cell(var) {
            Cell::Value(value) => Ok(value.clone()),
            Cell::Array(_) => Err(format!(
                "attempt to use array '{}' in a scalar context",
                self.name(var)
            )
            .into()),
        }
    }

    fn cell(&mut self, var: Var) -> &mut Cell {
        match var {
            Var::Global(index) => &mut self.globals[index],
            Var::Local(index) => &mut self.locals[self.frame + index],
        }
    }

    fn name(&self, var: Var) -> &str {
        match var {
            Var::Global(index) => &self.program.globals[index],
            Var::Local(_) => "parameter",
        }
    }

    /// It becomes one if it has not been used yet.
    pub fn array(&mut self, var: Var) -> Result<Shared> {
        let cell = self.cell(var);
        match cell {
            Cell::Array(array) => return Ok(array.clone()),
            Cell::Value(Value::Nothing) => {
                let array = Shared::default();
                *cell = Cell::Array(array.clone());
                return Ok(array);
            }
            Cell::Value(_) => {}
        }
        Err(format!("attempt to use scalar '{}' as an array", self.name(var)).into())
    }

    /// Whether nothing has been put in it yet.
    pub fn is_new(&mut self, var: Var) -> bool {
        matches!(self.cell(var), Cell::Value(Value::Nothing))
    }

    pub fn is_array(&mut self, var: Var) -> bool {
        matches!(self.cell(var), Cell::Array(_))
    }

    pub fn set_var(&mut self, var: Var, value: Value) -> Result<()> {
        if self.is_array(var) {
            let error = format!(
                "attempt to use array '{}' in a scalar context",
                self.name(var)
            );
            return Err(error.into());
        }
        if var == Var::Global(NF) {
            self.split_record();
            let count = value.number().clamp(0.0, 1e7);
            self.fields.resize(count as usize, Value::text(""));
            self.is_stale = true;
        }
        // What had to be joined is joined as it was said until now.
        if var == Var::Global(OFS) {
            self.record();
        }
        *self.cell(var) = Cell::Value(value);
        if let Var::Global(index) = var {
            self.changed(index)?;
        }
        Ok(())
    }

    /// What some variables change as soon as they have another value. The current record is
    /// separated as when it was read.
    fn changed(&mut self, index: usize) -> Result<()> {
        match index {
            FS => {
                self.split_record();
                let text = self.text(FS);
                self.separator = self.separate_by(&text)?;
            }
            FPAT => {
                self.split_record();
                self.separator = Separator::Fields(self.dynamic(&self.text(FPAT))?);
            }
            FIELDWIDTHS => {
                self.split_record();
                let text = self.text(FIELDWIDTHS);
                let width = |text: &str| {
                    let (skip, width) = text.split_once(':').unwrap_or(("0", text));
                    let width = if width == "*" {
                        usize::MAX
                    } else {
                        width.parse().ok()?
                    };
                    Some((skip.parse().ok()?, width))
                };
                let widths = text.split_whitespace().map(width);
                let widths = widths.collect::<Option<Vec<_>>>();
                let widths = widths.ok_or("invalid FIELDWIDTHS value")?;
                self.separator = Separator::Widths(widths);
            }
            RS => {
                let text = self.text(RS);
                self.ending = match text.as_bytes() {
                    [] => Ending::Paragraph,
                    [one] if !self.ignore_case => Ending::Char(*one),
                    _ => Ending::Pattern(self.dynamic(&text)?),
                };
            }
            IGNORECASE => {
                self.ignore_case = self.global(IGNORECASE).is_true();
                self.patterns.clear();
                self.changed(FS)?;
                self.changed(RS)?;
            }
            _ => {}
        }
        Ok(())
    }

    fn separate_by(&mut self, text: &str) -> Result<Separator> {
        let mut chars = text.chars();
        Ok(match (chars.next(), chars.next()) {
            (None, _) => Separator::Every,
            (Some(' '), None) => Separator::Blanks,
            (Some(c), None) => Separator::Char(c),
            _ => Separator::Pattern(self.dynamic(text)?),
        })
    }

    pub fn dynamic(&mut self, text: &str) -> Result<Rc<Pattern>> {
        if let Some(pattern) = self.patterns.get(text) {
            return Ok(pattern.clone());
        }
        let pattern = Rc::new(Pattern::extended(text, self.ignore_case)?);
        if self.patterns.len() > 500 {
            self.patterns.clear();
        }
        self.patterns.insert(text.into(), pattern.clone());
        Ok(pattern)
    }

    /// The expression that an argument is, which can also be text.
    pub fn pattern(&mut self, expr: &'a Expr) -> Result<Rc<Pattern>> {
        match expr {
            Expr::Regex(text) => self.dynamic(text),
            _ => {
                let value = self.eval(expr)?;
                let text = self.string(&value);
                self.dynamic(&text)
            }
        }
    }

    /// `split`, with the separator that it is given. Says whether it is the blanks.
    pub fn split_text(
        &mut self,
        text: &str,
        by: Option<&'a Expr>,
        each: impl FnMut(&str, &str),
    ) -> Result<bool> {
        let separator = match by {
            None => {
                let text = self.text(FS);
                self.separate_by(&text)?
            }
            Some(Expr::Regex(regex)) => Separator::Pattern(self.dynamic(regex)?),
            Some(by) => {
                let value = self.eval(by)?;
                let by = self.string(&value);
                self.separate_by(&by)?
            }
        };
        split(text, &separator, false, each);
        Ok(matches!(separator, Separator::Blanks))
    }

    /// The key of an element: with several, all of them joined.
    fn key(&mut self, index: &'a [Expr]) -> Result<Rc<str>> {
        if let [one] = index {
            let value = self.eval(one)?;
            return Ok(self.string(&value));
        }
        let mut key = String::new();
        for (at, part) in index.iter().enumerate() {
            if at > 0 {
                key.push_str(&self.text(SUBSEP));
            }
            let value = self.eval(part)?;
            key.push_str(&self.string(&value));
        }
        Ok(key.into())
    }

    pub fn get(&mut self, place: &'a Place) -> Result {
        match place {
            Place::Var(var) => self.get_var(*var),
            Place::Field(index) => {
                let index = self.eval(index)?.number();
                self.field(index)
            }
            Place::Item(array, index) => {
                let key = self.key(index)?;
                let array = self.array(*array)?;
                let value = array.borrow_mut().item(&key).clone();
                Ok(value)
            }
        }
    }

    pub fn set(&mut self, place: &'a Place, value: Value) -> Result<()> {
        match place {
            Place::Var(var) => self.set_var(*var, value),
            Place::Field(index) => {
                let index = self.eval(index)?.number();
                self.set_field(index, value)
            }
            Place::Item(array, index) => {
                let key = self.key(index)?;
                let array = self.array(*array)?;
                *array.borrow_mut().item(&key) = value;
                Ok(())
            }
        }
    }

    /// Changes it from what it was. The index is only calculated once.
    fn change(
        &mut self,
        place: &'a Place,
        new: impl FnOnce(f64) -> Result<f64>,
    ) -> Result<(f64, f64)> {
        match place {
            Place::Var(var) => {
                let old = self.get_var(*var)?.number();
                let new = new(old)?;
                self.set_var(*var, Value::Number(new))?;
                Ok((old, new))
            }
            Place::Field(index) => {
                let index = self.eval(index)?.number();
                let old = self.field(index)?.number();
                let new = new(old)?;
                self.set_field(index, Value::Number(new))?;
                Ok((old, new))
            }
            Place::Item(array, index) => {
                let key = self.key(index)?;
                let array = self.array(*array)?;
                let mut array = array.borrow_mut();
                let item = array.item(&key);
                let old = item.number();
                let new = new(old)?;
                *item = Value::Number(new);
                Ok((old, new))
            }
        }
    }

    pub fn is_true(&mut self, expr: &'a Expr) -> Result<bool> {
        Ok(self.eval(expr)?.is_true())
    }

    pub fn eval(&mut self, expr: &'a Expr) -> Result {
        Ok(match expr {
            Expr::Constant(value) => value.clone(),
            Expr::Regex(text) => {
                let pattern = self.dynamic(text)?;
                pattern.is_match(&self.record()).into()
            }
            Expr::Get(place) => self.get(place)?,
            Expr::Assign(place, value) => {
                let value = self.eval(value)?;
                self.set(place, value.clone())?;
                value
            }
            Expr::Update(place, op, value) => {
                let value = self.eval(value)?.number();
                self.change(place, |old| arithmetic(*op, old, value))?
                    .1
                    .into()
            }
            Expr::Step(place, step, is_after) => {
                let (old, new) = self.change(place, |old| Ok(old + step))?;
                if *is_after { old } else { new }.into()
            }
            Expr::Arithmetic(op, left, right) => {
                let left = self.eval(left)?.number();
                let right = self.eval(right)?.number();
                arithmetic(*op, left, right)?.into()
            }
            Expr::Compare(compare, left, right) => {
                let left = self.eval(left)?;
                let right = self.eval(right)?;
                self.compare(*compare, &left, &right).into()
            }
            Expr::Join(left, right) => {
                let left = self.eval(left)?;
                let right = self.eval(right)?;
                let (left, right) = (self.string(&left), self.string(&right));
                let mut text = String::with_capacity(left.len() + right.len());
                text.push_str(&left);
                text.push_str(&right);
                Value::Text(text.into())
            }
            Expr::And(left, right) => (self.is_true(left)? && self.is_true(right)?).into(),
            Expr::Or(left, right) => (self.is_true(left)? || self.is_true(right)?).into(),
            Expr::Not(value) => (!self.is_true(value)?).into(),
            Expr::Negative(value) => (-self.eval(value)?.number()).into(),
            Expr::Positive(value) => self.eval(value)?.number().into(),
            Expr::Choose(condition, yes, no) => {
                let chosen = if self.is_true(condition)? { yes } else { no };
                self.eval(chosen)?
            }
            Expr::Match(expected, text, pattern) => {
                let text = self.eval(text)?;
                let text = self.string(&text);
                let pattern = self.pattern(pattern)?;
                (pattern.is_match(&text) == *expected).into()
            }
            Expr::In(index, array) => {
                let key = self.key(index)?;
                let array = self.array(*array)?;
                let found = array.borrow().has(&key);
                found.into()
            }
            Expr::Call(function, args) => self.call(*function, args)?,
            Expr::Builtin(builtin, args) => self.builtin(*builtin, args)?,
            Expr::Getline(place, source) => self.getline(place.as_ref(), source)?.into(),
        })
    }

    pub fn order(&self, left: &Value, right: &Value) -> Option<Ordering> {
        if !left.is_text() && !right.is_text() {
            return left.number().partial_cmp(&right.number());
        }
        let (left, right) = (self.string(left), self.string(right));
        if self.ignore_case {
            return Some(left.to_lowercase().cmp(&right.to_lowercase()));
        }
        Some(left.cmp(&right))
    }

    fn compare(&self, compare: Compare, left: &Value, right: &Value) -> bool {
        let order = self.order(left, right);
        match compare {
            Compare::Less => order == Some(Ordering::Less),
            Compare::LessEqual => matches!(order, Some(Ordering::Less | Ordering::Equal)),
            Compare::Equal => order == Some(Ordering::Equal),
            Compare::Different => order != Some(Ordering::Equal),
            Compare::Greater => order == Some(Ordering::Greater),
            Compare::GreaterEqual => matches!(order, Some(Ordering::Greater | Ordering::Equal)),
        }
    }

    fn call(&mut self, index: usize, args: &'a [Expr]) -> Result {
        let function = &self.program.functions[index];
        if args.len() > function.params {
            let error = format!(
                "function '{}' called with more arguments than declared",
                function.name
            );
            return Err(error.into());
        }
        let mut cells = Vec::with_capacity(function.params);
        // Those that the function may turn into arrays, which have to be one here too.
        let mut unknown = vec![];
        for (at, arg) in args.iter().enumerate() {
            cells.push(match arg {
                Expr::Get(Place::Var(var)) => {
                    if *var == Var::Global(NF) {
                        self.split_record();
                    }
                    let cell = self.cell(*var).clone();
                    if matches!(cell, Cell::Value(Value::Nothing)) {
                        unknown.push((at, *var));
                    }
                    cell
                }
                _ => Cell::Value(self.eval(arg)?),
            });
        }
        let (result, frame) = self.enter(index, cells);
        for (at, var) in unknown {
            if let Cell::Array(array) = &self.locals[frame + at] {
                let array = Cell::Array(array.clone());
                if self.is_new(var) {
                    *self.cell(var) = array;
                }
            }
        }
        self.locals.truncate(frame);
        result
    }

    /// Calls it with values, and not with expressions.
    pub fn call_with(&mut self, index: usize, values: &[Value]) -> Result {
        let mut cells: Vec<_> = values.iter().cloned().map(Cell::Value).collect();
        cells.truncate(self.program.functions[index].params);
        let (result, frame) = self.enter(index, cells);
        self.locals.truncate(frame);
        result
    }

    pub fn function(&self, name: &str) -> Option<usize> {
        self.program
            .functions
            .iter()
            .position(|function| function.name == name)
    }

    /// Its result and where what it had in its variables starts, which has not been thrown yet.
    fn enter(&mut self, index: usize, mut cells: Vec<Cell>) -> (Result, usize) {
        let function = &self.program.functions[index];
        if self.depth >= MOST_CALLS {
            let error = format!("function '{}' calls itself too many times", function.name);
            return (Err(error.into()), self.locals.len());
        }
        cells.resize(function.params, Cell::Value(Value::Nothing));
        let before = std::mem::replace(&mut self.frame, self.locals.len());
        self.locals.append(&mut cells);
        self.depth += 1;
        let result = self.block(&function.body);
        self.depth -= 1;
        let frame = std::mem::replace(&mut self.frame, before);
        let result = result.map(|flow| match flow {
            Flow::Return(value) => value,
            _ => Value::Nothing,
        });
        (result, frame)
    }

    /// 1 if there was a record, 0 if there are no more and -1 if it could not be read.
    fn getline(&mut self, place: Option<&'a Place>, source: &'a Source) -> Result<f64> {
        let (expr, is_command) = match source {
            Source::Main => {
                let Some(record) = self.main_record()? else {
                    self.touch(place)?;
                    return Ok(0.0);
                };
                self.receive(place, &record)?;
                return Ok(1.0);
            }
            Source::File(name) => (name, false),
            Source::Command(command) => (command, true),
        };
        let name = self.eval(expr)?;
        let name = self.string(&name);
        let ending = self.ending.clone();
        let reader = self.files.reader(&name, is_command);
        let record = match reader.and_then(|reader| reader.record(&ending)) {
            Ok(Some(record)) => record,
            Ok(None) => {
                self.touch(place)?;
                return Ok(0.0);
            }
            Err(error) => {
                self.globals[ERRNO] = Cell::Value(Value::text(&crate::reason(&error)));
                self.touch(place)?;
                return Ok(-1.0);
            }
        };
        if is_command {
            self.count(NR);
            self.count(FNR);
        }
        self.receive(place, &record)?;
        Ok(1.0)
    }

    /// What the index changes, as in `getline a[++n]`, is done even if there is nothing.
    fn touch(&mut self, place: Option<&'a Place>) -> Result<()> {
        match place {
            Some(Place::Field(index)) => self.eval(index).map(drop),
            Some(Place::Item(_, index)) => self.key(index).map(drop),
            _ => Ok(()),
        }
    }

    fn receive(&mut self, place: Option<&'a Place>, record: &Record) -> Result<()> {
        let Some(place) = place else {
            self.set_record(record);
            return Ok(());
        };
        self.globals[RT] = Cell::Value(Value::text(&value::decode(&record.1)));
        self.set(place, Value::read(&value::decode(&record.0)))
    }

    fn block(&mut self, statements: &'a [Stmt]) -> Result<Flow> {
        for statement in statements {
            match self.statement(statement)? {
                Flow::Normal => {}
                flow => return Ok(flow),
            }
        }
        Ok(Flow::Normal)
    }

    fn statement(&mut self, statement: &'a Stmt) -> Result<Flow> {
        match statement {
            Stmt::Expr(expr) => {
                self.eval(expr)?;
            }
            Stmt::Print(args, output) => {
                let mut line = vec![];
                if args.is_empty() {
                    line.extend_from_slice(&value::encode(&self.record()));
                }
                for (at, arg) in args.iter().enumerate() {
                    if at > 0 {
                        line.extend_from_slice(&value::encode(&self.text(OFS)));
                    }
                    let value = self.eval(arg)?;
                    let text = format::print(&value, &self.text(OFMT));
                    line.extend_from_slice(&value::encode(&text));
                }
                line.extend_from_slice(&value::encode(&self.text(ORS)));
                self.write(output, &line)?;
            }
            Stmt::Printf(args, output) => {
                let text = self.formatted(args)?;
                self.write(output, &value::encode(&text))?;
            }
            Stmt::If(condition, then, other) => {
                if self.is_true(condition)? {
                    return self.statement(then);
                }
                if let Some(other) = other {
                    return self.statement(other);
                }
            }
            Stmt::While(condition, body) => {
                while self.is_true(condition)? {
                    match self.statement(body)? {
                        Flow::Break => break,
                        Flow::Return(value) => return Ok(Flow::Return(value)),
                        _ => {}
                    }
                }
            }
            Stmt::Do(body, condition) => loop {
                match self.statement(body)? {
                    Flow::Break => break,
                    Flow::Return(value) => return Ok(Flow::Return(value)),
                    _ => {}
                }
                if !self.is_true(condition)? {
                    break;
                }
            },
            Stmt::For(first, condition, step, body) => {
                if let Some(first) = first {
                    self.statement(first)?;
                }
                loop {
                    if let Some(condition) = condition
                        && !self.is_true(condition)?
                    {
                        break;
                    }
                    match self.statement(body)? {
                        Flow::Break => break,
                        Flow::Return(value) => return Ok(Flow::Return(value)),
                        _ => {}
                    }
                    if let Some(step) = step {
                        self.statement(step)?;
                    }
                }
            }
            Stmt::ForIn(var, array, body) => {
                let array = self.array(*array)?;
                let order = self
                    .array(Var::Global(PROCINFO))?
                    .borrow()
                    .peek("sorted_in")
                    .cloned();
                let order = order.map(|order| self.string(&order));
                let keys = self.sorted_keys(&array.borrow(), order.as_deref())?;
                for key in keys {
                    self.set_var(*var, Value::Text(key))?;
                    match self.statement(body)? {
                        Flow::Break => break,
                        Flow::Return(value) => return Ok(Flow::Return(value)),
                        _ => {}
                    }
                }
            }
            Stmt::Switch(value, cases, body) => return self.switch(value, cases, body),
            Stmt::Block(statements) => return self.block(statements),
            Stmt::Next => return Err(Stop::Next),
            Stmt::NextFile => return Err(Stop::NextFile),
            Stmt::Exit(code) => {
                if let Some(code) = code {
                    self.exit = self.eval(code)?.number() as i32;
                }
                return Err(Stop::Exit);
            }
            Stmt::Return(value) => {
                let value = match value {
                    Some(value) => self.eval(value)?,
                    None => Value::Nothing,
                };
                return Ok(Flow::Return(value));
            }
            Stmt::Break => return Ok(Flow::Break),
            Stmt::Continue => return Ok(Flow::Continue),
            Stmt::Delete(array, index) => {
                let array = self.array(*array)?;
                if index.is_empty() {
                    array.borrow_mut().clear();
                } else {
                    let key = self.key(index)?;
                    array.borrow_mut().remove(&key);
                }
            }
        }
        Ok(Flow::Normal)
    }

    fn switch(
        &mut self,
        value: &'a Expr,
        cases: &'a [(Option<Expr>, usize)],
        body: &'a [Stmt],
    ) -> Result<Flow> {
        let value = self.eval(value)?;
        let mut start = None;
        for (case, at) in cases {
            let is_this = match case {
                None => continue,
                Some(Expr::Regex(text)) => {
                    let pattern = self.dynamic(text)?;
                    pattern.is_match(&self.string(&value))
                }
                Some(case) => {
                    let case = self.eval(case)?;
                    self.compare(Compare::Equal, &value, &case)
                }
            };
            if is_this {
                start = Some(*at);
                break;
            }
        }
        let default = cases
            .iter()
            .find(|(case, _)| case.is_none())
            .map(|(_, at)| *at);
        let Some(start) = start.or(default) else {
            return Ok(Flow::Normal);
        };
        match self.block(&body[start..])? {
            Flow::Break => Ok(Flow::Normal),
            flow => Ok(flow),
        }
    }

    pub fn formatted(&mut self, args: &'a [Expr]) -> Result<String> {
        let mut values = Vec::with_capacity(args.len());
        for arg in args {
            values.push(self.eval(arg)?);
        }
        let Some((format, values)) = values.split_first() else {
            return Ok(String::new());
        };
        let format = self.string(format);
        Ok(format::format(&format, values, &self.text(CONVFMT))?)
    }

    fn write(&mut self, output: &'a Output, bytes: &[u8]) -> Result<()> {
        let Some((kind, name)) = output else {
            return Ok(self.files.print(bytes)?);
        };
        let name = self.eval(name)?;
        let name = self.string(&name);
        if name.is_empty() {
            let what = if *kind == Kind::Command {
                "command"
            } else {
                "file name"
            };
            return Err(format!("expression for redirection has null {what}").into());
        }
        Ok(self.files.write(*kind, &name, bytes)?)
    }
}

pub fn arithmetic(op: Op, left: f64, right: f64) -> Result<f64> {
    Ok(match op {
        Op::Add => left + right,
        Op::Subtract => left - right,
        Op::Multiply => left * right,
        Op::Divide if right == 0.0 => return Err("division by zero attempted".into()),
        Op::Divide => left / right,
        Op::Remainder if right == 0.0 => return Err("division by zero attempted in '%'".into()),
        Op::Remainder => left % right,
        Op::Power if right.fract() == 0.0 && right.abs() < 1024.0 => left.powi(right as i32),
        Op::Power => left.powf(right),
    })
}

/// Gives each part and what comes after it. In paragraphs, the newlines also separate.
fn split(text: &str, separator: &Separator, is_paragraph: bool, mut each: impl FnMut(&str, &str)) {
    if text.is_empty() {
        return;
    }
    let is_blank = |c: char| matches!(c, ' ' | '\t' | '\n');
    match separator {
        Separator::Blanks => {
            let mut rest = text.trim_start_matches(is_blank);
            while !rest.is_empty() {
                let end = rest.find(is_blank).unwrap_or(rest.len());
                let (field, after) = rest.split_at(end);
                rest = after.trim_start_matches(is_blank);
                each(field, &after[..after.len() - rest.len()]);
            }
        }
        Separator::Char(by) => {
            let mut rest = text;
            let is_end = |c: char| c == *by || is_paragraph && c == '\n';
            while let Some(at) = rest.find(is_end) {
                let next = at + rest[at..].chars().next().map_or(1, char::len_utf8);
                each(&rest[..at], &rest[at..next]);
                rest = &rest[next..];
            }
            each(rest, "");
        }
        Separator::Every => {
            for (at, c) in text.char_indices() {
                each(&text[at..at + c.len_utf8()], "");
            }
        }
        Separator::Pattern(pattern) => {
            let mut start = 0;
            for found in pattern
                .all(text)
                .into_iter()
                .filter(|found| !found.is_empty())
            {
                let field = &text[start..found.start];
                if is_paragraph && field.contains('\n') {
                    for line in field.split('\n') {
                        each(line, "\n");
                    }
                } else {
                    each(field, &text[found.clone()]);
                }
                start = found.end;
            }
            let last = &text[start..];
            if is_paragraph {
                last.split('\n').for_each(|line| each(line, ""));
            } else {
                each(last, "");
            }
        }
        Separator::Fields(pattern) => {
            let found = pattern.all(text);
            for (at, field) in found.iter().enumerate() {
                let next = found.get(at + 1).map_or(field.end, |next| next.start);
                each(&text[field.clone()], &text[field.end..next]);
            }
        }
        Separator::Widths(widths) => {
            let mut rest = text;
            for (skip, width) in widths {
                let place = |text: &str, count| {
                    text.char_indices()
                        .nth(count)
                        .map_or(text.len(), |(at, _)| at)
                };
                rest = &rest[place(rest, *skip)..];
                if rest.is_empty() {
                    break;
                }
                let end = place(rest, *width);
                each(&rest[..end], "");
                rest = &rest[end..];
            }
        }
    }
}
