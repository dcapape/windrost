//! Moverse por el texto de unidad en unidad: letras, palabras, frases, párrafos, líneas…

use super::{E_INVALIDARG, E_NOTIMPL};
use crate::input::Unit;
use crate::rich::Rich;
use crate::words;

/// `tomCharacter` y las demás.
pub mod unit {
    pub const CHARACTER: i32 = 1;
    pub const WORD: i32 = 2;
    pub const SENTENCE: i32 = 3;
    pub const PARAGRAPH: i32 = 4;
    pub const LINE: i32 = 5;
    pub const STORY: i32 = 6;
    pub const SCREEN: i32 = 7;
    pub const WINDOW: i32 = 11;
    pub const LETTERS: i32 = 13;
    pub const PARAGRAPHS: i32 = 14;
}
/// Lo que el control no tiene: filas, celdas, tablas y objetos.
const MISSING: [i32; 4] = [10, 12, 15, 16];

fn is_space(unit: u16) -> bool {
    matches!(unit, 0x09..=0x0D) || words::is_white(unit)
}

impl Rich {
    /// Dónde empieza y acaba la unidad en la que está una letra. `None` si no hay ninguna.
    pub fn unit(&self, unit: i32, at: usize) -> Result<Option<(usize, usize)>, i32> {
        let document = &self.document;
        let text = document.text();
        let whole = (0, text.len());
        Ok(Some(match unit {
            unit::CHARACTER => {
                // Las dos mitades de una letra van juntas.
                let start = document.before((at + 1).min(text.len()));
                (start, document.after(start))
            }
            unit::WORD => self.unit_at(Unit::Word, at, false),
            unit::SENTENCE => self.sentence(at),
            unit::PARAGRAPH => self.unit_at(Unit::Paragraph, at, false),
            unit::LINE => self.unit_at(Unit::Line, at, false),
            unit::STORY => whole,
            unit::LETTERS => document.run(at),
            unit::PARAGRAPHS => {
                let index = document.paragraph_of(at);
                let format = document.paragraph(index);
                let is_same = |&other: &usize| document.paragraph(other) == format;
                let before = (0..index).rev().take_while(is_same).count();
                let after = (index + 1..document.paragraph_count()).take_while(is_same);
                (
                    document.paragraph_start(index - before),
                    document.paragraph_end(index + after.count()),
                )
            }
            _ if MISSING.contains(&unit) => return Ok(None),
            _ => return Err(E_NOTIMPL),
        }))
    }

    /// Una frase acaba en un punto, o en `?` o `!`, con los blancos que lleve detrás.
    fn sentence(&self, at: usize) -> (usize, usize) {
        let text = self.document.text();
        let is_start = |place: usize| {
            let spaces = text[..place].iter().rev();
            let spaces = spaces.take_while(|&&unit| is_space(unit)).count();
            let last = (place - spaces).checked_sub(1).map(|last| text[last]);
            spaces > 0
                && !is_space(text[place])
                && last.is_some_and(|last| b".?!".map(u16::from).contains(&last))
        };
        let start = (1..=at).rev().find(|&place| is_start(place));
        let end = (at + 1..text.len()).find(|&place| is_start(place));
        (start.unwrap_or(0), end.unwrap_or(text.len()))
    }

    /// Si lo de antes de una letra acaba en un punto. Con `?` y `!` no se pone mayúscula.
    pub fn follows_stop(&self, at: usize) -> bool {
        let before = self.document.text()[..at].iter().rev();
        let last = before.copied().find(|&unit| !is_space(unit));
        last.is_none_or(|last| last == u16::from(b'.'))
    }

    /// Avanza o retrocede unas unidades, sin pasar de un sitio. Dice hasta dónde llega y
    /// cuántas ha pasado.
    pub fn walk(
        &self,
        unit: i32,
        from: usize,
        count: i32,
        most: usize,
    ) -> Result<(usize, i32), i32> {
        let (mut at, mut passed) = (from, 0);
        while passed != count {
            if count > 0 {
                if at >= most {
                    break;
                }
                let Some((_, end)) = self.unit(unit, at)? else {
                    break;
                };
                at = end.min(most);
                passed += 1;
            } else {
                if at == 0 {
                    // Aunque no haya sitio, dice si la unidad no se conoce.
                    self.unit(unit, 0)?;
                    break;
                }
                let Some((start, _)) = self.unit(unit, at - 1)? else {
                    break;
                };
                at = start;
                passed -= 1;
            }
        }
        Ok((at, passed))
    }

    /// Si en un sitio empieza una unidad.
    pub fn starts_unit(&self, unit: i32, at: usize) -> Result<bool, i32> {
        Ok(match self.unit(unit, at.min(self.document.length()))? {
            Some((start, end)) => at == start || at == end,
            None => true,
        })
    }

    /// Qué número tiene la unidad en la que está una letra, desde uno.
    pub fn unit_number(&self, unit: i32, at: usize) -> Result<i32, i32> {
        if unit == unit::CHARACTER {
            return Ok(at as i32 + 1);
        }
        let (mut place, mut number) = (0, 0);
        while place <= at {
            let Some((_, end)) = self.unit(unit, place)? else {
                return Ok(0);
            };
            (place, number) = (end, number + 1);
        }
        Ok(number)
    }

    /// La unidad de un número. Los negativos cuentan desde el final.
    pub fn unit_of_number(&self, unit: i32, index: i32) -> Result<(usize, usize), i32> {
        let last = self.document.length();
        if index == 0 {
            return Err(E_INVALIDARG);
        }
        let (start, wanted) = match index {
            1.. => (0, index - 1),
            _ => match self.unit(unit, last)? {
                Some((start, _)) => (start, index + 1),
                None => return Err(E_INVALIDARG),
            },
        };
        let (at, passed) = self.walk(unit, start, wanted, last)?;
        // Lo que hay detrás de la última no es otra.
        let is_last = passed > 0 && self.unit(unit, at)?.is_none_or(|(from, _)| from != at);
        if passed != wanted || is_last {
            return Err(E_INVALIDARG);
        }
        match self.unit(unit, at)? {
            Some(place) => Ok(place),
            None if index == 1 => Ok((0, 0)),
            None => Err(E_INVALIDARG),
        }
    }
}
