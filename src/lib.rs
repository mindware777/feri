//! feri: a Vulkan game engine.
//!
//! Implement [`Game`] and hand it to [`run`]; the engine owns the window,
//! the main loop and the renderer. 3D assets are loaded from `.glb` files; 2D
//! sprites and rectangles are drawn on top in window pixels.

mod app;
mod font;
mod gfx2d;
mod input;
mod json;
pub mod math;
mod mesh;
mod platform;
mod png;
mod renderer;
mod text;
pub mod ui;

pub use app::{Camera, Config, Context, Game, run, run_with};
pub use gfx2d::{Color, NineSlice, Rect};
pub use input::{Input, Key, MouseButton};
pub use mesh::{MeshData, Vertex};
pub use png::Image;
pub use renderer::{Filter, Mesh, Texture};
pub use text::Font;
pub use ui::{Align, Anchor, Justify, Layer, Ui};
