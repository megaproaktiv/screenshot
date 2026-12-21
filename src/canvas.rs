//! The editor's drawing surface: shows the picture with its marks and handles the mouse.

use crate::look::{self, badge_family};
use crate::model::{a, drag_rect, p, rect_handles, whole_pixels, BlurStyle, Doc, Mark};
use crate::render::{self, Ground};
use crate::store::Look;
use eframe::egui::{
    self, pos2, vec2, Color32, CursorIcon, FontId, Mesh, Painter, Pos2, Rect, Sense, Shape, Stroke, StrokeKind,
    TextureHandle, TextureOptions, Ui, Vec2,
};
use image::RgbaImage;
use std::collections::HashMap;
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Tool {
    Select,
    Arrow,
    Blur,
    Number,
    Text,
    /// Marks a part to copy or cut out.
    Cut,
    Crop,
}

#[derive(Clone, Copy, PartialEq)]
enum Drag {
    None,
    /// Drawing a new arrow or blur: its far end follows the pointer.
    New,
    Handle(usize),
    Move(Pos2),
    /// The same three for the marked part of the cut and crop tools.
    PartNew(Pos2),
    PartHandle(usize),
    PartMove(Pos2),
}

pub struct Canvas {
    /// Points per picture pixel; None fits the whole picture in.
    zoom: Option<f32>,
    pan: Vec2,
    drag: Drag,
    /// The picture in full, half and quarter size, so small views stay readable.
    tex: Vec<TextureHandle>,
    tex_for: Option<(String, Arc<RgbaImage>)>,
    ground: Vec<(Mark, Option<(Ground, Option<TextureHandle>)>)>,
    pieces: HashMap<usize, TextureHandle>,
    texts: Vec<(Mark, f32, TextureHandle)>,
    shown_zoom: f32,
    last_tool: Tool,
    /// The marked part, in picture pixels.
    pub part: Option<Rect>,
    /// A text box was just placed or double-clicked and wants to be typed into.
    pub type_now: bool,
}

pub fn color_image(img: &RgbaImage) -> egui::ColorImage {
    egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img)
}

fn c32(c: [u8; 3]) -> Color32 {
    Color32::from_rgb(c[0], c[1], c[2])
}

impl Canvas {
    pub fn new() -> Self {
        Self {
            zoom: None,
            pan: Vec2::ZERO,
            drag: Drag::None,
            tex: vec![],
            tex_for: None,
            ground: vec![],
            pieces: HashMap::new(),
            texts: vec![],
            shown_zoom: 1.0,
            last_tool: Tool::Select,
            part: None,
            type_now: false,
        }
    }

    pub fn fit(&mut self) {
        self.zoom = None;
        self.pan = Vec2::ZERO;
    }

    pub fn busy(&self) -> bool {
        self.drag != Drag::None
    }

    pub fn zoom_by(&mut self, f: f32) {
        self.zoom = Some((self.shown_zoom * f).clamp(0.05, 16.0));
    }

    /// 1.0 when one picture pixel covers one point of the screen it came from.
    pub fn zoom_level(&self, doc: &Doc) -> f32 {
        self.shown_zoom * doc.scale
    }

    fn textures(&mut self, ctx: &egui::Context, doc: &Doc) {
        if let Some((id, base)) = &self.tex_for {
            if *id == doc.id && Arc::ptr_eq(base, &doc.base) {
                return;
            }
            if *id != doc.id || base.dimensions() != doc.base.dimensions() {
                self.fit();
            }
        }
        self.tex_for = Some((doc.id.clone(), doc.base.clone()));
        self.ground.clear();
        self.pieces.clear();
        self.part = None;
        self.drag = Drag::None;
        let max = ctx.input(|i| i.max_texture_side) as u32;
        let (w, h) = (doc.base.width(), doc.base.height());
        let mut sizes: Vec<(u32, u32)> = [1, 2, 4].iter().map(|d| ((w / d).max(1), (h / d).max(1))).collect();
        sizes.retain(|(w, h)| *w <= max && *h <= max);
        if sizes.is_empty() {
            let k = max as f32 / w.max(h) as f32;
            sizes.push(((w as f32 * k).max(1.0) as u32, (h as f32 * k).max(1.0) as u32));
        }
        self.tex = sizes
            .iter()
            .map(|(tw, th)| {
                let ci = if (*tw, *th) == (w, h) {
                    color_image(&doc.base)
                } else {
                    color_image(&image::imageops::thumbnail(&*doc.base, *tw, *th))
                };
                ctx.load_texture("bild", ci, TextureOptions::LINEAR)
            })
            .collect();
    }

    /// Keeps blurs and pasted pictures in step with the marks; only works out what changed.
    fn update_ground(&mut self, ctx: &egui::Context, doc: &Doc) {
        let want: Vec<&Mark> = doc.marks.iter().filter(|m| m.is_ground()).collect();
        let same = self.ground.iter().zip(&want).take_while(|((m, _), w)| m == **w).count();
        self.ground.truncate(same);
        for m in &want[same..] {
            let below: Vec<Ground> = self.ground.iter().filter_map(|(_, b)| b.as_ref().map(|(g, _)| g.clone())).collect();
            let made = Ground::of(&doc.base, m, &below).map(|g| {
                let tex = match &g {
                    Ground::Blur(q) => {
                        let pixels = q.style == BlurStyle::Pixels;
                        let opts = if pixels { TextureOptions::NEAREST } else { TextureOptions::LINEAR };
                        Some(ctx.load_texture("unschaerfe", color_image(&q.img), opts))
                    }
                    Ground::Picture(_, piece) => {
                        // One texture per picture, however often it is moved or resized.
                        self.pieces.entry(piece.key()).or_insert_with(|| {
                            let max = ctx.input(|i| i.max_texture_side) as u32;
                            let img = piece.img();
                            let ci = if img.width().max(img.height()) <= max {
                                color_image(img)
                            } else {
                                color_image(&image::imageops::thumbnail(img, img.width().min(max), img.height().min(max)))
                            };
                            ctx.load_texture("eingefuegt", ci, TextureOptions::LINEAR)
                        });
                        None
                    }
                };
                (g, tex)
            });
            self.ground.push(((*m).clone(), made));
        }
    }

    pub fn show(&mut self, ui: &mut Ui, doc: &mut Doc, tool: Tool, style: &Look) {
        self.textures(ui.ctx(), doc);
        let whole = Rect::from_min_size(Pos2::ZERO, doc.size());
        if tool != self.last_tool {
            // A marked part can go on to be cropped; the crop frame itself is no marked part.
            if !(tool == Tool::Crop && self.last_tool == Tool::Cut) {
                self.part = None;
            }
            self.last_tool = tool;
        }
        match tool {
            Tool::Crop => {
                self.part.get_or_insert(whole);
            }
            Tool::Cut => {}
            _ => self.part = None,
        }
        let area = ui.available_rect_before_wrap();
        let resp = ui.allocate_rect(area, Sense::click_and_drag());
        let painter = ui.painter().with_clip_rect(area);
        painter.rect_filled(area, 0, look::BG);

        let size = doc.size();
        let room = (area.size() - vec2(56.0, 56.0)).max(vec2(40.0, 40.0));
        let fit = (room.x / size.x).min(room.y / size.y).min(1.0 / doc.scale);

        // Zooming keeps the spot under the pointer in place.
        if resp.contains_pointer() && self.drag == Drag::None {
            let (z, scroll, at) = ui.input(|i| (i.zoom_delta(), i.smooth_scroll_delta(), i.pointer.hover_pos()));
            if z != 1.0 {
                let old = self.zoom.unwrap_or(fit);
                let new = (old * z).clamp(0.05, 16.0);
                let from_center = at.unwrap_or(area.center()) - area.center();
                self.pan = from_center - (from_center - self.pan) * (new / old);
                self.zoom = Some(new);
            } else if scroll != Vec2::ZERO && self.zoom.is_some() {
                self.pan += scroll;
            }
        }
        let zoom = self.zoom.unwrap_or(fit);
        self.shown_zoom = zoom;
        // Never lose the picture off the edge.
        let limit = (size * zoom * 0.5 + area.size() * 0.5 - vec2(60.0, 60.0)).max(Vec2::ZERO);
        self.pan = self.pan.clamp(-limit, limit);

        let frame = Rect::from_center_size(area.center() + self.pan, size * zoom);
        let to_img = |q: Pos2| ((q - frame.min) / zoom).to_pos2();

        if matches!(tool, Tool::Cut | Tool::Crop) {
            self.part_mouse(ui, &resp, whole, tool, zoom, &to_img);
        } else {
            self.mouse(ui, &resp, doc, tool, style, zoom, &to_img);
        }
        self.update_ground(ui.ctx(), doc);
        self.paint(&painter, doc, frame, zoom);
        if let Some(r) = self.part {
            paint_part(&painter, frame, zoom, r, tool);
        }
    }

    /// Marking, moving and resizing a part with the cut and crop tools.
    fn part_mouse(&mut self, ui: &Ui, resp: &egui::Response, whole: Rect, tool: Tool, zoom: f32, to_img: &dyn Fn(Pos2) -> Pos2) {
        let handle_at = |part: Option<Rect>, q: Pos2| {
            rect_handles(part?).iter().position(|h| (*h - q).length() <= 10.0 / zoom)
        };
        let inside = |part: Option<Rect>, q: Pos2| part.is_some_and(|r| r.contains(q) && (tool == Tool::Cut || r != whole));

        if resp.drag_started_by(egui::PointerButton::Primary) {
            let from = ui.input(|i| i.pointer.press_origin()).or(resp.interact_pointer_pos());
            if let Some(q) = from.map(to_img) {
                self.drag = if let Some(h) = handle_at(self.part, q) {
                    Drag::PartHandle(h)
                } else if inside(self.part, q) {
                    Drag::PartMove(q)
                } else {
                    Drag::PartNew(q.clamp(whole.min, whole.max))
                };
            }
        }
        if resp.dragged() {
            if let Some(raw) = resp.interact_pointer_pos().map(to_img) {
                let q = raw.clamp(whole.min, whole.max);
                match (self.drag, self.part) {
                    (Drag::PartNew(from), _) => self.part = Some(Rect::from_two_pos(from, q)),
                    (Drag::PartHandle(h), Some(r)) => {
                        // The edges stay in order here: a handle stops one pixel before the other side.
                        let (mut min, mut max) = (a(r.min), a(r.max));
                        drag_rect(&mut min, &mut max, h, q);
                        for k in 0..2 {
                            if min[k] != r.min[k] {
                                min[k] = min[k].min(max[k] - 1.0);
                            }
                            max[k] = max[k].max(min[k] + 1.0);
                        }
                        self.part = Some(Rect::from_min_max(p(min), p(max)));
                    }
                    (Drag::PartMove(last), Some(r)) => {
                        let d = (raw - last).clamp(whole.min - r.min, whole.max - r.max);
                        self.part = Some(r.translate(d));
                        self.drag = Drag::PartMove(last + d);
                    }
                    _ => {}
                }
            }
        }
        if resp.drag_stopped() {
            self.drag = Drag::None;
            self.part = self
                .part
                .and_then(|r| whole_pixels(r, whole.size()))
                .filter(|r| r.size().min_elem() * zoom >= 4.0 || *r == whole);
        }
        if resp.clicked() && tool == Tool::Cut {
            let hit = resp.interact_pointer_pos().map(to_img).is_some_and(|q| inside(self.part, q));
            if !hit {
                self.part = None;
            }
        }
        if let Some(q) = resp.hover_pos().map(to_img) {
            let h = match self.drag {
                Drag::PartHandle(h) => Some(h),
                Drag::None => handle_at(self.part, q),
                _ => None,
            };
            ui.ctx().set_cursor_icon(match (h, self.drag) {
                (Some(0 | 4), _) => CursorIcon::ResizeNwSe,
                (Some(2 | 6), _) => CursorIcon::ResizeNeSw,
                (Some(1 | 5), _) => CursorIcon::ResizeVertical,
                (Some(_), _) => CursorIcon::ResizeHorizontal,
                (None, Drag::PartMove(_)) => CursorIcon::Grabbing,
                (None, Drag::None) if inside(self.part, q) => CursorIcon::Grab,
                _ => CursorIcon::Crosshair,
            });
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn mouse(
        &mut self,
        ui: &Ui,
        resp: &egui::Response,
        doc: &mut Doc,
        tool: Tool,
        style: &Look,
        zoom: f32,
        to_img: &dyn Fn(Pos2) -> Pos2,
    ) {
        let slack = 5.0 / zoom;
        let inside = Rect::from_min_size(Pos2::ZERO, doc.size());
        let handle_at = |doc: &Doc, q: Pos2| {
            let m = doc.marks.get(doc.selected?)?;
            m.handles().iter().position(|h| (*h - q).length() <= 9.0 / zoom)
        };
        // Number and text tools can also grab what they placed before.
        let own = |m: &Mark| match tool {
            Tool::Number => matches!(m, Mark::Number { .. }),
            Tool::Text => matches!(m, Mark::Text { .. }),
            _ => false,
        };
        let movable = |doc: &Doc, q: Pos2| {
            doc.mark_at(q, slack).filter(|i| tool == Tool::Select || own(&doc.marks[*i]))
        };
        let placed = |doc: &Doc, q: Pos2| match tool {
            Tool::Number => Some(Mark::Number {
                at: a(q),
                value: doc.next_number,
                size: style.number_size * doc.scale,
                color: style.number_color,
            }),
            Tool::Text => Some(Mark::Text {
                at: a(q),
                text: String::new(),
                size: style.text_size * doc.scale,
                color: style.text_color,
                fill: style.text_fill,
            }),
            _ => None,
        };

        if resp.drag_started_by(egui::PointerButton::Primary) {
            let from = ui.input(|i| i.pointer.press_origin()).or(resp.interact_pointer_pos());
            if let Some(q) = from.map(to_img) {
                if let Some(h) = handle_at(doc, q) {
                    self.drag = Drag::Handle(h);
                } else if let Some(i) = movable(doc, q) {
                    doc.selected = Some(i);
                    self.drag = Drag::Move(q);
                } else {
                    self.drag = match tool {
                        Tool::Arrow => {
                            doc.add(Mark::Arrow {
                                from: a(q),
                                to: a(q),
                                width: style.arrow_width * doc.scale,
                                color: style.arrow_color,
                                style: style.arrow_style,
                            });
                            Drag::New
                        }
                        Tool::Blur => {
                            doc.add(Mark::Blur {
                                min: a(q),
                                max: a(q),
                                strength: style.blur_strength * doc.scale,
                                style: style.blur_style,
                            });
                            Drag::New
                        }
                        _ => match placed(doc, q).filter(|_| inside.contains(q)) {
                            Some(m) => {
                                doc.add(m);
                                self.type_now = tool == Tool::Text;
                                Drag::Move(q)
                            }
                            None => {
                                doc.selected = None;
                                Drag::None
                            }
                        },
                    };
                }
            }
        }

        if resp.dragged() {
            if let (Some(q), Some(i)) = (resp.interact_pointer_pos().map(to_img), doc.selected) {
                let shift = ui.input(|s| s.modifiers.shift);
                let q = q.clamp(Pos2::ZERO, doc.size().to_pos2());
                if let Some(m) = doc.marks.get_mut(i) {
                    match self.drag {
                        Drag::New | Drag::Handle(_) => {
                            let h = match (self.drag, &*m) {
                                (Drag::Handle(h), _) => h,
                                (_, Mark::Arrow { .. }) => 1,
                                _ => 4,
                            };
                            let q = match (&*m, shift) {
                                // Shift keeps arrows on 45-degree steps.
                                (Mark::Arrow { from, to, .. }, true) => {
                                    let o = p(if h == 0 { *to } else { *from });
                                    let step = std::f32::consts::FRAC_PI_4;
                                    let d = q - o;
                                    o + Vec2::angled((d.angle() / step).round() * step) * d.length()
                                }
                                _ => q,
                            };
                            m.drag_handle(h, q);
                        }
                        Drag::Move(last) => {
                            m.translate(q - last);
                            self.drag = Drag::Move(q);
                        }
                        _ => {}
                    }
                }
            }
        }

        if resp.drag_stopped() {
            if let Some(m) = doc.selected.and_then(|i| doc.marks.get_mut(i)) {
                m.normalize();
                let too_small = match m {
                    Mark::Arrow { from, to, .. } => (p(*to) - p(*from)).length() * zoom < 6.0,
                    Mark::Blur { .. } => m.bounds().size().min_elem() * zoom < 4.0,
                    _ => false,
                };
                if too_small && self.drag == Drag::New {
                    doc.delete_selected();
                }
            }
            self.drag = Drag::None;
        }

        if resp.clicked() {
            if let Some(q) = resp.interact_pointer_pos().map(to_img) {
                let hit = doc.mark_at(q, slack);
                let again = hit.is_some_and(|i| own(&doc.marks[i]));
                match placed(doc, q).filter(|_| !again) {
                    Some(m) if inside.contains(q) => {
                        doc.add(m);
                        self.type_now = tool == Tool::Text;
                    }
                    Some(_) => doc.selected = None,
                    None => {
                        doc.selected = hit;
                        let is_text = hit.is_some_and(|i| matches!(doc.marks[i], Mark::Text { .. }));
                        self.type_now |= is_text && (tool == Tool::Text || resp.double_clicked());
                    }
                }
            }
        }

        if let Some(q) = resp.hover_pos().map(to_img) {
            let icon = match self.drag {
                Drag::Move(_) => CursorIcon::Grabbing,
                _ if handle_at(doc, q).is_some() => CursorIcon::PointingHand,
                _ if movable(doc, q).is_some() => CursorIcon::Grab,
                _ if tool == Tool::Select => CursorIcon::Default,
                _ if tool == Tool::Text => CursorIcon::Text,
                _ => CursorIcon::Crosshair,
            };
            ui.ctx().set_cursor_icon(icon);
        }
    }

    fn paint(&mut self, painter: &Painter, doc: &Doc, frame: Rect, zoom: f32) {
        painter.rect_filled(frame.expand(1.0), 0, Color32::from_black_alpha(160));
        checker(painter, frame);
        let full_uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        let sharp = zoom * painter.pixels_per_point();
        let level = if sharp < 0.3 { 2 } else if sharp < 0.6 { 1 } else { 0 };
        if let Some(t) = self.tex.get(level.min(self.tex.len().saturating_sub(1))) {
            painter.image(t.id(), frame, full_uv, Color32::WHITE);
        }
        let at = |q: Pos2| frame.min + q.to_vec2() * zoom;
        let on_screen = |r: Rect| Rect::from_min_max(at(r.min), at(r.max));
        // Marks end where the picture ends, as they will in the saved file.
        let inside = painter.with_clip_rect(painter.clip_rect().intersect(frame));
        for (g, t) in self.ground.iter().filter_map(|(_, b)| b.as_ref()) {
            match (g, t) {
                (Ground::Blur(patch), Some(t)) => {
                    let uv = pos2(
                        patch.rect.width() / (patch.cell * patch.img.width() as f32),
                        patch.rect.height() / (patch.cell * patch.img.height() as f32),
                    );
                    let mut m = Mesh::with_texture(t.id());
                    m.add_rect_with_uv(on_screen(patch.rect), Rect::from_min_max(Pos2::ZERO, uv), Color32::WHITE);
                    painter.add(Shape::mesh(m));
                }
                (Ground::Picture(r, piece), _) => {
                    if let Some(t) = self.pieces.get(&piece.key()) {
                        inside.image(t.id(), on_screen(*r), full_uv, Color32::WHITE);
                    }
                }
                _ => {}
            }
        }
        let mut texts = 0;
        for m in &doc.marks {
            match m {
                Mark::Arrow { from, to, width, color, style } => {
                    for piece in render::arrow_pieces(p(*from), p(*to), *width, *style) {
                        let pts = piece.into_iter().map(at).collect();
                        inside.add(Shape::convex_polygon(pts, c32(*color), Stroke::NONE));
                    }
                }
                Mark::Number { at: c, value, size, color } => {
                    let c = at(p(*c));
                    let r = size * 0.5 * zoom;
                    inside.circle_filled(c, r, Color32::WHITE);
                    inside.circle_filled(c, r * render::BADGE_FILL, c32(*color));
                    let font = FontId::new(render::badge_text_size(*size, *value) * zoom, badge_family());
                    let ink = c32(render::text_on(*color));
                    let g = inside.layout_no_wrap(value.to_string(), font, ink);
                    inside.galley(c - g.mesh_bounds.center().to_vec2(), g, ink);
                }
                Mark::Text { at: corner, text, size, color, fill } => {
                    // Drawn by the same code as the saved picture, at the size it has on screen.
                    let key = Mark::Text { at: [0.0; 2], text: text.clone(), size: *size, color: *color, fill: *fill };
                    let fresh = self.texts.get(texts).is_some_and(|(k, s, _)| *k == key && *s == sharp);
                    if !fresh {
                        let b = render::text_box_size(text, size * sharp);
                        let max = painter.ctx().input(|i| i.max_texture_side) as f32;
                        let (w, h) = ((b.x.ceil() + 2.0).min(max), (b.y.ceil() + 2.0).min(max));
                        let mut img = RgbaImage::new(w as u32, h as u32);
                        render::draw_text_box(&mut img, pos2(1.0, 1.0), text, size * sharp, *color, *fill);
                        let t = painter.ctx().load_texture("text", color_image(&img), TextureOptions::LINEAR);
                        self.texts.truncate(texts);
                        self.texts.push((key, sharp, t));
                    }
                    let t = &self.texts[texts].2;
                    texts += 1;
                    let ppp = painter.pixels_per_point();
                    let c = at(p(*corner));
                    let snap = |v: f32| (v * ppp).round() / ppp - 1.0 / ppp;
                    let r = Rect::from_min_size(pos2(snap(c.x), snap(c.y)), t.resolution_vec2() / ppp);
                    inside.image(t.id(), r, full_uv, Color32::WHITE);
                }
                Mark::Blur { .. } | Mark::Picture { .. } => {}
            }
        }
        self.texts.truncate(texts);
        if let Some(m) = doc.selected.and_then(|i| doc.marks.get(i)) {
            match m {
                Mark::Number { at: c, size, .. } => {
                    painter.circle_stroke(at(p(*c)), size * 0.5 * zoom + 3.5, Stroke::new(1.5, look::ACCENT));
                }
                Mark::Blur { .. } | Mark::Picture { .. } => {
                    painter.rect_stroke(on_screen(m.bounds()), 0, Stroke::new(1.5, look::ACCENT), StrokeKind::Middle);
                }
                Mark::Text { size, .. } => {
                    let r = on_screen(m.bounds()).expand(3.5);
                    let round = (size * 0.5 * zoom + 3.5).min(60.0) as u8;
                    painter.rect_stroke(r, round, Stroke::new(1.5, look::ACCENT), StrokeKind::Middle);
                }
                Mark::Arrow { .. } => {}
            }
            for h in m.handles() {
                knob(painter, at(h));
            }
        }
    }
}

fn knob(painter: &Painter, at: Pos2) {
    painter.circle(at, 5.0, Color32::WHITE, Stroke::new(2.0, look::ON_ACCENT));
}

/// The frame around the marked part, with everything outside it darkened while cropping.
fn paint_part(painter: &Painter, frame: Rect, zoom: f32, part: Rect, tool: Tool) {
    let r = Rect::from_min_max(frame.min + part.min.to_vec2() * zoom, frame.min + part.max.to_vec2() * zoom);
    if tool == Tool::Crop {
        for q in [
            Rect::from_min_max(frame.min, pos2(frame.max.x, r.min.y)),
            Rect::from_min_max(pos2(frame.min.x, r.max.y), frame.max),
            Rect::from_min_max(pos2(frame.min.x, r.min.y), pos2(r.min.x, r.max.y)),
            Rect::from_min_max(pos2(r.max.x, r.min.y), pos2(frame.max.x, r.max.y)),
        ] {
            painter.rect_filled(q, 0, Color32::from_black_alpha(150));
        }
        painter.rect_stroke(r, 0, Stroke::new(2.0, look::ACCENT), StrokeKind::Middle);
    } else {
        // Dark below, light dashes above: visible on any picture.
        let line = [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom(), r.left_top()];
        painter.rect_stroke(r, 0, Stroke::new(2.0, look::ON_ACCENT), StrokeKind::Middle);
        painter.extend(Shape::dashed_line(&line, Stroke::new(2.0, look::ACCENT), 6.0, 5.0));
    }
    for h in rect_handles(r) {
        knob(painter, h);
    }
}

/// Shows where a picture is see-through.
fn checker(painter: &Painter, frame: Rect) {
    let vis = frame.intersect(painter.clip_rect());
    if !vis.is_positive() {
        return;
    }
    painter.rect_filled(vis, 0, Color32::from_gray(58));
    let n = 12.0;
    let (x0, y0) = ((vis.min.x / n).floor() as i32, (vis.min.y / n).floor() as i32);
    let (x1, y1) = ((vis.max.x / n).ceil() as i32, (vis.max.y / n).ceil() as i32);
    let mut m = Mesh::default();
    for y in y0..y1 {
        for x in x0..x1 {
            if (x + y) % 2 == 0 {
                let r = Rect::from_min_size(pos2(x as f32 * n, y as f32 * n), Vec2::splat(n)).intersect(vis);
                m.add_colored_rect(r, Color32::from_gray(72));
            }
        }
    }
    painter.add(Shape::mesh(m));
}
