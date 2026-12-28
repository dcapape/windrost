//! Sorting with a comparison that cannot be trusted, like those given by programs.

/// Leaves the sorted indices in `order`, from zero. It is a merge sort, which keeps the order of
/// equal items and does not fail even if the comparison is not consistent: Rust's `sort_by` can
/// stop the program in that case. `spare` has to be the same length as `order`.
pub fn merge_sort(
    order: &mut [usize],
    spare: &mut [usize],
    compare: &mut dyn FnMut(usize, usize) -> i32,
) {
    let count = order.len();
    for (index, slot) in order.iter_mut().enumerate() {
        *slot = index;
    }
    let mut width = 1;
    while width < count {
        for start in (0..count).step_by(width * 2) {
            let middle = (start + width).min(count);
            let end = (start + width * 2).min(count);
            let (mut left, mut right) = (start, middle);
            for slot in &mut spare[start..end] {
                let take_left =
                    left < middle && (right >= end || compare(order[left], order[right]) <= 0);
                let from = if take_left { &mut left } else { &mut right };
                *slot = order[*from];
                *from += 1;
            }
        }
        order.copy_from_slice(spare);
        width *= 2;
    }
}
