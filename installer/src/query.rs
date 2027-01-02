//! The SQL of the packages, as Microsoft describes it in "SQL Syntax": what it asks for.

use crate::database::{Cell, Column, kind};
use crate::{Answer, error};

#[derive(Clone, Debug, PartialEq)]
enum Token {
    /// A name or a word of the language.
    Word(String),
    /// A name in accents, which is never a word of the language.
    Name(String),
    Text(String),
    Number(i32),
    Sign(&'static str),
}

const SIGNS: [&str; 13] = [
    "<>", "<=", ">=", "=", "<", ">", "(", ")", ",", ".", "?", "*", ";",
];

fn tokens(mut text: &str) -> Option<Vec<Token>> {
    let mut tokens = Vec::new();
    loop {
        text = text.trim_start();
        let Some(first) = text.chars().next() else {
            return Some(tokens);
        };
        if let '\'' | '"' | '`' = first {
            let (inside, rest) = text[1..].split_once(first)?;
            tokens.push(match first {
                '`' => Token::Name(inside.into()),
                _ => Token::Text(inside.into()),
            });
            text = rest;
        } else if let Some(sign) = SIGNS.into_iter().find(|sign| text.starts_with(sign)) {
            tokens.push(Token::Sign(sign));
            text = &text[sign.len()..];
        } else {
            let is_part = |c: char| c.is_alphanumeric() || "_$".contains(c);
            let start = (first == '-') as usize;
            let end = text[start..].find(|c| !is_part(c));
            let (word, rest) = text.split_at(end.map_or(text.len(), |end| end + start));
            tokens.push(match word.parse() {
                Ok(number) => Token::Number(number),
                Err(_) if word.is_empty() || start != 0 => return None,
                Err(_) => Token::Word(word.into()),
            });
            text = rest;
        }
    }
}

/// A column, with its table if it says it.
#[derive(Clone, Debug, PartialEq)]
pub struct Field {
    pub table: Option<String>,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Term {
    Field(Field),
    Value(Cell),
    /// Each `?`, by its position.
    Given(usize),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Sign {
    Equal,
    Different,
    Less,
    LessOrEqual,
    Greater,
    GreaterOrEqual,
}

#[derive(Clone, Debug)]
pub enum Condition {
    And(Box<Condition>, Box<Condition>),
    Or(Box<Condition>, Box<Condition>),
    Compare(Term, Sign, Term),
    IsNull(Term, bool),
}

#[derive(Clone, Debug)]
pub enum Query {
    Select {
        is_distinct: bool,
        /// None is all of them.
        fields: Vec<Field>,
        tables: Vec<String>,
        condition: Option<Condition>,
        order: Vec<Field>,
    },
    Insert {
        table: String,
        fields: Vec<Field>,
        values: Vec<Term>,
        is_temporary: bool,
    },
    Update {
        table: String,
        changes: Vec<(Field, Term)>,
        condition: Option<Condition>,
    },
    Delete {
        table: String,
        condition: Option<Condition>,
    },
    Create {
        table: String,
        columns: Vec<Column>,
        is_held: bool,
    },
    Drop(String),
    Add(String, Column),
    /// Keeping a temporary table, or letting it go.
    Hold(String, bool),
}

struct Parser {
    tokens: std::iter::Peekable<std::vec::IntoIter<Token>>,
    given: usize,
}

impl Parser {
    fn takes(&mut self, word: &str) -> bool {
        let is = |token: &Token| matches!(token, Token::Word(w) if w.eq_ignore_ascii_case(word));
        self.tokens.next_if(is).is_some()
    }

    fn needs(&mut self, word: &str) -> Option<()> {
        self.takes(word).then_some(())
    }

    fn sign(&mut self, sign: &'static str) -> bool {
        self.tokens.next_if_eq(&Token::Sign(sign)).is_some()
    }

    fn needs_sign(&mut self, sign: &'static str) -> Option<()> {
        self.sign(sign).then_some(())
    }

    fn name(&mut self) -> Option<String> {
        match self.tokens.next()? {
            Token::Name(name) | Token::Word(name) => Some(name),
            _ => None,
        }
    }

    fn field(&mut self) -> Option<Field> {
        let first = self.name()?;
        Some(match self.sign(".") {
            true => Field {
                table: Some(first),
                name: self.name()?,
            },
            // With both inside the same accents it is also understood.
            false => match first.split_once('.') {
                Some((table, name)) => Field {
                    table: Some(table.into()),
                    name: name.into(),
                },
                None => Field {
                    table: None,
                    name: first,
                },
            },
        })
    }

    fn list<T>(&mut self, one: impl Fn(&mut Self) -> Option<T>) -> Option<Vec<T>> {
        let mut all = vec![one(self)?];
        while self.sign(",") {
            all.push(one(self)?);
        }
        Some(all)
    }

    fn term(&mut self) -> Option<Term> {
        Some(match self.tokens.peek()? {
            Token::Name(_) => Term::Field(self.field()?),
            Token::Word(word) if word.eq_ignore_ascii_case("NULL") => {
                self.tokens.next();
                Term::Value(Cell::Null)
            }
            Token::Word(_) => Term::Field(self.field()?),
            _ => match self.tokens.next()? {
                Token::Text(text) => Term::Value(Cell::text(&text)),
                Token::Number(number) => Term::Value(Cell::Int(number)),
                Token::Sign("?") => {
                    self.given += 1;
                    Term::Given(self.given)
                }
                _ => return None,
            },
        })
    }

    fn condition(&mut self) -> Option<Condition> {
        let mut left = self.both()?;
        while self.takes("OR") {
            left = Condition::Or(left.into(), self.both()?.into());
        }
        Some(left)
    }

    fn both(&mut self) -> Option<Condition> {
        let mut left = self.comparison()?;
        while self.takes("AND") {
            left = Condition::And(left.into(), self.comparison()?.into());
        }
        Some(left)
    }

    fn comparison(&mut self) -> Option<Condition> {
        if self.sign("(") {
            let inside = self.condition()?;
            self.needs_sign(")")?;
            return Some(inside);
        }
        let left = self.term()?;
        if self.takes("IS") {
            let is_null = !self.takes("NOT");
            self.needs("NULL")?;
            return Some(Condition::IsNull(left, is_null));
        }
        let Token::Sign(sign) = self.tokens.next()? else {
            return None;
        };
        let sign = match sign {
            "=" => Sign::Equal,
            "<>" => Sign::Different,
            "<" => Sign::Less,
            "<=" => Sign::LessOrEqual,
            ">" => Sign::Greater,
            ">=" => Sign::GreaterOrEqual,
            _ => return None,
        };
        Some(Condition::Compare(left, sign, self.term()?))
    }

    fn filter(&mut self) -> Option<Option<Condition>> {
        match self.takes("WHERE") {
            true => self.condition().map(Some),
            false => Some(None),
        }
    }

    fn column(&mut self) -> Option<Column> {
        let name = self.field()?.name;
        let Token::Word(word) = self.tokens.next()? else {
            return None;
        };
        let mut kind = match word.to_ascii_uppercase().as_str() {
            "CHAR" | "CHARACTER" => {
                let mut size = 1;
                if self.sign("(") {
                    let Token::Number(number) = self.tokens.next()? else {
                        return None;
                    };
                    // More than that is without a limit.
                    size = u16::try_from(number).ok()?;
                    size = if size > kind::SIZE { 0 } else { size };
                    self.needs_sign(")")?;
                }
                kind::STRING | size
            }
            "LONGCHAR" => kind::STRING,
            "SHORT" | "INT" | "INTEGER" => kind::SHORT,
            "LONG" => kind::LONG,
            "OBJECT" => kind::STREAM,
            _ => return None,
        };
        kind |= kind::NULLABLE;
        loop {
            if self.takes("NOT") {
                self.needs("NULL")?;
                kind &= !kind::NULLABLE;
            } else if self.takes("TEMPORARY") {
                kind |= kind::TEMPORARY;
            } else if self.takes("LOCALIZABLE") {
                kind |= kind::LOCALIZABLE;
            } else {
                return Some(Column { name, kind });
            }
        }
    }

    fn query(&mut self) -> Option<Query> {
        if self.takes("SELECT") {
            let is_distinct = self.takes("DISTINCT");
            let fields = match self.sign("*") {
                true => Vec::new(),
                false => self.list(Self::field)?,
            };
            self.needs("FROM")?;
            let tables = self.list(Self::name)?;
            let condition = self.filter()?;
            let mut order = Vec::new();
            if self.takes("ORDER") {
                self.needs("BY")?;
                order = self.list(Self::field)?;
            }
            return Some(Query::Select {
                is_distinct,
                fields,
                tables,
                condition,
                order,
            });
        }
        if self.takes("INSERT") {
            self.needs("INTO")?;
            let table = self.name()?;
            let mut fields = Vec::new();
            if self.sign("(") {
                fields = self.list(Self::field)?;
                self.needs_sign(")")?;
            }
            self.needs("VALUES")?;
            self.needs_sign("(")?;
            let values = self.list(Self::term)?;
            self.needs_sign(")")?;
            let is_temporary = self.takes("TEMPORARY");
            return Some(Query::Insert {
                table,
                fields,
                values,
                is_temporary,
            });
        }
        if self.takes("UPDATE") {
            let table = self.name()?;
            self.needs("SET")?;
            let changes = self.list(|own| {
                let field = own.field()?;
                own.needs_sign("=")?;
                Some((field, own.term()?))
            })?;
            let condition = self.filter()?;
            return Some(Query::Update {
                table,
                changes,
                condition,
            });
        }
        if self.takes("DELETE") {
            self.needs("FROM")?;
            return Some(Query::Delete {
                table: self.name()?,
                condition: self.filter()?,
            });
        }
        if self.takes("CREATE") {
            self.needs("TABLE")?;
            let table = self.name()?;
            self.needs_sign("(")?;
            let mut columns = self.list(Self::column)?;
            self.needs("PRIMARY")?;
            self.needs("KEY")?;
            for key in self.list(Self::field)? {
                let mut columns = columns.iter_mut();
                columns.find(|column| column.name == key.name)?.kind |= kind::KEY;
            }
            self.needs_sign(")")?;
            let is_held = self.takes("HOLD");
            return Some(Query::Create {
                table,
                columns,
                is_held,
            });
        }
        if self.takes("DROP") {
            self.needs("TABLE")?;
            return Some(Query::Drop(self.name()?));
        }
        self.needs("ALTER")?;
        self.needs("TABLE")?;
        let table = self.name()?;
        if self.takes("ADD") {
            return Some(Query::Add(table, self.column()?));
        }
        let holds = self.takes("HOLD");
        if !holds {
            self.needs("FREE")?;
        }
        Some(Query::Hold(table, holds))
    }
}

pub fn parse(text: &str) -> Answer<Query> {
    let parsed = tokens(text).and_then(|tokens| {
        let mut parser = Parser {
            tokens: tokens.into_iter().peekable(),
            given: 0,
        };
        let query = parser.query()?;
        parser.sign(";");
        parser.tokens.next().is_none().then_some(query)
    });
    parsed.ok_or(error::BAD_QUERY_SYNTAX)
}
