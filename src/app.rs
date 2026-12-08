use crate::input::Input;
use crate::math::Mat4;
use crate::mesh::MeshData;
use crate::platform::{Event, Window};
use crate::renderer::{Mesh, Renderer};
use std::path::Path;

/// Window settings for [`run_with`].
#[derive(Clone, Debug)]
pub struct Config {
    pub title: String,
    pub width: u32,
    pub height: u32,
}

impl Default for Config {
    fn default() -> Self {
        Config { title: "feri".into(), width: 1280, height: 720 }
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

    /// Window size in pixels.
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
    fn on_resize(&mut self, _ctx: &mut Context, _width: u32, _height: u32) {}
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
    let renderer = Renderer::new(display, win, window.size());
    let mut ctx = Context {
        running: true,
        input: Input::default(),
        renderer,
        window,
        draws: Vec::new(),
        camera: Camera::default(),
    };
    game.on_create(&mut ctx);

    let mut last = std::time::Instant::now();
    while ctx.running {
        ctx.input.begin_frame();
        for ev in ctx.window.poll(&mut ctx.input) {
            match ev {
                Event::Close => ctx.running = false,
                Event::Resize(w, h) => {
                    ctx.renderer.resize();
                    game.on_resize(&mut ctx, w, h);
                }
            }
        }
        let now = std::time::Instant::now();
        let dt = now.duration_since(last).as_secs_f32().min(0.1);
        last = now;

        game.on_update(&mut ctx, dt);
        ctx.draws.clear();
        game.on_render(&mut ctx);

        let size = ctx.window.size();
        let (w, h) = ctx.renderer.extent();
        let aspect = if h > 0 { w as f32 / h as f32 } else { size.0 as f32 / size.1.max(1) as f32 };
        let c = ctx.camera;
        let view_proj = Mat4::perspective(c.fov_y, aspect, c.near, c.far) * c.view;
        let draws = std::mem::take(&mut ctx.draws);
        ctx.renderer.render(view_proj, &draws, size);
        ctx.draws = draws;
    }

    game.on_destroy(&mut ctx);
}
