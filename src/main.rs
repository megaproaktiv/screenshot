#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod autostart;
mod canvas;
mod hotkeys;
mod look;
mod model;
mod overlay;
mod platform;
mod render;
mod sample;
mod shot;
mod store;
#[cfg(test)]
mod tests;

use eframe::egui::{vec2, ViewportBuilder};

fn icon() -> eframe::egui::IconData {
    let i = look::app_icon();
    eframe::egui::IconData { width: i.width(), height: i.height(), rgba: i.into_raw() }
}

fn main() -> eframe::Result {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let shot = args.iter().position(|a| a == "--screenshot").map(|i| {
        args.get(i + 1).map(std::path::PathBuf::from).unwrap_or_else(|| {
            eprintln!("--screenshot braucht einen Dateinamen");
            std::process::exit(2);
        })
    });

    let at_login = args.iter().any(|a| a == autostart::ARG);

    let mut viewport = ViewportBuilder::default()
        .with_title(app::TITLE)
        .with_app_id("screenshot")
        .with_icon(icon())
        .with_inner_size(vec2(1240.0, 800.0))
        .with_min_inner_size(vec2(1060.0, 620.0));
    let mut options = eframe::NativeOptions { centered: true, ..Default::default() };
    if at_login {
        viewport = viewport.with_active(false);
    }
    if shot.is_some() {
        viewport = viewport.with_active(false);
        #[cfg(target_os = "windows")]
        {
            viewport = viewport.with_window_level(eframe::egui::WindowLevel::AlwaysOnBottom);
        }
        #[cfg(target_os = "macos")]
        {
            use winit::platform::macos::EventLoopBuilderExtMacOS;
            options.event_loop_builder = Some(Box::new(|b| {
                b.with_activate_ignoring_other_apps(false);
            }));
        }
    }
    options.viewport = viewport;
    eframe::run_native(
        app::TITLE,
        options,
        Box::new(move |cc| {
            let dir = if shot.is_some() { None } else { store::default_dir() };
            let a = app::App::new(&cc.egui_ctx, app::Options { dir, system: shot.is_none(), at_login });
            Ok(match shot {
                Some(path) => Box::new(shot::ShotRun::new(a, path)) as Box<dyn eframe::App>,
                None => Box::new(a),
            })
        }),
    )
}
