//! Text drawing: fonts plus a glyph atlas filled on demand, so only the
//! characters actually shown (e.g. a few hundred Hangul syllables) get rasterized.

use crate::font::FontData;
use crate::gfx2d::{Batch2D, Color, Rect};
use crate::renderer::{Renderer, Texture};
use std::collections::HashMap;

/// Handle to a loaded TrueType font.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Font(pub(crate) usize);

const ATLAS: usize = 1024;

#[derive(Clone, Copy)]
struct Glyph {
    uv: Rect,
    /// Bitmap placement relative to the pen on the baseline, pixels.
    rect: Rect,
}

pub(crate) struct TextSystem {
    fonts: Vec<FontData>,
    texture: Texture,
    pixels: Vec<u8>,
    glyphs: HashMap<(usize, u16, u32), Option<Glyph>>,
    shelf_x: usize,
    shelf_y: usize,
    shelf_h: usize,
    /// Rows `[y0, y1)` of the atlas changed since the last upload.
    dirty: Option<(usize, usize)>,
}

impl TextSystem {
    pub(crate) fn new(renderer: &mut Renderer) -> TextSystem {
        let img = crate::png::Image { width: ATLAS as u32, height: ATLAS as u32, rgba: vec![0; ATLAS * ATLAS * 4] };
        let texture = renderer
            .create_texture(&img, crate::renderer::Filter::Nearest)
            .unwrap_or_else(|e| panic!("feri: glyph atlas: {e}"));
        TextSystem {
            fonts: Vec::new(),
            texture,
            pixels: img.rgba,
            glyphs: HashMap::new(),
            shelf_x: 0,
            shelf_y: 0,
            shelf_h: 0,
            dirty: None,
        }
    }

    pub(crate) fn add_font(&mut self, bytes: Vec<u8>, variation: &[([u8; 4], f32)]) -> Result<Font, String> {
        let mut f = FontData::parse(bytes)?;
        f.set_variation(variation);
        self.fonts.push(f);
        Ok(Font(self.fonts.len() - 1))
    }

    /// Height of one line: ascent - descent + line gap.
    pub(crate) fn line_height(&self, font: Font, px: f32) -> f32 {
        self.fonts.get(font.0).map_or(px, |f| {
            let (a, d, g) = f.metrics(px);
            a - d + g
        })
    }

    /// Size of `text` at `px`, with `\n` starting new lines.
    pub(crate) fn measure(&self, font: Font, text: &str, px: f32) -> (f32, f32) {
        let Some(f) = self.fonts.get(font.0) else { return (0.0, 0.0) };
        let lh = self.line_height(font, px);
        let mut w: f32 = 0.0;
        let mut lines = 0;
        for line in text.split('\n') {
            lines += 1;
            w = w.max(line.chars().map(|c| f.advance(f.glyph_id(c), px)).sum());
        }
        (w, lines as f32 * lh)
    }

    #[allow(clippy::too_many_arguments)]
    /// Queue `text` with its top-left at `(x, y)` (pixels).
    pub(crate) fn draw(&mut self, batch: &mut Batch2D, font: Font, text: &str, x: f32, y: f32, px: f32, color: Color) {
        let Some(f) = self.fonts.get(font.0) else { return };
        let (ascent, descent, gap) = f.metrics(px);
        let lh = ascent - descent + gap;
        let mut baseline = (y + ascent).round();
        for line in text.split('\n') {
            let mut pen = x.round();
            for c in line.chars() {
                let f = &self.fonts[font.0];
                let gid = f.glyph_id(c);
                let adv = f.advance(gid, px);
                if let Some(g) = self.glyph(font, gid, px) {
                    let r = Rect::new(pen + g.rect.x, baseline + g.rect.y, g.rect.w, g.rect.h);
                    batch.quad(self.texture, r, g.uv, color);
                }
                pen += adv;
            }
            baseline += lh.round();
        }
    }

    fn glyph(&mut self, font: Font, gid: u16, px: f32) -> Option<Glyph> {
        let key = (font.0, gid, (px * 4.0).round() as u32);
        if let Some(g) = self.glyphs.get(&key) {
            return *g;
        }
        let bm = self.fonts[font.0].rasterize(gid, px);
        let g = bm.and_then(|bm| {
            let (w, h) = (bm.width as usize, bm.height as usize);
            let (x, y) = self.allocate(w + 1, h + 1)?;
            for row in 0..h {
                for col in 0..w {
                    let o = ((y + row) * ATLAS + x + col) * 4;
                    self.pixels[o..o + 4].copy_from_slice(&[255, 255, 255, bm.alpha[row * w + col]]);
                }
            }
            let d = self.dirty.get_or_insert((y, y + h));
            *d = (d.0.min(y), d.1.max(y + h));
            let a = ATLAS as f32;
            Some(Glyph {
                uv: Rect::new(x as f32 / a, y as f32 / a, w as f32 / a, h as f32 / a),
                rect: Rect::new(bm.left as f32, bm.top as f32, w as f32, h as f32),
            })
        });
        self.glyphs.insert(key, g);
        g
    }

    /// Shelf packing. When the atlas is full it is wiped and refilled on
    /// demand (glyphs already queued this frame may flicker once).
    fn allocate(&mut self, w: usize, h: usize) -> Option<(usize, usize)> {
        if w > ATLAS || h > ATLAS {
            return None;
        }
        if self.shelf_x + w > ATLAS {
            self.shelf_x = 0;
            self.shelf_y += self.shelf_h;
            self.shelf_h = 0;
        }
        if self.shelf_y + h > ATLAS {
            self.pixels.fill(0);
            self.glyphs.clear();
            self.shelf_x = 0;
            self.shelf_y = 0;
            self.shelf_h = 0;
            self.dirty = Some((0, ATLAS));
        }
        let pos = (self.shelf_x, self.shelf_y);
        self.shelf_x += w;
        self.shelf_h = self.shelf_h.max(h);
        Some(pos)
    }

    /// Send newly rasterized glyphs to the GPU (at most once per frame).
    pub(crate) fn flush(&mut self, renderer: &mut Renderer) {
        if let Some((y0, y1)) = self.dirty.take() {
            let rows = &self.pixels[y0 * ATLAS * 4..y1 * ATLAS * 4];
            if let Err(e) = renderer.update_texture_rows(self.texture, y0 as u32, ATLAS as u32, (y1 - y0) as u32, rows) {
                eprintln!("feri: glyph atlas upload: {e}");
            }
        }
    }
}
