//! The elements of a drawing. They are kept all together and are known by their number, so that a
//! single lock is enough and no element has to keep another one alive.

use alloc::string::String;
use alloc::vec::Vec;

#[derive(Default)]
pub struct Node {
    /// Empty in the texts.
    pub tag: String,
    pub text: String,
    /// In order of their names.
    pub attributes: Vec<(String, String)>,
    pub parent: Option<usize>,
    pub children: Vec<usize>,
    /// How many of the program's objects speak about it.
    pub handles: u32,
}

#[derive(Default)]
pub struct Tree {
    pub nodes: Vec<Node>,
    /// The places of those that no longer exist.
    free: Vec<usize>,
    pub root: Option<usize>,
}

impl Tree {
    /// A new one, on its own.
    pub fn add(&mut self, tag: &str) -> usize {
        let node = Node {
            tag: tag.into(),
            ..Node::default()
        };
        match self.free.pop() {
            Some(place) => {
                self.nodes[place] = node;
                place
            }
            None => {
                self.nodes.push(node);
                self.nodes.len() - 1
            }
        }
    }

    pub fn get(&self, node: usize, name: &str) -> Option<&str> {
        let mut own = self.nodes[node].attributes.iter();
        own.find(|(own, _)| own == name)
            .map(|(_, value)| value.as_str())
    }

    pub fn set(&mut self, node: usize, name: &str, value: String) {
        let own = &mut self.nodes[node].attributes;
        match own.binary_search_by(|(own, _)| own.as_str().cmp(name)) {
            Ok(at) => own[at].1 = value,
            Err(at) => own.insert(at, (name.into(), value)),
        }
    }

    /// Where a child is.
    pub fn place(&self, parent: usize, child: usize) -> Option<usize> {
        let mut children = self.nodes[parent].children.iter();
        children.position(|&own| own == child)
    }

    /// Takes an element out of where it is.
    pub fn detach(&mut self, node: usize) {
        if let Some(parent) = self.nodes[node].parent.take() {
            self.nodes[parent].children.retain(|&own| own != node);
        }
        if self.root == Some(node) {
            self.root = None;
        }
    }

    /// Puts it inside another one, before one of its children or at the end.
    pub fn insert(&mut self, parent: usize, node: usize, before: Option<usize>) {
        self.detach(node);
        let last = self.nodes[parent].children.len();
        let place = before.and_then(|before| self.place(parent, before));
        self.nodes[parent]
            .children
            .insert(place.unwrap_or(last), node);
        self.nodes[node].parent = Some(parent);
    }

    /// How many elements it is inside.
    pub fn depth(&self, mut node: usize) -> usize {
        let mut depth = 0;
        while let Some(parent) = self.nodes[node].parent {
            node = parent;
            depth += 1;
        }
        depth
    }

    /// Is it that one, or is it inside it?
    pub fn is_within(&self, mut node: usize, other: usize) -> bool {
        loop {
            if node == other {
                return true;
            }
            match self.nodes[node].parent {
                Some(parent) => node = parent,
                None => return false,
            }
        }
    }

    /// An element with everything inside it, each one after the one it is in.
    pub fn below(&self, node: usize) -> Vec<usize> {
        let mut all = alloc::vec![node];
        let mut at = 0;
        while at < all.len() {
            all.extend(&self.nodes[all[at]].children);
            at += 1;
        }
        all
    }

    pub fn find(&self, id: &str) -> Option<usize> {
        let all = self.below(self.root?);
        all.into_iter()
            .find(|&node| self.get(node, "id") == Some(id))
    }

    /// Forgets the elements that are neither in the drawing nor in the hands of the program.
    pub fn tidy(&mut self, node: usize) {
        let mut top = node;
        while let Some(parent) = self.nodes[top].parent {
            top = parent;
        }
        if self.root == Some(top) {
            return;
        }
        let all = self.below(top);
        if all.iter().all(|&node| self.nodes[node].handles == 0) {
            for node in all {
                self.nodes[node] = Node::default();
                self.free.push(node);
            }
        }
    }
}
