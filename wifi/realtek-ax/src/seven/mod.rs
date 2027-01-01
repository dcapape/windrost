//! What the chips of wifi 7 do in their own way: they have two halves, which here always go to the
//! same channel, other forms for what is sent and what comes, and a program that calibrates the radios.

pub(crate) mod air;
mod calibration;
mod fuse;
pub(crate) mod model;
mod order;
pub(crate) mod power;
mod radio;
pub(crate) mod signal;
pub(crate) mod start;
