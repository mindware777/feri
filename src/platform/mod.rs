//! OS window and event layer. Only X11 (Linux) for now.

#[cfg(target_os = "linux")]
mod x11;
#[cfg(target_os = "linux")]
pub(crate) use x11::Window;

pub(crate) enum Event {
    Close,
    Resize(u32, u32),
}
