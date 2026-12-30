//! Horizon Launcher v2: a fresh Ely.by launcher for Horizon, built with egui.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod auth;
mod catalog;
mod launch;
mod models;
mod net;
mod prepare;
mod store;
mod tasks;
mod theme;
mod ui;
mod util;
mod versions;
mod worlds;

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title(models::APP_NAME)
            .with_inner_size([1180.0, 760.0])
            .with_min_inner_size([980.0, 640.0])
            .with_app_id("horizon-launcher-v2"),
        ..Default::default()
    };
    eframe::run_native(
        models::APP_NAME,
        options,
        Box::new(|cc| Ok(Box::new(app::App::new(cc)))),
    )
}
