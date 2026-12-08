//! TrueType (`glyf` outline) parser and anti-aliased rasterizer, so the
//! engine can draw any language (Hangul included) from a `.ttf` without crates.
//!
//! Supported: `cmap` formats 4 and 12, simple and composite glyphs, `hmtx`
//! advances, and variable fonts (`fvar`/`avar`/`gvar`: e.g. pick weight 400 of
//! Noto Sans KR VF). Not supported: CFF/OTF outlines, kerning, hinting.

use std::collections::HashMap;

/// A parsed font file.
pub(crate) struct FontData {
    data: Vec<u8>,
    units_per_em: f32,
    ascent: f32,
    descent: f32,
    line_gap: f32,
    num_glyphs: u16,
    num_hmetrics: u16,
    loca_long: bool,
    glyf: usize,
    loca: usize,
    hmtx: usize,
    cmap: Cmap,
    cache: std::cell::RefCell<HashMap<char, u16>>,
    axes: Vec<Axis>,
    avar: Option<usize>,
    gvar: Option<Gvar>,
    /// Normalized design coordinates (-1..1 per axis); empty = default instance.
    coords: Vec<f32>,
    /// Advance changes from variations, font units.
    advance_deltas: std::cell::RefCell<HashMap<u16, f32>>,
}

/// Per-point `(x, y)` deltas.
type Deltas = (Vec<f32>, Vec<f32>);

struct Axis {
    tag: [u8; 4],
    min: f32,
    default: f32,
    max: f32,
}

struct Gvar {
    axis_count: usize,
    shared_tuples: usize,
    data: usize,
    offsets: usize,
    long_offsets: bool,
}

enum Cmap {
    Format4(usize),
    Format12(usize),
}

/// Coverage bitmap of one glyph. `left`/`top` place it relative to the pen
/// position on the baseline (pixels, y down).
#[derive(Debug)]
pub(crate) struct GlyphBitmap {
    pub width: u32,
    pub height: u32,
    pub left: i32,
    pub top: i32,
    pub alpha: Vec<u8>,
}

fn rd16(d: &[u8], o: usize) -> Result<u16, String> {
    d.get(o..o + 2).map(|b| u16::from_be_bytes([b[0], b[1]])).ok_or_else(|| "font: out of range".into())
}
fn rdi16(d: &[u8], o: usize) -> Result<i16, String> {
    rd16(d, o).map(|v| v as i16)
}
fn rd32(d: &[u8], o: usize) -> Result<u32, String> {
    d.get(o..o + 4).map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]])).ok_or_else(|| "font: out of range".into())
}

impl FontData {
    pub(crate) fn parse(data: Vec<u8>) -> Result<FontData, String> {
        let d = &data;
        let tag = rd32(d, 0)?;
        if tag != 0x0001_0000 && tag != u32::from_be_bytes(*b"true") {
            return Err(if &d[..4] == b"OTTO" {
                "font: CFF (.otf) outlines are not supported, use a TrueType .ttf".into()
            } else {
                "font: not a TrueType file".into()
            });
        }
        let n = rd16(d, 4)? as usize;
        let mut tables = HashMap::new();
        for i in 0..n {
            let r = 12 + 16 * i;
            let tag: [u8; 4] = d.get(r..r + 4).ok_or("font: bad table directory")?.try_into().unwrap();
            tables.insert(tag, rd32(d, r + 8)? as usize);
        }
        let t = |name: &[u8; 4]| {
            tables.get(name).copied().ok_or_else(|| format!("font: missing '{}' table", String::from_utf8_lossy(name)))
        };
        let (head, hhea, maxp) = (t(b"head")?, t(b"hhea")?, t(b"maxp")?);
        let glyf = t(b"glyf")?;
        let cmap_off = t(b"cmap")?;

        // Prefer a full-Unicode (format 12) subtable, then BMP (format 4).
        let mut cmap = None;
        for i in 0..rd16(d, cmap_off + 2)? as usize {
            let r = cmap_off + 4 + 8 * i;
            let (platform, encoding) = (rd16(d, r)?, rd16(d, r + 2)?);
            let sub = cmap_off + rd32(d, r + 4)? as usize;
            let unicode = platform == 0 || (platform == 3 && (encoding == 1 || encoding == 10));
            if !unicode {
                continue;
            }
            match rd16(d, sub)? {
                12 => cmap = Some(Cmap::Format12(sub)),
                4 if cmap.is_none() => cmap = Some(Cmap::Format4(sub)),
                _ => {}
            }
        }

        let mut axes = Vec::new();
        if let Some(&fvar) = tables.get(b"fvar") {
            let first = fvar + rd16(d, fvar + 4)? as usize;
            let size = rd16(d, fvar + 10)? as usize;
            for i in 0..rd16(d, fvar + 8)? as usize {
                let a = first + i * size;
                let fixed = |o: usize| rd32(d, o).map(|v| v as i32 as f32 / 65536.0);
                axes.push(Axis {
                    tag: d[a..a + 4].try_into().unwrap(),
                    min: fixed(a + 4)?,
                    default: fixed(a + 8)?,
                    max: fixed(a + 12)?,
                });
            }
        }
        let gvar = match tables.get(b"gvar") {
            Some(&g) => Some(Gvar {
                axis_count: rd16(d, g + 4)? as usize,
                shared_tuples: g + rd32(d, g + 8)? as usize,
                long_offsets: rd16(d, g + 14)? & 1 != 0,
                data: g + rd32(d, g + 16)? as usize,
                offsets: g + 20,
            }),
            None => None,
        };

        Ok(FontData {
            axes,
            avar: tables.get(b"avar").copied(),
            gvar,
            coords: Vec::new(),
            advance_deltas: Default::default(),
            units_per_em: rd16(d, head + 18)? as f32,
            loca_long: rdi16(d, head + 50)? != 0,
            ascent: rdi16(d, hhea + 4)? as f32,
            descent: rdi16(d, hhea + 6)? as f32,
            line_gap: rdi16(d, hhea + 8)? as f32,
            num_hmetrics: rd16(d, hhea + 34)?,
            num_glyphs: rd16(d, maxp + 4)?,
            glyf,
            loca: t(b"loca")?,
            hmtx: t(b"hmtx")?,
            cmap: cmap.ok_or("font: no Unicode cmap")?,
            cache: Default::default(),
            data,
        })
    }

    /// Choose a variable-font instance, e.g. `[(*b"wght", 400.0)]`. Axes not
    /// listed keep their default; unknown tags are ignored.
    pub(crate) fn set_variation(&mut self, settings: &[([u8; 4], f32)]) {
        let mut coords: Vec<f32> = self
            .axes
            .iter()
            .map(|a| {
                let v = settings.iter().find(|(t, _)| *t == a.tag).map_or(a.default, |s| s.1).clamp(a.min, a.max);
                if v < a.default {
                    (v - a.default) / (a.default - a.min).max(1e-6)
                } else {
                    (v - a.default) / (a.max - a.default).max(1e-6)
                }
            })
            .collect();
        if let Some(avar) = self.avar {
            let _ = self.apply_avar(avar, &mut coords);
        }
        self.coords = if coords.iter().all(|&c| c == 0.0) { Vec::new() } else { coords };
        self.advance_deltas.borrow_mut().clear();
    }

    /// Piecewise-linear remap of normalized coordinates (`avar` segment maps).
    fn apply_avar(&self, avar: usize, coords: &mut [f32]) -> Result<(), String> {
        let d = &self.data;
        let mut p = avar + 8;
        for c in coords.iter_mut().take(rd16(d, avar + 6)? as usize) {
            let n = rd16(d, p)? as usize;
            let map: Vec<(f32, f32)> = (0..n)
                .map(|i| Ok((rdi16(d, p + 2 + 4 * i)? as f32 / 16384.0, rdi16(d, p + 4 + 4 * i)? as f32 / 16384.0)))
                .collect::<Result<_, String>>()?;
            p += 2 + 4 * n;
            if let Some(k) = map.windows(2).position(|w| *c >= w[0].0 && *c <= w[1].0) {
                let (a, b) = (map[k], map[k + 1]);
                *c = if b.0 > a.0 { a.1 + (*c - a.0) / (b.0 - a.0) * (b.1 - a.1) } else { a.1 };
            }
        }
        Ok(())
    }

    /// `gvar` point deltas for glyph `gid` at the current instance. `n` counts
    /// all points including the 4 phantom points. With `iup` (contour ends and
    /// original coordinates of a simple glyph), points a tuple leaves out are
    /// interpolated from their neighbours.
    fn deltas(&self, gid: u16, n: usize, iup: Option<(&[usize], &[f32], &[f32])>) -> Option<Deltas> {
        let g = self.gvar.as_ref()?;
        if self.coords.is_empty() {
            return None;
        }
        self.deltas_inner(g, gid, n, iup).ok().flatten()
    }

    fn deltas_inner(
        &self,
        g: &Gvar,
        gid: u16,
        n: usize,
        iup: Option<(&[usize], &[f32], &[f32])>,
    ) -> Result<Option<Deltas>, String> {
        let d = &self.data;
        let (start, end) = if g.long_offsets {
            (rd32(d, g.offsets + 4 * gid as usize)? as usize, rd32(d, g.offsets + 4 * gid as usize + 4)? as usize)
        } else {
            (rd16(d, g.offsets + 2 * gid as usize)? as usize * 2, rd16(d, g.offsets + 2 * gid as usize + 2)? as usize * 2)
        };
        if end <= start {
            return Ok(None);
        }
        let base = g.data + start;
        let count_word = rd16(d, base)?;
        let mut serial = base + rd16(d, base + 2)? as usize;
        let shared_points = if count_word & 0x8000 != 0 { Some(read_points(d, &mut serial)?) } else { None };
        let (mut dx, mut dy) = (vec![0f32; n], vec![0f32; n]);
        let mut hdr = base + 4;
        let axes = g.axis_count;
        let f2 = |o: usize| rdi16(d, o).map(|v| v as f32 / 16384.0);
        for _ in 0..(count_word & 0x0fff) {
            let size = rd16(d, hdr)? as usize;
            let index = rd16(d, hdr + 2)?;
            hdr += 4;
            let peak: Vec<f32> = if index & 0x8000 != 0 {
                let v = (0..axes).map(|a| f2(hdr + 2 * a)).collect::<Result<_, _>>()?;
                hdr += 2 * axes;
                v
            } else {
                let t = g.shared_tuples + 2 * axes * (index & 0x0fff) as usize;
                (0..axes).map(|a| f2(t + 2 * a)).collect::<Result<_, _>>()?
            };
            let region: Option<(Vec<f32>, Vec<f32>)> = if index & 0x4000 != 0 {
                let s = (0..axes).map(|a| f2(hdr + 2 * a)).collect::<Result<_, _>>()?;
                let e = (0..axes).map(|a| f2(hdr + 2 * axes + 2 * a)).collect::<Result<_, _>>()?;
                hdr += 4 * axes;
                Some((s, e))
            } else {
                None
            };
            let next_serial = serial + size;
            let scalar = tuple_scalar(&self.coords, &peak, region.as_ref());
            if scalar != 0.0 {
                let mut p = serial;
                let points = if index & 0x2000 != 0 { read_points(d, &mut p)? } else { shared_points.clone().unwrap_or_default() };
                let count = if points.is_empty() { n } else { points.len() };
                let xs = read_deltas(d, &mut p, count)?;
                let ys = read_deltas(d, &mut p, count)?;
                let (mut tx, mut ty) = (vec![0f32; n], vec![0f32; n]);
                let mut touched = vec![points.is_empty(); n];
                for k in 0..count {
                    let i = if points.is_empty() { k } else { points[k] as usize };
                    if i < n {
                        tx[i] = xs[k];
                        ty[i] = ys[k];
                        touched[i] = true;
                    }
                }
                if let (false, Some((ends, ox, oy))) = (points.is_empty(), iup) {
                    interpolate_untouched(ends, ox, &mut tx, &touched);
                    interpolate_untouched(ends, oy, &mut ty, &touched);
                }
                for i in 0..n {
                    dx[i] += tx[i] * scalar;
                    dy[i] += ty[i] * scalar;
                }
            }
            serial = next_serial;
        }
        Ok(Some((dx, dy)))
    }

    fn scale(&self, px: f32) -> f32 {
        px / self.units_per_em
    }

    /// `(ascent, descent, line_gap)` in pixels; descent is negative.
    pub(crate) fn metrics(&self, px: f32) -> (f32, f32, f32) {
        let s = self.scale(px);
        (self.ascent * s, self.descent * s, self.line_gap * s)
    }

    /// Glyph id for `c`, 0 (the "missing" box) when the font lacks it.
    pub(crate) fn glyph_id(&self, c: char) -> u16 {
        if let Some(&g) = self.cache.borrow().get(&c) {
            return g;
        }
        let g = self.lookup(c as u32).unwrap_or(0);
        self.cache.borrow_mut().insert(c, g);
        g
    }

    fn lookup(&self, c: u32) -> Result<u16, String> {
        let d = &self.data;
        match self.cmap {
            Cmap::Format12(o) => {
                let groups = rd32(d, o + 12)? as usize;
                let (mut lo, mut hi) = (0, groups);
                while lo < hi {
                    let mid = (lo + hi) / 2;
                    let g = o + 16 + 12 * mid;
                    let (start, end) = (rd32(d, g)?, rd32(d, g + 4)?);
                    if c < start {
                        hi = mid;
                    } else if c > end {
                        lo = mid + 1;
                    } else {
                        return Ok((rd32(d, g + 8)? + (c - start)) as u16);
                    }
                }
                Ok(0)
            }
            Cmap::Format4(o) => {
                if c > 0xffff {
                    return Ok(0);
                }
                let segs = rd16(d, o + 6)? as usize / 2;
                let ends = o + 14;
                let starts = ends + 2 * segs + 2;
                let deltas = starts + 2 * segs;
                let ranges = deltas + 2 * segs;
                for i in 0..segs {
                    if rd16(d, ends + 2 * i)? as u32 >= c {
                        let start = rd16(d, starts + 2 * i)? as u32;
                        if start > c {
                            return Ok(0);
                        }
                        let delta = rd16(d, deltas + 2 * i)?;
                        let range = rd16(d, ranges + 2 * i)? as usize;
                        if range == 0 {
                            return Ok((c as u16).wrapping_add(delta));
                        }
                        let addr = ranges + 2 * i + range + 2 * (c - start) as usize;
                        let g = rd16(d, addr)?;
                        return Ok(if g == 0 { 0 } else { g.wrapping_add(delta) });
                    }
                }
                Ok(0)
            }
        }
    }

    /// Horizontal advance of a glyph in pixels.
    pub(crate) fn advance(&self, gid: u16, px: f32) -> f32 {
        let i = gid.min(self.num_hmetrics.saturating_sub(1)) as usize;
        let base = rd16(&self.data, self.hmtx + 4 * i).unwrap_or(0) as f32;
        (base + self.advance_delta(gid)) * self.scale(px)
    }

    /// Advance change at the current instance: the spread of the two
    /// horizontal phantom points' deltas.
    fn advance_delta(&self, gid: u16) -> f32 {
        if self.gvar.is_none() || self.coords.is_empty() {
            return 0.0;
        }
        if let Some(&v) = self.advance_deltas.borrow().get(&gid) {
            return v;
        }
        let n = self.point_count(gid).unwrap_or(0) + 4;
        let v = self.deltas(gid, n, None).map_or(0.0, |(dx, _)| dx[n - 3] - dx[n - 4]);
        self.advance_deltas.borrow_mut().insert(gid, v);
        v
    }

    /// Outline points of a simple glyph, or components of a composite.
    fn point_count(&self, gid: u16) -> Result<usize, String> {
        let Some((start, _)) = self.glyph_range(gid) else { return Ok(0) };
        let d = &self.data;
        let contours = rdi16(d, start)?;
        if contours >= 0 {
            let n = contours as usize;
            return Ok(if n == 0 { 0 } else { rd16(d, start + 10 + 2 * (n - 1))? as usize + 1 });
        }
        let (mut p, mut count) = (start + 10, 0);
        loop {
            let flags = rd16(d, p)?;
            count += 1;
            p += 4 + if flags & 1 != 0 { 4 } else { 2 };
            p += if flags & 8 != 0 { 2 } else if flags & 0x40 != 0 { 4 } else if flags & 0x80 != 0 { 8 } else { 0 };
            if flags & 0x20 == 0 {
                return Ok(count);
            }
        }
    }

    fn glyph_range(&self, gid: u16) -> Option<(usize, usize)> {
        if gid >= self.num_glyphs {
            return None;
        }
        let (a, b) = if self.loca_long {
            (
                rd32(&self.data, self.loca + 4 * gid as usize).ok()? as usize,
                rd32(&self.data, self.loca + 4 * gid as usize + 4).ok()? as usize,
            )
        } else {
            (
                rd16(&self.data, self.loca + 2 * gid as usize).ok()? as usize * 2,
                rd16(&self.data, self.loca + 2 * gid as usize + 2).ok()? as usize * 2,
            )
        };
        (b > a).then_some((self.glyf + a, self.glyf + b))
    }

    /// Outline contours in font units: points `(x, y, on_curve)`.
    fn outline(&self, gid: u16, depth: u32, out: &mut Vec<Vec<(f32, f32, bool)>>) -> Result<(), String> {
        let Some((start, _)) = self.glyph_range(gid) else { return Ok(()) };
        if depth > 8 {
            return Err("font: composite glyph nesting too deep".into());
        }
        let d = &self.data;
        let contours = rdi16(d, start)?;
        if contours >= 0 {
            let n = contours as usize;
            let mut ends = Vec::with_capacity(n);
            for i in 0..n {
                ends.push(rd16(d, start + 10 + 2 * i)? as usize);
            }
            let npts = ends.last().map_or(0, |e| e + 1);
            let ins_len = rd16(d, start + 10 + 2 * n)? as usize;
            let mut p = start + 12 + 2 * n + ins_len;
            let mut flags = Vec::with_capacity(npts);
            while flags.len() < npts {
                let f = *d.get(p).ok_or("font: truncated flags")?;
                p += 1;
                flags.push(f);
                if f & 8 != 0 {
                    let rep = *d.get(p).ok_or("font: truncated flags")?;
                    p += 1;
                    for _ in 0..rep {
                        flags.push(f);
                    }
                }
            }
            let mut read_coords = |short: u8, same: u8| -> Result<Vec<f32>, String> {
                let mut v = 0i32;
                let mut out = Vec::with_capacity(npts);
                for &f in flags.iter().take(npts) {
                    if f & short != 0 {
                        let b = *d.get(p).ok_or("font: truncated coords")? as i32;
                        p += 1;
                        v += if f & same != 0 { b } else { -b };
                    } else if f & same == 0 {
                        v += rdi16(d, p)? as i32;
                        p += 2;
                    }
                    out.push(v as f32);
                }
                Ok(out)
            };
            let mut xs = read_coords(2, 16)?;
            let mut ys = read_coords(4, 32)?;
            if let Some((dx, dy)) = self.deltas(gid, npts + 4, Some((&ends, &xs, &ys))) {
                for i in 0..npts {
                    xs[i] += dx[i];
                    ys[i] += dy[i];
                }
            }
            let mut first = 0;
            for &e in &ends {
                out.push((first..=e.min(npts - 1)).map(|i| (xs[i], ys[i], flags[i] & 1 != 0)).collect());
                first = e + 1;
            }
        } else {
            let mut p = start + 10;
            let comp_deltas = self.point_count(gid).ok().and_then(|n| self.deltas(gid, n + 4, None));
            let mut comp = 0;
            loop {
                let flags = rd16(d, p)?;
                let child = rd16(d, p + 2)?;
                p += 4;
                let (dx, dy) = if flags & 1 != 0 {
                    p += 4;
                    (rdi16(d, p - 4)? as f32, rdi16(d, p - 2)? as f32)
                } else {
                    p += 2;
                    (d[p - 2] as i8 as f32, d[p - 1] as i8 as f32)
                };
                let (mut dx, mut dy) = if flags & 2 != 0 { (dx, dy) } else { (0.0, 0.0) }; // point matching: ignored
                if let Some((vx, vy)) = &comp_deltas
                    && flags & 2 != 0
                {
                    dx += vx[comp];
                    dy += vy[comp];
                }
                comp += 1;
                let f2 = |o: usize| rdi16(d, o).map(|v| v as f32 / 16384.0);
                let (mut a, mut b, mut c, mut dd) = (1.0, 0.0, 0.0, 1.0);
                if flags & 8 != 0 {
                    a = f2(p)?;
                    dd = a;
                    p += 2;
                } else if flags & 0x40 != 0 {
                    a = f2(p)?;
                    dd = f2(p + 2)?;
                    p += 4;
                } else if flags & 0x80 != 0 {
                    a = f2(p)?;
                    b = f2(p + 2)?;
                    c = f2(p + 4)?;
                    dd = f2(p + 6)?;
                    p += 8;
                }
                let mut parts = Vec::new();
                self.outline(child, depth + 1, &mut parts)?;
                for contour in parts {
                    out.push(contour.into_iter().map(|(x, y, on)| (a * x + c * y + dx, b * x + dd * y + dy, on)).collect());
                }
                if flags & 0x20 == 0 {
                    break;
                }
            }
        }
        Ok(())
    }

    /// Rasterize a glyph at `px` pixels per em. `None` for empty glyphs (space).
    pub(crate) fn rasterize(&self, gid: u16, px: f32) -> Option<GlyphBitmap> {
        let mut contours = Vec::new();
        self.outline(gid, 0, &mut contours).ok()?;
        let s = self.scale(px);
        let mut lines: Vec<[(f32, f32); 2]> = Vec::new();
        for c in &contours {
            flatten(c, s, &mut lines);
        }
        if lines.is_empty() {
            return None;
        }
        let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for l in &lines {
            for &(x, y) in l {
                x0 = x0.min(x);
                x1 = x1.max(x);
                y0 = y0.min(y);
                y1 = y1.max(y);
            }
        }
        // Pixel grid aligned so the pen origin stays on an integer pixel.
        let left = x0.floor() as i32;
        let top = y0.floor() as i32;
        let w = (x1.ceil() as i32 - left).max(1) as usize;
        let h = (y1.ceil() as i32 - top).max(1) as usize;
        let mut acc = vec![0f32; w * h + w + 3];
        for l in &lines {
            let p = |(x, y): (f32, f32)| (x - left as f32, y - top as f32);
            draw_line(&mut acc, w, h, p(l[0]), p(l[1]));
        }
        let mut sum = 0.0;
        let alpha = acc[..w * h]
            .iter()
            .map(|a| {
                sum += a;
                (sum.abs().min(1.0) * 255.0 + 0.5) as u8
            })
            .collect();
        Some(GlyphBitmap { width: w as u32, height: h as u32, left, top, alpha })
    }
}

/// Packed point numbers; empty means "all points".
fn read_points(d: &[u8], p: &mut usize) -> Result<Vec<u16>, String> {
    let mut count = *d.get(*p).ok_or("gvar: eof")? as usize;
    *p += 1;
    if count & 0x80 != 0 {
        count = ((count & 0x7f) << 8) | *d.get(*p).ok_or("gvar: eof")? as usize;
        *p += 1;
    }
    let mut out = Vec::with_capacity(count);
    let mut last = 0u16;
    while out.len() < count {
        let ctl = *d.get(*p).ok_or("gvar: eof")?;
        *p += 1;
        for _ in 0..(ctl & 0x7f) as usize + 1 {
            if out.len() >= count {
                break;
            }
            let v = if ctl & 0x80 != 0 {
                *p += 2;
                rd16(d, *p - 2)?
            } else {
                *p += 1;
                *d.get(*p - 1).ok_or("gvar: eof")? as u16
            };
            last = last.wrapping_add(v);
            out.push(last);
        }
    }
    Ok(out)
}

/// Packed deltas (runs of zero, byte or word values).
fn read_deltas(d: &[u8], p: &mut usize, count: usize) -> Result<Vec<f32>, String> {
    let mut out = Vec::with_capacity(count);
    while out.len() < count {
        let ctl = *d.get(*p).ok_or("gvar: eof")?;
        *p += 1;
        let run = (ctl & 0x3f) as usize + 1;
        for _ in 0..run {
            if out.len() >= count {
                break;
            }
            out.push(if ctl & 0x80 != 0 {
                0.0
            } else if ctl & 0x40 != 0 {
                *p += 2;
                rdi16(d, *p - 2)? as f32
            } else {
                *p += 1;
                *d.get(*p - 1).ok_or("gvar: eof")? as i8 as f32
            });
        }
    }
    Ok(out)
}

/// How much a tuple applies at `coords` (0..1).
fn tuple_scalar(coords: &[f32], peak: &[f32], region: Option<&(Vec<f32>, Vec<f32>)>) -> f32 {
    let mut s = 1.0;
    for (i, &p) in peak.iter().enumerate() {
        let v = coords.get(i).copied().unwrap_or(0.0);
        if p == 0.0 {
            continue;
        }
        if v == p {
            continue;
        }
        if let Some((start, end)) = region {
            let (a, b) = (start[i], end[i]);
            if v < a || v > b {
                return 0.0;
            }
            s *= if v < p { (v - a) / (p - a) } else { (b - v) / (b - p) };
        } else {
            if v == 0.0 || v < p.min(0.0) || v > p.max(0.0) {
                return 0.0;
            }
            s *= v / p;
        }
    }
    s
}

/// IUP: give points a tuple left out a delta interpolated (or shifted) from
/// the nearest touched points before and after them on the same contour.
fn interpolate_untouched(ends: &[usize], orig: &[f32], delta: &mut [f32], touched: &[bool]) {
    let mut first = 0;
    for &end in ends {
        let idx: Vec<usize> = (first..=end).filter(|&i| touched[i]).collect();
        if !idx.is_empty() {
            for k in 0..idx.len() {
                let (a, b) = (idx[k], idx[(k + 1) % idx.len()]);
                // Untouched points strictly between a and b, wrapping around the contour.
                let mut i = if a == end { first } else { a + 1 };
                while i != b {
                    let (oa, ob, o) = (orig[a], orig[b], orig[i]);
                    let (da, db) = (delta[a], delta[b]);
                    delta[i] = if oa == ob {
                        if da == db { da } else { 0.0 }
                    } else {
                        let (lo, hi, dlo, dhi) = if oa < ob { (oa, ob, da, db) } else { (ob, oa, db, da) };
                        if o <= lo {
                            dlo
                        } else if o >= hi {
                            dhi
                        } else {
                            dlo + (o - lo) / (hi - lo) * (dhi - dlo)
                        }
                    };
                    i = if i == end { first } else { i + 1 };
                }
            }
        }
        first = end + 1;
    }
}

/// Turn a quadratic TrueType contour into line segments in pixel space
/// (y flipped to point down, origin at the pen position).
fn flatten(c: &[(f32, f32, bool)], s: f32, out: &mut Vec<[(f32, f32); 2]>) {
    let n = c.len();
    if n < 2 {
        return;
    }
    let pts: Vec<((f32, f32), bool)> = c.iter().map(|&(x, y, on)| ((x * s, -y * s), on)).collect();
    let mid = |a: (f32, f32), b: (f32, f32)| ((a.0 + b.0) * 0.5, (a.1 + b.1) * 0.5);
    // Walk the contour starting from an on-curve point, ending back on it.
    // With no on-curve points, start at the implied midpoint of the last two.
    type Pt = ((f32, f32), bool);
    let (start, seq): ((f32, f32), Vec<Pt>) = match pts.iter().position(|p| p.1) {
        Some(i) => (pts[i].0, (1..=n).map(|k| pts[(i + k) % n]).collect()),
        None => {
            let start = mid(pts[n - 1].0, pts[0].0);
            (start, pts.iter().copied().chain(std::iter::once((start, true))).collect())
        }
    };
    let mut cur = start;
    let mut ctrl: Option<(f32, f32)> = None;
    for (pt, on) in seq {
        match (on, ctrl) {
            (true, None) => out.push([cur, pt]),
            (true, Some(cp)) => quad(cur, cp, pt, out),
            (false, None) => {
                ctrl = Some(pt);
                continue;
            }
            (false, Some(cp)) => {
                let m = mid(cp, pt);
                quad(cur, cp, m, out);
                cur = m;
                ctrl = Some(pt);
                continue;
            }
        }
        cur = pt;
        ctrl = None;
    }
}

fn quad(a: (f32, f32), b: (f32, f32), c: (f32, f32), out: &mut Vec<[(f32, f32); 2]>) {
    let dev = ((a.0 - 2.0 * b.0 + c.0).powi(2) + (a.1 - 2.0 * b.1 + c.1).powi(2)).sqrt();
    let n = ((dev * 2.0).sqrt().ceil() as usize).clamp(1, 16);
    let mut prev = a;
    for i in 1..=n {
        let t = i as f32 / n as f32;
        let u = 1.0 - t;
        let p = (u * u * a.0 + 2.0 * u * t * b.0 + t * t * c.0, u * u * a.1 + 2.0 * u * t * b.1 + t * t * c.1);
        out.push([prev, p]);
        prev = p;
    }
}

/// Signed-area coverage accumulation (the font-rs technique): each edge adds
/// its exact area contribution per pixel; a running sum then gives coverage.
fn draw_line(acc: &mut [f32], w: usize, h: usize, p0: (f32, f32), p1: (f32, f32)) {
    if p0.1 == p1.1 {
        return;
    }
    let (dir, p0, p1) = if p0.1 < p1.1 { (1.0, p0, p1) } else { (-1.0, p1, p0) };
    let dxdy = (p1.0 - p0.0) / (p1.1 - p0.1);
    let mut x = p0.0;
    let y_start = p0.1.max(0.0) as usize;
    if p0.1 < 0.0 {
        x -= p0.1 * dxdy;
    }
    let y_end = (p1.1.ceil() as usize).min(h);
    let wf = w as f32;
    for y in y_start..y_end {
        let ls = y * w;
        let dy = (y as f32 + 1.0).min(p1.1) - (y as f32).max(p0.1);
        let xnext = x + dxdy * dy;
        let d = dy * dir;
        let (xa, xb) = if x < xnext { (x, xnext) } else { (xnext, x) };
        let (xa, xb) = (xa.clamp(0.0, wf), xb.clamp(0.0, wf));
        let xa_floor = xa.floor();
        let xai = xa_floor as usize;
        let xb_ceil = xb.ceil();
        let xbi = xb_ceil as usize;
        if xbi <= xai + 1 {
            let xmf = 0.5 * (x + xnext).clamp(0.0, 2.0 * wf) - xa_floor;
            acc[ls + xai] += d - d * xmf;
            acc[ls + xai + 1] += d * xmf;
        } else {
            let s = 1.0 / (xb - xa);
            let xaf = xa - xa_floor;
            let a0 = 0.5 * s * (1.0 - xaf) * (1.0 - xaf);
            let xbf = xb - xb_ceil + 1.0;
            let am = 0.5 * s * xbf * xbf;
            acc[ls + xai] += d * a0;
            if xbi == xai + 2 {
                acc[ls + xai + 1] += d * (1.0 - a0 - am);
            } else {
                let a1 = s * (1.5 - xaf);
                acc[ls + xai + 1] += d * (a1 - a0);
                for xi in xai + 2..xbi - 1 {
                    acc[ls + xi] += d * s;
                }
                let a2 = a1 + (xbi - xai - 3) as f32 * s;
                acc[ls + xbi - 1] += d * (1.0 - a2 - am);
            }
            acc[ls + xbi] += d * am;
        }
        x = xnext;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rasterizes_a_square_with_full_coverage_inside() {
        let mut acc = vec![0f32; 10 * 10 + 13];
        let sq = [(2.0, 2.0), (8.0, 2.0), (8.0, 8.0), (2.0, 8.0)];
        for i in 0..4 {
            draw_line(&mut acc, 10, 10, sq[i], sq[(i + 1) % 4]);
        }
        let mut sum = 0.0;
        let cov: Vec<f32> = acc[..100].iter().map(|a| {
            sum += a;
            sum.abs().min(1.0)
        }).collect();
        assert!((cov[5 * 10 + 5] - 1.0).abs() < 1e-4);
        assert!(cov[0].abs() < 1e-4);
        assert!(cov[5 * 10 + 9].abs() < 1e-4);
        let total: f32 = cov.iter().sum();
        assert!((total - 36.0).abs() < 1e-3);
    }

    #[test]
    fn iup_interpolates_between_touched_points() {
        // One contour of 4 points on a line; points 0 and 2 touched.
        let ends = [3];
        let orig = [0.0, 50.0, 100.0, 200.0];
        let mut d = [10.0, 0.0, 20.0, 0.0];
        interpolate_untouched(&ends, &orig, &mut d, &[true, false, true, false]);
        assert_eq!(d[1], 15.0); // halfway between 10 and 20
        assert_eq!(d[3], 20.0); // beyond the range: takes the nearer end's delta
    }

    #[test]
    fn tuple_scalar_ramps_toward_peak() {
        assert_eq!(tuple_scalar(&[0.5], &[1.0], None), 0.5);
        assert_eq!(tuple_scalar(&[-0.5], &[1.0], None), 0.0);
        assert_eq!(tuple_scalar(&[1.0], &[1.0], None), 1.0);
        let region = (vec![0.0], vec![1.0]);
        assert_eq!(tuple_scalar(&[0.75], &[0.5], Some(&region)), 0.5);
    }

    #[test]
    fn variable_font_weight_changes_the_outline() {
        let Ok(bytes) = std::fs::read(concat!(env!("HOME"), "/.fonts/NotoSansKR.ttf")) else { return };
        let mut f = FontData::parse(bytes).unwrap();
        let g = f.glyph_id('한');
        assert_ne!(g, 0);
        let ink = |f: &FontData| f.rasterize(g, 48.0).unwrap().alpha.iter().map(|&a| a as u32).sum::<u32>();
        let thin = ink(&f);
        f.set_variation(&[(*b"wght", 700.0)]);
        let bold = ink(&f);
        assert!(bold > thin * 2, "bold {bold} vs thin {thin}");
    }

    #[test]
    fn system_font_if_present() {
        // Smoke test against a real font when the machine has one.
        let Ok(bytes) = std::fs::read("/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf") else { return };
        let f = FontData::parse(bytes).unwrap();
        let g = f.glyph_id('A');
        assert_ne!(g, 0);
        let bm = f.rasterize(g, 32.0).unwrap();
        assert!(bm.width > 10 && bm.height > 15);
        assert!(bm.alpha.contains(&255));
        assert!(f.rasterize(f.glyph_id(' '), 32.0).is_none());
    }
}
