#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(not(windows))]
compile_error!("widget-hub est une app Windows ; `cargo test --lib` teste la logique ailleurs.");

mod app;
mod config;
mod fonts;
mod github;
mod journal;
mod local;
mod logos;
mod monitors;
mod secrets;
mod single_instance;
mod style;
mod titlebar;
mod worker;

use eframe::egui;

fn main() -> eframe::Result {
    let Some(_instance) = single_instance::acquire() else {
        return Ok(());
    };

    if let Err(error) = secrets::init() {
        journal::error("Gestionnaire d'identification indisponible", error);
    }
    let config = config::Config::load();
    let size = style::WINDOW_SIZE;
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("Widget Hub")
        .with_app_id("widget-hub")
        .with_inner_size(size)
        .with_min_inner_size(style::MIN_WINDOW_SIZE)
        .with_icon(icon());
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

/// Icône de la barre de titre et de la barre des tâches : la même que celle de l'exe,
/// logo H3 réduit à 64 px depuis `assets/icon.png`.
fn icon() -> egui::IconData {
    let image = image::load_from_memory_with_format(
        include_bytes!("../assets/icon.png"),
        image::ImageFormat::Png,
    )
    .expect("assets/icon.png vérifié à la compilation")
    .to_rgba8();
    egui::IconData {
        width: image.width(),
        height: image.height(),
        rgba: image.into_raw(),
    }
}
