# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## Project

`feri` is a Vulkan game engine written in Rust (edition 2024). It is a library crate: games depend on it (`cargo add --git`, a git submodule as a path dependency, or crates.io) and call `feri::run(game)` with a type implementing `feri::Game`. The engine owns the window, main loop and renderer; `examples/empty.rs` is the minimal starting game. Keep platform and Vulkan types (`HWND`, `Display*`, `ash` handles) out of the public API.

## Design decisions

- **Minimal dependencies.** Only a few low-level crates (e.g. `windows`/`windows-sys` as a `cfg(windows)` target dependency); no cross-platform wrappers (winit, wgpu, SDL). Vulkan via `ash` (loads libvulkan at runtime).
- **Targets:** Windows and Linux (distributed as a Flatpak).
- **Windows platform layer:** Win32 via `windows-rs`, Vulkan surface via `VK_KHR_win32_surface`.
- **Linux platform layer:** X11 only (no Wayland), Vulkan surface via `VK_KHR_xcb_surface` / `VK_KHR_xlib_surface`. On Wayland sessions it runs through XWayland, so the Flatpak manifest needs `--socket=x11` (not `fallback-x11`) plus `--device=dri` and `--share=ipc`.
- **Template goal:** like Android's "Empty Activity": the engine owns the main loop, and a game implements lifecycle callbacks.

## Commands

Linux builds need the X11 dev headers for the `x11` crate (links libX11 via pkg-config): `sudo apt install libx11-dev pkg-config` on Debian/Ubuntu. Flatpak builds get them from `org.freedesktop.Sdk`.

- Build: `cargo build`
- Run the example game: `cargo run --example empty`
- Test all: `cargo test`
- Run one test: `cargo test <test_name>`
- Lint: `cargo clippy --all-targets`
- Format: `cargo fmt`
