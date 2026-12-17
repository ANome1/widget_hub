#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(not(windows))]
compile_error!("widget-hub est une app Windows ; `cargo test --lib` teste la logique ailleurs.");

mod app;
mod backdrop;
mod borderless;
mod config;
mod fonts;
mod github;
mod journal;
mod local;
mod monitors;
mod render;
mod single_instance;
mod style;
mod worker;

use eframe::egui;

fn main() -> eframe::Result {
    if let Some(target) = backdrop::helper_target() {
        backdrop::run_helper(target);
        return Ok(());
    }
    let Some(_instance) = single_instance::acquire() else {
        return Ok(());
    };

    let config = config::Config::load();
    let size = egui::vec2(style::WIDTH, 520.0);
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("Widget Hub")
        .with_app_id("widget-hub")
        .with_inner_size(size)
        .with_decorations(false)
        .with_transparent(true)
        .with_resizable(false)
        .with_taskbar(true);
    if let Some(position) = config
        .position()
        .filter(|position| monitors::is_visible(*position, size))
    {
        viewport = viewport.with_position(position);
    }

    eframe::run_native(
        "widget-hub",
        eframe::NativeOptions {
            viewport,
            centered: true,
            ..Default::default()
        },
        Box::new(|cc| {
            cc.egui_ctx.set_theme(egui::Theme::Dark);
            fonts::install(&cc.egui_ctx);
            Ok(Box::new(app::HubApp::new(&cc.egui_ctx, config)))
        }),
    )
}
