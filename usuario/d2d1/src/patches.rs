//! Gradient meshes (`ID2D1GradientMesh`): patches with curved sides and a color at each corner.

use crate::object::{Object, Table, query};
use crate::owned::Owned;
use crate::picture::{CLEAR, Cells, Picture, Pixel, mix, scaled};
use crate::shape::apply;
use crate::target::own_factory;
use crate::types::{Color, GRADIENT_MESH, Matrix, Point, RESOURCE, Rect};
use crate::{E_INVALIDARG, S_OK, give};
use alloc::vec::Vec;

/// `D2D1_GRADIENT_MESH_PATCH`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Patch {
    /// By columns.
    points: [[Point; 4]; 4],
    /// Those of the first column, up and down, and those of the last one.
    colors: [Color; 4],
    /// `D2D1_PATCH_EDGE_MODE`: those of the top, the left, the bottom and the right.
    edges: [u32; 4],
}

const SMOOTH: u32 = 1;
/// The pixels right at the edge are also painted.
const INFLATED: u32 = 2;

type Mesh = Object<(Owned, Vec<Patch>)>;

static TABLE: Table<6> = Table([
    query_mesh as *const (),
    Mesh::add_reference as *const (),
    Mesh::release as *const (),
    factory as *const (),
    count as *const (),
    get as *const (),
]);

pub unsafe extern "system" fn create(
    this: u64,
    patches: *const Patch,
    count: u32,
    target: *mut u64,
) -> i32 {
    unsafe {
        *target = 0;
        let patches = match count {
            0 => Vec::new(),
            _ if patches.is_null() => return E_INVALIDARG,
            _ => core::slice::from_raw_parts(patches, count as usize).to_vec(),
        };
        let mut edges = patches.iter().flat_map(|patch| patch.edges);
        if edges.any(|edge| edge > INFLATED) {
            return E_INVALIDARG;
        }
        *target = Mesh::create(&TABLE, (own_factory(this).clone(), patches));
    }
    S_OK
}

unsafe extern "system" fn query_mesh(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[RESOURCE, GRADIENT_MESH]) }
}

unsafe extern "system" fn factory(this: u64, target: *mut u64) {
    unsafe { give(&Mesh::at(this).data.0, target) }
}

unsafe extern "system" fn count(this: u64) -> u32 {
    unsafe { Mesh::at(this) }.data.1.len() as u32
}

unsafe extern "system" fn get(this: u64, start: u32, target: *mut Patch, count: u32) -> i32 {
    unsafe {
        let all = &Mesh::at(this).data.1;
        let start = start as usize;
        let Some(wanted) = all.get(start..start.saturating_add(count as usize)) else {
            return E_INVALIDARG;
        };
        core::ptr::copy_nonoverlapping(wanted.as_ptr(), target, wanted.len());
    }
    S_OK
}

/// The patches of a mesh, if it is one of these.
pub unsafe fn of<'a>(mesh: u64) -> Option<&'a [Patch]> {
    // SAFETY: the caller guarantees it.
    unsafe { Mesh::is(mesh, &TABLE).then(|| &Mesh::at(mesh).data.1[..]) }
}

/// What some patches take up. A curve never leaves its points behind.
pub fn bounds(patches: &[Patch], matrix: &Matrix) -> Rect {
    let points = patches.iter().flat_map(|patch| patch.points.as_flattened());
    let points: Vec<Point> = points.map(|&point| apply(matrix, point)).collect();
    match points.is_empty() {
        true => Rect::default(),
        false => Rect::of(&points),
    }
}

/// How much each of the four points of a curve counts.
fn shares(t: f32) -> [f32; 4] {
    let u = 1.0 - t;
    [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t]
}

/// A place in a patch that has already been calculated.
#[derive(Clone, Copy)]
struct Corner {
    at: (f64, f64),
    color: Pixel,
}

/// What has been painted of each pixel: which of its sixteen parts, and with what color.
struct Canvas {
    area: Cells,
    pixels: Vec<(u16, Pixel)>,
}

impl Canvas {
    fn new(area: Cells) -> Self {
        let count = area.width() * area.height();
        Self {
            area,
            pixels: alloc::vec![(0, CLEAR); count],
        }
    }

    fn triangle(&mut self, mut corners: [Corner; 3], edges: u32) {
        let cross = |a: (f64, f64), b: (f64, f64), p: (f64, f64)| {
            (b.0 - a.0) * (p.1 - a.1) - (b.1 - a.1) * (p.0 - a.0)
        };
        let mut whole = cross(corners[0].at, corners[1].at, corners[2].at);
        if whole < 0.0 {
            corners.swap(1, 2);
            whole = -whole;
        }
        if whole.is_nan() || whole <= 1e-12 {
            return;
        }
        let [a, b, c] = corners.map(|corner| corner.at);
        let sides = [(b, c), (c, a), (a, b)];
        // What falls right on a side belongs to only one of the two it separates.
        let is_own = sides.map(|(from, to)| {
            edges == INFLATED || from.1 > to.1 || (from.1 == to.1 && from.0 < to.0)
        });
        // How much each corner counts there, or nothing if it is outside.
        let inside = |p: (f64, f64)| {
            let parts = sides.map(|(from, to)| cross(from, to, p));
            let is_in = |at: usize| parts[at] > 0.0 || (parts[at] == 0.0 && is_own[at]);
            (is_in(0) && is_in(1) && is_in(2)).then_some(parts)
        };
        let range = |part: fn((f64, f64)) -> f64, from: i32, to: i32| {
            let all = [a, b, c].map(part);
            let least = all.into_iter().fold(f64::INFINITY, f64::min);
            let most = all.into_iter().fold(f64::NEG_INFINITY, f64::max);
            (libm::floor(least) as i32 - 1).max(from)..(libm::floor(most) as i32 + 1).min(to)
        };
        let columns = range(|at| at.0, self.area.left, self.area.right);
        for y in range(|at| at.1, self.area.top, self.area.bottom) {
            for x in columns.clone() {
                let (mut covered, mut parts, mut count) = (0, [0.0; 3], 0);
                let mut look = |x: f64, y: f64, own: u16| {
                    if let Some(found) = inside((x, y)) {
                        covered |= own;
                        parts = core::array::from_fn(|at| parts[at] + found[at]);
                        count += 1;
                    }
                };
                if edges == SMOOTH {
                    for part in 0..16 {
                        let (across, down) = ((part % 4) as f64, (part / 4) as f64);
                        let (x, y) = (x as f64 + 0.125, y as f64 + 0.125);
                        look(x + across * 0.25, y + down * 0.25, 1 << part);
                    }
                } else {
                    look(x as f64 + 0.5, y as f64 + 0.5, u16::MAX);
                }
                if covered == 0 {
                    continue;
                }
                let share = parts.map(|part| (part / (whole * count as f64)) as f32);
                let color = core::array::from_fn(|part| {
                    let each = corners.iter().zip(share);
                    each.map(|(corner, share)| corner.color[part] * share).sum()
                });
                let row = (y - self.area.top) as usize * self.area.width();
                let pixel = &mut self.pixels[row + (x - self.area.left) as usize];
                *pixel = (pixel.0 | covered, color);
            }
        }
    }

    fn patch(&mut self, patch: &Patch, matrix: &Matrix, edges: u32) {
        /// The sides of the straight pieces, in pixels.
        const STEP: f32 = 6.0;
        let points = patch
            .points
            .map(|column| column.map(|at| apply(matrix, at)));
        let taken = Rect::of(points.as_flattened());
        let longest = (taken.right - taken.left).max(taken.bottom - taken.top);
        let parts = libm::ceilf(longest / STEP).clamp(1.0, 100.0) as usize;
        let colors = patch
            .colors
            .map(|[red, green, blue, alpha]| [red * alpha, green * alpha, blue * alpha, alpha]);
        let corner = |column: usize, row: usize| {
            let (u, v) = (column as f32 / parts as f32, row as f32 / parts as f32);
            let (across, down) = (shares(u), shares(v));
            let (mut x, mut y) = (0.0, 0.0);
            for (column, across) in points.iter().zip(across) {
                for (point, down) in column.iter().zip(down) {
                    x += (point.x * across * down) as f64;
                    y += (point.y * across * down) as f64;
                }
            }
            let left = mix(colors[0], colors[1], v);
            let right = mix(colors[2], colors[3], v);
            Corner {
                // Without the last bits, so that what is right on an edge stays there.
                at: (rough(x), rough(y)),
                color: mix(left, right, u),
            }
        };
        let mut before: Vec<Corner> = (0..=parts).map(|row| corner(0, row)).collect();
        for column in 1..=parts {
            let own: Vec<Corner> = (0..=parts).map(|row| corner(column, row)).collect();
            for (left, right) in before.windows(2).zip(own.windows(2)) {
                self.triangle([left[0], right[0], left[1]], edges);
                self.triangle([right[0], right[1], left[1]], edges);
            }
            before = own;
        }
    }
}

fn rough(value: f64) -> f64 {
    libm::round(value * 256.0) / 256.0
}

/// How some patches look, with each one over those before it.
pub fn paint(patches: &[Patch], matrix: &Matrix, area: Cells) -> Picture {
    let has = |wanted: u32| patches.iter().any(|patch| patch.edges.contains(&wanted));
    let is_smooth = has(SMOOTH);
    let mut all = Canvas::new(area);
    for patch in patches {
        let edges = match is_smooth {
            true => SMOOTH,
            false if patch.edges.contains(&INFLATED) => INFLATED,
            false => 0,
        };
        let taken = crate::image::outer(&bounds(core::slice::from_ref(patch), matrix));
        let mut own = Canvas::new(taken.grown(1, 1).within(&area));
        own.patch(patch, matrix, edges);
        let width = own.area.width().max(1);
        for (at, (covered, color)) in own.pixels.into_iter().enumerate() {
            if covered == 0 {
                continue;
            }
            let x = own.area.left as usize + at % width - area.left as usize;
            let y = own.area.top as usize + at / width - area.top as usize;
            let (before, under) = &mut all.pixels[y * area.width() + x];
            let count = |bits: u16| bits.count_ones() as f32;
            *under = match *before & covered {
                // Side by side: each one has its part of the pixel.
                0 => {
                    let share = count(covered) / (count(covered) + count(*before));
                    mix(*under, color, share)
                }
                _ => core::array::from_fn(|part| color[part] + under[part] * (1.0 - color[3])),
            };
            *before |= covered;
        }
    }
    let data = all.pixels.into_iter();
    let data = data.map(|(covered, color)| scaled(color, covered.count_ones() as f32 / 16.0));
    Picture {
        area,
        data: data.collect(),
    }
}
