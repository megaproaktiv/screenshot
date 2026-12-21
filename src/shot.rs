//! `--screenshot <file.png>`: start as on a first run, draw for a while, save the window, exit.
//! It shows the practice picture rather than the person's own captures, and leaves the
//! shortcuts alone so a running copy keeps them.

use crate::app::App;
use eframe::egui;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub struct ShotRun {
    app: App,
    path: PathBuf,
    frame: u32,
    began: Instant,
    got: Arc<Mutex<Option<Arc<egui::ColorImage>>>>,
}

impl ShotRun {
    pub fn new(app: App, path: PathBuf) -> Self {
        Self { app, path, frame: 0, began: Instant::now(), got: Default::default() }
    }
}

impl eframe::App for ShotRun {
    fn logic(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaintWhileHidden);
        ctx.request_repaint_after(Duration::from_millis(5));
        if let Some(img) = self.got.lock().ok().and_then(|mut g| g.take()) {
            let bytes: Vec<u8> = img.pixels().iter().flat_map(|p| p.to_array()).collect();
            let r = image::RgbaImage::from_raw(img.resolution()[0] as u32, img.resolution()[1] as u32, bytes)
                .ok_or_else(|| "leeres Bild".to_owned())
                .and_then(|i| i.save(&self.path).map_err(|e| e.to_string()));
            if let Err(e) = &r {
                eprintln!("Bild konnte nicht gespeichert werden: {e}");
            }
            std::process::exit(r.is_err() as i32);
        }
        if self.began.elapsed() > Duration::from_secs(40) {
            eprintln!("Das Fenster hat kein Bild geliefert.");
            std::process::exit(1);
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        self.app.window(ui);
        self.frame += 1;
        if self.frame == 120 {
            let got = self.got.clone();
            ui.ctx().request_screenshot(move |img| {
                if let Ok(mut g) = got.lock() {
                    *g = Some(img);
                }
            });
        }
        ui.ctx().request_repaint();
    }
}
