//! Red-black trees whose nodes are in the structures of the program (`RTL_RB_TREE`). Whoever
//! inserts looks for the place, and here the tree is balanced.

use core::ptr;

/// `RTL_BALANCED_NODE`. The lowest bit of the parent says that it is red.
#[repr(C)]
pub struct Node {
    /// Left and right.
    children: [*mut Node; 2],
    parent: u64,
}

#[repr(C)]
pub struct Tree {
    root: *mut Node,
    least: *mut Node,
}

const LEFT: usize = 0;
const RIGHT: usize = 1;

unsafe fn parent(node: *mut Node) -> *mut Node {
    unsafe { ((*node).parent & !7) as *mut Node }
}

/// Those that do not exist are black.
unsafe fn is_red(node: *mut Node) -> bool {
    !node.is_null() && unsafe { (*node).parent & 1 != 0 }
}

unsafe fn paint(node: *mut Node, red: bool) {
    unsafe { (*node).parent = (*node).parent & !1 | red as u64 };
}

unsafe fn set_parent(node: *mut Node, parent: *mut Node) {
    if !node.is_null() {
        unsafe { (*node).parent = parent as u64 | (*node).parent & 1 };
    }
}

unsafe fn side_of(node: *mut Node, parent: *mut Node) -> usize {
    unsafe { ((*parent).children[RIGHT] == node) as usize }
}

/// Puts `new` where `old` hung from.
unsafe fn replace(tree: &mut Tree, old: *mut Node, new: *mut Node) {
    unsafe {
        let above = parent(old);
        match above.is_null() {
            true => tree.root = new,
            false => (*above).children[side_of(old, above)] = new,
        }
        set_parent(new, above);
    }
}

/// The child on the other side goes up, and the node goes down to `side`.
unsafe fn rotate(tree: &mut Tree, node: *mut Node, side: usize) {
    unsafe {
        let up = (*node).children[1 - side];
        replace(tree, node, up);
        let middle = (*up).children[side];
        (*node).children[1 - side] = middle;
        set_parent(middle, node);
        (*up).children[side] = node;
        set_parent(node, up);
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlRbInsertNodeEx(
    tree: *mut Tree,
    above: *mut Node,
    to_the_right: u8,
    node: *mut Node,
) {
    unsafe {
        let tree = &mut *tree;
        (*node).children = [ptr::null_mut(); 2];
        (*node).parent = above as u64 | 1;
        if above.is_null() {
            (tree.root, tree.least) = (node, node);
            paint(node, false);
            return;
        }
        let side = (to_the_right != 0) as usize;
        (*above).children[side] = node;
        if side == LEFT && tree.least == above {
            tree.least = node;
        }
        let mut node = node;
        loop {
            let above = parent(node);
            if !is_red(above) {
                break;
            }
            // A red one is not the root: it has a parent.
            let top = parent(above);
            let side = side_of(above, top);
            let uncle = (*top).children[1 - side];
            if is_red(uncle) {
                paint(above, false);
                paint(uncle, false);
                paint(top, true);
                node = top;
                continue;
            }
            let mut middle = above;
            if side_of(node, above) != side {
                rotate(tree, above, side);
                middle = node;
            }
            paint(middle, false);
            paint(top, true);
            rotate(tree, top, 1 - side);
            break;
        }
        paint(tree.root, false);
    }
}

unsafe fn leftmost(mut node: *mut Node) -> *mut Node {
    unsafe {
        while !(*node).children[LEFT].is_null() {
            node = (*node).children[LEFT];
        }
    }
    node
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlRbRemoveNode(tree: *mut Tree, node: *mut Node) {
    unsafe {
        let tree = &mut *tree;
        let [left, right] = (*node).children;
        if tree.least == node {
            tree.least = match right.is_null() {
                true => parent(node),
                false => leftmost(right),
            };
        }
        // What takes the place of the one that leaves, from which one it hangs, and whether a black
        // one is missing there.
        let (mut child, mut above, is_short);
        if left.is_null() || right.is_null() {
            child = if left.is_null() { right } else { left };
            above = parent(node);
            is_short = !is_red(node);
            replace(tree, node, child);
        } else {
            let next = leftmost(right);
            is_short = !is_red(next);
            child = (*next).children[RIGHT];
            if next == right {
                above = next;
            } else {
                above = parent(next);
                replace(tree, next, child);
                (*next).children[RIGHT] = right;
                set_parent(right, next);
            }
            replace(tree, node, next);
            (*next).children[LEFT] = left;
            set_parent(left, next);
            paint(next, is_red(node));
        }
        if !is_short {
            return;
        }
        while child != tree.root && !is_red(child) {
            let side = ((*above).children[RIGHT] == child) as usize;
            let mut sibling = (*above).children[1 - side];
            if is_red(sibling) {
                paint(sibling, false);
                paint(above, true);
                rotate(tree, above, side);
                sibling = (*above).children[1 - side];
            }
            let [near, far] = [side, 1 - side].map(|side| (*sibling).children[side]);
            if !is_red(near) && !is_red(far) {
                paint(sibling, true);
                child = above;
                above = parent(child);
                continue;
            }
            if !is_red(far) {
                paint(near, false);
                paint(sibling, true);
                rotate(tree, sibling, 1 - side);
                sibling = near;
            }
            paint(sibling, is_red(above));
            paint(above, false);
            paint((*sibling).children[1 - side], false);
            rotate(tree, above, side);
            child = tree.root;
        }
        if !child.is_null() {
            paint(child, false);
        }
    }
}
