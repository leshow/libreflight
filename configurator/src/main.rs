//! desktop app for setting up a libreflight board

mod app;
mod colors;
mod graph;
mod link;
mod tabs;
mod telemetry;
mod text;
mod theme;

use eframe::egui::ViewportBuilder;

fn main() -> eframe::Result {
    tracing_subscriber::fmt::init();

    let options = eframe::NativeOptions {
        viewport: ViewportBuilder::default()
            .with_inner_size([960.0, 620.0])
            .with_min_inner_size([720.0, 420.0]),
        // the quad preview draws plain meshes, which egui doesn't smooth
        multisampling: 4,
        ..Default::default()
    };
    eframe::run_native(
        "libreflight",
        options,
        Box::new(|cc| {
            text::set_lang(text::Lang::En);
            theme::apply(&cc.egui_ctx);
            Ok(Box::new(app::App::default()))
        }),
    )
}
