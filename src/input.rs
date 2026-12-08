//! Keyboard and mouse state, updated by the platform layer once per frame.

/// Keys the engine tracks. Platform keycodes outside this set are ignored.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Key {
    A, B, C, D, E, F, G, H, I, J, K, L, M,
    N, O, P, Q, R, S, T, U, V, W, X, Y, Z,
    Num0, Num1, Num2, Num3, Num4, Num5, Num6, Num7, Num8, Num9,
    Up, Down, Left, Right,
    Space, Enter, Escape, Tab, Backspace,
    LeftShift, RightShift, LeftCtrl, RightCtrl, LeftAlt, RightAlt,
    F1, F2, F3, F4, F5, F6, F7, F8, F9, F10, F11, F12,
}

const KEY_COUNT: usize = Key::F12 as usize + 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MouseButton {
    Left,
    Middle,
    Right,
}

/// Input state for the current frame.
#[derive(Debug)]
pub struct Input {
    down: [bool; KEY_COUNT],
    pressed: [bool; KEY_COUNT],
    released: [bool; KEY_COUNT],
    buttons_down: [bool; 3],
    buttons_pressed: [bool; 3],
    buttons_released: [bool; 3],
    mouse_pos: (f32, f32),
    mouse_delta: (f32, f32),
    scroll: f32,
}

impl Default for Input {
    fn default() -> Self {
        Input {
            down: [false; KEY_COUNT],
            pressed: [false; KEY_COUNT],
            released: [false; KEY_COUNT],
            buttons_down: [false; 3],
            buttons_pressed: [false; 3],
            buttons_released: [false; 3],
            mouse_pos: (0.0, 0.0),
            mouse_delta: (0.0, 0.0),
            scroll: 0.0,
        }
    }
}

impl Input {
    /// Is the key held this frame?
    pub fn key_down(&self, k: Key) -> bool {
        self.down[k as usize]
    }
    /// Did the key go down this frame?
    pub fn key_pressed(&self, k: Key) -> bool {
        self.pressed[k as usize]
    }
    /// Did the key go up this frame?
    pub fn key_released(&self, k: Key) -> bool {
        self.released[k as usize]
    }
    pub fn mouse_down(&self, b: MouseButton) -> bool {
        self.buttons_down[b as usize]
    }
    pub fn mouse_pressed(&self, b: MouseButton) -> bool {
        self.buttons_pressed[b as usize]
    }
    pub fn mouse_released(&self, b: MouseButton) -> bool {
        self.buttons_released[b as usize]
    }
    /// Cursor position in window pixels, origin top-left.
    pub fn mouse_position(&self) -> (f32, f32) {
        self.mouse_pos
    }
    /// Cursor movement in pixels since the last frame.
    pub fn mouse_delta(&self) -> (f32, f32) {
        self.mouse_delta
    }
    /// Wheel steps this frame: positive is away from the user.
    pub fn scroll(&self) -> f32 {
        self.scroll
    }

    pub(crate) fn begin_frame(&mut self) {
        self.pressed = [false; KEY_COUNT];
        self.released = [false; KEY_COUNT];
        self.buttons_pressed = [false; 3];
        self.buttons_released = [false; 3];
        self.mouse_delta = (0.0, 0.0);
        self.scroll = 0.0;
    }

    pub(crate) fn set_key(&mut self, k: Key, down: bool) {
        let i = k as usize;
        if down && !self.down[i] {
            self.pressed[i] = true;
        } else if !down && self.down[i] {
            self.released[i] = true;
        }
        self.down[i] = down;
    }

    pub(crate) fn set_button(&mut self, b: MouseButton, down: bool) {
        let i = b as usize;
        if down && !self.buttons_down[i] {
            self.buttons_pressed[i] = true;
        } else if !down && self.buttons_down[i] {
            self.buttons_released[i] = true;
        }
        self.buttons_down[i] = down;
    }

    pub(crate) fn move_mouse(&mut self, x: f32, y: f32) {
        self.mouse_delta.0 += x - self.mouse_pos.0;
        self.mouse_delta.1 += y - self.mouse_pos.1;
        self.mouse_pos = (x, y);
    }

    /// Forget movement so far this frame (first cursor sample after startup).
    pub(crate) fn begin_frame_delta_reset(&mut self) {
        self.mouse_delta = (0.0, 0.0);
    }

    pub(crate) fn add_scroll(&mut self, steps: f32) {
        self.scroll += steps;
    }

    /// Release everything, e.g. when the window loses focus.
    pub(crate) fn clear_held(&mut self) {
        for i in 0..KEY_COUNT {
            if self.down[i] {
                self.released[i] = true;
            }
        }
        self.down = [false; KEY_COUNT];
        self.buttons_down = [false; 3];
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn press_is_reported_for_one_frame() {
        let mut i = Input::default();
        i.set_key(Key::W, true);
        assert!(i.key_pressed(Key::W) && i.key_down(Key::W));
        i.begin_frame();
        assert!(!i.key_pressed(Key::W) && i.key_down(Key::W));
        i.set_key(Key::W, false);
        assert!(i.key_released(Key::W) && !i.key_down(Key::W));
    }
}
