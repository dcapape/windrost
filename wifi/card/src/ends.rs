//! Which endpoints of a USB adapter are used. Each maker has its own.

use alloc::vec::Vec;
pub use usb::configuration::{Point, Setting, Way};

/// The endpoints that matter of an interface, in the order in which it says them.
#[derive(Clone, Default)]
pub struct Ends {
    pub inputs: Vec<Point>,
    pub outputs: Vec<Point>,
}

impl Ends {
    /// Those of bulk or those of interrupts.
    pub fn of(one: &Setting, way: Way) -> Self {
        let all = |is_in| {
            let all = one.points.iter().copied();
            all.filter(|point| point.way == way && point.is_in() == is_in)
                .collect()
        };
        Self {
            inputs: all(true),
            outputs: all(false),
        }
    }

    pub fn counts(&self) -> (usize, usize) {
        (self.inputs.len(), self.outputs.len())
    }

    /// Only the first ones, if there are so many: some have more than the ones that are used.
    pub fn first(mut self, inputs: usize, outputs: usize) -> Option<Self> {
        self.inputs.truncate(inputs);
        self.outputs.truncate(outputs);
        (self.counts() == (inputs, outputs)).then_some(self)
    }
}
