//! `ImageAttributes`: what is changed in the colors of an image when drawing it, and what there is
//! beyond its edge.

use crate::bitmap::{Image, Palette};
use crate::surface::ARGB;
use crate::{Failure, Result, WholeRect, api, at, discard, give, list};
use alloc::vec::Vec;

/// `ColorMatrix`: red, green, blue, alpha and a one, by rows.
type Mixer = [[f32; 5]; 5];

/// What is done to the colors, in this order.
#[derive(Clone, Default)]
struct Changes {
    /// While it is set, nothing is done.
    is_off: bool,
    replaced: Vec<[u32; 2]>,
    /// Between these two colors, it becomes transparent.
    keys: Option<(u32, u32)>,
    mixer: Option<Mixer>,
    /// For the grays, if they have their own or do not change.
    grays: Option<Option<Mixer>>,
    threshold: Option<f32>,
    gamma: Option<f32>,
    /// `ColorChannelFlags`: only one of the four inks.
    ink: Option<i32>,
}

impl Changes {
    fn is_any(&self) -> bool {
        let Self {
            is_off,
            keys,
            replaced,
            mixer,
            threshold,
            gamma,
            ink,
            ..
        } = self;
        let has_some = mixer.is_some() || threshold.is_some() || gamma.is_some();
        !is_off && (has_some || keys.is_some() || !replaced.is_empty() || ink.is_some())
    }

    fn color(&self, color: u32) -> u32 {
        let bytes = |color: u32| color.to_be_bytes();
        let mut color = color;
        if let Some([_, new]) = self.replaced.iter().find(|[old, _]| *old == color) {
            color = *new;
        }
        if let Some((low, high)) = self.keys {
            let within = |at: usize| (bytes(low)[at]..=bytes(high)[at]).contains(&bytes(color)[at]);
            if (1..4).all(within) {
                return 0;
            }
        }
        let [alpha, red, green, blue] = bytes(color);
        let mut parts = [red, green, blue, alpha].map(|part| part as f32 / 255.0);
        let mixer = match self.grays {
            Some(own) if red == green && green == blue => own,
            _ => self.mixer,
        };
        if let Some(mixer) = mixer {
            let [red, green, blue, alpha] = parts;
            let from = [red, green, blue, alpha, 1.0];
            parts = core::array::from_fn(|to| {
                let sum: f32 = from
                    .iter()
                    .zip(&mixer)
                    .map(|(part, row)| part * row[to])
                    .sum();
                sum.clamp(0.0, 1.0)
            });
        }
        if let Some(threshold) = self.threshold {
            for part in &mut parts[..3] {
                *part = if *part >= threshold { 1.0 } else { 0.0 };
            }
        }
        if let Some(gamma) = self.gamma {
            for part in &mut parts[..3] {
                *part = libm::powf(*part, gamma);
            }
        }
        if let Some(ink) = self.ink {
            let [red, green, blue, _] = parts;
            let black = 1.0 - red.max(green).max(blue);
            let amount = match ink {
                0 => 1.0 - red,
                1 => 1.0 - green,
                2 => 1.0 - blue,
                _ => black,
            };
            let amount = if ink < 3 { amount - black } else { amount };
            parts[..3].fill(1.0 - amount);
        }
        let [red, green, blue, alpha] = parts.map(|part| (part * 255.0 + 0.5) as u8);
        u32::from_be_bytes([alpha, red, green, blue])
    }
}

/// `ColorAdjustType`, without the one for counting.
const KINDS: usize = 5;
const ALL: usize = 0;
pub const BITMAP: usize = 1;
pub const BRUSH: usize = 2;

#[derive(Clone)]
pub struct Attributes {
    pub wrap: i32,
    pub color: u32,
    changes: [Changes; KINDS],
}

pub const CLAMP: i32 = 4;

impl Attributes {
    pub fn new() -> Self {
        Self {
            wrap: CLAMP,
            color: 0,
            changes: Default::default(),
        }
    }

    pub fn wrapping(wrap: i32) -> Result<Self> {
        let mut attributes = Self::new();
        attributes.set_wrap(wrap)?;
        Ok(attributes)
    }

    pub fn only_wrap(&self) -> Self {
        Self {
            wrap: self.wrap,
            color: self.color,
            ..Self::new()
        }
    }

    /// Nothing is seen beyond the edge.
    pub fn is_usual(&self) -> bool {
        self.wrap == CLAMP && self.color == 0
    }

    pub fn set_wrap(&mut self, wrap: i32) -> Result {
        if !(0..=CLAMP).contains(&wrap) {
            return Err(Failure::InvalidParameter);
        }
        self.wrap = wrap;
        Ok(())
    }

    /// Those of a kind, or the ones that are for all if it has none.
    fn of(&self, kind: usize) -> Option<&Changes> {
        let own = &self.changes[kind];
        if own.is_off {
            return None;
        }
        [own, &self.changes[ALL]]
            .into_iter()
            .find(|changes| changes.is_any())
    }

    pub fn has_changes(&self, kind: usize) -> bool {
        self.of(kind).is_some()
    }

    /// The image with its colors changed, or nothing if they do not change.
    pub fn changed(&self, image: &Image, kind: usize) -> Result<Option<Image>> {
        let Some(changes) = self.of(kind) else {
            return Ok(None);
        };
        let mut copy = Image::new(image.width, image.height, ARGB)?;
        copy.density = image.density;
        // Colors are often repeated.
        let mut last = (0, changes.color(0));
        for y in 0..image.height {
            for (x, color) in image.row(y).enumerate() {
                if color != last.0 {
                    last = (color, changes.color(color));
                }
                copy.set(x as i32, y, last.1);
            }
        }
        Ok(Some(copy))
    }

    /// A piece of an image, with the changes for brushes.
    pub fn applied(&self, image: &Image, part: WholeRect) -> Result<Image> {
        let part = image.copy(part, image.format)?;
        Ok(self.changed(&part, BRUSH)?.unwrap_or(part))
    }

    /// The point of the image that stands in for another one outside it.
    fn place(&self, at: i32, size: i32, is_flipped: bool) -> Option<i32> {
        if (0..size).contains(&at) {
            return Some(at);
        }
        if self.wrap == CLAMP {
            return None;
        }
        let (turn, rest) = (at.div_euclid(size), at.rem_euclid(size));
        Some(match is_flipped && turn & 1 != 0 {
            true => size - 1 - rest,
            false => rest,
        })
    }

    pub fn across(&self, x: i32, width: i32) -> Option<i32> {
        self.place(x, width, matches!(self.wrap, 1 | 3))
    }

    pub fn down(&self, y: i32, height: i32) -> Option<i32> {
        self.place(y, height, matches!(self.wrap, 2 | 3))
    }
}

unsafe fn changes<'a>(attributes: *mut Attributes, kind: i32) -> Result<&'a mut Changes> {
    let attributes = unsafe { at(attributes) }?;
    let kind = usize::try_from(kind).map_err(|_| Failure::InvalidParameter)?;
    attributes
        .changes
        .get_mut(kind)
        .ok_or(Failure::InvalidParameter)
}

api! {
    fn GdipCreateImageAttributes(target: *mut *mut Attributes) {
        give(target, Attributes::new())?;
    }

    fn GdipCloneImageAttributes(attributes: *mut Attributes, target: *mut *mut Attributes) {
        give(target, at(attributes)?.clone())?;
    }

    fn GdipDisposeImageAttributes(attributes: *mut Attributes) {
        discard(attributes)?;
    }

    fn GdipResetImageAttributes(attributes: *mut Attributes, kind: i32) {
        *changes(attributes, kind)? = Changes::default();
    }

    /// Of this kind nothing changes, not even with those that are for all.
    fn GdipSetImageAttributesToIdentity(attributes: *mut Attributes, kind: i32) {
        *changes(attributes, kind)? = Changes { is_off: true, ..Changes::default() };
    }

    fn GdipSetImageAttributesNoOp(attributes: *mut Attributes, kind: i32, is_on: i32) {
        changes(attributes, kind)?.is_off = is_on != 0;
    }

    fn GdipSetImageAttributesWrapMode(
        attributes: *mut Attributes, wrap: i32, color: u32, _clamp: i32,
    ) {
        let attributes = at(attributes)?;
        attributes.set_wrap(wrap)?;
        attributes.color = color;
    }

    fn GdipSetImageAttributesColorMatrix(
        attributes: *mut Attributes, kind: i32, is_on: i32, mixer: *const Mixer,
        grays: *const Mixer, flags: i32,
    ) {
        /// `ColorMatrixFlagsSkipGrays` and `ColorMatrixFlagsAltGray`.
        const SKIP: i32 = 1;
        const OWN: i32 = 2;
        let changes = changes(attributes, kind)?;
        if is_on == 0 {
            (changes.mixer, changes.grays) = (None, None);
            return Ok(());
        }
        let mixer = *mixer.as_ref().ok_or(Failure::InvalidParameter)?;
        let grays = match flags {
            0 => None,
            SKIP => Some(None),
            OWN => Some(Some(*grays.as_ref().ok_or(Failure::InvalidParameter)?)),
            _ => return Err(Failure::InvalidParameter),
        };
        (changes.mixer, changes.grays) = (Some(mixer), grays);
    }

    fn GdipSetImageAttributesThreshold(
        attributes: *mut Attributes, kind: i32, is_on: i32, threshold: f32,
    ) {
        changes(attributes, kind)?.threshold = (is_on != 0).then_some(threshold);
    }

    fn GdipSetImageAttributesGamma(
        attributes: *mut Attributes, kind: i32, is_on: i32, gamma: f32,
    ) {
        if is_on != 0 && gamma <= 0.0 {
            return Err(Failure::InvalidParameter);
        }
        changes(attributes, kind)?.gamma = (is_on != 0).then_some(gamma);
    }

    fn GdipSetImageAttributesColorKeys(
        attributes: *mut Attributes, kind: i32, is_on: i32, low: u32, high: u32,
    ) {
        let (least, most) = (low.to_be_bytes(), high.to_be_bytes());
        if is_on != 0 && (1..4).any(|at| least[at] > most[at]) {
            return Err(Failure::InvalidParameter);
        }
        changes(attributes, kind)?.keys = (is_on != 0).then_some((low, high));
    }

    fn GdipSetImageAttributesOutputChannel(
        attributes: *mut Attributes, kind: i32, is_on: i32, ink: i32,
    ) {
        if is_on != 0 && !(0..4).contains(&ink) {
            return Err(Failure::InvalidParameter);
        }
        changes(attributes, kind)?.ink = (is_on != 0).then_some(ink);
    }

    /// There is no color management: the inks are always calculated in the same way.
    fn GdipSetImageAttributesOutputChannelColorProfile(
        attributes: *mut Attributes, kind: i32, is_on: i32, path: *const u16,
    ) {
        changes(attributes, kind)?;
        if is_on != 0 && path.is_null() {
            return Err(Failure::InvalidParameter);
        }
    }

    fn GdipSetImageAttributesRemapTable(
        attributes: *mut Attributes, kind: i32, is_on: i32, count: u32, map: *const [u32; 2],
    ) {
        let changes = changes(attributes, kind)?;
        changes.replaced.clear();
        if is_on != 0 {
            if count == 0 {
                return Err(Failure::InvalidParameter);
            }
            changes.replaced = list(map, count as i32)?.to_vec();
        }
    }

    fn GdipSetImageAttributesCachedBackground(attributes: *mut Attributes, _is_on: i32) {
        at(attributes)?;
    }

    fn GdipGetImageAttributesAdjustedPalette(
        attributes: *mut Attributes, palette: *mut Palette, kind: i32,
    ) {
        let kind = kind as usize;
        if !(1..KINDS).contains(&kind) {
            return Err(Failure::InvalidParameter);
        }
        let changes = at(attributes)?.of(kind);
        for color in at(palette)?.colors_mut() {
            *color = changes.map_or(*color, |changes| changes.color(*color));
        }
    }
}
