//! Retained-mode mobile surface.
//!
//! This crate is the local rendering loop: a view tree, a flex subset, hit
//! testing, a software frame, and a clock. It is not a Durable Object and it
//! does not host agent memory. Agents talk to it through the process in
//! `surface-cli`, and they keep their conversation in `surface-optchat`.

pub mod clock;
pub mod font;
pub mod frame;
pub mod geom;
pub mod tree;

pub use clock::Clock;
pub use frame::{decode_jpeg, decode_png, diff_frames, encode_png, shrink_png, DiffStats, Frame};
pub use geom::*;
pub use tree::{
    accessibility, collect_stamps, decode_stamps, encode_stamps, hit_test, layout, paint,
    rasterize_stamps, role_name, scroll_ancestor, A11yNode, Node, Stamp, Surface, Widget,
};
