//! Immediate-mode UI with a layout pass. Spec: `docs/ui-design.md`.
//!
//! Each frame the game records a widget tree in `Game::on_ui`; the engine then
//! lays it out (Fit / Fixed / Grow sizes, anchors), draws it, and remembers the
//! rectangles. Clicks and hovers are answered from the previous frame's
//! rectangles, which is one frame late and never noticeable.
//!
//! Everything is in UI units: a 1280x720 reference screen scaled to the
//! window (fixed for the run, see CLAUDE.md).

use crate::gfx2d::{Batch2D, Color, NineSlice, Rect};
use crate::input::{Input, MouseButton};
use crate::renderer::Texture;
use crate::text::{Font, TextSystem};
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::panic::Location;

/// Reference resolution UI layouts are written for.
pub const REFERENCE_SIZE: (f32, f32) = (1280.0, 720.0);

/// Numbers accepted by size and spacing modifiers, so `200` and `200.0` both work.
pub trait Px {
    fn px(self) -> f32;
}
impl Px for f32 {
    fn px(self) -> f32 {
        self
    }
}
impl Px for i32 {
    fn px(self) -> f32 {
        self as f32
    }
}
impl Px for u32 {
    fn px(self) -> f32 {
        self as f32
    }
}
impl Px for usize {
    fn px(self) -> f32 {
        self as f32
    }
}

/// Where an area sits on the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Anchor {
    TopLeft,
    Top,
    TopRight,
    Left,
    Center,
    Right,
    BottomLeft,
    Bottom,
    BottomRight,
}

impl Anchor {
    fn factors(self) -> (f32, f32) {
        use Anchor::*;
        match self {
            TopLeft => (0.0, 0.0),
            Top => (0.5, 0.0),
            TopRight => (1.0, 0.0),
            Left => (0.0, 0.5),
            Center => (0.5, 0.5),
            Right => (1.0, 0.5),
            BottomLeft => (0.0, 1.0),
            Bottom => (0.5, 1.0),
            BottomRight => (1.0, 1.0),
        }
    }
}

/// Cross-axis placement of children.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Start,
    Center,
    End,
    /// Children fill the container's cross axis.
    Stretch,
}

/// Main-axis distribution of leftover space.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Justify {
    Start,
    Center,
    End,
    SpaceBetween,
}

/// Draw / input order, lowest first. Higher layers take the mouse first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Layer {
    Hud,
    Window,
    Modal,
    Popup,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Size {
    Fit,
    Fixed(f32),
    Grow,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Dir {
    Row,
    Column,
    Stack,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Bg {
    None,
    Color(Color),
    /// Theme button colors, varying with hover / press.
    Button(Option<Color>),
    Panel,
    Image(NineSlice, Color),
}

enum Content {
    None,
    Text { text: String, size: Option<f32>, color: Option<Color> },
    Image { tex: Texture, uv: Rect, tint: Color },
    /// Checkbox square; `owner` is the clickable row, for hover shading.
    Check { on: bool, owner: u64 },
    Slider { t: f32 },
    Progress { t: f32 },
    Slot { icon: Option<(Texture, Rect)>, count: Option<u32>, selected: bool },
}

struct Node {
    id: u64,
    children: Vec<usize>,
    dir: Dir,
    w: Size,
    h: Size,
    min: (f32, f32),
    max: (f32, f32),
    padding: [f32; 4],
    gap: f32,
    align: Align,
    justify: Justify,
    bg: Bg,
    content: Content,
    interactive: bool,
    enabled: bool,
    /// The widget changed its bound value this frame.
    changed: bool,
    fit: (f32, f32),
    rect: Rect,
}

impl Node {
    fn new(id: u64, dir: Dir) -> Node {
        Node {
            id,
            children: Vec::new(),
            dir,
            w: Size::Fit,
            h: Size::Fit,
            min: (0.0, 0.0),
            max: (f32::INFINITY, f32::INFINITY),
            padding: [0.0; 4],
            gap: 0.0,
            align: Align::Start,
            justify: Justify::Start,
            bg: Bg::None,
            content: Content::None,
            interactive: false,
            enabled: true,
            changed: false,
            fit: (0.0, 0.0),
            rect: Rect::default(),
        }
    }
}

struct Root {
    node: usize,
    anchor: Anchor,
    offset: (f32, f32),
    layer: Layer,
}

/// Look of the built-in widgets. Set once, e.g. in `on_create` via `ctx.ui().theme`.
#[derive(Clone, Debug)]
pub struct Theme {
    /// Font for all text; without one, text takes space but is not drawn.
    pub font: Option<Font>,
    pub text_size: f32,
    pub text_color: Color,
    pub button: Color,
    pub button_hover: Color,
    pub button_pressed: Color,
    pub button_disabled: Color,
    pub button_text: Color,
    pub button_padding: (f32, f32),
    pub panel: Color,
    pub panel_padding: f32,
    pub gap: f32,
    /// Selection outlines, checkmarks, slider and progress fills.
    pub accent: Color,
    /// Background of slider and progress tracks.
    pub track: Color,
    /// Optional art: when set, buttons / panels draw these instead of flat colors.
    pub button_image: Option<ButtonImages>,
    pub panel_image: Option<NineSlice>,
}

/// Nine-slice images for each button state (e.g. from the Kenney UI pack).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ButtonImages {
    pub normal: NineSlice,
    pub hover: NineSlice,
    pub pressed: NineSlice,
}

impl Default for Theme {
    fn default() -> Self {
        Theme {
            font: None,
            text_size: 18.0,
            text_color: Color::hex(0xf2f2f2),
            button: Color::hex(0x3b4252),
            button_hover: Color::hex(0x4c566a),
            button_pressed: Color::hex(0x2e3440),
            button_disabled: Color::hex(0x3b4252).with_alpha(0.5),
            button_text: Color::hex(0xeceff4),
            button_padding: (16.0, 8.0),
            panel: Color::hex(0x1d2129).with_alpha(0.85),
            panel_padding: 12.0,
            gap: 8.0,
            accent: Color::hex(0xe0a526),
            track: Color::hex(0x2a2f3a),
            button_image: None,
            panel_image: None,
        }
    }
}

/// The UI for one frame. Handed to `Game::on_ui`.
pub struct Ui {
    pub theme: Theme,
    nodes: Vec<Node>,
    roots: Vec<Root>,
    parents: Vec<usize>,
    seeds: Vec<u64>,
    counts: HashMap<(u64, u64), u32>,
    /// Previous frame: blocking rectangles in draw order `(id, rect, interactive)`.
    hits: Vec<(u64, Rect, bool)>,
    rects: HashMap<u64, Rect>,
    hot: Option<u64>,
    active: Option<u64>,
    active_right: Option<u64>,
    clicked: Option<u64>,
    right_clicked: Option<u64>,
    mouse: (f32, f32),
    drag: (f32, f32),
    wants_mouse: bool,
    scale: f32,
    screen: (f32, f32),
}

impl Ui {
    /// `window` in pixels; `ui_scale` is the player's UI size setting (1.0 = 100%).
    pub(crate) fn new(window: (u32, u32), ui_scale: f32) -> Ui {
        let scale = (window.0 as f32 / REFERENCE_SIZE.0).min(window.1 as f32 / REFERENCE_SIZE.1) * ui_scale;
        Ui {
            theme: Theme::default(),
            nodes: Vec::new(),
            roots: Vec::new(),
            parents: Vec::new(),
            seeds: Vec::new(),
            counts: HashMap::new(),
            hits: Vec::new(),
            rects: HashMap::new(),
            hot: None,
            active: None,
            active_right: None,
            clicked: None,
            right_clicked: None,
            mouse: (0.0, 0.0),
            drag: (0.0, 0.0),
            wants_mouse: false,
            scale,
            screen: (window.0 as f32 / scale, window.1 as f32 / scale),
        }
    }

    /// Pixels per UI unit (fixed for the run).
    pub fn scale(&self) -> f32 {
        self.scale
    }

    /// Screen size in UI units.
    pub fn screen_size(&self) -> (f32, f32) {
        self.screen
    }

    /// Was the mouse over (or dragging) UI this frame? Check it before
    /// letting the game react to clicks or camera drags.
    pub fn wants_mouse(&self) -> bool {
        self.wants_mouse
    }

    // ---- frame lifecycle (engine side) ----

    pub(crate) fn begin(&mut self, input: &Input) {
        let (mx, my) = input.mouse_position();
        self.mouse = (mx / self.scale, my / self.scale);
        let (dx, dy) = input.mouse_delta();
        self.drag = (dx / self.scale, dy / self.scale);
        let hit = self.hits.iter().rev().find(|(_, r, _)| r.contains(self.mouse.0, self.mouse.1));
        self.hot = hit.and_then(|&(id, _, interactive)| interactive.then_some(id));
        let over_ui = hit.is_some();

        self.clicked = None;
        self.right_clicked = None;
        if input.mouse_pressed(MouseButton::Left) {
            self.active = self.hot;
        }
        if input.mouse_released(MouseButton::Left) {
            if self.active.is_some() && self.active == self.hot {
                self.clicked = self.active;
            }
            self.active = None;
        }
        if input.mouse_pressed(MouseButton::Right) {
            self.active_right = self.hot;
        }
        if input.mouse_released(MouseButton::Right) {
            if self.active_right.is_some() && self.active_right == self.hot {
                self.right_clicked = self.active_right;
            }
            self.active_right = None;
        }
        self.wants_mouse = over_ui || self.active.is_some();

        self.nodes.clear();
        self.roots.clear();
        self.parents.clear();
        self.seeds.clear();
        self.counts.clear();
    }

    pub(crate) fn finish(&mut self, text: &mut TextSystem, batch: &mut Batch2D) {
        let order = self.layout(Some(text));
        self.hits.clear();
        self.rects.clear();
        for &ri in &order {
            self.draw(self.roots[ri].node, text, batch);
        }
    }

    /// Measure and place every node; returns root indices in draw order.
    fn layout(&mut self, text: Option<&TextSystem>) -> Vec<usize> {
        for i in (0..self.nodes.len()).rev() {
            self.measure(i, text);
        }
        let mut order: Vec<usize> = (0..self.roots.len()).collect();
        order.sort_by_key(|&i| self.roots[i].layer); // stable: keeps call order within a layer
        for &ri in &order {
            let Root { node, anchor, offset, .. } = self.roots[ri];
            let n = &self.nodes[node];
            let w = match n.w {
                Size::Grow => self.screen.0,
                _ => n.fit.0,
            };
            let h = match n.h {
                Size::Grow => self.screen.1,
                _ => n.fit.1,
            };
            let (fx, fy) = anchor.factors();
            let x = (self.screen.0 - w) * fx + offset.0;
            let y = (self.screen.1 - h) * fy + offset.1;
            self.place(node, Rect::new(x, y, w, h));
        }
        order
    }

    // ---- recording helpers ----

    #[track_caller]
    fn next_id(&mut self) -> u64 {
        let loc = Location::caller();
        let mut h = std::hash::DefaultHasher::new();
        (loc.file(), loc.line(), loc.column()).hash(&mut h);
        let loc_hash = h.finish();
        let seed = self.seeds.last().copied().unwrap_or(0);
        let n = self.counts.entry((seed, loc_hash)).or_insert(0);
        let mut h = std::hash::DefaultHasher::new();
        (seed, loc_hash, *n).hash(&mut h);
        *n += 1;
        h.finish()
    }

    fn push(&mut self, node: Node) -> usize {
        let i = self.nodes.len();
        self.nodes.push(node);
        if let Some(&p) = self.parents.last() {
            self.nodes[p].children.push(i);
        }
        i
    }

    fn container(&mut self, node: Node, f: impl FnOnce(&mut Ui)) -> usize {
        let id = node.id;
        let i = self.push(node);
        self.parents.push(i);
        self.seeds.push(id);
        f(self);
        self.seeds.pop();
        self.parents.pop();
        i
    }

    fn widget(&mut self, i: usize) -> Widget<'_> {
        Widget { ui: self, node: i }
    }

    // ---- public recording API ----

    /// A top-level region pinned to a screen anchor. All UI lives in areas.
    #[track_caller]
    pub fn area(&mut self, anchor: Anchor) -> Area<'_> {
        let id = self.next_id();
        Area { ui: self, id, anchor, offset: (0.0, 0.0), layer: Layer::Hud }
    }

    /// Lay children out left to right.
    #[track_caller]
    pub fn row(&mut self, f: impl FnOnce(&mut Ui)) -> Widget<'_> {
        let id = self.next_id();
        let i = self.container(Node::new(id, Dir::Row), f);
        self.widget(i)
    }

    /// Lay children out top to bottom.
    #[track_caller]
    pub fn column(&mut self, f: impl FnOnce(&mut Ui)) -> Widget<'_> {
        let id = self.next_id();
        let i = self.container(Node::new(id, Dir::Column), f);
        self.widget(i)
    }

    /// Children on top of each other (e.g. a badge over an icon).
    #[track_caller]
    pub fn stack(&mut self, f: impl FnOnce(&mut Ui)) -> Widget<'_> {
        let id = self.next_id();
        let i = self.container(Node::new(id, Dir::Stack), f);
        self.widget(i)
    }

    /// A column with the theme's panel background and padding.
    #[track_caller]
    pub fn panel(&mut self, f: impl FnOnce(&mut Ui)) -> Widget<'_> {
        let id = self.next_id();
        let mut n = Node::new(id, Dir::Column);
        n.bg = Bg::Panel;
        n.padding = [self.theme.panel_padding; 4];
        n.gap = self.theme.gap;
        let i = self.container(n, f);
        self.widget(i)
    }

    /// Empty space that grows to fill its parent's main axis.
    #[track_caller]
    pub fn spacer(&mut self) -> Widget<'_> {
        let id = self.next_id();
        let mut n = Node::new(id, Dir::Stack);
        n.w = Size::Grow;
        n.h = Size::Grow;
        let i = self.push(n);
        self.widget(i)
    }

    /// A line (or lines, split on `\n`) of text in the theme font.
    #[track_caller]
    pub fn text(&mut self, text: impl Into<String>) -> Widget<'_> {
        let id = self.next_id();
        let mut n = Node::new(id, Dir::Stack);
        n.content = Content::Text { text: text.into(), size: None, color: None };
        let i = self.push(n);
        self.widget(i)
    }

    /// A texture, 32x32 units unless sized.
    #[track_caller]
    pub fn image(&mut self, tex: Texture) -> Widget<'_> {
        let id = self.next_id();
        let i = self.push(image_node(id, tex));
        self.widget(i)
    }

    /// A text button. Check `.clicked()` on the result.
    #[track_caller]
    pub fn button(&mut self, label: impl Into<String>) -> Widget<'_> {
        let id = self.next_id();
        let mut n = Node::new(id, Dir::Row);
        n.bg = Bg::Button(None);
        n.interactive = true;
        n.align = Align::Center;
        n.justify = Justify::Center;
        let (px, py) = self.theme.button_padding;
        n.padding = [px, py, px, py];
        let label = label.into();
        let color = self.theme.button_text;
        let i = self.container(n, |ui| {
            let mut t = Node::new(0, Dir::Stack);
            t.content = Content::Text { text: label, size: None, color: Some(color) };
            ui.push(t);
        });
        self.widget(i)
    }

    /// A button showing a texture.
    #[track_caller]
    pub fn image_button(&mut self, tex: Texture) -> Widget<'_> {
        let id = self.next_id();
        let mut n = Node::new(id, Dir::Stack);
        n.bg = Bg::Button(None);
        n.interactive = true;
        n.align = Align::Center;
        n.padding = [6.0; 4];
        let i = self.container(n, |ui| {
            ui.push(image_node(0, tex));
        });
        self.widget(i)
    }

    /// A checkbox with a label; clicking the box or the label toggles `value`.
    #[track_caller]
    pub fn checkbox(&mut self, value: &mut bool, label: impl Into<String>) -> Widget<'_> {
        let id = self.next_id();
        let changed = self.clicked == Some(id);
        if changed {
            *value = !*value;
        }
        let mut n = Node::new(id, Dir::Row);
        n.interactive = true;
        n.align = Align::Center;
        n.gap = self.theme.gap;
        n.changed = changed;
        let (on, label) = (*value, label.into());
        let i = self.container(n, |ui| {
            let mut b = Node::new(0, Dir::Stack);
            b.w = Size::Fixed(22.0);
            b.h = Size::Fixed(22.0);
            b.content = Content::Check { on, owner: id };
            ui.push(b);
            if !label.is_empty() {
                let mut t = Node::new(0, Dir::Stack);
                t.content = Content::Text { text: label, size: None, color: None };
                ui.push(t);
            }
        });
        self.widget(i)
    }

    /// A horizontal slider editing `value` within `range` (200x20 unless sized).
    #[track_caller]
    pub fn slider(&mut self, value: &mut f32, range: std::ops::RangeInclusive<f32>) -> Widget<'_> {
        let id = self.next_id();
        let (lo, hi) = (*range.start(), *range.end());
        let mut changed = false;
        if self.active == Some(id)
            && let Some(r) = self.rects.get(&id)
        {
            let t = ((self.mouse.0 - r.x) / r.w.max(1.0)).clamp(0.0, 1.0);
            let v = lo + t * (hi - lo);
            if v != *value {
                *value = v;
                changed = true;
            }
        }
        let mut n = Node::new(id, Dir::Stack);
        n.interactive = true;
        n.w = Size::Fixed(200.0);
        n.h = Size::Fixed(20.0);
        n.changed = changed;
        let t = if hi > lo { ((*value - lo) / (hi - lo)).clamp(0.0, 1.0) } else { 0.0 };
        n.content = Content::Slider { t };
        let i = self.push(n);
        self.widget(i)
    }

    /// Cycle through `options` with < and > buttons; edits the index `value`.
    /// 240 units wide unless sized.
    #[track_caller]
    pub fn choice(&mut self, value: &mut usize, options: &[&str]) -> Widget<'_> {
        let id = self.next_id();
        let mut n = Node::new(id, Dir::Row);
        n.align = Align::Center;
        n.gap = 4.0;
        n.w = Size::Fixed(240.0);
        let mut delta: isize = 0;
        let i = self.container(n, |ui| {
            if ui.button("<").width(36).clicked() {
                delta = -1;
            }
            let label = options.get(*value).copied().unwrap_or("");
            let mut t = Node::new(0, Dir::Row);
            t.w = Size::Grow;
            t.justify = Justify::Center;
            let mut tx = Node::new(0, Dir::Stack);
            tx.content = Content::Text { text: label.to_string(), size: None, color: None };
            let ti = ui.push(t);
            ui.parents.push(ti);
            ui.push(tx);
            ui.parents.pop();
            if ui.button(">").width(36).clicked() {
                delta = 1;
            }
        });
        if delta != 0 && !options.is_empty() {
            let n = options.len() as isize;
            *value = ((*value as isize + delta).rem_euclid(n)) as usize;
            self.nodes[i].changed = true;
            // Show the new value this frame.
            let label_node = self.nodes[self.nodes[i].children[1]].children[0];
            if let Content::Text { text, .. } = &mut self.nodes[label_node].content {
                *text = options[*value].to_string();
            }
        }
        self.widget(i)
    }

    /// A progress bar, `t` in 0..1 (200x14 unless sized).
    #[track_caller]
    pub fn progress(&mut self, t: f32) -> Widget<'_> {
        let id = self.next_id();
        let mut n = Node::new(id, Dir::Stack);
        n.w = Size::Fixed(200.0);
        n.h = Size::Fixed(14.0);
        n.content = Content::Progress { t: t.clamp(0.0, 1.0) };
        let i = self.push(n);
        self.widget(i)
    }

    /// An inventory / hotbar slot (56x56 unless sized). Add `.count(n)`,
    /// `.selected(true)`, `.uv(...)`; check `.clicked()`.
    #[track_caller]
    pub fn slot(&mut self, icon: Option<Texture>) -> Widget<'_> {
        let id = self.next_id();
        let mut n = Node::new(id, Dir::Stack);
        n.interactive = true;
        n.w = Size::Fixed(56.0);
        n.h = Size::Fixed(56.0);
        n.content = Content::Slot { icon: icon.map(|t| (t, Rect::UNIT)), count: None, selected: false };
        let i = self.push(n);
        self.widget(i)
    }

    /// Give the widgets made in `f` IDs derived from `key` instead of call
    /// order. Use it for lists whose items can be reordered or removed.
    pub fn key(&mut self, key: impl Hash, f: impl FnOnce(&mut Ui)) {
        let mut h = std::hash::DefaultHasher::new();
        (self.seeds.last().copied().unwrap_or(0), 0x6b65u16, key).hash(&mut h);
        self.seeds.push(h.finish());
        f(self);
        self.seeds.pop();
    }

    // ---- layout ----

    fn text_size(&self, n: &Node) -> f32 {
        match n.content {
            Content::Text { size: Some(s), .. } => s,
            _ => self.theme.text_size,
        }
    }

    /// Bottom-up: natural (Fit) size of node `i`; children are already measured.
    fn measure(&mut self, i: usize, text: Option<&TextSystem>) {
        let n = &self.nodes[i];
        let content = match &n.content {
            Content::Text { text: t, .. } => match (self.theme.font, text) {
                (Some(f), Some(text)) => {
                    // Measure at the pixel size actually drawn, then convert back.
                    let px = self.text_size(n) * self.scale;
                    let (w, h) = text.measure(f, t, px);
                    (w / self.scale, h / self.scale)
                }
                _ => (0.0, self.text_size(n)),
            },
            Content::Image { .. } => (32.0, 32.0),
            // Sized by their Fixed defaults.
            Content::Check { .. } | Content::Slider { .. } | Content::Progress { .. } | Content::Slot { .. } => (0.0, 0.0),
            Content::None => (0.0, 0.0),
        };
        let kids: Vec<(f32, f32)> = n.children.iter().map(|&c| self.nodes[c].fit).collect();
        let gaps = n.gap * kids.len().saturating_sub(1) as f32;
        let inner = match n.dir {
            Dir::Row => (kids.iter().map(|k| k.0).sum::<f32>() + gaps, kids.iter().map(|k| k.1).fold(0.0, f32::max)),
            Dir::Column => (kids.iter().map(|k| k.0).fold(0.0, f32::max), kids.iter().map(|k| k.1).sum::<f32>() + gaps),
            Dir::Stack => (kids.iter().map(|k| k.0).fold(0.0, f32::max), kids.iter().map(|k| k.1).fold(0.0, f32::max)),
        };
        let p = n.padding;
        let natural = (content.0.max(inner.0) + p[0] + p[2], content.1.max(inner.1) + p[1] + p[3]);
        let pick = |s: Size, nat: f32| match s {
            Size::Fixed(v) => v,
            _ => nat,
        };
        let fit = (
            pick(n.w, natural.0).clamp(n.min.0, n.max.0.max(n.min.0)),
            pick(n.h, natural.1).clamp(n.min.1, n.max.1.max(n.min.1)),
        );
        self.nodes[i].fit = fit;
    }

    /// Top-down: give node `i` its rectangle and place its children.
    fn place(&mut self, i: usize, rect: Rect) {
        self.nodes[i].rect = rect;
        let n = &self.nodes[i];
        let p = n.padding;
        let inner = Rect::new(rect.x + p[0], rect.y + p[1], (rect.w - p[0] - p[2]).max(0.0), (rect.h - p[1] - p[3]).max(0.0));
        let children = n.children.clone();
        if children.is_empty() {
            return;
        }
        let (dir, gap, align, justify) = (n.dir, n.gap, n.align, n.justify);
        let cross = |fit: f32, size: Size, avail: f32| -> (f32, f32) {
            let s = if size == Size::Grow || align == Align::Stretch { avail } else { fit.min(avail.max(fit)) };
            let off = match align {
                Align::Start | Align::Stretch => 0.0,
                Align::Center => (avail - s) * 0.5,
                Align::End => avail - s,
            };
            (s, off)
        };
        if dir == Dir::Stack {
            for c in children {
                let cn = &self.nodes[c];
                let (w, ox) = cross(cn.fit.0, cn.w, inner.w);
                let (h, oy) = cross(cn.fit.1, cn.h, inner.h);
                self.place(c, Rect::new(inner.x + ox, inner.y + oy, w, h));
            }
            return;
        }
        let row = dir == Dir::Row;
        let main_of = |n: &Node| if row { (n.fit.0, n.w) } else { (n.fit.1, n.h) };
        let avail_main = if row { inner.w } else { inner.h };
        let used: f32 = children.iter().map(|&c| main_of(&self.nodes[c]).0).sum::<f32>()
            + gap * (children.len() - 1) as f32;
        let growers = children.iter().filter(|&&c| main_of(&self.nodes[c]).1 == Size::Grow).count();
        let free = (avail_main - used).max(0.0);
        let share = if growers > 0 { free / growers as f32 } else { 0.0 };
        let leftover = if growers > 0 { 0.0 } else { free };
        let (mut pos, extra_gap) = match justify {
            Justify::Start => (0.0, 0.0),
            Justify::Center => (leftover * 0.5, 0.0),
            Justify::End => (leftover, 0.0),
            Justify::SpaceBetween if children.len() > 1 => (0.0, leftover / (children.len() - 1) as f32),
            Justify::SpaceBetween => (leftover * 0.5, 0.0),
        };
        for c in children {
            let cn = &self.nodes[c];
            let (fit_main, size_main) = main_of(cn);
            let main = fit_main + if size_main == Size::Grow { share } else { 0.0 };
            let r = if row {
                let (h, oy) = cross(cn.fit.1, cn.h, inner.h);
                Rect::new(inner.x + pos, inner.y + oy, main, h)
            } else {
                let (w, ox) = cross(cn.fit.0, cn.w, inner.w);
                Rect::new(inner.x + ox, inner.y + pos, w, main)
            };
            self.place(c, r);
            pos += main + gap + extra_gap;
        }
    }

    // ---- drawing ----

    fn to_px(&self, r: Rect) -> Rect {
        Rect::new(r.x * self.scale, r.y * self.scale, r.w * self.scale, r.h * self.scale).round()
    }

    fn draw(&mut self, i: usize, text: &mut TextSystem, batch: &mut Batch2D) {
        let n = &self.nodes[i];
        let (id, rect, interactive, enabled) = (n.id, n.rect, n.interactive && n.enabled, n.enabled);
        let px = self.to_px(rect);
        let t = &self.theme;
        let state_color = |base: Option<Color>| {
            let b = base.unwrap_or(t.button);
            if !enabled {
                b.with_alpha(b.a * 0.5)
            } else if self.active == Some(id) && self.hot == Some(id) {
                base.map_or(t.button_pressed, |c| shade(c, 0.8))
            } else if self.hot == Some(id) || self.active == Some(id) {
                base.map_or(t.button_hover, |c| shade(c, 1.15))
            } else {
                b
            }
        };
        let hot = self.hot == Some(id) || self.active == Some(id);
        let down = self.active == Some(id) && self.hot == Some(id);
        let dim = |c: Color| if enabled { c } else { c.with_alpha(c.a * 0.5) };
        let mut has_bg = true;
        match n.bg {
            Bg::None => has_bg = false,
            Bg::Color(c) => batch.quad(Texture::WHITE, px, Rect::UNIT, c),
            Bg::Image(ns, tint) => batch.nine_slice(&ns, px, tint, self.scale),
            Bg::Panel => match &t.panel_image {
                Some(ns) => batch.nine_slice(ns, px, Color::WHITE, self.scale),
                None => batch.quad(Texture::WHITE, px, Rect::UNIT, t.panel),
            },
            Bg::Button(base) => match &t.button_image {
                Some(imgs) => {
                    let ns = if !enabled { &imgs.normal } else if down { &imgs.pressed } else if hot { &imgs.hover } else { &imgs.normal };
                    batch.nine_slice(ns, px, dim(base.unwrap_or(Color::WHITE)), self.scale);
                }
                None => batch.quad(Texture::WHITE, px, Rect::UNIT, state_color(base)),
            },
        }
        if has_bg || n.interactive {
            self.hits.push((id, rect, interactive));
        }
        if id != 0 {
            self.rects.insert(id, rect);
        }
        match &n.content {
            Content::Text { text: s, color, .. } => {
                if let Some(f) = t.font {
                    let size = self.text_size(n) * self.scale;
                    let c = color.unwrap_or(t.text_color);
                    let c = if enabled { c } else { c.with_alpha(c.a * 0.5) };
                    // Vertically centered when the box is taller than the text.
                    let (_, th) = text.measure(f, s, size);
                    let y = px.y + ((px.h - th) * 0.5).max(0.0).round();
                    text.draw(batch, f, s, px.x, y, size, c);
                }
            }
            Content::Image { tex, uv, tint } => batch.quad(*tex, px, *uv, dim(*tint)),
            Content::Check { on, owner } => {
                let owner_hot = self.hot == Some(*owner) || self.active == Some(*owner);
                let box_c = if owner_hot { shade(t.button_hover, 1.2) } else { t.button_hover };
                batch.quad(Texture::WHITE, px, Rect::UNIT, dim(box_c));
                if *on {
                    let inset = (px.w * 0.25).round();
                    batch.quad(Texture::WHITE, px.inset(inset), Rect::UNIT, dim(t.accent));
                }
            }
            Content::Slider { t: v } => {
                let track_h = (px.h * 0.3).round().max(2.0);
                let track = Rect::new(px.x, px.y + ((px.h - track_h) * 0.5).round(), px.w, track_h);
                batch.quad(Texture::WHITE, track, Rect::UNIT, dim(t.track));
                batch.quad(Texture::WHITE, Rect::new(track.x, track.y, (px.w * v).round(), track.h), Rect::UNIT, dim(t.accent));
                let kw = px.h.round();
                let kx = (px.x + (px.w - kw) * v).round();
                let knob = Rect::new(kx, px.y, kw, px.h);
                batch.quad(Texture::WHITE, knob, Rect::UNIT, dim(if hot { t.button_hover } else { t.button_text }));
            }
            Content::Progress { t: v } => {
                batch.quad(Texture::WHITE, px, Rect::UNIT, dim(t.track));
                batch.quad(Texture::WHITE, Rect::new(px.x, px.y, (px.w * v).round(), px.h), Rect::UNIT, dim(t.accent));
            }
            Content::Slot { icon, count, selected } => {
                let bg = if down { t.button_pressed } else if hot { t.button_hover } else { t.button };
                if *selected {
                    let b = (3.0 * self.scale).round().max(1.0);
                    batch.quad(Texture::WHITE, px, Rect::UNIT, dim(t.accent));
                    batch.quad(Texture::WHITE, px.inset(b), Rect::UNIT, dim(bg));
                } else {
                    batch.quad(Texture::WHITE, px, Rect::UNIT, dim(bg));
                }
                if let Some((tex, uv)) = icon {
                    batch.quad(*tex, px.inset((px.w * 0.18).round()), *uv, dim(Color::WHITE));
                }
                if let (Some(c), Some(f)) = (count, t.font) {
                    let s = c.to_string();
                    let size = 14.0 * self.scale;
                    let (w, h) = text.measure(f, &s, size);
                    let pad = 3.0 * self.scale;
                    let (x, y) = (px.right() - w - pad, px.bottom() - h - pad * 0.5);
                    text.draw(batch, f, &s, x + 1.0, y + 1.0, size, Color::BLACK.with_alpha(0.7));
                    text.draw(batch, f, &s, x, y, size, dim(Color::WHITE));
                }
            }
            Content::None => {}
        }
        for c in self.nodes[i].children.clone() {
            self.draw(c, text, batch);
        }
    }
}

fn image_node(id: u64, tex: Texture) -> Node {
    let mut n = Node::new(id, Dir::Stack);
    n.content = Content::Image { tex, uv: Rect::UNIT, tint: Color::WHITE };
    n
}

fn shade(c: Color, k: f32) -> Color {
    Color::rgba((c.r * k).min(1.0), (c.g * k).min(1.0), (c.b * k).min(1.0), c.a)
}

/// Builder for a top-level area. Finish with [`Area::show`].
pub struct Area<'a> {
    ui: &'a mut Ui,
    id: u64,
    anchor: Anchor,
    offset: (f32, f32),
    layer: Layer,
}

impl<'a> Area<'a> {
    /// Shift from the anchor point, in UI units (+x right, +y down).
    pub fn offset(mut self, x: impl Px, y: impl Px) -> Self {
        self.offset = (x.px(), y.px());
        self
    }
    pub fn layer(mut self, layer: Layer) -> Self {
        self.layer = layer;
        self
    }
    /// Record the area's contents (laid out as a column).
    pub fn show(self, f: impl FnOnce(&mut Ui)) -> Widget<'a> {
        let ui = self.ui;
        let parents = std::mem::take(&mut ui.parents);
        let i = ui.container(Node::new(self.id, Dir::Column), f);
        ui.parents = parents;
        ui.roots.push(Root { node: i, anchor: self.anchor, offset: self.offset, layer: self.layer });
        Widget { ui, node: i }
    }
}

/// A recorded widget or container: chain modifiers, then ask for input state.
///
/// Modifiers can come after the widget is created because layout runs at the
/// end of the frame. Input queries answer from the previous frame.
pub struct Widget<'a> {
    ui: &'a mut Ui,
    node: usize,
}

impl Widget<'_> {
    fn n(&mut self) -> &mut Node {
        &mut self.ui.nodes[self.node]
    }

    // ---- size ----
    pub fn width(mut self, w: impl Px) -> Self {
        self.n().w = Size::Fixed(w.px());
        self
    }
    pub fn height(mut self, h: impl Px) -> Self {
        self.n().h = Size::Fixed(h.px());
        self
    }
    pub fn size(self, w: impl Px, h: impl Px) -> Self {
        self.width(w).height(h)
    }
    /// Take the parent's leftover space on both axes.
    pub fn grow(mut self) -> Self {
        self.n().w = Size::Grow;
        self.n().h = Size::Grow;
        self
    }
    pub fn grow_x(mut self) -> Self {
        self.n().w = Size::Grow;
        self
    }
    pub fn grow_y(mut self) -> Self {
        self.n().h = Size::Grow;
        self
    }
    pub fn min_width(mut self, w: impl Px) -> Self {
        self.n().min.0 = w.px();
        self
    }
    pub fn min_height(mut self, h: impl Px) -> Self {
        self.n().min.1 = h.px();
        self
    }
    pub fn max_width(mut self, w: impl Px) -> Self {
        self.n().max.0 = w.px();
        self
    }
    pub fn max_height(mut self, h: impl Px) -> Self {
        self.n().max.1 = h.px();
        self
    }

    // ---- container layout ----
    /// Space between children.
    pub fn gap(mut self, g: impl Px) -> Self {
        self.n().gap = g.px();
        self
    }
    /// Inner margin on all sides.
    pub fn padding(mut self, p: impl Px) -> Self {
        self.n().padding = [p.px(); 4];
        self
    }
    /// Inner margin: horizontal, vertical.
    pub fn padding_xy(mut self, x: impl Px, y: impl Px) -> Self {
        let (x, y) = (x.px(), y.px());
        self.n().padding = [x, y, x, y];
        self
    }
    pub fn align(mut self, a: Align) -> Self {
        self.n().align = a;
        self
    }
    pub fn justify(mut self, j: Justify) -> Self {
        self.n().justify = j;
        self
    }

    // ---- look ----
    /// Background color (for buttons: the base color; hover/press shade it).
    pub fn bg(mut self, c: Color) -> Self {
        let n = self.n();
        n.bg = match n.bg {
            Bg::Button(_) => Bg::Button(Some(c)),
            _ => Bg::Color(c),
        };
        self
    }
    /// Text size in UI units (text, and button labels).
    pub fn font_size(mut self, s: impl Px) -> Self {
        let s = s.px();
        self.each_text(|size, _| *size = Some(s));
        self
    }
    /// Text color (text, and button labels).
    pub fn color(mut self, c: Color) -> Self {
        self.each_text(|_, color| *color = Some(c));
        self
    }
    /// Tint for images (and image buttons).
    pub fn tint(self, c: Color) -> Self {
        let i = self.node;
        let targets: Vec<usize> = std::iter::once(i).chain(self.ui.nodes[i].children.iter().copied()).collect();
        for t in targets {
            if let Content::Image { tint, .. } = &mut self.ui.nodes[t].content {
                *tint = c;
            }
        }
        self
    }
    /// Show only part of an image (0..1 texture coordinates).
    pub fn uv(self, r: Rect) -> Self {
        let i = self.node;
        let targets: Vec<usize> = std::iter::once(i).chain(self.ui.nodes[i].children.iter().copied()).collect();
        for t in targets {
            match &mut self.ui.nodes[t].content {
                Content::Image { uv, .. } => *uv = r,
                Content::Slot { icon: Some((_, uv)), .. } => *uv = r,
                _ => {}
            }
        }
        self
    }
    /// Background image (nine-slice), tinted.
    pub fn bg_image(mut self, ns: NineSlice, tint: Color) -> Self {
        self.n().bg = Bg::Image(ns, tint);
        self
    }
    /// Item count badge on a slot (hidden for `None`).
    pub fn count(mut self, n: impl Into<Option<u32>>) -> Self {
        let n = n.into();
        if let Content::Slot { count, .. } = &mut self.n().content {
            *count = n;
        }
        self
    }
    /// Highlight a slot as selected.
    pub fn selected(mut self, on: bool) -> Self {
        if let Content::Slot { selected, .. } = &mut self.n().content {
            *selected = on;
        }
        self
    }
    /// Greyed out and not clickable when `false`.
    pub fn enabled(self, on: bool) -> Self {
        let i = self.node;
        self.ui.nodes[i].enabled = on;
        for c in self.ui.nodes[i].children.clone() {
            self.ui.nodes[c].enabled = on;
        }
        self
    }

    fn each_text(&mut self, mut f: impl FnMut(&mut Option<f32>, &mut Option<Color>)) {
        let i = self.node;
        let targets: Vec<usize> = std::iter::once(i).chain(self.ui.nodes[i].children.iter().copied()).collect();
        for t in targets {
            if let Content::Text { size, color, .. } = &mut self.ui.nodes[t].content {
                f(size, color);
            }
        }
    }

    // ---- input (from the previous frame's layout) ----
    /// The bound value (checkbox, slider, choice) was changed this frame.
    pub fn changed(&self) -> bool {
        self.ui.nodes[self.node].changed
    }
    fn id(&self) -> u64 {
        self.ui.nodes[self.node].id
    }
    fn live(&self) -> bool {
        self.ui.nodes[self.node].enabled
    }
    /// Pressed and released with the left button over this widget.
    pub fn clicked(&self) -> bool {
        self.live() && self.ui.clicked == Some(self.id())
    }
    pub fn right_clicked(&self) -> bool {
        self.live() && self.ui.right_clicked == Some(self.id())
    }
    pub fn hovered(&self) -> bool {
        self.ui.hot == Some(self.id())
    }
    /// The left button went down on this widget and is still held.
    pub fn pressed(&self) -> bool {
        self.live() && self.ui.active == Some(self.id())
    }
    /// Mouse movement this frame while pressed, in UI units.
    pub fn drag_delta(&self) -> (f32, f32) {
        if self.pressed() { self.ui.drag } else { (0.0, 0.0) }
    }
    /// Where the widget was last frame, in UI units.
    pub fn rect(&self) -> Option<Rect> {
        self.ui.rects.get(&self.id()).copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ui() -> Ui {
        Ui::new((1280, 720), 1.0)
    }

    fn layout(ui: &mut Ui) {
        ui.layout(None);
    }

    #[test]
    fn row_with_gap_and_padding_is_centered_at_bottom() {
        let mut ui = ui();
        ui.area(Anchor::Bottom).offset(0, -10).show(|ui| {
            ui.row(|ui| {
                for _ in 0..3 {
                    ui.spacer().size(40, 40);
                }
            })
            .gap(5)
            .padding(10);
        });
        layout(&mut ui);
        let row = ui.nodes[1].rect;
        assert_eq!((row.w, row.h), (40.0 * 3.0 + 10.0 + 20.0, 60.0));
        assert_eq!(row.x, (1280.0 - row.w) / 2.0);
        assert_eq!(row.bottom(), 710.0);
        let third = ui.nodes[ui.nodes[1].children[2]].rect;
        assert_eq!(third.x, row.x + 10.0 + 2.0 * 45.0);
    }

    #[test]
    fn grow_takes_leftover_space() {
        let mut ui = ui();
        ui.area(Anchor::TopLeft).show(|ui| {
            ui.row(|ui| {
                ui.spacer().size(50, 10);
                ui.spacer().height(10).grow_x();
            })
            .width(300);
        });
        // grow_x set after size: the second spacer's width is Grow.
        layout(&mut ui);
        let kids = ui.nodes[1].children.clone();
        assert_eq!(ui.nodes[kids[1]].rect.w, 250.0);
    }

    #[test]
    fn ids_are_stable_and_distinct_in_loops() {
        let mut ui = ui();
        let mut first = Vec::new();
        for frame in 0..2 {
            ui.nodes.clear();
            ui.counts.clear();
            let mut ids = Vec::new();
            for _ in 0..3 {
                let id = ui.next_id();
                ids.push(id);
            }
            if frame == 0 {
                first = ids.clone();
            } else {
                assert_eq!(ids, first);
            }
            ids.dedup();
            assert_eq!(ids.len(), 3);
        }
    }

    #[test]
    fn click_needs_press_and_release_on_same_widget() {
        let mut ui = ui();
        ui.hits = vec![(7, Rect::new(0.0, 0.0, 100.0, 100.0), true)];
        let mut input = Input::default();
        input.move_mouse(50.0, 50.0);
        input.set_button(MouseButton::Left, true);
        ui.begin(&input);
        assert_eq!(ui.active, Some(7));
        assert!(ui.wants_mouse());
        ui.hits = vec![(7, Rect::new(0.0, 0.0, 100.0, 100.0), true)];
        input.begin_frame();
        input.set_button(MouseButton::Left, false);
        ui.begin(&input);
        assert_eq!(ui.clicked, Some(7));
    }
}
