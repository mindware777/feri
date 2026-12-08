# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## Project

`feri` is a Vulkan game engine written in Rust (edition 2024). It is a library crate: games depend on it (`cargo add --git`, a git submodule as a path dependency, or crates.io) and call `feri::run(game)` with a type implementing `feri::Game`. The engine owns the window, main loop and renderer; `examples/empty.rs` is the minimal starting game. Keep platform and Vulkan types (`HWND`, `Display*`, `ash` handles) out of the public API.

## Design decisions

- **Minimal dependencies.** Only a few low-level crates (e.g. `windows`/`windows-sys` as a `cfg(windows)` target dependency); no cross-platform wrappers (winit, wgpu, SDL). Vulkan via `ash` (loads libvulkan at runtime).
- **Targets:** Windows and Linux (distributed as a Flatpak).
- **Windows platform layer:** Win32 via `windows-rs`, Vulkan surface via `VK_KHR_win32_surface`.
- **Linux platform layer:** X11 only (no Wayland), Vulkan surface via `VK_KHR_xcb_surface` / `VK_KHR_xlib_surface`. On Wayland sessions it runs through XWayland, so the Flatpak manifest needs `--socket=x11` (not `fallback-x11`) plus `--device=dri` and `--share=ipc`.
- **3D assets: GLB only for now.** `MeshData::load_glb` (own JSON + PNG/inflate decoders, no crates) bakes node transforms into one mesh, uses the material base color as vertex color and the first base-color texture (embedded or external PNG uri, e.g. Kenney's `Textures/colormap.png`). No other model formats; prefer simplicity over optimization.
- **Renderer:** two pipelines in one render pass: 3D meshes (`shaders/mesh.*`, depth, push constants `mvp` + `model` = 128 bytes, no culling), then 2D sprites on top (`shaders/sprite.*`, alpha blend, no depth, window pixels origin top-left). Textures live in one table (`Texture` handle, `Texture::WHITE` = 1x1 white, nearest or linear sampler); meshes reference a texture. 2D quads are batched per texture into a mapped per-frame vertex buffer. Host-visible buffers everywhere; simple over fast.
- **Shaders:** GLSL sources in `shaders/`, compiled SPIR-V (`*.spv`) is committed and embedded with `include_bytes!`, so building needs no shader compiler. After editing a shader run `glslc mesh.vert -o mesh.vert.spv` (Debian: `sudo apt install glslc`).
- **Fixed resolution:** the window size never changes at runtime. It is chosen at startup (`Config`), the window is not resizable, and a resolution change goes through the game's settings screen and applies after a restart. Code may treat `ctx.window_size()` as a constant; there is no resize callback. (Swapchain recreation on `OUT_OF_DATE` stays only as a driver-level safety net.)
- **Text:** feri reads `.ttf` itself (`font.rs` TrueType glyf parser + rasterizer, `text.rs` on-demand glyph atlas), so Hangul works. Variable fonts are supported (`fvar`/`avar`/`gvar`; pick an instance with `ctx.load_font_with(path, &[("wght", 400.0)])` since VF defaults are often Thin). No CFF/.otf, no kerning or hinting.
- **2D / UI:** immediate-mode syntax like egui (`ui.button("x").width(200).clicked()`), with Clay-style layout: each frame records a widget tree, lays it out (Fit/Grow/Fixed, anchors in a 1280x720 reference space), then draws; input uses the previous frame's rects. Full spec: `docs/ui-design.md`.
- **Template goal:** like Android's "Empty Activity": the engine owns the main loop, and a game implements lifecycle callbacks.

## Commands

Linux builds need the X11 dev headers for the `x11` crate (links libX11 via pkg-config): `sudo apt install libx11-dev pkg-config` on Debian/Ubuntu. Flatpak builds get them from `org.freedesktop.Sdk`.

- Build: `cargo build`
- Run the example game: `cargo run --example empty` (opens a window; Esc is up to the game, closing the window quits)
- Test all: `cargo test`
- Run one test: `cargo test <test_name>`
- Lint: `cargo clippy --all-targets`
- Format: `cargo fmt`
