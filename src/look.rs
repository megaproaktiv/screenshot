//! Colours, fonts, icons and the few controls the program draws itself.

use crate::render;
use eframe::egui::{
    self, pos2, vec2, Align2, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Painter, Pos2, Rect,
    Response, Sense, Stroke, StrokeKind, Ui, Vec2, Role, WidgetInfo,
};
use std::sync::Arc;

pub const BG: Color32 = Color32::from_rgb(21, 23, 27);
pub const PANEL: Color32 = Color32::from_rgb(33, 36, 42);
pub const RAISED: Color32 = Color32::from_rgb(45, 49, 57);
pub const HOVER: Color32 = Color32::from_rgb(57, 62, 72);
pub const LINE: Color32 = Color32::from_rgb(54, 59, 68);
pub const TEXT: Color32 = Color32::from_rgb(234, 236, 240);
pub const MUTED: Color32 = Color32::from_rgb(160, 167, 179);
pub const ACCENT: Color32 = Color32::from_rgb(255, 197, 61);
pub const ON_ACCENT: Color32 = Color32::from_rgb(28, 29, 33);
pub const BAD: Color32 = Color32::from_rgb(255, 130, 120);

pub fn badge_family() -> FontFamily {
    FontFamily::Name("badge".into())
}

pub fn setup(ctx: &egui::Context) {
    let mut f = FontDefinitions::default();
    if let Ok(b) = std::fs::read("/System/Library/Fonts/SFNS.ttf") {
        f.font_data.insert("system".into(), Arc::new(FontData::from_owned(b)));
        f.families.entry(FontFamily::Proportional).or_default().insert(0, "system".into());
    }
    let (bytes, index) = render::badge_font();
    let mut badge = FontData::from_owned(bytes.clone());
    badge.index = *index;
    f.font_data.insert("badge".into(), Arc::new(badge));
    f.families.insert(badge_family(), vec!["badge".into()]);
    ctx.set_fonts(f);

    ctx.set_theme(egui::Theme::Dark);
    ctx.options_mut(|o| o.zoom_with_keyboard = false);
    ctx.all_styles_mut(|s| {
        s.spacing.item_spacing = vec2(8.0, 8.0);
        s.spacing.button_padding = vec2(10.0, 5.0);
        s.spacing.interact_size.y = 26.0;
        s.spacing.slider_width = 130.0;
        s.interaction.selectable_labels = false;
        for (style, size) in [
            (egui::TextStyle::Body, 13.5),
            (egui::TextStyle::Button, 13.5),
            (egui::TextStyle::Small, 11.5),
            (egui::TextStyle::Heading, 17.0),
        ] {
            s.text_styles.insert(style, FontId::proportional(size));
        }
        let v = &mut s.visuals;
        v.dark_mode = true;
        v.panel_fill = PANEL;
        v.window_fill = PANEL;
        v.window_stroke = Stroke::new(1.0, LINE);
        v.extreme_bg_color = BG;
        v.faint_bg_color = RAISED;
        v.selection.bg_fill = Color32::from_rgb(122, 92, 22);
        v.selection.stroke = Stroke::new(1.0, TEXT);
        v.slider_trailing_fill = true;
        for (w, bg) in [
            (&mut v.widgets.noninteractive, PANEL),
            (&mut v.widgets.inactive, RAISED),
            (&mut v.widgets.hovered, HOVER),
            (&mut v.widgets.active, HOVER),
            (&mut v.widgets.open, HOVER),
        ] {
            w.bg_fill = bg;
            w.weak_bg_fill = bg;
            w.fg_stroke = Stroke::new(1.0, TEXT);
            w.bg_stroke = Stroke::NONE;
            w.corner_radius = CornerRadius::same(6);
            w.expansion = 0.0;
        }
        v.widgets.inactive.bg_fill = Color32::from_rgb(66, 72, 84);
        v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, LINE);
        v.widgets.hovered.bg_stroke = Stroke::new(1.0, Color32::from_rgb(84, 91, 104));
    });
}

#[derive(Clone, Copy, PartialEq)]
pub enum Icon {
    Area,
    Window,
    Screen,
    Region,
    Select,
    Arrow,
    Blur,
    Number,
    Undo,
    Redo,
    Copy,
    Save,
    Share,
    Gear,
    Trash,
    Plus,
    Text,
    Cut,
    Crop,
    Paste,
    Grip,
    Pencil,
}

/// Draws an icon into a square of about 20 points.
pub fn icon(pt: &Painter, icon: Icon, c: Pos2, color: Color32) {
    let s = Stroke::new(1.6, color);
    let at = |x: f32, y: f32| c + vec2(x, y);
    let line = |pts: &[(f32, f32)]| {
        pt.line(pts.iter().map(|(x, y)| at(*x, *y)).collect(), s);
    };
    let frame = |x0: f32, y0: f32, x1: f32, y1: f32, r: u8| {
        pt.rect_stroke(Rect::from_min_max(at(x0, y0), at(x1, y1)), CornerRadius::same(r), s, StrokeKind::Middle);
    };
    match icon {
        Icon::Area => {
            for (sx, sy) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
                line(&[(8.0 * sx, 3.5 * sy), (8.0 * sx, 7.0 * sy), (3.5 * sx, 7.0 * sy)]);
            }
            pt.circle_filled(c, 1.8, color);
        }
        Icon::Window => {
            frame(-8.0, -7.0, 8.0, 7.0, 2);
            line(&[(-8.0, -2.8), (8.0, -2.8)]);
            pt.circle_filled(at(-5.3, -4.9), 0.9, color);
            pt.circle_filled(at(-2.6, -4.9), 0.9, color);
        }
        Icon::Screen => {
            frame(-8.5, -7.0, 8.5, 4.5, 2);
            line(&[(0.0, 4.5), (0.0, 8.0)]);
            line(&[(-4.0, 8.0), (4.0, 8.0)]);
        }
        Icon::Region => {
            let q = [at(-8.0, -6.5), at(8.0, -6.5), at(8.0, 6.5), at(-8.0, 6.5), at(-8.0, -6.5)];
            pt.extend(egui::Shape::dashed_line(&q, s, 3.2, 2.4));
            pt.circle_filled(c, 2.6, color);
        }
        Icon::Select => {
            let q = [(-4.5, -7.5), (-4.5, 6.0), (-1.2, 3.0), (1.2, 7.8), (3.6, 6.6), (1.3, 1.9), (5.6, 1.6)];
            let mut v: Vec<Pos2> = q.iter().map(|(x, y)| at(*x, *y)).collect();
            v.push(v[0]);
            pt.line(v, s);
        }
        Icon::Arrow => {
            line(&[(-6.5, 6.5), (6.0, -6.0)]);
            line(&[(-1.0, -6.5), (6.5, -6.5), (6.5, 1.0)]);
        }
        Icon::Blur => {
            for i in 0..4 {
                for j in 0..4 {
                    let r = [2.1, 1.7, 1.3, 0.8][i];
                    pt.circle_filled(at(-6.6 + i as f32 * 4.4, -6.6 + j as f32 * 4.4), r, color);
                }
            }
        }
        Icon::Number => {
            pt.circle_stroke(c, 8.0, s);
            line(&[(-2.0, -2.2), (0.7, -4.2), (0.7, 4.2)]);
        }
        Icon::Undo | Icon::Redo => {
            let m = if icon == Icon::Undo { 1.0 } else { -1.0 };
            line(&[(-3.2 * m, -7.0), (-7.0 * m, -3.2), (-3.2 * m, 0.6)]);
            let mut v = vec![at(-7.0 * m, -3.2), at(1.8 * m, -3.2)];
            for k in 0..=8 {
                let a = -std::f32::consts::FRAC_PI_2 + k as f32 / 8.0 * std::f32::consts::PI;
                v.push(at((1.8 + 4.6 * a.cos()) * m, 1.4 + 4.6 * a.sin()));
            }
            v.push(at(-2.5 * m, 6.0));
            pt.line(v, s);
        }
        Icon::Copy => {
            frame(-3.0, -3.5, 7.0, 7.5, 2);
            line(&[(-6.5, 4.0), (-6.5, -7.0), (3.5, -7.0)]);
        }
        Icon::Save => {
            line(&[(0.0, -7.5), (0.0, 2.5)]);
            line(&[(-4.0, -1.5), (0.0, 2.5), (4.0, -1.5)]);
            line(&[(-7.0, 3.5), (-7.0, 7.0), (7.0, 7.0), (7.0, 3.5)]);
        }
        Icon::Share => {
            line(&[(0.0, 2.5), (0.0, -7.5)]);
            line(&[(-3.6, -4.0), (0.0, -7.6), (3.6, -4.0)]);
            line(&[(-3.5, -1.0), (-6.5, -1.0), (-6.5, 7.5), (6.5, 7.5), (6.5, -1.0), (3.5, -1.0)]);
        }
        Icon::Gear => {
            // Three sliders read more clearly at this size than a cog.
            for (y, x) in [(-5.5, 3.0), (0.0, -3.0), (5.5, 2.0)] {
                line(&[(-8.0, y), (8.0, y)]);
                pt.circle_filled(at(x, y), 2.7, color);
            }
        }
        Icon::Trash => {
            line(&[(-6.5, -5.0), (6.5, -5.0)]);
            line(&[(-2.2, -5.0), (-2.2, -7.5), (2.2, -7.5), (2.2, -5.0)]);
            line(&[(-5.0, -5.0), (-4.2, 7.5), (4.2, 7.5), (5.0, -5.0)]);
        }
        Icon::Text => {
            frame(-8.5, -7.5, 8.5, 7.5, 4);
            line(&[(-3.5, -3.6), (3.5, -3.6)]);
            line(&[(0.0, -3.6), (0.0, 4.0)]);
        }
        Icon::Cut => {
            // Scissors, pointing up.
            line(&[(-4.2, -8.0), (2.9, 3.2)]);
            line(&[(4.2, -8.0), (-2.9, 3.2)]);
            pt.circle_stroke(at(-4.2, 5.4), 2.5, s);
            pt.circle_stroke(at(4.2, 5.4), 2.5, s);
        }
        Icon::Crop => {
            line(&[(-4.5, -8.5), (-4.5, 4.5), (8.5, 4.5)]);
            line(&[(-8.5, -4.5), (4.5, -4.5), (4.5, 8.5)]);
        }
        Icon::Paste => {
            frame(-6.5, -6.0, 6.5, 8.0, 2);
            pt.rect_filled(Rect::from_min_max(at(-3.2, -8.2), at(3.2, -4.2)), 1, color);
        }
        Icon::Grip => {
            for x in [-2.6, 2.6] {
                for y in [-5.2, 0.0, 5.2] {
                    pt.circle_filled(at(x, y), 1.5, color);
                }
            }
        }
        Icon::Pencil => {
            line(&[(-7.0, 7.0), (-6.0, 2.6), (3.6, -7.0), (7.0, -3.6), (-2.6, 6.0), (-7.0, 7.0)]);
            line(&[(1.0, -4.4), (4.4, -1.0)]);
        }
        Icon::Plus => {
            line(&[(-5.0, 0.0), (5.0, 0.0)]);
            line(&[(0.0, -5.0), (0.0, 5.0)]);
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Plain,
    Primary,
    On,
}

/// A button with an icon and, if there is room for it, a word and a shortcut.
pub fn button(ui: &mut Ui, ic: Icon, text: &str, key: &str, kind: Kind, enabled: bool) -> Response {
    let font = FontId::proportional(13.5);
    let (fill, ink) = match kind {
        Kind::Plain => (Color32::TRANSPARENT, TEXT),
        Kind::Primary => (ACCENT, ON_ACCENT),
        Kind::On => (RAISED, ACCENT),
    };
    let ink = if enabled { ink } else { ink.gamma_multiply(0.35) };
    let label = (!text.is_empty()).then(|| ui.painter().layout_no_wrap(text.to_owned(), font, ink));
    let sub_ink = if kind == Kind::Primary { ON_ACCENT.gamma_multiply(0.75) } else { MUTED };
    let sub = (!key.is_empty()).then(|| ui.painter().layout_no_wrap(key.to_owned(), FontId::proportional(12.0), sub_ink));
    let w = 34.0 + label.as_ref().map_or(0.0, |g| g.size().x + 7.0) + sub.as_ref().map_or(0.0, |g| g.size().x + 7.0);
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 34.0), if enabled { Sense::click() } else { Sense::hover() });
    let fill = match (enabled && resp.hovered(), kind) {
        (true, Kind::Primary) => Color32::from_rgb(255, 211, 106),
        (true, _) => HOVER,
        _ => fill,
    };
    let p = ui.painter();
    p.rect_filled(rect, 7, fill);
    if resp.has_focus() {
        p.rect_stroke(rect, 7, Stroke::new(1.5, ACCENT), StrokeKind::Inside);
    }
    icon(p, ic, pos2(rect.min.x + 17.0, rect.center().y), ink);
    let mut x = rect.min.x + 33.0;
    for g in [label, sub].into_iter().flatten() {
        p.galley(pos2(x, rect.center().y - g.size().y * 0.5), g.clone(), ink);
        x += g.size().x + 7.0;
    }
    resp
}

/// An icon-only button needs its name for the tooltip and for screen readers.
pub fn icon_button(ui: &mut Ui, ic: Icon, name: &str, key: &str, kind: Kind, enabled: bool) -> Response {
    let r = button(ui, ic, "", "", kind, enabled);
    r.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, name));
    let tip = if key.is_empty() { name.to_owned() } else { format!("{name}  {key}") };
    r.on_hover_text(tip)
}

pub fn named(r: Response, name: &str) -> Response {
    r.widget_info(|| WidgetInfo::labeled(Role::Button, true, name));
    r
}

/// Choice between a few words, side by side. Returns true if it changed.
pub fn segments<T: PartialEq + Copy>(ui: &mut Ui, value: &mut T, options: &[(T, &str)]) -> bool {
    let mut changed = false;
    let w = ui.available_width() / options.len() as f32;
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::hover());
    ui.painter().rect_filled(rect, 7, BG);
    for (i, (v, name)) in options.iter().enumerate() {
        let r = Rect::from_min_size(rect.min + vec2(w * i as f32, 0.0), vec2(w, 28.0)).shrink(2.0);
        let resp = named(ui.interact(r, ui.scope_id().with((name, i)), Sense::click()), name);
        let on = *value == *v;
        if on || resp.hovered() {
            ui.painter().rect_filled(r, 5, if on { HOVER } else { RAISED });
        }
        let ink = if on { TEXT } else { MUTED };
        ui.painter().text(r.center(), Align2::CENTER_CENTER, name, FontId::proportional(12.5), ink);
        if resp.clicked() && !on {
            *value = *v;
            changed = true;
        }
    }
    changed
}

pub const SWATCHES: [([u8; 3], &str); 8] = [
    ([229, 56, 59], "Rot"),
    ([247, 127, 0], "Orange"),
    ([255, 197, 61], "Gelb"),
    ([38, 155, 92], "Grün"),
    ([33, 118, 255], "Blau"),
    ([138, 79, 255], "Violett"),
    ([28, 30, 36], "Schwarz"),
    ([255, 255, 255], "Weiß"),
];

pub fn swatches(ui: &mut Ui, color: &mut [u8; 3]) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        for (c, name) in SWATCHES {
            let (rect, resp) = ui.allocate_exact_size(Vec2::splat(24.0), Sense::click());
            let resp = named(resp, name).on_hover_text(name);
            let on = *color == c;
            let p = ui.painter();
            p.circle_filled(rect.center(), 8.5, Color32::from_rgb(c[0], c[1], c[2]));
            p.circle_stroke(rect.center(), 8.5, Stroke::new(1.0, Color32::from_white_alpha(70)));
            if on || resp.hovered() {
                p.circle_stroke(rect.center(), 11.0, Stroke::new(1.8, if on { ACCENT } else { MUTED }));
            }
            if resp.clicked() && !on {
                *color = c;
                changed = true;
            }
        }
    });
    changed
}

pub fn title(ui: &mut Ui, text: &str) {
    ui.label(egui::RichText::new(text).size(14.5).strong().color(TEXT));
}

pub fn note(ui: &mut Ui, text: &str) {
    ui.label(egui::RichText::new(text).size(12.0).color(MUTED));
}

/// The program's icon: four picture corners and a dot, like the one in the menu bar.
pub fn app_icon() -> image::RgbaImage {
    let mut i = image::RgbaImage::new(512, 512);
    crate::sample::rect(&mut i, 50.0, 50.0, 412.0, 412.0, 120.0, [40, 45, 55]);
    let yellow = [ACCENT.r(), ACCENT.g(), ACCENT.b()];
    for (sx, sy) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
        for (cx, cy, w, h) in [(98.0, 124.0, 76.0, 24.0), (124.0, 98.0, 24.0, 76.0)] {
            let (x, y) = (256.0 + sx * cx - w * 0.5, 256.0 + sy * cy - h * 0.5);
            crate::sample::rect(&mut i, x, y, w, h, 12.0, yellow);
        }
    }
    render::fill(&mut i, tiny_skia::PathBuilder::from_circle(256.0, 256.0, 46.0), yellow);
    i
}
