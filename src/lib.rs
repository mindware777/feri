//! feri: a Vulkan game engine.
//!
//! Implement [`Game`] and hand it to [`run`]; the engine owns the window,
//! the main loop and the renderer.

mod app;

pub use app::{Context, Game, run};
