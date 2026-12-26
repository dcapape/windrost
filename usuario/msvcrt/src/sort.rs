use alloc::vec::Vec;
use core::cmp::Ordering;
use core::ptr;

/// Ordena los índices por mezcla, que conserva el orden de los iguales y no falla
/// aunque la comparación no sea coherente.
fn merge_sort(count: usize, compare: &mut dyn FnMut(usize, usize) -> i32) -> Vec<usize> {
    let mut order: Vec<usize> = (0..count).collect();
    let mut target = order.clone();
    let mut width = 1;
    while width < count {
        for start in (0..count).step_by(width * 2) {
            let middle = (start + width).min(count);
            let end = (start + width * 2).min(count);
            let (mut left, mut right) = (start, middle);
            for slot in &mut target[start..end] {
                let take_left =
                    left < middle && (right >= end || compare(order[left], order[right]) <= 0);
                let from = if take_left { &mut left } else { &mut right };
                *slot = order[*from];
                *from += 1;
            }
        }
        core::mem::swap(&mut order, &mut target);
        width *= 2;
    }
    order
}

unsafe fn sort(
    base: *mut u8,
    count: usize,
    size: usize,
    compare: &mut dyn FnMut(*const u8, *const u8) -> i32,
) {
    if count < 2 || size == 0 {
        return;
    }
    // SAFETY: los índices no pasan de `count`.
    unsafe {
        let at = |index: usize| base.add(index * size).cast_const();
        let order = merge_sort(count, &mut |a, b| compare(at(a), at(b)));
        let copy = core::slice::from_raw_parts(base, count * size).to_vec();
        for (index, from) in order.into_iter().enumerate() {
            let source = copy.as_ptr().add(from * size);
            base.add(index * size)
                .copy_from_nonoverlapping(source, size);
        }
    }
}

type Compare = unsafe extern "C" fn(*const u8, *const u8) -> i32;
type CompareWith = unsafe extern "C" fn(*mut u8, *const u8, *const u8) -> i32;

#[unsafe(no_mangle)]
pub unsafe extern "C" fn qsort(base: *mut u8, count: usize, size: usize, compare: Compare) {
    unsafe { sort(base, count, size, &mut |a, b| compare(a, b)) };
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn qsort_s(
    base: *mut u8,
    count: usize,
    size: usize,
    compare: CompareWith,
    context: *mut u8,
) {
    unsafe { sort(base, count, size, &mut |a, b| compare(context, a, b)) };
}

unsafe fn search(
    base: *const u8,
    count: usize,
    size: usize,
    compare: &mut dyn FnMut(*const u8) -> i32,
) -> *const u8 {
    let (mut low, mut high) = (0, count);
    while low < high {
        let middle = low + (high - low) / 2;
        let item = unsafe { base.add(middle * size) };
        match compare(item).cmp(&0) {
            Ordering::Equal => return item,
            Ordering::Less => high = middle,
            Ordering::Greater => low = middle + 1,
        }
    }
    ptr::null()
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn bsearch(
    key: *const u8,
    base: *const u8,
    count: usize,
    size: usize,
    compare: Compare,
) -> *const u8 {
    unsafe { search(base, count, size, &mut |item| compare(key, item)) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn bsearch_s(
    key: *const u8,
    base: *const u8,
    count: usize,
    size: usize,
    compare: CompareWith,
    context: *mut u8,
) -> *const u8 {
    unsafe { search(base, count, size, &mut |item| compare(context, key, item)) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _lfind(
    key: *const u8,
    base: *const u8,
    count: *const u32,
    size: u32,
    compare: Compare,
) -> *const u8 {
    let items = (0..unsafe { *count } as usize).map(|i| unsafe { base.add(i * size as usize) });
    items
        .into_iter()
        .find(|&item| unsafe { compare(key, item) } == 0)
        .unwrap_or(ptr::null())
}
