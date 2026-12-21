//! Shapes shared by the editor view and the exported picture, the blur, and the export itself.

use crate::model::{p, ArrowStyle, BlurStyle, Mark, Piece, TextFill};
use ab_glyph::{Font, FontRef, PxScale, ScaleFont};
use eframe::egui::{pos2, vec2, Pos2, Rect, Vec2};
use image::{Rgba, RgbaImage};
use std::sync::OnceLock;

/// The bold font for number badges, as (bytes, index in the file).
pub fn badge_font() -> &'static (Vec<u8>, u32) {
    static F: OnceLock<(Vec<u8>, u32)> = OnceLock::new();
    F.get_or_init(|| {
        for (path, idx) in [
            ("/System/Library/Fonts/HelveticaNeue.ttc", 1),
            ("/System/Library/Fonts/Helvetica.ttc", 1),
            ("C:/Windows/Fonts/segoeuib.ttf", 0),
            ("/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf", 0),
        ] {
            if let Ok(b) = std::fs::read(path) {
                if FontRef::try_from_slice_and_index(&b, idx).is_ok() {
                    return (b, idx);
                }
            }
        }
        let defs = eframe::egui::FontDefinitions::default();
        let d = defs.font_data.get("Ubuntu-Light").expect("built-in font");
        (AsRef::<[u8]>::as_ref(&*d.font).to_vec(), 0)
    })
}

/// Arrow outline as convex pieces: shaft first, then one or two heads.
pub fn arrow_pieces(from: Pos2, to: Pos2, width: f32, style: ArrowStyle) -> Vec<Vec<Pos2>> {
    let d = to - from;
    let len = d.length();
    if len < 0.5 {
        return vec![];
    }
    let u = d / len;
    let n = u.rot90();
    let double = style == ArrowStyle::Double;
    let head = (width * 3.6).min(len * if double { 0.45 } else { 0.7 });
    let half = head * 0.5;
    let shaft = (width * 0.5).min(half * 0.6);
    let tail = match style {
        ArrowStyle::Tapered => shaft * 0.25,
        _ => shaft,
    };
    // The shaft runs a little into the head so no seam shows.
    let start = if double { from + u * head * 0.9 } else { from };
    let end = to - u * head * 0.9;
    let mut out = vec![vec![start + n * tail, start - n * tail, end - n * shaft, end + n * shaft]];
    out.push(vec![to, to - u * head + n * half, to - u * head - n * half]);
    if double {
        out.push(vec![from, from + u * head - n * half, from + u * head + n * half]);
    }
    out
}

/// A blurred (or pixelated) part of the picture, kept small and stretched back when drawn.
#[derive(Clone)]
pub struct Patch {
    pub rect: Rect,
    /// Picture pixels per patch cell.
    pub cell: f32,
    pub img: RgbaImage,
    pub style: BlurStyle,
}

/// Something that lies on the picture beneath arrows, numbers and text, in the order it was added:
/// a blur hides a picture pasted before it, a picture pasted later covers the blur.
#[derive(Clone)]
pub enum Ground {
    Blur(Patch),
    Picture(Rect, Piece),
}

impl Ground {
    /// Works one mark out; `below` is what already lies on the picture.
    pub fn of(base: &RgbaImage, mark: &Mark, below: &[Ground]) -> Option<Ground> {
        match mark {
            Mark::Blur { .. } => blur_patch(base, mark, below).map(Ground::Blur),
            Mark::Picture { piece, .. } => {
                let b = mark.bounds();
                let r = Rect::from_min_size(b.min.round(), b.size().round().max(vec2(1.0, 1.0)));
                Some(Ground::Picture(r, piece.clone()))
            }
            _ => None,
        }
    }

    pub fn rect(&self) -> Rect {
        match self {
            Ground::Blur(q) => q.rect,
            Ground::Picture(r, _) => *r,
        }
    }

    fn paint(&self, dst: &mut RgbaImage, ox: i32, oy: i32) {
        match self {
            Ground::Blur(q) => paint_patch(dst, q, ox, oy),
            Ground::Picture(r, piece) => {
                let (w, h) = (r.width() as u32, r.height() as u32);
                let img = piece.img();
                let fitted = (img.dimensions() != (w, h))
                    .then(|| image::imageops::resize(img, w, h, image::imageops::FilterType::Triangle));
                for (x, y, q) in fitted.as_ref().unwrap_or(img).enumerate_pixels() {
                    let (dx, dy) = (r.min.x as i32 + x as i32 + ox, r.min.y as i32 + y as i32 + oy);
                    blend(dst, dx, dy, [q.0[0], q.0[1], q.0[2]], q.0[3] as f32 / 255.0);
                }
            }
        }
    }
}

/// Works out the patch for one blur. `below` is what lies under it, so a weak blur laid over
/// a strong one can't bring the original back.
fn blur_patch(base: &RgbaImage, mark: &Mark, below: &[Ground]) -> Option<Patch> {
    let Mark::Blur { strength, style, .. } = mark else { return None };
    let full = Rect::from_min_max(Pos2::ZERO, pos2(base.width() as f32, base.height() as f32));
    let r = mark.bounds().intersect(full);
    if !r.is_positive() {
        return None;
    }
    let r = Rect::from_min_max(r.min.floor(), r.max.ceil());
    let (x0, y0, w, h) = (r.min.x as u32, r.min.y as u32, r.width() as u32, r.height() as u32);
    let mut src = image::imageops::crop_imm(base, x0, y0, w, h).to_image();
    for b in below.iter().filter(|b| b.rect().intersects(r)) {
        b.paint(&mut src, -(x0 as i32), -(y0 as i32));
    }
    let cell = match style {
        BlurStyle::Pixels => strength.round().max(2.0),
        BlurStyle::Soft => (strength * 0.5).round().max(1.0),
    } as u32;
    let (sw, sh) = (w.div_ceil(cell), h.div_ceil(cell));
    let mut small = RgbaImage::new(sw, sh);
    for sy in 0..sh {
        for sx in 0..sw {
            let mut sum = [0u64; 3];
            let (mut n, mut alpha) = (0u64, 0u64);
            for y in sy * cell..((sy + 1) * cell).min(h) {
                for x in sx * cell..((sx + 1) * cell).min(w) {
                    let q = src.get_pixel(x, y).0;
                    let al = q[3] as u64;
                    for c in 0..3 {
                        sum[c] += q[c] as u64 * al;
                    }
                    alpha += al;
                    n += 1;
                }
            }
            let [r, g, b] = sum.map(|s| (s / alpha.max(1)) as u8);
            small.put_pixel(sx, sy, Rgba([r, g, b, (alpha / n.max(1)) as u8]));
        }
    }
    if *style == BlurStyle::Soft {
        for _ in 0..3 {
            small = box_blur(&small, true);
            small = box_blur(&small, false);
        }
    }
    Some(Patch { rect: r, cell: cell as f32, img: small, style: *style })
}

/// Average over five neighbours along one axis.
fn box_blur(src: &RgbaImage, horizontal: bool) -> RgbaImage {
    let (w, h) = (src.width() as i32, src.height() as i32);
    RgbaImage::from_fn(w as u32, h as u32, |x, y| {
        let mut s = [0u32; 4];
        for d in -2..=2 {
            let (a, b) = if horizontal { (x as i32 + d, y as i32) } else { (x as i32, y as i32 + d) };
            let q = src.get_pixel(a.clamp(0, w - 1) as u32, b.clamp(0, h - 1) as u32).0;
            for c in 0..4 {
                s[c] += q[c] as u32;
            }
        }
        Rgba(s.map(|v| (v / 5) as u8))
    })
}

fn paint_patch(dst: &mut RgbaImage, patch: &Patch, ox: i32, oy: i32) {
    let (pw, ph) = (patch.img.width() as i32, patch.img.height() as i32);
    for y in patch.rect.min.y as i32..patch.rect.max.y as i32 {
        for x in patch.rect.min.x as i32..patch.rect.max.x as i32 {
            let (dx, dy) = (x + ox, y + oy);
            if dx < 0 || dy < 0 || dx >= dst.width() as i32 || dy >= dst.height() as i32 {
                continue;
            }
            let fx = (x as f32 + 0.5 - patch.rect.min.x) / patch.cell;
            let fy = (y as f32 + 0.5 - patch.rect.min.y) / patch.cell;
            let px = match patch.style {
                BlurStyle::Pixels => *patch.img.get_pixel((fx as i32).min(pw - 1) as u32, (fy as i32).min(ph - 1) as u32),
                BlurStyle::Soft => {
                    let (gx, gy) = (fx - 0.5, fy - 0.5);
                    let (ix, iy) = (gx.floor(), gy.floor());
                    let (tx, ty) = (gx - ix, gy - iy);
                    let at = |i: i32, j: i32| patch.img.get_pixel(i.clamp(0, pw - 1) as u32, j.clamp(0, ph - 1) as u32).0;
                    let (i, j) = (ix as i32, iy as i32);
                    let (a, b, c, d) = (at(i, j), at(i + 1, j), at(i, j + 1), at(i + 1, j + 1));
                    let mut o = [0u8; 4];
                    for k in 0..4 {
                        let top = a[k] as f32 * (1.0 - tx) + b[k] as f32 * tx;
                        let bot = c[k] as f32 * (1.0 - tx) + d[k] as f32 * tx;
                        o[k] = (top * (1.0 - ty) + bot * ty).round() as u8;
                    }
                    Rgba(o)
                }
            };
            dst.put_pixel(dx as u32, dy as u32, px);
        }
    }
}

/// The finished picture with every mark burnt in.
pub fn flatten(base: &RgbaImage, marks: &[Mark]) -> RgbaImage {
    let mut img = base.clone();
    let mut ground: Vec<Ground> = vec![];
    for m in marks {
        if let Some(g) = Ground::of(base, m, &ground) {
            g.paint(&mut img, 0, 0);
            ground.push(g);
        }
    }
    for m in marks {
        match m {
            Mark::Arrow { from, to, width, color, style } => {
                let mut pb = tiny_skia::PathBuilder::new();
                for piece in &arrow_pieces(p(*from), p(*to), *width, *style) {
                    // All pieces run the same way round, so overlaps stay filled.
                    let area: f32 = (0..piece.len())
                        .map(|i| {
                            let (s, t) = (piece[i], piece[(i + 1) % piece.len()]);
                            s.x * t.y - t.x * s.y
                        })
                        .sum();
                    let pts: Vec<Pos2> =
                        if area < 0.0 { piece.iter().rev().copied().collect() } else { piece.clone() };
                    pb.move_to(pts[0].x, pts[0].y);
                    for q in &pts[1..] {
                        pb.line_to(q.x, q.y);
                    }
                    pb.close();
                }
                fill(&mut img, pb.finish(), *color);
            }
            Mark::Number { at, value, size, color } => {
                let c = p(*at);
                fill(&mut img, tiny_skia::PathBuilder::from_circle(c.x, c.y, size * 0.5), [255; 3]);
                fill(&mut img, tiny_skia::PathBuilder::from_circle(c.x, c.y, size * 0.5 * BADGE_FILL), *color);
                draw_text_centered(&mut img, &value.to_string(), c, badge_text_size(*size, *value), text_on(*color));
            }
            Mark::Text { at, text, size, color, fill } => draw_text_box(&mut img, p(*at), text, *size, *color, *fill),
            Mark::Blur { .. } | Mark::Picture { .. } => {}
        }
    }
    img
}

const LINE_HEIGHT: f32 = 1.28;

/// Size of the box around a text, border included.
pub fn text_box_size(text: &str, size: f32) -> Vec2 {
    let lines: Vec<&str> = text.split('\n').collect();
    let w = lines.iter().map(|l| each_glyph(l, size, |_| {})).fold(size * 0.6, f32::max);
    vec2(w + size * 1.3, lines.len() as f32 * size * LINE_HEIGHT + size * 0.75)
}

/// Text in a box with round corners and a coloured border. `at` is the upper left corner.
pub fn draw_text_box(img: &mut RgbaImage, at: Pos2, text: &str, size: f32, color: [u8; 3], fill: TextFill) {
    let b = text_box_size(text, size);
    let (border, radius) = ((size * 0.11).max(1.0), size * 0.5);
    let mut pb = tiny_skia::PathBuilder::new();
    rounded(&mut pb, at.x, at.y, b.x, b.y, radius);
    if fill != TextFill::Color {
        rounded(&mut pb, at.x + border, at.y + border, b.x - 2.0 * border, b.y - 2.0 * border, radius - border);
    }
    if fill == TextFill::White {
        // Reaches halfway under the border, so no seam shows between them.
        let mut inner = tiny_skia::PathBuilder::new();
        let h = border * 0.5;
        rounded(&mut inner, at.x + h, at.y + h, b.x - border, b.y - border, radius - h);
        self::fill(img, inner.finish(), [255; 3]);
    }
    fill_rule(img, pb.finish(), color, tiny_skia::FillRule::EvenOdd);
    let ink = match fill {
        TextFill::Color => text_on(color),
        // Yellow or white words would vanish on white.
        TextFill::White if text_on(color) != [255; 3] => [24, 26, 30],
        _ => color,
    };
    for (i, line) in text.split('\n').enumerate() {
        let y = at.y + size * (0.375 + LINE_HEIGHT * (i as f32 + 0.5) + 0.35);
        draw_text(img, line, pos2(at.x + size * 0.65, y), size, ink);
    }
}

pub fn rounded(pb: &mut tiny_skia::PathBuilder, x: f32, y: f32, w: f32, h: f32, r: f32) {
    let r = r.min(w * 0.5).min(h * 0.5).max(0.0);
    pb.move_to(x + r, y);
    pb.line_to(x + w - r, y);
    pb.quad_to(x + w, y, x + w, y + r);
    pb.line_to(x + w, y + h - r);
    pb.quad_to(x + w, y + h, x + w - r, y + h);
    pb.line_to(x + r, y + h);
    pb.quad_to(x, y + h, x, y + h - r);
    pb.line_to(x, y + r);
    pb.quad_to(x, y, x + r, y);
    pb.close();
}

/// Share of the badge's radius that is coloured; the rest is the white ring.
pub const BADGE_FILL: f32 = 0.91;

pub fn badge_text_size(size: f32, value: u32) -> f32 {
    size * match value {
        0..=9 => 0.64,
        10..=99 => 0.52,
        _ => 0.38,
    }
}

/// Black or white, whichever reads better on the colour.
pub fn text_on(c: [u8; 3]) -> [u8; 3] {
    let l = 0.299 * c[0] as f32 + 0.587 * c[1] as f32 + 0.114 * c[2] as f32;
    if l > 165.0 {
        [24, 26, 30]
    } else {
        [255; 3]
    }
}

pub fn fill(img: &mut RgbaImage, path: Option<tiny_skia::Path>, color: [u8; 3]) {
    fill_rule(img, path, color, tiny_skia::FillRule::Winding);
}

fn fill_rule(img: &mut RgbaImage, path: Option<tiny_skia::Path>, color: [u8; 3], rule: tiny_skia::FillRule) {
    let Some(path) = path else { return };
    // Draw on a small canvas around the shape, then blend; a full-size one is slow on big screens.
    let b = path.bounds();
    let x0 = (b.left().floor() - 1.0).max(0.0) as i32;
    let y0 = (b.top().floor() - 1.0).max(0.0) as i32;
    let x1 = ((b.right().ceil() + 1.0) as i32).min(img.width() as i32);
    let y1 = ((b.bottom().ceil() + 1.0) as i32).min(img.height() as i32);
    if x1 <= x0 || y1 <= y0 {
        return;
    }
    let Some(mut mask) = tiny_skia::Mask::new((x1 - x0) as u32, (y1 - y0) as u32) else { return };
    let shift = tiny_skia::Transform::from_translate(-x0 as f32, -y0 as f32);
    mask.fill_path(&path, rule, true, shift);
    let w = (x1 - x0) as usize;
    for (i, cov) in mask.data().iter().enumerate() {
        if *cov > 0 {
            blend(img, x0 + (i % w) as i32, y0 + (i / w) as i32, color, *cov as f32 / 255.0);
        }
    }
}

fn blend(img: &mut RgbaImage, x: i32, y: i32, c: [u8; 3], t: f32) {
    if x < 0 || y < 0 || x >= img.width() as i32 || y >= img.height() as i32 {
        return;
    }
    let q = img.get_pixel_mut(x as u32, y as u32);
    let under = q.0[3] as f32 / 255.0 * (1.0 - t);
    let out = t + under;
    if out <= 0.0 {
        return;
    }
    for k in 0..3 {
        q.0[k] = ((c[k] as f32 * t + q.0[k] as f32 * under) / out).round() as u8;
    }
    q.0[3] = (out * 255.0).round() as u8;
}

/// Draws text so that its visible ink is centred on a point.
pub fn draw_text_centered(img: &mut RgbaImage, text: &str, c: Pos2, size: f32, color: [u8; 3]) {
    let mut ink = Rect::NOTHING;
    each_glyph(text, size, |g| {
        let b = g.px_bounds();
        ink = ink.union(Rect::from_min_max(pos2(b.min.x, b.min.y), pos2(b.max.x, b.max.y)));
    });
    draw_text(img, text, c - ink.center().to_vec2(), size, color);
}

/// `at` is the left end of the baseline.
pub fn draw_text(img: &mut RgbaImage, text: &str, at: Pos2, size: f32, color: [u8; 3]) {
    each_glyph(text, size, |g| {
        let b = g.px_bounds();
        let (ox, oy) = ((at.x + b.min.x).round() as i32, (at.y + b.min.y).round() as i32);
        g.draw(|x, y, cov| blend(img, ox + x as i32, oy + y as i32, color, cov.min(1.0)));
    });
}

/// Goes through the letters of one line and returns how wide it is.
fn each_glyph(text: &str, size: f32, mut f: impl FnMut(ab_glyph::OutlinedGlyph)) -> f32 {
    let (bytes, idx) = badge_font();
    let Ok(main) = FontRef::try_from_slice_and_index(bytes, *idx) else { return 0.0 };
    let mut x = 0.0;
    for ch in text.chars().filter(|c| !c.is_control()) {
        // Letters the bold font lacks, such as Greek extras or Chinese, come from a bigger one.
        let spare = if main.glyph_id(ch).0 == 0 { spare_font() } else { None };
        let font = spare.filter(|s| s.glyph_id(ch).0 != 0).unwrap_or(&main);
        // Same size convention as egui: pixels per em.
        let k = font.units_per_em().map_or(1.0, |u| font.height_unscaled() / u);
        let scale = PxScale::from(size * k);
        let id = font.glyph_id(ch);
        if let Some(g) = font.outline_glyph(id.with_scale_and_position(scale, ab_glyph::point(x, 0.0))) {
            f(g);
        }
        x += font.as_scaled(scale).h_advance(id);
    }
    x
}

fn spare_font() -> Option<&'static FontRef<'static>> {
    static BYTES: OnceLock<Option<Vec<u8>>> = OnceLock::new();
    static FONT: OnceLock<Option<FontRef<'static>>> = OnceLock::new();
    FONT.get_or_init(|| {
        let b = BYTES.get_or_init(|| {
            ["/System/Library/Fonts/Supplemental/Arial Unicode.ttf", "C:/Windows/Fonts/arial.ttf"]
                .iter()
                .find_map(|p| std::fs::read(p).ok())
        });
        FontRef::try_from_slice(b.as_ref()?).ok()
    })
    .as_ref()
}
