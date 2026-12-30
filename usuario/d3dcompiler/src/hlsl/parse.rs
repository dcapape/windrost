//! From the words of the text to its tree.
//!
//! It comes from `d3dcompiler/parse.rs` of WIE, changed: it takes the whole of what is written for
//! shader models 2 to 5 (qualifiers, templates, `typedef`, `switch`, local arrays, initializer
//! lists…) and skips what only effects use.

use super::ast::*;
use super::lex::{Placed, Token};
use super::{At, Problem, Result, Stage, Target};
use alloc::boxed::Box;
use alloc::collections::{BTreeMap, BTreeSet};
use alloc::format;
use alloc::rc::Rc;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

/// How deep blocks and parentheses can go: the stack has an end.
const MAX_DEPTH: usize = 200;

pub fn parse(tokens: Vec<Placed>, is_row_major: bool, target: Target) -> Result<Unit> {
    let mut parser = Parser::new(tokens, is_row_major, target);
    let mut unit = Unit::default();
    parser.globals(&mut unit)?;
    Ok(unit)
}

/// That of the attribute the program ends with, whatever there is before it.
pub fn last_text(tokens: Vec<Placed>) -> Result<(At, String)> {
    let is_open = |one: &Placed| one.token == Token::Sign("[");
    let start = tokens.iter().rposition(is_open).unwrap_or(0);
    let target = Target {
        stage: Stage::Compute,
        major: 5,
        minor: 1,
    };
    let mut parser = Parser::new(tokens, false, target);
    // The bracket, the name of the attribute and the parenthesis.
    parser.at = start + 3;
    if let Some(found) = parser.text()? {
        return Ok(found);
    }
    let name = parser.word()?;
    Err(parser.error("X3004", format!("undeclared identifier '{name}'")))
}

struct Parser {
    tokens: Vec<Placed>,
    at: usize,
    /// Structures and `typedef`.
    types: BTreeMap<String, Type>,
    /// Integers known while reading, for the sizes of the arrays.
    constants: BTreeMap<String, u32>,
    /// Those of the variables: one may be called `Texture`.
    names: BTreeSet<String>,
    is_row_major: bool,
    target: Target,
    depth: usize,
}

impl Parser {
    fn new(tokens: Vec<Placed>, is_row_major: bool, target: Target) -> Self {
        Self {
            tokens,
            at: 0,
            types: BTreeMap::new(),
            constants: BTreeMap::new(),
            names: BTreeSet::new(),
            is_row_major,
            target,
            depth: 0,
        }
    }

    fn peek(&mut self) -> &Token {
        // The matrix order changes from here on.
        while let Some(Token::PackRows(is_rows)) = self.tokens.get(self.at).map(|one| &one.token) {
            self.is_row_major = *is_rows;
            self.at += 1;
        }
        self.ahead(0)
    }

    fn ahead(&self, count: usize) -> &Token {
        self.tokens
            .get(self.at + count)
            .map_or(&Token::End, |one| &one.token)
    }

    fn place(&mut self) -> At {
        self.peek();
        let last = self.tokens.len().saturating_sub(1);
        self.tokens
            .get(self.at.min(last))
            .map_or(At::default(), |one| one.at)
    }

    fn is(&mut self, sign: &str) -> bool {
        matches!(self.peek(), Token::Sign(found) if *found == sign)
    }

    fn is_word(&mut self, word: &str) -> bool {
        matches!(self.peek(), Token::Word(found) if found == word)
    }

    fn eat(&mut self, sign: &str) -> bool {
        let is_it = self.is(sign);
        self.at += is_it as usize;
        is_it
    }

    fn eat_word(&mut self, word: &str) -> bool {
        let is_it = self.is_word(word);
        self.at += is_it as usize;
        is_it
    }

    fn expect(&mut self, sign: &str) -> Result {
        match self.eat(sign) {
            true => Ok(()),
            false => Err(self.unexpected()),
        }
    }

    fn word(&mut self) -> Result<String> {
        let Token::Word(word) = self.peek().clone() else {
            return Err(self.unexpected());
        };
        self.at += 1;
        Ok(word)
    }

    fn unexpected(&mut self) -> Problem {
        let found = match self.peek().clone() {
            Token::Word(word) => format!("token '{word}'"),
            Token::Sign(sign) => format!("token '{sign}'"),
            Token::Integer(value, _) => format!("integer constant '{value}'"),
            Token::Real(value) => format!("floating point constant '{value}'"),
            Token::Text(_) => "string constant".to_string(),
            Token::End | Token::PackRows(_) => "end of file".to_string(),
        };
        self.error("X3000", format!("syntax error: unexpected {found}"))
    }

    fn error(&mut self, code: &'static str, message: impl Into<String>) -> Problem {
        Problem::new(self.place(), code, message)
    }

    /// Goes past a block, parenthesis included. `(`, `[`, `{` and `<` have their pair.
    fn skip(&mut self, open: &str, close: &str) -> Result {
        self.expect(open)?;
        let mut depth = 1;
        while depth > 0 {
            if *self.peek() == Token::End {
                return Err(self.unexpected());
            }
            depth += self.is(open) as usize;
            depth -= self.is(close) as usize;
            self.at += 1;
        }
        Ok(())
    }

    fn nested<T>(&mut self, read: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err(self.error("X3000", "the program is too nested"));
        }
        let result = read(self);
        self.depth -= 1;
        result
    }

    // Outside functions.

    fn globals(&mut self, unit: &mut Unit) -> Result {
        while *self.peek() != Token::End {
            if self.eat(";") {
                continue;
            }
            let attributes = self.attributes()?;
            if self.is_word("typedef") {
                self.typedef()?;
                continue;
            }
            let is_buffer = self.is_word("cbuffer");
            if is_buffer || self.is_word("tbuffer") {
                let buffer = self.buffer(!is_buffer)?;
                unit.globals.push(Global::Buffer(buffer));
                continue;
            }
            const GROUPS: [&str; 7] = [
                "technique",
                "Technique",
                "technique10",
                "technique11",
                "TECHNIQUE",
                "fxgroup",
                "Technique10",
            ];
            if GROUPS.into_iter().any(|word| self.is_word(word)) {
                while !self.is("{") {
                    if *self.peek() == Token::End {
                        return Err(self.unexpected());
                    }
                    self.at += 1;
                }
                self.skip("{", "}")?;
                continue;
            }
            if self.is_effect() {
                self.skip_declaration()?;
                continue;
            }
            let qualifiers = self.qualifiers()?;
            let ty = self.ty()?;
            // A structure alone.
            if self.eat(";") {
                continue;
            }
            if matches!(self.ahead(1), Token::Sign("(")) {
                if let Some(function) = self.function(attributes, qualifiers, ty)? {
                    unit.functions.push(Rc::new(function));
                }
                continue;
            }
            for variable in self.declarators(ty, qualifiers)? {
                self.remember(&variable);
                unit.globals.push(Global::Variable(variable));
            }
        }
        Ok(())
    }

    /// Objects that only exist for effects.
    fn is_effect(&mut self) -> bool {
        const WORDS: [&str; 9] = [
            "blendstate",
            "depthstencilstate",
            "rasterizerstate",
            "rendertargetview",
            "depthstencilview",
            "vertexshader",
            "pixelshader",
            "geometryshader",
            "computeshader",
        ];
        matches!(self.peek(), Token::Word(word) if WORDS.contains(&&word.to_lowercase()[..]))
            && matches!(self.ahead(1), Token::Word(_))
    }

    /// Up to the semicolon that closes it.
    fn skip_declaration(&mut self) -> Result {
        while !self.eat(";") {
            if self.is("{") {
                self.skip("{", "}")?;
            } else if *self.peek() == Token::End {
                return Err(self.unexpected());
            } else {
                self.at += 1;
            }
        }
        Ok(())
    }

    /// Constant integers are used as the size of arrays.
    fn remember(&mut self, variable: &Variable) {
        self.constants.remove(&variable.name);
        if !variable.qualifiers.is_const || !matches!(variable.ty, Type::Numeric(_)) {
            return;
        }
        if let Some(value) = variable.value.as_ref().and_then(|value| self.known(value)) {
            self.constants.insert(variable.name.clone(), value);
        }
    }

    fn typedef(&mut self) -> Result {
        self.at += 1;
        self.qualifiers()?;
        let ty = self.ty()?;
        loop {
            let name = self.word()?;
            let ty = self.array(ty.clone())?;
            self.types.insert(name, ty);
            if !self.eat(",") {
                break;
            }
        }
        self.expect(";")
    }

    fn buffer(&mut self, is_texture: bool) -> Result<Buffer> {
        self.at += 1;
        let at = self.place();
        let name = match self.peek() {
            Token::Word(_) => self.word()?,
            _ => String::new(),
        };
        let mut register = None;
        while self.eat(":") {
            let word = self.word()?;
            if word != "register" {
                return Err(self.unexpected());
            }
            register = self.register()?.or(register);
        }
        self.expect("{")?;
        let mut members = Vec::new();
        while !self.eat("}") {
            if self.eat(";") {
                continue;
            }
            let qualifiers = self.qualifiers()?;
            let ty = self.ty()?;
            members.extend(self.declarators(ty, qualifiers)?);
        }
        self.eat(";");
        Ok(Buffer {
            at,
            name,
            is_texture,
            register,
            members,
        })
    }

    /// What goes before a type. A word that is not followed by another one is a name.
    fn qualifiers(&mut self) -> Result<Qualifiers> {
        let mut found = Qualifiers::default();
        let (mut is_centroid, mut is_sample, mut is_flat) = (false, false, false);
        let (mut is_linear, mut is_straight) = (false, false);
        loop {
            let Token::Word(word) = self.peek().clone() else {
                break;
            };
            if !matches!(self.ahead(1), Token::Word(_)) {
                break;
            }
            match &word[..] {
                "static" => found.is_static = true,
                "const" => found.is_const = true,
                "uniform" => found.is_uniform = true,
                "groupshared" => found.is_shared = true,
                "globallycoherent" => found.is_coherent = true,
                "in" => found.is_in = true,
                "out" => found.is_out = true,
                "inout" => (found.is_in, found.is_out) = (true, true),
                "linear" => is_linear = true,
                "nointerpolation" => is_flat = true,
                "noperspective" => is_straight = true,
                "centroid" => is_centroid = true,
                "sample" => is_sample = true,
                "point" => found.primitive = Some(Primitive::Point),
                "line" => found.primitive = Some(Primitive::Line),
                "triangle" => found.primitive = Some(Primitive::Triangle),
                "lineadj" => found.primitive = Some(Primitive::LineAdjacent),
                "triangleadj" => found.primitive = Some(Primitive::TriangleAdjacent),
                "row_major" => {
                    // It only applies to this declaration.
                    self.at += 1;
                    let before = core::mem::replace(&mut self.is_row_major, true);
                    let rest = self.qualifiers();
                    self.pending_order(before);
                    return Ok(merge(found, rest?));
                }
                "column_major" => {
                    self.at += 1;
                    let before = core::mem::replace(&mut self.is_row_major, false);
                    let rest = self.qualifiers();
                    self.pending_order(before);
                    return Ok(merge(found, rest?));
                }
                "extern" | "shared" | "volatile" | "inline" | "precise" | "unorm" | "snorm"
                | "export" => {}
                _ => break,
            }
            self.at += 1;
        }
        found.interpolation = match (is_flat, is_straight, is_centroid, is_sample) {
            (true, ..) => Interpolation::Constant,
            (_, false, false, false) if is_linear => Interpolation::Linear,
            (_, false, false, false) => Interpolation::Undefined,
            (_, false, true, _) => Interpolation::LinearCentroid,
            (_, false, _, true) => Interpolation::LinearSample,
            (_, true, true, _) => Interpolation::LinearNoPerspectiveCentroid,
            (_, true, _, true) => Interpolation::LinearNoPerspectiveSample,
            (_, true, ..) => Interpolation::LinearNoPerspective,
        };
        Ok(found)
    }

    /// Resolves the type that comes next with the order that is set, and puts back the other one.
    fn pending_order(&mut self, before: bool) {
        let order = core::mem::replace(&mut self.is_row_major, before);
        let Token::Word(word) = self.ahead(0).clone() else {
            return;
        };
        // The word is changed for one that already carries its order.
        let marked = format!("{word}{}", if order { "\u{1}" } else { "\u{2}" });
        if let Some(one) = self.tokens.get_mut(self.at) {
            one.token = Token::Word(marked);
        }
    }

    // Types.

    fn is_type(&self, word: &str) -> bool {
        self.types.contains_key(word)
            || simple_type(word).is_some()
            || is_template(word) && !self.names.contains(word)
    }

    /// Does a declaration start here?
    fn is_declaration(&mut self) -> bool {
        const WORDS: [&str; 12] = [
            "static",
            "const",
            "uniform",
            "row_major",
            "column_major",
            "precise",
            "struct",
            "typedef",
            "unorm",
            "snorm",
            "volatile",
            "unsigned",
        ];
        let Token::Word(word) = self.peek().clone() else {
            return false;
        };
        if WORDS.contains(&&word[..]) {
            return true;
        }
        self.is_type(&word)
            && match self.ahead(1) {
                Token::Word(_) => true,
                Token::Sign("<") => is_template(&word),
                _ => false,
            }
    }

    fn ty(&mut self) -> Result<Type> {
        let at = self.place();
        let word = self.word()?;
        let (word, is_row_major) = match word.strip_suffix(['\u{1}', '\u{2}']) {
            Some(plain) => (plain.to_string(), word.ends_with('\u{1}')),
            None => (word, self.is_row_major),
        };
        if word == "unsigned" {
            self.eat_word("int");
            return Ok(Type::UINT);
        }
        if word == "struct" || word == "class" {
            return self.structure();
        }
        let ordered = |ty: Type| match ty {
            Type::Numeric(numeric) => Type::Numeric(Numeric {
                is_row_major,
                ..numeric
            }),
            ty => ty,
        };
        if let Some(ty) = self.types.get(&word) {
            return Ok(ty.clone());
        }
        if is_template(&word) {
            return self.template(&word).map(ordered);
        }
        if let Some(ty) = simple_type(&word) {
            return Ok(ordered(ty));
        }
        let code = match word.starts_with("double") {
            true => {
                let message = "double-precision numbers are not supported by this compiler";
                return Err(Problem::new(at, "X3653", message));
            }
            false => "X3000",
        };
        Err(Problem::new(
            at,
            code,
            format!("unrecognized identifier '{word}'"),
        ))
    }

    fn template(&mut self, word: &str) -> Result<Type> {
        let is_constants = matches!(word, CONSTANTS | TEXTURE_CONSTANTS);
        if is_constants && !self.target.has_ranges() {
            return Err(self.error("X3000", format!("unrecognized identifier '{word}'")));
        }
        let mut inner = Type::vector(Scalar::Float, 4);
        let mut sizes = Vec::new();
        if self.eat("<") {
            self.qualifiers()?;
            inner = self.ty()?;
            while self.eat(",") {
                // Without `>`, which closes the template.
                let size = self.binary(8)?;
                sizes.push(self.known_size(size)?);
            }
            // `Buffer<vector<float, 4>>` ends with a sign that looks like another one.
            if self.is(">>") {
                let at = self.at;
                self.tokens[at].token = Token::Sign(">");
            } else {
                self.expect(">")?;
            }
        }
        if is_constants && !matches!(inner, Type::Struct(_)) {
            let message = format!("the element of a {word} can only be a struct");
            return Err(self.error("X3594", message));
        }
        let scalar = inner
            .numeric()
            .map_or(Scalar::Float, |numeric| numeric.scalar);
        let side = |index: usize| match sizes.get(index) {
            Some(size @ 1..=4) => *size as u8,
            _ => 4,
        };
        match word {
            "vector" => {
                let shape = Shape::Vector;
                let numeric = Numeric::vector(scalar, side(0));
                return Ok(Type::Numeric(Numeric { shape, ..numeric }));
            }
            "matrix" => return Ok(Type::Numeric(Numeric::matrix(scalar, side(0), side(1)))),
            // Of the stages that are not compiled; they may be in the same file.
            "InputPatch" | "OutputPatch" => {
                return Ok(Type::Array(
                    Rc::new(inner),
                    sizes.first().copied().unwrap_or(1),
                ));
            }
            _ => {}
        }
        let (kind, is_writable) = object(word).ok_or_else(|| self.unexpected())?;
        Ok(Type::Object(Object {
            kind,
            is_writable,
            is_ordered: word.starts_with(ORDERED),
            element: Rc::new(inner),
        }))
    }

    /// `struct` has already been read.
    fn structure(&mut self) -> Result<Type> {
        let name = match self.peek() {
            Token::Word(_) => self.word()?,
            _ => String::new(),
        };
        // `struct Name variable;`
        if !self.is("{") && !self.is(":") {
            return match self.types.get(&name) {
                Some(ty) => Ok(ty.clone()),
                None => Err(self.error("X3000", format!("unrecognized identifier '{name}'"))),
            };
        }
        let mut fields: Vec<Field> = Vec::new();
        if self.eat(":") {
            let base = self.word()?;
            match self.types.get(&base) {
                Some(Type::Struct(base)) => fields.extend(base.fields.iter().cloned()),
                _ => return Err(self.error("X3000", format!("'{base}' is not a structure"))),
            }
        }
        self.expect("{")?;
        while !self.eat("}") {
            if self.eat(";") {
                continue;
            }
            let qualifiers = self.qualifiers()?;
            let ty = self.ty()?;
            if matches!(self.ahead(1), Token::Sign("(")) {
                let message = "functions inside a structure are not supported by this compiler";
                return Err(self.error("X3000", message));
            }
            for one in self.declarators(ty, qualifiers)? {
                fields.push(Field {
                    name: one.name,
                    ty: one.ty,
                    semantic: one.semantic,
                    interpolation: one.qualifiers.interpolation,
                });
            }
        }
        let ty = Type::Struct(Rc::new(Struct {
            name: name.clone(),
            fields,
        }));
        if !name.is_empty() {
            self.types.insert(name, ty.clone());
        }
        Ok(ty)
    }

    /// `[2][3]`: the first one is the outermost.
    fn array(&mut self, ty: Type) -> Result<Type> {
        let mut sizes = Vec::new();
        while self.eat("[") {
            // With nothing inside, whoever initializes it says so.
            let size = match self.is("]") {
                true => 0,
                false => self.size()?,
            };
            self.expect("]")?;
            sizes.push(size);
        }
        let wrap = |ty, size| Type::Array(Rc::new(ty), size);
        Ok(sizes.into_iter().rev().fold(ty, wrap))
    }

    fn size(&mut self) -> Result<u32> {
        let value = self.select()?;
        self.known_size(value)
    }

    fn known_size(&self, value: Expr) -> Result<u32> {
        self.known(&value).ok_or_else(|| {
            Problem::new(
                value.at,
                "X3058",
                "array dimensions must be literal scalar expressions",
            )
        })
    }

    /// The value of an expression with only known integers.
    fn known(&self, value: &Expr) -> Option<u32> {
        Some(match &value.kind {
            Node::Int(value) | Node::Uint(value) => *value,
            Node::Float(value) => *value as i32 as u32,
            Node::Name(name) => *self.constants.get(name)?,
            Node::Cast(Type::Numeric(_), value) => self.known(value)?,
            Node::Make(Type::Numeric(_), values) if values.len() == 1 => self.known(&values[0])?,
            Node::Unary(Unary::Minus, value) => self.known(value)?.wrapping_neg(),
            Node::Unary(Unary::Plus, value) => self.known(value)?,
            Node::Select(condition, yes, no) => match self.known(condition)? {
                0 => self.known(no)?,
                _ => self.known(yes)?,
            },
            Node::Binary(sign, left, right) => {
                let (left, right) = (self.known(left)?, self.known(right)?);
                match sign {
                    Binary::Add => left.wrapping_add(right),
                    Binary::Subtract => left.wrapping_sub(right),
                    Binary::Multiply => left.wrapping_mul(right),
                    Binary::Divide => left.checked_div(right)?,
                    Binary::Remainder => left.checked_rem(right)?,
                    Binary::ShiftLeft => left.wrapping_shl(right),
                    Binary::ShiftRight => left.wrapping_shr(right),
                    Binary::And => left & right,
                    Binary::Or => left | right,
                    Binary::Xor => left ^ right,
                    _ => return None,
                }
            }
            _ => return None,
        })
    }

    // Declarations.

    /// `a, b[2] : TEXCOORD0 = …;`, with its semicolon.
    fn declarators(&mut self, ty: Type, qualifiers: Qualifiers) -> Result<Vec<Variable>> {
        let mut all = Vec::new();
        loop {
            all.push(self.declarator(ty.clone(), qualifiers)?);
            if !self.eat(",") {
                break;
            }
        }
        self.expect(";")?;
        Ok(all)
    }

    fn declarator(&mut self, ty: Type, qualifiers: Qualifiers) -> Result<Variable> {
        let at = self.place();
        let name = self.word()?;
        self.names.insert(name.clone());
        let mut variable = Variable {
            at,
            name,
            ty: self.array(ty)?,
            qualifiers,
            semantic: None,
            register: None,
            offset: None,
            value: None,
        };
        while self.eat(":") {
            let word = self.word()?;
            match &word[..] {
                "register" => variable.register = self.register()?.or(variable.register),
                "packoffset" => variable.offset = Some(self.offset()?),
                _ => variable.semantic = Some(Semantic::parse(&word)),
            }
        }
        // The notes that only effects read.
        if self.is("<") {
            self.skip("<", ">")?;
        }
        if self.is("{") {
            // The states of a `BlendState`, a `SamplerState`…
            self.skip("{", "}")?;
        } else if self.eat("=") {
            if self.eat_word("sampler_state") {
                self.skip("{", "}")?;
            } else {
                let value = self.initial()?;
                if let Type::Array(inner, 0) = &variable.ty {
                    let items = match &value.kind {
                        Node::List(items) => items.len() as u32,
                        _ => 0,
                    };
                    // `{ 1, 2, 3, 4 }` for pairs are two.
                    let is_flat = |one: &Expr| matches!(one.kind, Node::Float(_) | Node::Int(_));
                    let is_flat = matches!(&value.kind, Node::List(items)
                        if items.iter().all(is_flat));
                    let count = match is_flat {
                        true => items / inner.count().max(1) as u32,
                        false => items,
                    };
                    variable.ty = Type::Array(inner.clone(), count);
                }
                variable.value = Some(value);
            }
        }
        Ok(variable)
    }

    /// A value, or a list of them between braces.
    fn initial(&mut self) -> Result<Expr> {
        let at = self.place();
        if !self.eat("{") {
            return self.assignment();
        }
        let mut items = Vec::new();
        while !self.eat("}") {
            items.push(self.nested(Self::initial)?);
            if !self.eat(",") {
                self.expect("}")?;
                break;
            }
        }
        let kind = Node::List(items);
        Ok(Expr { at, kind })
    }

    /// `(b0)`, `(ps_5_0, t1)`, `(b0, space0)`.
    fn register(&mut self) -> Result<Option<Register>> {
        self.expect("(")?;
        let mut found = None;
        let mut is_ours = true;
        loop {
            let word = self.word()?;
            // Only for that target: `ps` or `ps_5_0`.
            if let Some("vs" | "ps" | "gs" | "hs" | "ds" | "cs") = word.split('_').next() {
                let is_all = word == self.target.letters();
                is_ours = is_all || Target::parse(&word) == Ok(self.target);
                if !self.eat(",") {
                    break;
                }
                continue;
            }
            let digits = word.trim_start_matches(|letter: char| !letter.is_ascii_digit());
            let letters = &word[..word.len() - digits.len()];
            if letters.len() == 1 {
                let Ok(mut index) = digits.parse() else {
                    let message = format!("invalid register specification '{word}'");
                    return Err(self.error("X3530", message));
                };
                if self.eat("[") {
                    let more: u32 = self.size()?;
                    index += more;
                    self.expect("]")?;
                }
                let class = letters.to_ascii_lowercase().chars().next().unwrap_or(' ');
                let space = 0;
                found = Some(Register {
                    class,
                    index,
                    space,
                });
            } else if let ("space", Ok(space)) = (letters, digits.parse()) {
                if !self.target.has_ranges() {
                    let message = "space is only supported for shader targets 5.1 and higher";
                    return Err(self.error("X3721", message));
                }
                match &mut found {
                    Some(found) => found.space = space,
                    None => return Err(self.error("X3591", "incorrect bind semantic")),
                }
            }
            if !self.eat(",") {
                break;
            }
        }
        self.expect(")")?;
        Ok(found.filter(|_| is_ours))
    }

    /// `(c1.y)`.
    fn offset(&mut self) -> Result<u32> {
        self.expect("(")?;
        let word = self.word()?;
        let register: Option<u32> = word.strip_prefix('c').and_then(|rest| rest.parse().ok());
        let mut lane = 0;
        if self.eat(".") {
            let letter = self.word()?;
            lane = lane_of(&letter).unwrap_or(0) as u32;
        }
        self.expect(")")?;
        match register {
            Some(register) => Ok(register * 4 + lane),
            None => Err(self.error("X3530", format!("invalid packoffset location '{word}'"))),
        }
    }

    /// From the name on. Without a body it is only an announcement.
    fn function(
        &mut self,
        attributes: Vec<Attribute>,
        qualifiers: Qualifiers,
        result: Type,
    ) -> Result<Option<Function>> {
        let at = self.place();
        let name = self.word()?;
        self.expect("(")?;
        let mut parameters = Vec::new();
        if self.is_word("void") && matches!(self.ahead(1), Token::Sign(")")) {
            self.at += 1;
        }
        while !self.is(")") {
            let mut qualifiers = self.qualifiers()?;
            // Without saying anything, they come in.
            qualifiers.is_in |= !qualifiers.is_out;
            // The constants that are passed do not change: they are as good as a structure.
            let ty = match self.ty()? {
                Type::Object(one) if matches!(one.kind, Kind::Constants { .. }) => {
                    one.element.as_ref().clone()
                }
                ty => ty,
            };
            parameters.push(self.declarator(ty, qualifiers)?);
            if !self.eat(",") {
                break;
            }
        }
        self.expect(")")?;
        let mut semantic = None;
        while self.eat(":") {
            let word = self.word()?;
            match &word[..] {
                "register" => {
                    self.register()?;
                }
                _ => semantic = Some(Semantic::parse(&word)),
            }
        }
        if self.eat(";") {
            return Ok(None);
        }
        let hidden = self.constants.clone();
        for parameter in &parameters {
            self.constants.remove(&parameter.name);
        }
        let body = self.block();
        self.constants = hidden;
        Ok(Some(Function {
            at,
            name,
            attributes,
            result,
            semantic,
            interpolation: qualifiers.interpolation,
            parameters,
            body: body?,
        }))
    }

    /// `[numthreads(8, 8, 1)]`.
    fn attributes(&mut self) -> Result<Vec<Attribute>> {
        let mut found = Vec::new();
        while self.eat("[") {
            let is_double = self.eat("[");
            let mut name = self.word()?;
            while self.eat("::") {
                name = self.word()?;
            }
            let (mut values, mut text) = (Vec::new(), None);
            if self.eat("(") {
                // `[RootSignature("…")]`, or `[domain("quad")]`, of the stages that are not compiled.
                text = self.text()?;
                match text {
                    Some(_) => self.expect(")")?,
                    None => values = self.arguments()?,
                }
            }
            self.expect("]")?;
            if is_double {
                self.expect("]")?;
            }
            found.push(Attribute { name, values, text });
        }
        Ok(found)
    }

    /// A text, if there is one here, with or without parentheses. Several in a row are one.
    fn text(&mut self) -> Result<Option<(At, String)>> {
        let at = self.place();
        let depth = (0..).take_while(|count| *self.ahead(*count) == Token::Sign("("));
        let depth = depth.count();
        if !matches!(self.ahead(depth), Token::Text(_)) {
            return Ok(None);
        }
        self.at += depth;
        let mut whole = String::new();
        while let Token::Text(text) = self.peek() {
            whole.push_str(text);
            self.at += 1;
        }
        for _ in 0..depth {
            self.expect(")")?;
        }
        Ok(Some((at, whole)))
    }

    // Statements.

    fn block(&mut self) -> Result<Vec<Statement>> {
        self.expect("{")?;
        let hidden = self.constants.clone();
        let types = self.types.clone();
        let mut all = Vec::new();
        while !self.eat("}") {
            all.push(self.nested(Self::statement)?);
        }
        self.constants = hidden;
        self.types = types;
        Ok(super::lower::outlive(all))
    }

    /// What depends on an `if` or a loop, with or without braces.
    fn body(&mut self) -> Result<Vec<Statement>> {
        match self.is("{") {
            true => self.block(),
            false => Ok(Vec::from([self.nested(Self::statement)?])),
        }
    }

    fn condition(&mut self) -> Result<Expr> {
        self.expect("(")?;
        let value = self.expression()?;
        self.expect(")")?;
        Ok(value)
    }

    fn statement(&mut self) -> Result<Statement> {
        let hint = self.hint()?;
        let at = self.place();
        let kind = self.action(hint)?;
        Ok(Statement { at, kind })
    }

    fn hint(&mut self) -> Result<Hint> {
        let mut hint = Hint::None;
        for one in self.attributes()? {
            hint = match &one.name.to_ascii_lowercase()[..] {
                "branch" | "loop" | "fastopt" | "call" | "forcecase" => Hint::Jump,
                "flatten" => Hint::Flatten,
                "unroll" => Hint::Unroll(one.values.first().and_then(|size| self.known(size))),
                _ => hint,
            };
        }
        Ok(hint)
    }

    fn action(&mut self, hint: Hint) -> Result<Action> {
        if self.is("{") {
            return Ok(Action::Block(self.block()?));
        }
        if self.eat(";") {
            return Ok(Action::Block(Vec::new()));
        }
        let word = match self.peek() {
            Token::Word(word) => word.clone(),
            _ => String::new(),
        };
        match &word[..] {
            "if" => {
                self.at += 1;
                let condition = self.condition()?;
                let then = self.body()?;
                let otherwise = match self.eat_word("else") {
                    true => self.body()?,
                    false => Vec::new(),
                };
                return Ok(Action::If {
                    condition,
                    then,
                    otherwise,
                    hint,
                });
            }
            "for" => {
                self.at += 1;
                self.expect("(")?;
                let at = self.place();
                let mut start = Vec::new();
                if !self.eat(";") {
                    let kind = self.simple()?;
                    start.push(Statement { at, kind });
                }
                let condition = match self.is(";") {
                    true => None,
                    false => Some(self.expression()?),
                };
                self.expect(";")?;
                let step = match self.is(")") {
                    true => None,
                    false => Some(self.expression()?),
                };
                self.expect(")")?;
                return Ok(Action::Loop {
                    start,
                    condition,
                    step,
                    body: self.body()?,
                    is_checked_after: false,
                    hint,
                });
            }
            "while" => {
                self.at += 1;
                let condition = Some(self.condition()?);
                return Ok(Action::Loop {
                    start: Vec::new(),
                    condition,
                    step: None,
                    body: self.body()?,
                    is_checked_after: false,
                    hint,
                });
            }
            "do" => {
                self.at += 1;
                let body = self.body()?;
                if !self.eat_word("while") {
                    return Err(self.unexpected());
                }
                let condition = Some(self.condition()?);
                self.expect(";")?;
                return Ok(Action::Loop {
                    start: Vec::new(),
                    condition,
                    step: None,
                    body,
                    is_checked_after: true,
                    hint,
                });
            }
            "switch" => {
                self.at += 1;
                return self.switch();
            }
            _ => {}
        }
        let simple = match &word[..] {
            "return" => {
                self.at += 1;
                Action::Return(match self.is(";") {
                    true => None,
                    false => Some(self.expression()?),
                })
            }
            "discard" => {
                self.at += 1;
                Action::Discard
            }
            "break" => {
                self.at += 1;
                Action::Break
            }
            "continue" => {
                self.at += 1;
                Action::Continue
            }
            _ => return self.simple(),
        };
        self.expect(";")?;
        Ok(simple)
    }

    /// A declaration or an expression, with its semicolon.
    fn simple(&mut self) -> Result<Action> {
        if !self.is_declaration() {
            let value = self.expression()?;
            self.expect(";")?;
            return Ok(Action::Do(value));
        }
        if self.is_word("typedef") {
            self.typedef()?;
            return Ok(Action::Block(Vec::new()));
        }
        let qualifiers = self.qualifiers()?;
        let ty = self.ty()?;
        if self.eat(";") {
            return Ok(Action::Block(Vec::new()));
        }
        let all = self.declarators(ty, qualifiers)?;
        for one in &all {
            self.remember(one);
        }
        Ok(Action::Declare(all))
    }

    fn switch(&mut self) -> Result<Action> {
        let value = self.condition()?;
        self.expect("{")?;
        let mut cases: Vec<(Vec<Option<Expr>>, Vec<Statement>)> = Vec::new();
        while !self.eat("}") {
            let label = if self.eat_word("case") {
                Some(Some(self.select()?))
            } else if self.eat_word("default") {
                Some(None)
            } else {
                None
            };
            match (label, cases.last_mut()) {
                (Some(label), last) => {
                    self.expect(":")?;
                    match last {
                        // Several labels for the same thing.
                        Some((labels, body)) if body.is_empty() => labels.push(label),
                        _ => cases.push((Vec::from([label]), Vec::new())),
                    }
                }
                (None, Some((_, body))) => body.push(self.nested(Self::statement)?),
                (None, None) => return Err(self.unexpected()),
            }
        }
        Ok(Action::Switch { value, cases })
    }

    // Expressions.

    fn expression(&mut self) -> Result<Expr> {
        let mut left = self.assignment()?;
        while self.eat(",") {
            let right = self.assignment()?;
            let at = left.at;
            let kind = Node::Comma(Box::new(left), Box::new(right));
            left = Expr { at, kind };
        }
        Ok(left)
    }

    fn assignment(&mut self) -> Result<Expr> {
        let target = self.nested(Self::select)?;
        const SIGNS: [(&str, Option<Binary>); 11] = [
            ("=", None),
            ("+=", Some(Binary::Add)),
            ("-=", Some(Binary::Subtract)),
            ("*=", Some(Binary::Multiply)),
            ("/=", Some(Binary::Divide)),
            ("%=", Some(Binary::Remainder)),
            ("&=", Some(Binary::And)),
            ("|=", Some(Binary::Or)),
            ("^=", Some(Binary::Xor)),
            ("<<=", Some(Binary::ShiftLeft)),
            (">>=", Some(Binary::ShiftRight)),
        ];
        let Some((_, sign)) = SIGNS.into_iter().find(|(sign, _)| self.eat(sign)) else {
            return Ok(target);
        };
        let value = match sign {
            None => self.nested(Self::initial)?,
            Some(_) => self.nested(Self::assignment)?,
        };
        let at = target.at;
        let kind = Node::Assign(sign, Box::new(target), Box::new(value));
        Ok(Expr { at, kind })
    }

    fn select(&mut self) -> Result<Expr> {
        let condition = self.binary(0)?;
        if !self.eat("?") {
            return Ok(condition);
        }
        let yes = self.nested(Self::assignment)?;
        self.expect(":")?;
        let no = self.nested(Self::assignment)?;
        let at = condition.at;
        let kind = Node::Select(Box::new(condition), Box::new(yes), Box::new(no));
        Ok(Expr { at, kind })
    }

    /// From the loosest to the tightest.
    fn binary(&mut self, level: usize) -> Result<Expr> {
        const LEVELS: [&[(&str, Binary)]; 10] = [
            &[("||", Binary::Either)],
            &[("&&", Binary::Both)],
            &[("|", Binary::Or)],
            &[("^", Binary::Xor)],
            &[("&", Binary::And)],
            &[("==", Binary::Equal), ("!=", Binary::NotEqual)],
            &[
                ("<", Binary::Less),
                ("<=", Binary::LessEqual),
                (">", Binary::Greater),
                (">=", Binary::GreaterEqual),
            ],
            &[("<<", Binary::ShiftLeft), (">>", Binary::ShiftRight)],
            &[("+", Binary::Add), ("-", Binary::Subtract)],
            &[
                ("*", Binary::Multiply),
                ("/", Binary::Divide),
                ("%", Binary::Remainder),
            ],
        ];
        let Some(signs) = LEVELS.get(level) else {
            return self.unary();
        };
        let mut left = self.binary(level + 1)?;
        while let Some((_, sign)) = signs.iter().find(|(sign, _)| self.eat(sign)) {
            let right = self.binary(level + 1)?;
            let at = left.at;
            let kind = Node::Binary(*sign, Box::new(left), Box::new(right));
            left = Expr { at, kind };
        }
        Ok(left)
    }

    fn unary(&mut self) -> Result<Expr> {
        let at = self.place();
        const SIGNS: [(&str, Unary); 4] = [
            ("-", Unary::Minus),
            ("+", Unary::Plus),
            ("!", Unary::Not),
            ("~", Unary::Complement),
        ];
        if let Some((_, sign)) = SIGNS.into_iter().find(|(sign, _)| self.eat(sign)) {
            let value = self.nested(Self::unary)?;
            let kind = Node::Unary(sign, Box::new(value));
            return Ok(Expr { at, kind });
        }
        let is_up = self.is("++");
        if is_up || self.is("--") {
            self.at += 1;
            let target = Box::new(self.nested(Self::unary)?);
            let kind = Node::Step {
                target,
                is_up,
                is_after: false,
            };
            return Ok(Expr { at, kind });
        }
        // `(float3)x`, but not `(a)`.
        if self.is("(") {
            let start = self.at;
            self.at += 1;
            let is_type = match self.peek().clone() {
                Token::Word(word) => {
                    word == "struct"
                        || self.is_type(&word) && !matches!(self.ahead(1), Token::Sign("("))
                        || matches!(&word[..], "row_major" | "column_major" | "const" | "unorm")
                }
                _ => false,
            };
            if is_type {
                self.qualifiers()?;
                let ty = self.ty()?;
                let ty = self.array(ty)?;
                self.expect(")")?;
                let value = self.nested(Self::unary)?;
                let kind = Node::Cast(ty, Box::new(value));
                return Ok(Expr { at, kind });
            }
            self.at = start;
        }
        self.postfix()
    }

    fn postfix(&mut self) -> Result<Expr> {
        let mut value = self.primary()?;
        loop {
            let at = value.at;
            let kind = if self.eat(".") {
                let name = self.word()?;
                match self.eat("(") {
                    true => Node::Method(Box::new(value), name, self.arguments()?),
                    false => Node::Field(Box::new(value), name),
                }
            } else if self.eat("[") {
                let index = self.expression()?;
                self.expect("]")?;
                Node::Index(Box::new(value), Box::new(index))
            } else if self.is("++") || self.is("--") {
                let is_up = self.is("++");
                self.at += 1;
                Node::Step {
                    target: Box::new(value),
                    is_up,
                    is_after: true,
                }
            } else {
                return Ok(value);
            };
            value = Expr { at, kind };
        }
    }

    fn primary(&mut self) -> Result<Expr> {
        let at = self.place();
        let token = self.peek().clone();
        let kind = match token {
            Token::Integer(value, false) => {
                self.at += 1;
                Node::Int(value)
            }
            Token::Integer(value, true) => {
                self.at += 1;
                Node::Uint(value)
            }
            Token::Real(value) => {
                self.at += 1;
                Node::Float(value)
            }
            Token::Sign("(") => {
                self.at += 1;
                let value = self.nested(Self::expression)?;
                self.expect(")")?;
                return Ok(value);
            }
            Token::Word(word) => {
                let is_call = matches!(self.ahead(1), Token::Sign("("));
                let is_made = is_call || is_template(&word) && self.is_type(&word);
                if is_made && self.is_type(&word) {
                    let ty = self.ty()?;
                    self.expect("(")?;
                    Node::Make(ty, self.arguments()?)
                } else {
                    self.at += 1;
                    match &word[..] {
                        "true" => Node::Bool(true),
                        "false" => Node::Bool(false),
                        _ if self.eat("(") => Node::Call(word, self.arguments()?),
                        _ => Node::Name(word),
                    }
                }
            }
            _ => return Err(self.unexpected()),
        };
        Ok(Expr { at, kind })
    }

    /// After the parenthesis, up to the one that closes it.
    fn arguments(&mut self) -> Result<Vec<Expr>> {
        let mut all = Vec::new();
        if self.eat(")") {
            return Ok(all);
        }
        loop {
            all.push(self.nested(Self::assignment)?);
            if !self.eat(",") {
                break;
            }
        }
        self.expect(")")?;
        Ok(all)
    }
}

fn merge(one: Qualifiers, other: Qualifiers) -> Qualifiers {
    Qualifiers {
        is_static: one.is_static || other.is_static,
        is_const: one.is_const || other.is_const,
        is_uniform: one.is_uniform || other.is_uniform,
        is_shared: one.is_shared || other.is_shared,
        is_coherent: one.is_coherent || other.is_coherent,
        is_in: one.is_in || other.is_in,
        is_out: one.is_out || other.is_out,
        interpolation: one.interpolation.max(other.interpolation),
        primitive: one.primitive.or(other.primitive),
    }
}

/// The number of `x`, `y`, `z`, `w` and of their color names.
pub fn lane_of(letter: &str) -> Option<u8> {
    let lane = "xyzwrgba".find(letter).filter(|_| letter.len() == 1)?;
    Some(lane as u8 % 4)
}

/// `float`, `int3`, `half4x4`.
fn simple_type(word: &str) -> Option<Type> {
    if word == "void" {
        return Some(Type::Void);
    }
    const NAMES: [(&str, Scalar); 12] = [
        ("bool", Scalar::Bool),
        ("int", Scalar::Int),
        ("uint", Scalar::Uint),
        ("dword", Scalar::Uint),
        ("float", Scalar::Float),
        ("half", Scalar::Float),
        ("min16float", Scalar::Float),
        ("min10float", Scalar::Float),
        ("min16int", Scalar::Int),
        ("min12int", Scalar::Int),
        ("min16uint", Scalar::Uint),
        ("FLOAT", Scalar::Float),
    ];
    let side = |digit: u8| (b'1'..=b'4').contains(&digit).then_some(digit - b'0');
    NAMES.into_iter().find_map(|(name, scalar)| {
        let numeric = match *word.strip_prefix(name)?.as_bytes() {
            [] => Numeric::vector(scalar, 1),
            [columns] => Numeric {
                shape: Shape::Vector,
                ..Numeric::vector(scalar, side(columns)?)
            },
            [rows, b'x', columns] => Numeric::matrix(scalar, side(rows)?, side(columns)?),
            _ => return None,
        };
        Some(Type::Numeric(numeric))
    })
}

fn is_template(word: &str) -> bool {
    matches!(word, "vector" | "matrix" | "InputPatch" | "OutputPatch") || object(word).is_some()
}

const CONSTANTS: &str = "ConstantBuffer";
const TEXTURE_CONSTANTS: &str = "TextureBuffer";
/// It goes where the others that can be written to have `RW`.
const ORDERED: &str = "RasterizerOrdered";

/// The objects, and whether they can be written to.
fn object(word: &str) -> Option<(Kind, bool)> {
    let writable = word
        .strip_prefix("RW")
        .or_else(|| word.strip_prefix(ORDERED));
    let kind = match writable.unwrap_or(word) {
        "Buffer" => Kind::Typed(Dimension::Buffer),
        "Texture1D" => Kind::Typed(Dimension::One),
        "Texture1DArray" => Kind::Typed(Dimension::OneArray),
        "Texture2D" => Kind::Typed(Dimension::Two),
        "Texture2DArray" => Kind::Typed(Dimension::TwoArray),
        "Texture3D" => Kind::Typed(Dimension::Three),
        "StructuredBuffer" => Kind::Structured(Counter::None),
        "ByteAddressBuffer" => Kind::Raw,
        _ if writable.is_some() => return None,
        "Texture2DMS" => Kind::Typed(Dimension::TwoMany),
        "Texture2DMSArray" => Kind::Typed(Dimension::TwoManyArray),
        "TextureCube" => Kind::Typed(Dimension::Cube),
        "TextureCubeArray" => Kind::Typed(Dimension::CubeArray),
        "AppendStructuredBuffer" => return Some((Kind::Structured(Counter::Append), true)),
        "ConsumeStructuredBuffer" => return Some((Kind::Structured(Counter::Consume), true)),
        "SamplerState" | "sampler" => Kind::Sampler(None),
        "SamplerComparisonState" => Kind::Comparison,
        CONSTANTS => Kind::Constants { is_texture: false },
        TEXTURE_CONSTANTS => Kind::Constants { is_texture: true },
        "sampler1D" => Kind::Sampler(Some(Dimension::One)),
        "sampler2D" => Kind::Sampler(Some(Dimension::Two)),
        "sampler3D" => Kind::Sampler(Some(Dimension::Three)),
        "samplerCUBE" => Kind::Sampler(Some(Dimension::Cube)),
        "PointStream" => Kind::Stream(Topology::Point),
        "LineStream" => Kind::Stream(Topology::Line),
        "TriangleStream" => Kind::Stream(Topology::Triangle),
        "texture" | "Texture" | "texture1D" | "texture2D" | "texture3D" | "textureCUBE" => {
            Kind::Texture
        }
        _ => return None,
    };
    Some((kind, writable.is_some()))
}
