//! Picking an area or a window on a frozen picture of every screen.

use crate::look;
use crate::platform::{self, Win};
use eframe::egui::{
    self, pos2, vec2, Align2, Color32, CursorIcon, Event, FontId, Key, Mesh, PointerButton, Pos2, Rect, Sense, Shape, Stroke,
    StrokeKind, TextureHandle, TextureOptions, Ui, ViewportBuilder, ViewportId,
};
use image::RgbaImage;
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Mode {
    /// Drag for a part, click for a whole window.
    Area,
    Window,
    /// Set the fixed region: a new one, or a new place for an existing one.
    Define { replace: Option<usize>, then_capture: bool },
}

pub struct Frozen {
    /// Where this screen sits on the desktop, in points.
    pub rect: Rect,
    pub img: Arc<RgbaImage>,
    pub tex: TextureHandle,
}

impl Frozen {
    pub fn new(ctx: &egui::Context, rect: Rect, img: RgbaImage) -> Self {
        let size = [img.width() as usize, img.height() as usize];
        let ci = egui::ColorImage::from_rgba_unmultiplied(size, &img);
        // Hard pixel edges, so the magnifier shows real pixels.
        let opts = TextureOptions { magnification: egui::TextureFilter::Nearest, ..TextureOptions::LINEAR };
        Self { rect, tex: ctx.load_texture("bildschirm", ci, opts), img: Arc::new(img) }
    }

    pub fn scale(&self) -> f32 {
        self.img.width() as f32 / self.rect.width()
    }

    /// Cuts a piece out; `r` is relative to this screen.
    pub fn cut(&self, r: Rect) -> RgbaImage {
        let s = self.scale();
        let (x, y) = ((r.min.x * s).round() as u32, (r.min.y * s).round() as u32);
        let (w, h) = ((r.width() * s).round().max(1.0) as u32, (r.height() * s).round().max(1.0) as u32);
        image::imageops::crop_imm(&*self.img, x, y, w, h).to_image()
    }
}

#[derive(Clone, Debug)]
pub enum Outcome {
    Cancel,
    /// Screen number and area relative to that screen.
    Area(usize, Rect),
    Window(Win),
}

pub struct Picker {
    pub mode: Mode,
    pub screens: Vec<Frozen>,
    pub windows: Vec<Win>,
    pub prev_app: Option<i32>,
    pub was_hidden: bool,
    start: Option<(usize, Pos2)>,
    raised: Vec<bool>,
    /// Where the pointer is on the desktop, when the system can be asked directly. Windows
    /// that aren't in front don't hear about every movement.
    live: Option<Pos2>,
}

const MIN_DRAG: f32 = 5.0;

impl Picker {
    pub fn new(mode: Mode, screens: Vec<Frozen>, windows: Vec<Win>) -> Self {
        let raised = vec![false; screens.len()];
        Self { mode, screens, windows, prev_app: None, was_hidden: false, start: None, raised, live: None }
    }

    /// Shows one selection window per screen.
    pub fn show(&mut self, ctx: &egui::Context) -> Option<Outcome> {
        let mut out = None;
        let cursor = platform::cursor();
        self.live = cfg!(target_os = "macos").then_some(cursor);
        for i in 0..self.screens.len() {
            let rect = self.screens[i].rect;
            let title = format!("Screenshot Auswahl {}", i + 1);
            let b = ViewportBuilder::default()
                .with_title(&title)
                .with_position(rect.min)
                .with_inner_size(rect.size())
                .with_decorations(false)
                .with_resizable(false)
                .with_has_shadow(false)
                .with_taskbar(false)
                .with_always_on_top();
            let r = ctx.show_viewport_immediate(ViewportId::from_hash_of(("auswahl", i)), b, |ui, _| self.ui(ui, i));
            out = out.or(r);
            if !self.raised[i] {
                let key = rect.contains(cursor) || self.screens.len() == 1;
                if key {
                    platform::activate_self();
                }
                self.raised[i] = platform::raise_overlay(&title, rect, key);
            }
        }
        out
    }

    /// The window under a point of screen `i`, relative to that screen.
    fn window_at(&self, i: usize, p: Pos2) -> Option<(Win, Rect)> {
        let off = self.screens[i].rect.min.to_vec2();
        let w = self.windows.iter().find(|w| w.rect.contains(p + off))?;
        Some((w.clone(), w.rect.translate(-off)))
    }

    pub fn ui(&mut self, ui: &mut Ui, i: usize) -> Option<Outcome> {
        let full = Rect::from_min_size(Pos2::ZERO, self.screens[i].rect.size());
        ui.allocate_rect(full, Sense::click_and_drag());
        ui.ctx().set_cursor_icon(if self.mode == Mode::Window { CursorIcon::PointingHand } else { CursorIcon::Crosshair });
        // The exact spot of a press or its end, even when both arrive in one frame.
        let button = |s: &egui::InputState, down: bool| {
            s.events.iter().find_map(|e| match e {
                Event::PointerButton { pos, button: PointerButton::Primary, pressed, .. } if *pressed == down => Some(*pos),
                _ => None,
            })
        };
        let (latest, moved, pressed, released, esc, right, shift) = ui.input(|s| {
            (
                s.pointer.latest_pos(),
                s.events.iter().any(|e| matches!(e, Event::PointerMoved(_) | Event::PointerButton { .. })),
                button(s, true),
                button(s, false),
                s.key_pressed(Key::Escape),
                s.pointer.button_pressed(PointerButton::Secondary),
                s.modifiers.shift,
            )
        });
        let live = self.live.map(|c| c - self.screens[i].rect.min.to_vec2());
        let pos = released.or(if moved { latest } else { live.or(latest) });
        let shift = shift || (self.live.is_some() && platform::shift_down());
        if esc || right {
            return Some(Outcome::Cancel);
        }

        let p = ui.painter().clone();
        let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        p.image(self.screens[i].tex.id(), full, uv, Color32::WHITE);
        let shade = Color32::from_black_alpha(110);

        let Some(raw) = pos.filter(|q| self.start.is_some() || full.contains(*q)) else {
            p.rect_filled(full, 0, shade);
            return None;
        };
        let pos = raw.clamp(full.min, full.max);
        if let Some(at) = pressed.filter(|q| full.contains(*q)) {
            self.start = Some((i, at));
        }

        // What would be captured right now?
        let hovered = self.window_at(i, pos);
        let mut dragged = None;
        if let Some((s, from)) = self.start {
            if s == i && self.mode != Mode::Window && (pos - from).length() >= MIN_DRAG {
                let mut r = Rect::from_two_pos(from, pos);
                // With Shift the selection stays inside the window it began in.
                if shift {
                    if let Some((_, w)) = self.window_at(i, from) {
                        r = r.intersect(w);
                    }
                }
                let k = self.screens[i].scale();
                let snap = |v: f32| (v * k).round() / k;
                dragged = Some(
                    Rect::from_min_max(pos2(snap(r.min.x), snap(r.min.y)), pos2(snap(r.max.x), snap(r.max.y)))
                        .intersect(full),
                );
            }
        }
        let target = dragged.or_else(|| hovered.as_ref().map(|(_, r)| r.intersect(full)));

        match target {
            Some(t) => {
                for r in [
                    Rect::from_min_max(full.min, pos2(full.max.x, t.min.y)),
                    Rect::from_min_max(pos2(full.min.x, t.max.y), full.max),
                    Rect::from_min_max(pos2(full.min.x, t.min.y), pos2(t.min.x, t.max.y)),
                    Rect::from_min_max(pos2(t.max.x, t.min.y), pos2(full.max.x, t.max.y)),
                ] {
                    p.rect_filled(r, 0, shade);
                }
                p.rect_stroke(t, 0, Stroke::new(2.0, look::ACCENT), StrokeKind::Outside);
                let k = self.screens[i].scale();
                let dims = format!("{} × {}", (t.width() * k).round(), (t.height() * k).round());
                let text = match (&hovered, dragged) {
                    (Some((w, _)), None) => format!("{}   {dims}", w.app),
                    _ => dims,
                };
                let at = if t.min.y > 34.0 { pos2(t.min.x, t.min.y - 8.0) } else { pos2(t.min.x + 8.0, t.min.y + 32.0) };
                tag(&p, full, at, &text);
            }
            None => {
                p.rect_filled(full, 0, shade);
            }
        }
        if dragged.is_none() {
            let hint = match self.mode {
                Mode::Area => "Ziehen: Ausschnitt     Klicken: ganzes Fenster     ⇧ halten: im Fenster bleiben     Esc: Abbrechen",
                Mode::Window => "Fenster anklicken     Esc: Abbrechen",
                Mode::Define { .. } => "Festen Bereich aufziehen oder ein Fenster anklicken     Esc: Abbrechen",
            };
            let g = p.layout_no_wrap(hint.into(), FontId::proportional(14.0), look::TEXT);
            let r = Rect::from_center_size(pos2(full.center().x, full.max.y - 90.0), g.size() + vec2(36.0, 20.0));
            p.rect_filled(r, 10, Color32::from_rgba_unmultiplied(24, 26, 31, 235));
            p.galley(r.center() - g.size() * 0.5, g, look::TEXT);
        }
        if self.mode != Mode::Window {
            self.magnifier(&p, i, full, pos);
        }

        if released.is_some() && self.start.is_some_and(|(s, _)| s == i) {
            self.start = None;
            return match (dragged, hovered) {
                (Some(r), _) if r.width() >= 2.0 && r.height() >= 2.0 => Some(Outcome::Area(i, r)),
                (Some(_), _) | (_, None) => None,
                (None, Some((_, r))) if matches!(self.mode, Mode::Define { .. }) => Some(Outcome::Area(i, r.intersect(full))),
                (None, Some((w, _))) => Some(Outcome::Window(w)),
            };
        }
        None
    }

    fn magnifier(&self, p: &egui::Painter, i: usize, full: Rect, pos: Pos2) {
        const SIDE: f32 = 126.0;
        const CELLS: f32 = 21.0;
        let mut at = pos + vec2(22.0, 22.0);
        if at.x + SIDE > full.max.x {
            at.x = pos.x - 22.0 - SIDE;
        }
        if at.y + SIDE > full.max.y {
            at.y = pos.y - 22.0 - SIDE;
        }
        let r = Rect::from_min_size(at, vec2(SIDE, SIDE));
        let (w, h) = (self.screens[i].img.width() as f32, self.screens[i].img.height() as f32);
        let k = self.screens[i].scale();
        let c = ((pos - full.min) * k).floor() + vec2(0.5, 0.5);
        let half = CELLS * 0.5;
        let uv = Rect::from_min_max(pos2((c.x - half) / w, (c.y - half) / h), pos2((c.x + half) / w, (c.y + half) / h));
        p.rect_filled(r.expand(2.0), 4, Color32::BLACK);
        let mut m = Mesh::with_texture(self.screens[i].tex.id());
        m.add_rect_with_uv(r, uv, Color32::WHITE);
        p.add(Shape::mesh(m));
        // The pixel under the pointer sits in the middle cell.
        let cell = SIDE / CELLS;
        for (c, w) in [(Color32::from_black_alpha(150), 3.0), (look::ACCENT, 1.5)] {
            let s = Stroke::new(w, c);
            p.hline(r.x_range(), r.center().y, s);
            p.vline(r.center().x, r.y_range(), s);
            p.rect_stroke(Rect::from_center_size(r.center(), vec2(cell, cell)), 0, s, StrokeKind::Outside);
        }
        p.rect_stroke(r, 2, Stroke::new(1.5, Color32::WHITE), StrokeKind::Outside);
    }
}

/// A small dark label whose lower left corner is at `at`, kept on screen.
fn tag(p: &egui::Painter, full: Rect, at: Pos2, text: &str) {
    let g = p.layout_no_wrap(text.to_owned(), FontId::proportional(13.0), look::TEXT);
    let size = g.size() + vec2(16.0, 8.0);
    let x = at.x.clamp(full.min.x, (full.max.x - size.x).max(full.min.x));
    let r = Align2::LEFT_BOTTOM.anchor_size(pos2(x, at.y), size);
    p.rect_filled(r, 5, Color32::from_rgba_unmultiplied(24, 26, 31, 235));
    p.galley(r.min + vec2(8.0, 4.0), g, look::TEXT);
}
