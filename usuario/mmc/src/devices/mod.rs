//! The Device Manager. It only asks what Windows offers for that, so it is also useful there.

mod events;
mod icons;
mod model;
mod properties;
mod tree;
mod uninstall;
mod update;
mod view;
mod window;
mod words;

pub use window::run;
