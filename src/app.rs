use crate::gfx2d::{Batch2D, Color, NineSlice, Rect};
use crate::input::Input;
use crate::math::Mat4;
use crate::mesh::MeshData;
use crate::platform::{Event, Window};
use crate::png::{self, Image};
use crate::renderer::{Filter, Mesh, Renderer, Texture};
use crate::text::{Font, TextSystem};
use crate::ui::Ui;
use std::path::Path;

/// Window settings for [`run_with`].
#[derive(Clone, Debug)]
pub struct Config {
    pub title: String,
    pub width: u32,
    pub height: u32,
    /// The player's UI size setting (1.0 = 100%), on top of the automatic
    /// scaling from the 1280x720 reference resolution.
    pub ui_scale: f32,
}

impl Default for Config {
    fn default() -> Self {
        Config { title: "feri".into(), width: 1280, height: 720, ui_scale: 1.0 }
    }
}

/// Camera used to draw the frame.
#[derive(Clone, Copy, Debug)]
pub struct Camera {
    pub view: Mat4,
    /// Vertical field of view in radians.
    pub fov_y: f32,
    pub near: f32,
    pub far: f32,
}

impl Default for Camera {
    fn default() -> Self {
        Camera { view: Mat4::IDENTITY, fov_y: 60f32.to_radians(), near: 0.1, far: 500.0 }
    }
}

/// Engine state handed to every [`Game`] callback.
pub struct Context {
    running: bool,
    input: Input,
    renderer: Renderer,
    window: Window,
    draws: Vec<(Mesh, Mat4)>,
    sprites: Batch2D,
    text: TextSystem,
    ui: Ui,
    /// Camera for the next frame; set it in `on_update` or `on_render`.
    pub camera: Camera,
}

impl Context {
    /// Ask the engine to leave the main loop after the current frame.
    pub fn quit(&mut self) {
        self.running = false;
    }

    /// Keyboard and mouse state for this frame.
    pub fn input(&self) -> &Input {
        &self.input
    }

    /// Window size in pixels. Fixed for the whole run: a resolution change
    /// goes through the game's settings and takes effect after a restart.
    pub fn window_size(&self) -> (u32, u32) {
        self.window.size()
    }

    /// Background color, linear RGBA.
    pub fn set_clear_color(&mut self, rgba: [f32; 4]) {
        self.renderer.clear_color = rgba;
    }

    /// Upload mesh data to the GPU.
    pub fn create_mesh(&mut self, data: &MeshData) -> Mesh {
        self.renderer.create_mesh(data).unwrap_or_else(|e| panic!("feri: create_mesh: {e}"))
    }

    /// Load a `.glb` file and upload it.
    pub fn load_glb(&mut self, path: impl AsRef<Path>) -> Result<Mesh, String> {
        let data = MeshData::load_glb(path)?;
        self.renderer.create_mesh(&data)
    }

    /// Upload an image as a texture.
    pub fn create_texture(&mut self, image: &Image, filter: Filter) -> Texture {
        self.renderer.create_texture(image, filter).unwrap_or_else(|e| panic!("feri: create_texture: {e}"))
    }

    /// Load a PNG as a texture with smooth (linear) filtering, right for UI art.
    pub fn load_texture(&mut self, path: impl AsRef<Path>) -> Result<Texture, String> {
        self.load_texture_filtered(path, Filter::Linear)
    }

    /// Load a PNG as a texture with the given filtering.
    pub fn load_texture_filtered(&mut self, path: impl AsRef<Path>, filter: Filter) -> Result<Texture, String> {
        let path = path.as_ref();
        let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let img = png::decode(&bytes).map_err(|e| format!("{}: {e}", path.display()))?;
        self.renderer.create_texture(&img, filter)
    }

    /// A nine-slice of `texture` with a `border` (texture pixels) that stays unstretched.
    pub fn nine_slice(&self, texture: Texture, border: f32) -> NineSlice {
        NineSlice::new(texture, self.texture_size(texture), border)
    }

    /// Texture size in pixels.
    pub fn texture_size(&self, texture: Texture) -> (u32, u32) {
        self.renderer.texture_size(texture)
    }

    /// Draw a filled rectangle on top of the 3D scene (window pixels, origin top-left).
    pub fn draw_rect(&mut self, rect: Rect, color: Color) {
        self.sprites.quad(Texture::WHITE, rect, Rect::UNIT, color);
    }

    /// Draw a whole texture stretched over `rect`, multiplied by `tint`.
    pub fn draw_sprite(&mut self, texture: Texture, rect: Rect, tint: Color) {
        self.sprites.quad(texture, rect, Rect::UNIT, tint);
    }

    /// Draw the `uv` part (0..1 coordinates) of a texture over `rect`.
    pub fn draw_sprite_uv(&mut self, texture: Texture, rect: Rect, uv: Rect, tint: Color) {
        self.sprites.quad(texture, rect, uv, tint);
    }

    /// Load a TrueType (`.ttf`) font at its default instance.
    pub fn load_font(&mut self, path: impl AsRef<Path>) -> Result<Font, String> {
        self.load_font_with(path, &[])
    }

    /// Load a variable font at a chosen instance, e.g. `&[("wght", 400.0)]`
    /// for Regular. Each call gives an independent font, so load twice for
    /// two weights. Axes the font lacks are ignored.
    pub fn load_font_with(&mut self, path: impl AsRef<Path>, axes: &[(&str, f32)]) -> Result<Font, String> {
        let path = path.as_ref();
        let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let variation: Vec<([u8; 4], f32)> = axes
            .iter()
            .filter_map(|(tag, v)| <[u8; 4]>::try_from(tag.as_bytes()).ok().map(|t| (t, *v)))
            .collect();
        self.text.add_font(bytes, &variation).map_err(|e| format!("{}: {e}", path.display()))
    }

    /// Draw text with its top-left corner at `(x, y)` window pixels, `px` pixels tall (em size).
    pub fn draw_text(&mut self, font: Font, text: &str, x: f32, y: f32, px: f32, color: Color) {
        self.text.draw(&mut self.sprites, font, text, x, y, px, color);
    }

    /// Size in pixels of `text` drawn at `px`.
    pub fn measure_text(&self, font: Font, text: &str, px: f32) -> (f32, f32) {
        self.text.measure(font, text, px)
    }

    /// The UI, e.g. to set `ctx.ui().theme` in `on_create`. Widgets are made in `Game::on_ui`.
    pub fn ui(&mut self) -> &mut Ui {
        &mut self.ui
    }

    /// Was the mouse over UI (or dragging it) this frame? Skip world clicks
    /// and camera drags when it was.
    pub fn ui_wants_mouse(&self) -> bool {
        self.ui.wants_mouse()
    }

    /// Queue `mesh` to be drawn this frame with the `model` transform.
    pub fn draw(&mut self, mesh: Mesh, model: Mat4) {
        self.draws.push((mesh, model));
    }
}

/// Lifecycle callbacks a game implements. All have empty defaults.
pub trait Game {
    fn on_create(&mut self, _ctx: &mut Context) {}
    fn on_update(&mut self, _ctx: &mut Context, _dt: f32) {}
    fn on_render(&mut self, _ctx: &mut Context) {}
    /// Build this frame's UI; drawn over everything rendered in `on_render`.
    fn on_ui(&mut self, _ui: &mut Ui) {}
    fn on_destroy(&mut self, _ctx: &mut Context) {}
}

/// Open a default window and run `game` until it quits or the window closes.
pub fn run<G: Game>(game: G) {
    run_with(Config::default(), game)
}

/// Like [`run`], with window settings.
pub fn run_with<G: Game>(config: Config, mut game: G) {
    let window = Window::new(&config.title, config.width, config.height);
    let (display, win) = window.xlib_handles();
    let mut renderer = Renderer::new(display, win, window.size());
    let text = TextSystem::new(&mut renderer);
    let ui = Ui::new(window.size(), config.ui_scale);
    let mut ctx = Context {
        running: true,
        input: Input::default(),
        renderer,
        window,
        draws: Vec::new(),
        sprites: Batch2D::default(),
        text,
        ui,
        camera: Camera::default(),
    };
    game.on_create(&mut ctx);

    let mut last = std::time::Instant::now();
    while ctx.running {
        ctx.input.begin_frame();
        for ev in ctx.window.poll(&mut ctx.input) {
            match ev {
                Event::Close => ctx.running = false,
            }
        }
        // Resolve UI input first so `on_update` sees this frame's `ui_wants_mouse`.
        ctx.ui.begin(&ctx.input);
        let now = std::time::Instant::now();
        let dt = now.duration_since(last).as_secs_f32().min(0.1);
        last = now;

        game.on_update(&mut ctx, dt);
        ctx.draws.clear();
        ctx.sprites.clear();
        game.on_render(&mut ctx);
        game.on_ui(&mut ctx.ui);
        ctx.ui.finish(&mut ctx.text, &mut ctx.sprites);
        ctx.text.flush(&mut ctx.renderer);

        let size = ctx.window.size();
        let aspect = size.0 as f32 / size.1.max(1) as f32;
        let c = ctx.camera;
        let view_proj = Mat4::perspective(c.fov_y, aspect, c.near, c.far) * c.view;
        let draws = std::mem::take(&mut ctx.draws);
        ctx.renderer.render(view_proj, &draws, &ctx.sprites, size);
        ctx.draws = draws;
    }

    game.on_destroy(&mut ctx);
}
