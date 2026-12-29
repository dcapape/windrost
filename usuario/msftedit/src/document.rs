//! The text with its formatting, and the changes that can be undone.
//!
//! Paragraphs end in a single `\r`, including the last one, which is always there and cannot be
//! deleted. Character formatting goes in consecutive runs, and paragraph formatting, in a list with
//! where each one starts.

use crate::format::{Letter, Paragraph};
use alloc::rc::Rc;
use alloc::vec::Vec;

/// End of a paragraph.
pub const END: u16 = 0x0D;
pub const FEED: u16 = 0x0A;
/// Line break inside a paragraph.
pub const LINE: u16 = 0x0B;
pub const TAB: u16 = 0x09;

pub fn is_high(unit: u16) -> bool {
    (0xD800..0xDC00).contains(&unit)
}

pub fn is_low(unit: u16) -> bool {
    (0xDC00..0xE000).contains(&unit)
}

/// A loose piece of text, with its formatting.
#[derive(Clone)]
pub struct Piece {
    pub text: Vec<u16>,
    /// How long each run of identical characters is.
    pub letters: Vec<(usize, Letter)>,
    /// That of each paragraph it touches, so there is one more than paragraph ends.
    pub paragraphs: Vec<Rc<Paragraph>>,
}

impl Piece {
    pub fn breaks(&self) -> usize {
        self.text.iter().filter(|&&unit| unit == END).count()
    }
}

pub struct Document {
    text: Vec<u16>,
    letters: Vec<(usize, Letter)>,
    paragraphs: Vec<(usize, Rc<Paragraph>)>,
}

impl Document {
    pub fn new(letter: Letter, paragraph: Rc<Paragraph>) -> Self {
        Self {
            text: alloc::vec![END],
            letters: alloc::vec![(0, letter)],
            paragraphs: alloc::vec![(0, paragraph)],
        }
    }

    /// Everything, with the last paragraph end.
    pub fn text(&self) -> &[u16] {
        &self.text
    }

    /// Its length without the last paragraph end.
    pub fn length(&self) -> usize {
        self.text.len() - 1
    }

    // Letras.

    fn run_of(&self, at: usize) -> usize {
        self.letters.partition_point(|run| run.0 <= at).max(1) - 1
    }

    pub fn letter(&self, at: usize) -> Letter {
        self.letters[self.run_of(at)].1
    }

    /// The run of identical characters that a position is in.
    pub fn run(&self, at: usize) -> (usize, usize) {
        let index = self.run_of(at);
        let next = self.letters.get(index + 1);
        (
            self.letters[index].0,
            next.map_or(self.text.len(), |next| next.0),
        )
    }

    /// The runs of identical characters between two positions.
    pub fn letters(
        &self,
        from: usize,
        to: usize,
    ) -> impl Iterator<Item = (usize, usize, Letter)> + '_ {
        let first = self.run_of(from);
        let ends = self.letters[first + 1..].iter().map(|run| run.0);
        let ends = ends.chain([self.text.len()]);
        let runs = self.letters[first..].iter().zip(ends);
        runs.map(move |(run, end)| (run.0.max(from), end.min(to), run.1))
            .take_while(|run| run.0 < run.1)
    }

    // Paragraphs.

    pub fn paragraph_count(&self) -> usize {
        self.paragraphs.len()
    }

    pub fn paragraph_of(&self, at: usize) -> usize {
        self.paragraphs.partition_point(|p| p.0 <= at).max(1) - 1
    }

    pub fn paragraph(&self, index: usize) -> &Rc<Paragraph> {
        &self.paragraphs[index].1
    }

    pub fn paragraph_start(&self, index: usize) -> usize {
        self.paragraphs[index].0
    }

    /// Where it ends, including its end mark.
    pub fn paragraph_end(&self, index: usize) -> usize {
        let next = self.paragraphs.get(index + 1);
        next.map_or(self.text.len(), |next| next.0)
    }

    pub fn starts_paragraph(&self, at: usize) -> bool {
        at == 0 || self.text[at - 1] == END
    }

    // Changes. Each one returns what was there.

    pub fn piece(&self, from: usize, to: usize) -> Piece {
        let paragraphs = self.paragraph_of(from)..=self.paragraph_of(to);
        Piece {
            text: self.text[from..to].to_vec(),
            letters: self.letters(from, to).map(|(a, b, l)| (b - a, l)).collect(),
            paragraphs: self.paragraphs[paragraphs]
                .iter()
                .map(|p| p.1.clone())
                .collect(),
        }
    }

    /// Puts a piece where there was another.
    pub fn swap(&mut self, at: usize, length: usize, new: Piece) -> Piece {
        let end = at + length;
        let old = self.piece(at, end);
        let moved = |place: usize| place - length + new.text.len();

        let (first, last) = (self.paragraph_of(at), self.paragraph_of(end));
        for paragraph in &mut self.paragraphs[last + 1..] {
            paragraph.0 = moved(paragraph.0);
        }
        let breaks = new.text.iter().enumerate();
        let breaks = breaks.filter(|&(_, &unit)| unit == END);
        let starts = breaks.map(|(index, _)| at + index + 1);
        let starts: Vec<usize> = [self.paragraphs[first].0]
            .into_iter()
            .chain(starts)
            .collect();
        let formats = new.paragraphs.into_iter();
        self.paragraphs
            .splice(first..=last, starts.into_iter().zip(formats));

        self.replace_letters(at, length, new.letters);
        self.text.splice(at..end, new.text);
        old
    }

    /// Replaces the character runs of a place with others, which may have a different length.
    fn replace_letters(&mut self, at: usize, length: usize, new: Vec<(usize, Letter)>) {
        let end = at + length;
        let after = self.letter(end);
        let from = self.letters.partition_point(|run| run.0 < at);
        let to = self.letters.partition_point(|run| run.0 <= end);
        let mut place = at;
        let mut runs = Vec::with_capacity(new.len() + 1);
        for (count, letter) in new {
            if count > 0 {
                runs.push((place, letter));
                place += count;
            }
        }
        for run in &mut self.letters[to..] {
            run.0 = run.0 - end + place;
        }
        runs.push((place, after));
        // Without two identical ones in a row.
        let mut before = from.checked_sub(1).map(|index| self.letters[index].1);
        runs.retain(|run| before.replace(run.1) != Some(run.1));
        let is_repeated = self
            .letters
            .get(to)
            .is_some_and(|next| Some(next.1) == before);
        self.letters.splice(from..to + is_repeated as usize, runs);
    }

    pub fn set_letters(&mut self, at: usize, new: Vec<(usize, Letter)>) -> Vec<(usize, Letter)> {
        let length = new.iter().map(|run| run.0).sum::<usize>();
        let old = self.letters(at, at + length);
        let old = old.map(|(from, to, letter)| (to - from, letter)).collect();
        // The last paragraph end also has a character format, and there is nothing behind it.
        if at + length == self.text.len() {
            let from = self.letters.partition_point(|run| run.0 < at);
            let mut place = at;
            self.letters.truncate(from);
            for (count, letter) in new {
                if self.letters.last().map(|run| run.1) != Some(letter) {
                    self.letters.push((place, letter));
                }
                place += count;
            }
        } else {
            self.replace_letters(at, length, new);
        }
        old
    }

    /// Changes the characters of a place with a function.
    pub fn change_letters(
        &mut self,
        from: usize,
        to: usize,
        change: impl Fn(&mut Letter),
    ) -> Vec<(usize, Letter)> {
        let new = self.letters(from, to).map(|(from, to, mut letter)| {
            change(&mut letter);
            (to - from, letter)
        });
        let new = new.collect();
        self.set_letters(from, new)
    }

    pub fn set_paragraphs(&mut self, first: usize, new: Vec<Rc<Paragraph>>) -> Vec<Rc<Paragraph>> {
        let places = self.paragraphs[first..].iter_mut();
        places
            .zip(new)
            .map(|(place, new)| core::mem::replace(&mut place.1, new))
            .collect()
    }

    // Movimiento.

    pub fn before(&self, at: usize) -> usize {
        match at {
            0 => 0,
            2.. if is_low(self.text[at - 1]) && is_high(self.text[at - 2]) => at - 2,
            _ => at - 1,
        }
    }

    /// It may reach past the last paragraph end.
    pub fn after(&self, at: usize) -> usize {
        match self.text[at..] {
            [] => at,
            [first, second, ..] if is_high(first) && is_low(second) => at + 2,
            _ => at + 1,
        }
    }

    pub fn is_hidden(&self, at: usize) -> bool {
        self.letter(at).has(crate::format::effect::HIDDEN)
    }
}

// Deshacer.

pub type Selection = (usize, usize);

/// A change, with what has to be put back to remove it.
pub enum Change {
    /// At `at` there are `length` units where the piece was.
    Text {
        at: usize,
        length: usize,
        piece: Piece,
    },
    Letters {
        at: usize,
        letters: Vec<(usize, Letter)>,
    },
    Paragraphs {
        first: usize,
        formats: Vec<Rc<Paragraph>>,
    },
}

impl Change {
    /// If it changes the length of the text: where, what it removes and what it puts in.
    pub fn moved(&self) -> Option<(usize, usize, usize)> {
        match self {
            Self::Text { at, length, piece } => Some((*at, *length, piece.text.len())),
            _ => None,
        }
    }

    /// Does it and returns the opposite.
    pub fn apply(self, document: &mut Document) -> Self {
        match self {
            Self::Text { at, length, piece } => {
                let new = piece.text.len();
                let piece = document.swap(at, length, piece);
                let length = new;
                Self::Text { at, length, piece }
            }
            Self::Letters { at, letters } => Self::Letters {
                at,
                letters: document.set_letters(at, letters),
            },
            Self::Paragraphs { first, formats } => Self::Paragraphs {
                first,
                formats: document.set_paragraphs(first, formats),
            },
        }
    }
}

/// What is being done. Consecutive actions of the same type are undone at once.
#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Typing,
    Backspace,
    Delete,
    Cut,
    Paste,
    /// Dragged with the mouse.
    Drop,
    /// Text that the program puts in without removing anything.
    Insert,
    Other,
}

impl Kind {
    /// `UNDONAMEID`.
    fn name(self) -> u64 {
        match self {
            Self::Other => 0,
            Self::Typing | Self::Backspace | Self::Insert => 1,
            Self::Delete => 2,
            Self::Drop => 3,
            Self::Cut => 4,
            Self::Paste => 5,
        }
    }
}

pub struct Step {
    pub changes: Vec<Change>,
    pub kind: Kind,
    /// The selection before and after.
    pub before: Selection,
    pub after: Selection,
}

/// Whether what is done is recorded.
#[derive(Clone, Copy, PartialEq)]
pub enum Keeping {
    On,
    /// For a while, as the program does its own thing.
    Suspended,
    Off,
}

pub struct History {
    past: Vec<Step>,
    future: Vec<Step>,
    limit: usize,
    pub keeping: Keeping,
    /// What is being joined into a single change, and whether there is already something.
    group: Option<bool>,
    /// The next one can be joined with the last one.
    open: bool,
}

impl History {
    pub fn new() -> Self {
        Self {
            past: Vec::new(),
            future: Vec::new(),
            limit: 100,
            keeping: Keeping::On,
            group: None,
            open: false,
        }
    }

    pub fn close(&mut self) {
        self.open = false;
    }

    pub fn forget(&mut self) {
        self.past.clear();
        self.future.clear();
        self.open = false;
    }

    pub fn set_limit(&mut self, limit: usize) {
        self.limit = limit;
        self.future.clear();
        self.trim();
    }

    fn trim(&mut self) {
        let extra = self.past.len().saturating_sub(self.limit);
        self.past.drain(..extra);
    }

    pub fn can_undo(&self) -> bool {
        !self.past.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.future.is_empty()
    }

    pub fn undo_name(&self) -> u64 {
        self.past.last().map_or(0, |step| step.kind.name())
    }

    pub fn redo_name(&self) -> u64 {
        self.future.last().map_or(0, |step| step.kind.name())
    }

    /// Whatever is done until `end_group` is undone at once.
    pub fn start_group(&mut self) {
        self.group = Some(false);
        self.open = false;
    }

    pub fn is_grouped(&self) -> bool {
        self.group.is_some()
    }

    pub fn end_group(&mut self) {
        self.group = None;
        self.open = false;
    }

    /// Adds some changes to the last ones.
    fn join(&mut self, step: Step) {
        self.open = false;
        if let Some(last) = self.past.last_mut() {
            last.changes.extend(step.changes);
            if last.kind != Kind::Drop || step.kind != Kind::Drop {
                last.kind = Kind::Other;
            }
            last.after = step.after;
        }
    }

    pub fn record(&mut self, step: Step) {
        self.future.clear();
        match self.keeping {
            Keeping::On => {}
            Keeping::Off => return,
            Keeping::Suspended => {
                // It goes with the last one, which otherwise would no longer match the text.
                self.join(step);
                return;
            }
        }
        if let Some(is_started) = &mut self.group
            && core::mem::replace(is_started, true)
            && !self.past.is_empty()
        {
            self.join(step);
            return;
        }
        let was_open = core::mem::replace(&mut self.open, true);
        if was_open
            && let Some(last) = self.past.last_mut()
            && last.kind == step.kind
            && last.join(&step)
        {
            last.after = step.after;
            return;
        }
        self.past.push(step);
        self.trim();
    }

    pub fn undo(
        &mut self,
        document: &mut Document,
        moved: &mut dyn FnMut((usize, usize, usize)),
    ) -> Option<Selection> {
        let step = self.past.pop()?.reverse(document, moved);
        let selection = step.before;
        self.future.push(step);
        self.open = false;
        Some(selection)
    }

    pub fn redo(
        &mut self,
        document: &mut Document,
        moved: &mut dyn FnMut((usize, usize, usize)),
    ) -> Option<Selection> {
        let step = self.future.pop()?.reverse(document, moved);
        let selection = step.after;
        self.past.push(step);
        self.open = false;
        Some(selection)
    }
}

impl Step {
    fn reverse(
        self,
        document: &mut Document,
        moved: &mut dyn FnMut((usize, usize, usize)),
    ) -> Self {
        let changes = self.changes.into_iter().rev();
        let undo = |change: Change| {
            change.moved().into_iter().for_each(&mut *moved);
            change.apply(document)
        };
        Self {
            changes: changes.map(undo).collect(),
            ..self
        }
    }

    /// Joins another text change that goes right after, or right before if it is a backspace.
    fn join(&mut self, next: &Self) -> bool {
        let ([Change::Text { at, length, piece }], [new]) =
            (&mut self.changes[..], &next.changes[..])
        else {
            return false;
        };
        let Change::Text {
            at: new_at,
            length: new_length,
            piece: new_piece,
        } = new
        else {
            return false;
        };
        match self.kind {
            Kind::Typing if new_piece.text.is_empty() && *new_at == *at + *length => {
                *length += new_length;
                true
            }
            Kind::Backspace if *new_length == 0 && *new_at + new_piece.text.len() == *at => {
                let mut whole = new_piece.clone();
                // The paragraph in which they join is the one that was already stored.
                whole.paragraphs.pop();
                whole.text.append(&mut piece.text);
                whole.letters.append(&mut piece.letters);
                whole.paragraphs.append(&mut piece.paragraphs);
                (*at, *piece) = (*new_at, whole);
                true
            }
            _ => false,
        }
    }
}
