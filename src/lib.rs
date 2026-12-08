//! feri: a Vulkan game engine.
//!
//! Implement [`Game`] and hand it to [`run`]; the engine owns the window,
//! the main loop and the renderer. 3D assets are loaded from `.glb` files.

mod app;
mod input;
mod json;
pub mod math;
mod mesh;
mod platform;
mod png;
mod renderer;

pub use app::{Camera, Config, Context, Game, run, run_with};
pub use input::{Input, Key, MouseButton};
pub use mesh::{MeshData, Vertex};
pub use png::Image;
pub use renderer::Mesh;
