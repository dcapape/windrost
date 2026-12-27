//! Ordenar con una comparación en la que no se puede confiar, como las que dan los programas.

/// Deja en `order` los índices ordenados, desde cero. Es por mezcla, que conserva el orden
/// de los iguales y no falla aunque la comparación no sea coherente: el `sort_by` de Rust
/// puede entonces detener el programa. `spare` tiene que medir lo mismo que `order`.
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
