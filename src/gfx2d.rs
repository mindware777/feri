//! 2D drawing: screen-space textured quads batched per texture, drawn on top
//! of the 3D scene with alpha blending. Coordinates are window pixels, origin
//! top-left (the same space as `Input::mouse_position`).

use crate::renderer::Texture;

/// sRGB color with straight alpha, components 0..1 (as written in image editors).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Color {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Color {
    pub const WHITE: Color = Color::rgba(1.0, 1.0, 1.0, 1.0);
    pub const BLACK: Color = Color::rgba(0.0, 0.0, 0.0, 1.0);
    pub const GRAY: Color = Color::rgba(0.5, 0.5, 0.5, 1.0);
    pub const RED: Color = Color::rgba(0.9, 0.2, 0.2, 1.0);
    pub const GREEN: Color = Color::rgba(0.3, 0.8, 0.3, 1.0);
    pub const BLUE: Color = Color::rgba(0.25, 0.45, 0.9, 1.0);
    pub const YELLOW: Color = Color::rgba(1.0, 0.85, 0.2, 1.0);
    pub const TRANSPARENT: Color = Color::rgba(0.0, 0.0, 0.0, 0.0);

    pub const fn rgba(r: f32, g: f32, b: f32, a: f32) -> Color {
        Color { r, g, b, a }
    }
    pub const fn rgb(r: f32, g: f32, b: f32) -> Color {
        Color::rgba(r, g, b, 1.0)
    }
    /// From `0xRRGGBB`, e.g. `Color::hex(0x3a7bd5)`.
    pub const fn hex(rgb: u32) -> Color {
        Color::rgb(
            ((rgb >> 16) & 0xff) as f32 / 255.0,
            ((rgb >> 8) & 0xff) as f32 / 255.0,
            (rgb & 0xff) as f32 / 255.0,
        )
    }
    pub const fn with_alpha(self, a: f32) -> Color {
        Color::rgba(self.r, self.g, self.b, a)
    }

    /// Linear-light components for the GPU (the swapchain is sRGB).
    pub(crate) fn to_linear(self) -> [f32; 4] {
        let f = |c: f32| if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) };
        [f(self.r), f(self.g), f(self.b), self.a]
    }
}

/// Axis-aligned rectangle: top-left corner plus size.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect { x, y, w, h }
    }
    /// The full 0..1 texture area.
    pub const UNIT: Rect = Rect::new(0.0, 0.0, 1.0, 1.0);

    pub fn right(&self) -> f32 {
        self.x + self.w
    }
    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }
    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.right() && y >= self.y && y < self.bottom()
    }
    /// Shrink by `d` on every side (negative grows).
    pub fn inset(&self, d: f32) -> Rect {
        Rect::new(self.x + d, self.y + d, (self.w - 2.0 * d).max(0.0), (self.h - 2.0 * d).max(0.0))
    }
    /// Snap edges to whole pixels so sprites stay crisp.
    pub fn round(&self) -> Rect {
        let (x0, y0) = (self.x.round(), self.y.round());
        Rect::new(x0, y0, self.right().round() - x0, self.bottom().round() - y0)
    }
}

/// A texture split into a 3x3 grid so it can be stretched to any size while
/// keeping its corners crisp (panels, buttons). Build one with `ctx.nine_slice`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NineSlice {
    pub texture: Texture,
    /// Texture size in pixels.
    pub size: (u32, u32),
    /// Width of the fixed border, in texture pixels (same on all sides).
    pub border: f32,
    /// On-screen size of one texture pixel, in UI units (default 1).
    pub scale: f32,
}

impl NineSlice {
    pub fn new(texture: Texture, size: (u32, u32), border: f32) -> NineSlice {
        NineSlice { texture, size, border, scale: 1.0 }
    }
    /// Draw size multiplier for the borders (e.g. 2.0 for chunky pixel art).
    pub fn with_scale(mut self, scale: f32) -> NineSlice {
        self.scale = scale;
        self
    }
}

/// Vertex layout shared with `shaders/sprite.vert`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Vertex2D {
    pub pos: [f32; 2],
    pub uv: [f32; 2],
    pub color: [f32; 4],
}

/// One frame of 2D draws, in call order. Consecutive quads with the same
/// texture share a draw call.
#[derive(Default)]
pub(crate) struct Batch2D {
    pub vertices: Vec<Vertex2D>,
    /// `(texture, first vertex, vertex count)`.
    pub runs: Vec<(Texture, u32, u32)>,
}

impl Batch2D {
    pub fn clear(&mut self) {
        self.vertices.clear();
        self.runs.clear();
    }

    /// Queue a quad covering `rect` (pixels) sampling `uv` (0..1) of `tex`.
    pub fn quad(&mut self, tex: Texture, rect: Rect, uv: Rect, color: Color) {
        if rect.w <= 0.0 || rect.h <= 0.0 || color.a <= 0.0 {
            return;
        }
        let c = color.to_linear();
        let (x0, y0, x1, y1) = (rect.x, rect.y, rect.right(), rect.bottom());
        let (u0, v0, u1, v1) = (uv.x, uv.y, uv.right(), uv.bottom());
        let v = |x, y, u, w| Vertex2D { pos: [x, y], uv: [u, w], color: c };
        let first = self.vertices.len() as u32;
        self.vertices.extend_from_slice(&[
            v(x0, y0, u0, v0),
            v(x1, y0, u1, v0),
            v(x1, y1, u1, v1),
            v(x0, y0, u0, v0),
            v(x1, y1, u1, v1),
            v(x0, y1, u0, v1),
        ]);
        match self.runs.last_mut() {
            Some((t, _, count)) if *t == tex => *count += 6,
            _ => self.runs.push((tex, first, 6)),
        }
    }
}

impl Batch2D {
    /// Queue a nine-slice over `rect` (pixels). `px_per_unit` converts the
    /// slice's border (UI units) to pixels.
    pub fn nine_slice(&mut self, ns: &NineSlice, rect: Rect, tint: Color, px_per_unit: f32) {
        let (tw, th) = (ns.size.0.max(1) as f32, ns.size.1.max(1) as f32);
        let b = (ns.border * ns.scale * px_per_unit).round().min(rect.w * 0.5).min(rect.h * 0.5);
        let (bu, bv) = (ns.border / tw, ns.border / th);
        let xs = [rect.x, rect.x + b, rect.right() - b, rect.right()];
        let ys = [rect.y, rect.y + b, rect.bottom() - b, rect.bottom()];
        let us = [0.0, bu, 1.0 - bu, 1.0];
        let vs = [0.0, bv, 1.0 - bv, 1.0];
        for row in 0..3 {
            for col in 0..3 {
                let r = Rect::new(xs[col], ys[row], xs[col + 1] - xs[col], ys[row + 1] - ys[row]);
                let uv = Rect::new(us[col], vs[row], us[col + 1] - us[col], vs[row + 1] - vs[row]);
                self.quad(ns.texture, r, uv, tint);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_texture_quads_share_a_run() {
        let mut b = Batch2D::default();
        let (a, t) = (Texture(0), Texture(1));
        b.quad(a, Rect::new(0.0, 0.0, 10.0, 10.0), Rect::UNIT, Color::WHITE);
        b.quad(a, Rect::new(10.0, 0.0, 10.0, 10.0), Rect::UNIT, Color::WHITE);
        b.quad(t, Rect::new(0.0, 0.0, 10.0, 10.0), Rect::UNIT, Color::WHITE);
        b.quad(t, Rect::new(0.0, 0.0, 0.0, 10.0), Rect::UNIT, Color::WHITE); // empty: skipped
        assert_eq!(b.runs, vec![(a, 0, 12), (t, 12, 6)]);
        assert_eq!(b.vertices.len(), 18);
    }

    #[test]
    fn nine_slice_keeps_corners_fixed() {
        let mut b = Batch2D::default();
        let ns = NineSlice::new(Texture(1), (32, 32), 8.0);
        b.nine_slice(&ns, Rect::new(0.0, 0.0, 100.0, 40.0), Color::WHITE, 1.0);
        assert_eq!(b.vertices.len(), 9 * 6);
        // Top-left corner quad: 8x8 pixels sampling the 8/32 corner of the texture.
        assert_eq!(b.vertices[2].pos, [8.0, 8.0]);
        assert_eq!(b.vertices[2].uv, [0.25, 0.25]);
        // Bottom-right corner ends at the rect corner with uv 1,1.
        let last = b.vertices[9 * 6 - 4];
        assert_eq!((last.pos, last.uv), ([100.0, 40.0], [1.0, 1.0]));
    }

    #[test]
    fn srgb_to_linear_endpoints() {
        assert_eq!(Color::WHITE.to_linear(), [1.0, 1.0, 1.0, 1.0]);
        let mid = Color::rgb(0.5, 0.5, 0.5).to_linear()[0];
        assert!((mid - 0.214).abs() < 0.01);
    }

    #[test]
    fn rect_round_snaps_edges() {
        let r = Rect::new(0.4, 0.6, 10.2, 10.2).round();
        assert_eq!(r, Rect::new(0.0, 1.0, 11.0, 10.0));
    }
}
