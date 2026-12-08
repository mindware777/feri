//! X11 window via Xlib.

use super::Event;
use crate::input::{Input, Key, MouseButton};
use std::ffi::CString;
use std::os::raw::{c_uint, c_ulong};
use std::ptr;
use x11::keysym::*;
use x11::xlib;

pub(crate) struct Window {
    display: *mut xlib::Display,
    window: xlib::Window,
    wm_delete: xlib::Atom,
    size: (u32, u32),
    has_mouse_pos: bool,
}

impl Window {
    pub(crate) fn new(title: &str, width: u32, height: u32) -> Window {
        unsafe {
            let display = xlib::XOpenDisplay(ptr::null());
            assert!(!display.is_null(), "feri: cannot open X display (is DISPLAY set?)");
            let screen = xlib::XDefaultScreen(display);
            let root = xlib::XRootWindow(display, screen);
            let window = xlib::XCreateSimpleWindow(
                display,
                root,
                0,
                0,
                width as c_uint,
                height as c_uint,
                0,
                xlib::XBlackPixel(display, screen),
                xlib::XBlackPixel(display, screen),
            );
            xlib::XSelectInput(
                display,
                window,
                xlib::KeyPressMask
                    | xlib::KeyReleaseMask
                    | xlib::ButtonPressMask
                    | xlib::ButtonReleaseMask
                    | xlib::PointerMotionMask
                    
                    | xlib::FocusChangeMask,
            );
            let title_c = CString::new(title).unwrap_or_default();
            xlib::XStoreName(display, window, title_c.as_ptr());
            let name = CString::new("WM_DELETE_WINDOW").unwrap();
            let mut wm_delete = xlib::XInternAtom(display, name.as_ptr(), xlib::False);
            xlib::XSetWMProtocols(display, window, &mut wm_delete, 1);
            // The resolution is fixed for the whole run (changed only via settings
            // + restart), so tell the window manager the window cannot be resized.
            let hints = xlib::XAllocSizeHints();
            (*hints).flags = xlib::PMinSize | xlib::PMaxSize;
            (*hints).min_width = width as i32;
            (*hints).max_width = width as i32;
            (*hints).min_height = height as i32;
            (*hints).max_height = height as i32;
            xlib::XSetWMNormalHints(display, window, hints);
            xlib::XFree(hints.cast());
            // Without this, a held key arrives as release/press pairs.
            xlib::XkbSetDetectableAutoRepeat(display, xlib::True, ptr::null_mut());
            xlib::XMapWindow(display, window);
            xlib::XFlush(display);
            Window { display, window, wm_delete, size: (width, height), has_mouse_pos: false }
        }
    }

    pub(crate) fn size(&self) -> (u32, u32) {
        self.size
    }

    /// Raw handles for `VK_KHR_xlib_surface`.
    pub(crate) fn xlib_handles(&self) -> (*mut std::ffi::c_void, c_ulong) {
        (self.display.cast(), self.window)
    }

    /// Drain pending X events into `input`; return window-level events.
    pub(crate) fn poll(&mut self, input: &mut Input) -> Vec<Event> {
        let mut out = Vec::new();
        unsafe {
            while xlib::XPending(self.display) > 0 {
                let mut ev: xlib::XEvent = std::mem::zeroed();
                xlib::XNextEvent(self.display, &mut ev);
                match ev.get_type() {
                    xlib::KeyPress | xlib::KeyRelease => {
                        let sym = xlib::XLookupKeysym(&mut ev.key, 0);
                        if let Some(k) = map_key(sym as c_uint) {
                            input.set_key(k, ev.get_type() == xlib::KeyPress);
                        }
                    }
                    xlib::ButtonPress | xlib::ButtonRelease => {
                        let down = ev.get_type() == xlib::ButtonPress;
                        match ev.button.button {
                            1 => input.set_button(MouseButton::Left, down),
                            2 => input.set_button(MouseButton::Middle, down),
                            3 => input.set_button(MouseButton::Right, down),
                            4 if down => input.add_scroll(1.0),
                            5 if down => input.add_scroll(-1.0),
                            _ => {}
                        }
                    }
                    xlib::MotionNotify => {
                        let (x, y) = (ev.motion.x as f32, ev.motion.y as f32);
                        if !self.has_mouse_pos {
                            input.move_mouse(x, y);
                            input.begin_frame_delta_reset();
                            self.has_mouse_pos = true;
                        } else {
                            input.move_mouse(x, y);
                        }
                    }
                    xlib::FocusOut => input.clear_held(),
                    xlib::ClientMessage if ev.client_message.data.get_long(0) as xlib::Atom == self.wm_delete => {
                        out.push(Event::Close);
                    }
                    _ => {}
                }
            }
        }
        out
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        unsafe {
            xlib::XDestroyWindow(self.display, self.window);
            xlib::XCloseDisplay(self.display);
        }
    }
}

#[allow(non_upper_case_globals)]
fn map_key(sym: c_uint) -> Option<Key> {
    use Key::*;
    const LETTERS: [Key; 26] = [A, B, C, D, E, F, G, H, I, J, K, L, M, N, O, P, Q, R, S, T, U, V, W, X, Y, Z];
    const DIGITS: [Key; 10] = [Num0, Num1, Num2, Num3, Num4, Num5, Num6, Num7, Num8, Num9];
    const FKEYS: [Key; 12] = [F1, F2, F3, F4, F5, F6, F7, F8, F9, F10, F11, F12];
    Some(match sym {
        s if (XK_a..=XK_z).contains(&s) => LETTERS[(s - XK_a) as usize],
        s if (XK_A..=XK_Z).contains(&s) => LETTERS[(s - XK_A) as usize],
        s if (XK_0..=XK_9).contains(&s) => DIGITS[(s - XK_0) as usize],
        s if (XK_F1..=XK_F12).contains(&s) => FKEYS[(s - XK_F1) as usize],
        XK_Up => Up,
        XK_Down => Down,
        XK_Left => Left,
        XK_Right => Right,
        XK_space => Space,
        XK_Return => Enter,
        XK_Escape => Escape,
        XK_Tab => Tab,
        XK_BackSpace => Backspace,
        XK_Shift_L => LeftShift,
        XK_Shift_R => RightShift,
        XK_Control_L => LeftCtrl,
        XK_Control_R => RightCtrl,
        XK_Alt_L => LeftAlt,
        XK_Alt_R => RightAlt,
        _ => return None,
    })
}

