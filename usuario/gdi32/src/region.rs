//! Regiones: listas de rectángulos que no se tocan entre sí.

use crate::objects::{Object, table};
use crate::{Bool, FALSE, INVALID_HANDLE, Point, TRUE, fail};
use alloc::vec::Vec;
use comun::window::Rect;

const ERROR: i32 = 0;
const NULL: i32 = 1;
const SIMPLE: i32 = 2;
const COMPLEX: i32 = 3;

#[derive(Clone, Default)]
pub struct Region(pub Vec<Rect>);

/// Añade lo que queda de `area` tras quitarle `hole`.
fn subtract(area: &Rect, hole: &Rect, rest: &mut Vec<Rect>) {
    let common = area.intersect(hole);
    if common.is_empty() {
        rest.push(*area);
        return;
    }
    let parts = [
        Rect::new(area.left, area.top, area.right, common.top),
        Rect::new(area.left, common.top, common.left, common.bottom),
        Rect::new(common.right, common.top, area.right, common.bottom),
        Rect::new(area.left, common.bottom, area.right, area.bottom),
    ];
    rest.extend(parts.iter().filter(|part| !part.is_empty()));
}

impl Region {
    pub fn rectangle(area: Rect) -> Self {
        // Los bordes pueden venir al revés.
        let area = Rect::new(
            area.left.min(area.right),
            area.top.min(area.bottom),
            area.left.max(area.right),
            area.top.max(area.bottom),
        );
        Self(if area.is_empty() {
            Vec::new()
        } else {
            alloc::vec![area]
        })
    }

    pub fn bounds(&self) -> Rect {
        self.0.iter().fold(Rect::default(), |all, r| all.union(r))
    }

    pub fn intersect(&self, other: &Self) -> Self {
        let pairs = self
            .0
            .iter()
            .flat_map(|a| other.0.iter().map(|b| a.intersect(b)));
        Self(pairs.filter(|area| !area.is_empty()).collect())
    }

    pub fn subtract(&self, other: &Self) -> Self {
        let mut left = self.0.clone();
        for hole in &other.0 {
            let mut rest = Vec::with_capacity(left.len());
            left.iter().for_each(|area| subtract(area, hole, &mut rest));
            left = rest;
        }
        Self(left)
    }

    pub fn union(&self, other: &Self) -> Self {
        let mut all = self.subtract(other);
        all.0.extend(&other.0);
        // Si entre todos llenan el contorno, es un solo rectángulo.
        let bounds = all.bounds();
        let area = |r: &Rect| r.width() as i64 * r.height() as i64;
        if all.0.iter().map(area).sum::<i64>() == area(&bounds) {
            return Self::rectangle(bounds);
        }
        all
    }

    pub fn offset(&self, x: i32, y: i32) -> Self {
        Self(self.0.iter().map(|area| area.offset(x, y)).collect())
    }

    /// Lo que devuelven las funciones de Windows sobre una región.
    pub fn complexity(&self) -> i32 {
        match self.0.len() {
            0 => NULL,
            1 => SIMPLE,
            _ => COMPLEX,
        }
    }

    pub fn contains(&self, x: i32, y: i32) -> bool {
        self.0.iter().any(|area| area.contains(x, y))
    }

    /// Una por filas: para cada una, dónde empieza y dónde acaba.
    pub fn rows(top: i32, spans: impl Iterator<Item = (i32, i32)>) -> Self {
        let mut areas: Vec<Rect> = Vec::new();
        for (row, (left, right)) in (top..).zip(spans) {
            if left >= right {
                continue;
            }
            match areas.last_mut() {
                Some(last) if last.bottom == row && (last.left, last.right) == (left, right) => {
                    last.bottom += 1;
                }
                _ => areas.push(Rect::new(left, row, right, row + 1)),
            }
        }
        Self(areas)
    }
}

pub fn add(region: Region) -> u64 {
    table().add(Object::Region(region))
}

#[unsafe(no_mangle)]
pub extern "system" fn CreateRectRgn(left: i32, top: i32, right: i32, bottom: i32) -> u64 {
    add(Region::rectangle(Rect::new(left, top, right, bottom)))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateRectRgnIndirect(area: *const Rect) -> u64 {
    add(Region::rectangle(unsafe { *area }))
}

#[unsafe(no_mangle)]
pub extern "system" fn CreateEllipticRgn(left: i32, top: i32, right: i32, bottom: i32) -> u64 {
    add(crate::draw::ellipse(Rect::new(left, top, right, bottom)))
}

#[unsafe(no_mangle)]
pub extern "system" fn CreateRoundRectRgn(
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
    width: i32,
    height: i32,
) -> u64 {
    // A diferencia de `RoundRect`, no incluye el borde derecho ni el de abajo.
    let area = Rect::new(left, top, right - 1, bottom - 1);
    add(crate::draw::rounded(area, width, height))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreatePolygonRgn(points: *const Point, count: i32, mode: i32) -> u64 {
    const WINDING: i32 = 2;
    let points = unsafe { core::slice::from_raw_parts(points, count.max(0) as usize) };
    add(crate::draw::polygon(points, mode == WINDING))
}

#[unsafe(no_mangle)]
pub extern "system" fn SetRectRgn(
    region: u64,
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
) -> Bool {
    match table().get_mut(region) {
        Some(Object::Region(region)) => {
            *region = Region::rectangle(Rect::new(left, top, right, bottom));
            TRUE
        }
        _ => fail(INVALID_HANDLE),
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn CombineRgn(target: u64, first: u64, second: u64, mode: i32) -> i32 {
    const COPY: i32 = 5;
    let mut table = table();
    let Some(a) = table.region(first) else {
        return ERROR;
    };
    let result = if mode == COPY {
        a.clone()
    } else {
        let Some(b) = table.region(second) else {
            return ERROR;
        };
        match mode {
            1 => a.intersect(b),
            2 => a.union(b),
            3 => a.subtract(b).union(&b.subtract(a)),
            4 => a.subtract(b),
            _ => return ERROR,
        }
    };
    let complexity = result.complexity();
    match table.get_mut(target) {
        Some(Object::Region(region)) => *region = result,
        _ => return ERROR,
    }
    complexity
}

#[unsafe(no_mangle)]
pub extern "system" fn OffsetRgn(region: u64, x: i32, y: i32) -> i32 {
    match table().get_mut(region) {
        Some(Object::Region(region)) => {
            *region = region.offset(x, y);
            region.complexity()
        }
        _ => ERROR,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetRgnBox(region: u64, area: *mut Rect) -> i32 {
    match table().region(region) {
        Some(region) => {
            unsafe { *area = region.bounds() };
            region.complexity()
        }
        None => ERROR,
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn EqualRgn(first: u64, second: u64) -> Bool {
    let table = table();
    match (table.region(first), table.region(second)) {
        (Some(a), Some(b)) => (a.subtract(b).0.is_empty() && b.subtract(a).0.is_empty()) as Bool,
        _ => ERROR,
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn PtInRegion(region: u64, x: i32, y: i32) -> Bool {
    table().region(region).is_some_and(|r| r.contains(x, y)) as Bool
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RectInRegion(region: u64, area: *const Rect) -> Bool {
    let area = Region::rectangle(unsafe { *area });
    let table = table();
    let region = table.region(region);
    region.is_some_and(|region| !region.intersect(&area).0.is_empty()) as Bool
}

fn with_clip(context: u64, change: impl FnOnce(&Region, (i32, i32)) -> Region) -> i32 {
    let mut table = table();
    let Some(context) = table.context(context) else {
        return ERROR;
    };
    let origin = context.offset();
    let clip = match &context.state.clip {
        Some(clip) => clip.clone(),
        None => Region::rectangle(context.area.offset(-context.area.left, -context.area.top)),
    };
    let clip = change(&clip, origin);
    context.select_clip(Some(clip))
}

#[unsafe(no_mangle)]
pub extern "system" fn IntersectClipRect(
    context: u64,
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
) -> i32 {
    let area = Region::rectangle(Rect::new(left, top, right, bottom));
    with_clip(context, |clip, (x, y)| clip.intersect(&area.offset(x, y)))
}

#[unsafe(no_mangle)]
pub extern "system" fn ExcludeClipRect(
    context: u64,
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
) -> i32 {
    let area = Region::rectangle(Rect::new(left, top, right, bottom));
    with_clip(context, |clip, (x, y)| clip.subtract(&area.offset(x, y)))
}

#[unsafe(no_mangle)]
pub extern "system" fn SelectClipRgn(context: u64, region: u64) -> i32 {
    ExtSelectClipRgn(context, region, 5)
}

#[unsafe(no_mangle)]
pub extern "system" fn ExtSelectClipRgn(context: u64, region: u64, mode: i32) -> i32 {
    const COPY: i32 = 5;
    if region == 0 {
        return match table().context(context) {
            Some(context) if mode == COPY => {
                context.select_clip(None);
                SIMPLE
            }
            _ => ERROR,
        };
    }
    let Some(region) = table().region(region).cloned() else {
        return ERROR;
    };
    with_clip(context, |clip, _| match mode {
        1 => clip.intersect(&region),
        2 => clip.union(&region),
        3 => clip.subtract(&region).union(&region.subtract(clip)),
        4 => clip.subtract(&region),
        _ => region,
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetClipBox(context: u64, area: *mut Rect) -> i32 {
    let mut table = table();
    let Some(context) = table.context(context) else {
        return ERROR;
    };
    let (x, y) = context.origin();
    let visible = Region(context.visible());
    unsafe { *area = visible.bounds().offset(-x, -y) };
    visible.complexity()
}

#[unsafe(no_mangle)]
pub extern "system" fn GetClipRgn(context: u64, target: u64) -> i32 {
    let mut table = table();
    let clip = match table.context(context) {
        Some(context) => context.state.clip.clone(),
        None => return -1,
    };
    match (clip, table.get_mut(target)) {
        (Some(clip), Some(Object::Region(region))) => {
            *region = clip;
            1
        }
        (None, _) => 0,
        _ => -1,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RectVisible(context: u64, area: *const Rect) -> Bool {
    let mut table = table();
    let Some(context) = table.context(context) else {
        return ERROR;
    };
    let (x, y) = context.origin();
    let area = unsafe { *area }.offset(x, y);
    let visible = context.visible();
    visible.iter().any(|part| !part.intersect(&area).is_empty()) as Bool
}

#[unsafe(no_mangle)]
pub extern "system" fn PtVisible(context: u64, x: i32, y: i32) -> Bool {
    let mut table = table();
    let Some(context) = table.context(context) else {
        return FALSE;
    };
    let origin = context.origin();
    let visible = Region(context.visible());
    visible.contains(x + origin.0, y + origin.1) as Bool
}
