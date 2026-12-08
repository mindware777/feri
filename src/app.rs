/// Engine state handed to every [`Game`] callback.
pub struct Context {
    running: bool,
}

impl Context {
    /// Ask the engine to leave the main loop after the current frame.
    pub fn quit(&mut self) {
        self.running = false;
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

/// Run `game` until it calls [`Context::quit`].
///
/// No window or renderer yet: this only drives the lifecycle callbacks.
pub fn run<G: Game>(mut game: G) {
    let mut ctx = Context { running: true };
    game.on_create(&mut ctx);

    let mut last = std::time::Instant::now();
    while ctx.running {
        let now = std::time::Instant::now();
        let dt = now.duration_since(last).as_secs_f32();
        last = now;

        game.on_update(&mut ctx, dt);
        game.on_render(&mut ctx);
    }

    game.on_destroy(&mut ctx);
}
