//! Minimal game: the "empty activity" starting point.
//! Run with `cargo run --example empty`.

#[derive(Default)]
struct EmptyGame {
    elapsed: f32,
}

impl feri::Game for EmptyGame {
    fn on_create(&mut self, _ctx: &mut feri::Context) {
        println!("created");
    }

    fn on_update(&mut self, ctx: &mut feri::Context, dt: f32) {
        self.elapsed += dt;
        if self.elapsed > 1.0 {
            ctx.quit();
        }
    }

    fn on_destroy(&mut self, _ctx: &mut feri::Context) {
        println!("destroyed after {:.2}s", self.elapsed);
    }
}

fn main() {
    feri::run(EmptyGame::default());
}
