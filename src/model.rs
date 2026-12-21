//! A capture plus the marks on it. Marks stay editable; only cropping and cutting out change
//! the picture itself, and both can be undone.

use eframe::egui::{pos2, vec2, Pos2, Rect, Vec2};
use crate::render;
use base64::{engine::general_purpose::STANDARD, Engine};
use image::RgbaImage;
use serde::{Deserialize, Serialize};
use std::sync::{Arc, OnceLock};

pub type Rgb = [u8; 3];

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub enum ArrowStyle {
    Straight,
    Tapered,
    Double,
}

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub enum BlurStyle {
    Soft,
    Pixels,
}

/// What is behind the words in a text box.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub enum TextFill {
    White,
    Color,
    None,
}

/// A pasted piece of picture. It is stored as PNG text beside the other marks and only
/// unpacked when it is needed.
#[derive(Clone)]
pub struct Piece(Arc<PieceData>);

struct PieceData {
    text: String,
    img: OnceLock<RgbaImage>,
}

impl Piece {
    pub fn new(img: RgbaImage) -> Result<Self, String> {
        let text = STANDARD.encode(crate::store::encode_png(&img)?);
        Ok(Self(Arc::new(PieceData { text, img: OnceLock::from(img) })))
    }

    pub fn img(&self) -> &RgbaImage {
        self.0.img.get_or_init(|| {
            STANDARD
                .decode(&self.0.text)
                .ok()
                .and_then(|b| image::load_from_memory(&b).ok())
                .map(|i| i.to_rgba8())
                .unwrap_or_else(|| RgbaImage::new(1, 1))
        })
    }

    /// Tells pieces apart while the program runs.
    pub fn key(&self) -> usize {
        Arc::as_ptr(&self.0) as usize
    }
}

impl PartialEq for Piece {
    fn eq(&self, o: &Self) -> bool {
        Arc::ptr_eq(&self.0, &o.0) || self.0.text == o.0.text
    }
}

impl std::fmt::Debug for Piece {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "Piece({} bytes)", self.0.text.len())
    }
}

impl Serialize for Piece {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.0.text)
    }
}

impl<'de> Deserialize<'de> for Piece {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Ok(Self(Arc::new(PieceData { text: String::deserialize(d)?, img: OnceLock::new() })))
    }
}

/// All positions and sizes are in picture pixels.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub enum Mark {
    Arrow { from: [f32; 2], to: [f32; 2], width: f32, color: Rgb, style: ArrowStyle },
    Blur { min: [f32; 2], max: [f32; 2], strength: f32, style: BlurStyle },
    Number { at: [f32; 2], value: u32, size: f32, color: Rgb },
    /// `at` is the upper left corner of the box.
    Text { at: [f32; 2], text: String, size: f32, color: Rgb, fill: TextFill },
    Picture { min: [f32; 2], max: [f32; 2], piece: Piece },
}

/// The eight grab points of a rectangle, clockwise from the upper left.
pub fn rect_handles(r: Rect) -> Vec<Pos2> {
    vec![
        r.left_top(),
        r.center_top(),
        r.right_top(),
        r.right_center(),
        r.right_bottom(),
        r.center_bottom(),
        r.left_bottom(),
        r.left_center(),
    ]
}

/// Moves the edges that belong to one of those grab points.
pub fn drag_rect(min: &mut [f32; 2], max: &mut [f32; 2], i: usize, to: Pos2) {
    if matches!(i, 0 | 6 | 7) {
        min[0] = to.x;
    }
    if matches!(i, 2..=4) {
        max[0] = to.x;
    }
    if matches!(i, 0..=2) {
        min[1] = to.y;
    }
    if matches!(i, 4..=6) {
        max[1] = to.y;
    }
}

pub fn p(a: [f32; 2]) -> Pos2 {
    pos2(a[0], a[1])
}
pub fn a(p: Pos2) -> [f32; 2] {
    [p.x, p.y]
}

fn dist_to_segment(q: Pos2, a: Pos2, b: Pos2) -> f32 {
    let ab = b - a;
    let t = if ab.length_sq() > 0.0 { ((q - a).dot(ab) / ab.length_sq()).clamp(0.0, 1.0) } else { 0.0 };
    (q - (a + ab * t)).length()
}

impl Mark {
    pub fn hit(&self, q: Pos2, slack: f32) -> bool {
        match self {
            Mark::Arrow { from, to, width, .. } => dist_to_segment(q, p(*from), p(*to)) <= width * 1.2 + slack,
            Mark::Blur { .. } | Mark::Text { .. } | Mark::Picture { .. } => {
                self.bounds().expand(slack * 0.5).contains(q)
            }
            Mark::Number { at, size, .. } => (q - p(*at)).length() <= size * 0.5 + slack,
        }
    }

    /// Blurs and pasted pictures lie on the picture itself, beneath arrows, numbers and text.
    pub fn is_ground(&self) -> bool {
        matches!(self, Mark::Blur { .. } | Mark::Picture { .. })
    }

    pub fn bounds(&self) -> Rect {
        match self {
            Mark::Arrow { from, to, width, .. } => Rect::from_two_pos(p(*from), p(*to)).expand(width * 1.5),
            Mark::Blur { min, max, .. } | Mark::Picture { min, max, .. } => Rect::from_two_pos(p(*min), p(*max)),
            Mark::Number { at, size, .. } => Rect::from_center_size(p(*at), Vec2::splat(*size)),
            Mark::Text { at, text, size, .. } => Rect::from_min_size(p(*at), render::text_box_size(text, *size)),
        }
    }

    pub fn translate(&mut self, d: Vec2) {
        let mv = |v: &mut [f32; 2]| {
            v[0] += d.x;
            v[1] += d.y;
        };
        match self {
            Mark::Arrow { from, to, .. } => {
                mv(from);
                mv(to);
            }
            Mark::Blur { min, max, .. } | Mark::Picture { min, max, .. } => {
                mv(min);
                mv(max);
            }
            Mark::Number { at, .. } | Mark::Text { at, .. } => mv(at),
        }
    }

    /// Grab points shown while the mark is selected.
    pub fn handles(&self) -> Vec<Pos2> {
        match self {
            Mark::Arrow { from, to, .. } => vec![p(*from), p(*to)],
            Mark::Blur { .. } => rect_handles(self.bounds()),
            Mark::Picture { .. } => {
                let r = self.bounds();
                vec![r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom()]
            }
            Mark::Number { .. } | Mark::Text { .. } => vec![],
        }
    }

    pub fn drag_handle(&mut self, i: usize, to_pos: Pos2) {
        match self {
            Mark::Arrow { from, to, .. } => *(if i == 0 { from } else { to }) = a(to_pos),
            Mark::Blur { min, max, .. } => drag_rect(min, max, i, to_pos),
            Mark::Picture { min, max, .. } => {
                // Pictures keep their proportions; the opposite corner stays put.
                let r = Rect::from_two_pos(p(*min), p(*max));
                let fixed = [r.right_bottom(), r.left_bottom(), r.left_top(), r.right_top()][i % 4];
                let aspect = r.width() / r.height().max(1.0);
                let d = to_pos - fixed;
                let w = d.x.abs().max(d.y.abs() * aspect).max(8.0);
                let dir = vec2(if matches!(i, 0 | 3) { -1.0 } else { 1.0 }, if i < 2 { -1.0 } else { 1.0 });
                let new = Rect::from_two_pos(fixed, fixed + dir * vec2(w, w / aspect));
                (*min, *max) = (a(new.min), a(new.max));
            }
            Mark::Number { .. } | Mark::Text { .. } => {}
        }
    }

    /// Puts the corners of a blur back in order after a handle crossed over.
    pub fn normalize(&mut self) {
        let r = self.bounds();
        if let Mark::Blur { min, max, .. } = self {
            *min = a(r.min);
            *max = a(r.max);
        }
    }
}

/// One step of the history. The picture is shared, so steps that only change marks are small.
#[derive(Clone)]
struct State {
    base: Arc<RgbaImage>,
    marks: Vec<Mark>,
}

/// The part of a rectangle that lies on a picture, on whole pixels.
pub fn whole_pixels(r: Rect, size: Vec2) -> Option<Rect> {
    let r = Rect::from_min_max(r.min.round(), r.max.round()).intersect(Rect::from_min_size(Pos2::ZERO, size));
    (r.width() >= 1.0 && r.height() >= 1.0).then_some(r)
}

fn crop(img: &RgbaImage, r: Rect) -> RgbaImage {
    image::imageops::crop_imm(img, r.min.x as u32, r.min.y as u32, r.width() as u32, r.height() as u32).to_image()
}

pub struct Doc {
    pub id: String,
    pub base: Arc<RgbaImage>,
    /// The picture as it is on disk, to notice when it has to be written again.
    pub saved: Arc<RgbaImage>,
    /// Pixels per point of the screen it came from; default mark sizes follow it.
    pub scale: f32,
    pub marks: Vec<Mark>,
    committed: State,
    undo: Vec<State>,
    redo: Vec<State>,
    pub selected: Option<usize>,
    /// The number the next click places.
    pub next_number: u32,
}

impl Doc {
    pub fn new(id: String, base: Arc<RgbaImage>, scale: f32, marks: Vec<Mark>) -> Self {
        let mut d = Self {
            id,
            saved: base.clone(),
            committed: State { base: base.clone(), marks: marks.clone() },
            base,
            scale,
            marks,
            undo: vec![],
            redo: vec![],
            selected: None,
            next_number: 1,
        };
        d.renumber();
        d
    }

    pub fn size(&self) -> Vec2 {
        vec2(self.base.width() as f32, self.base.height() as f32)
    }

    fn renumber(&mut self) {
        let numbers = self.marks.iter().filter_map(|m| match m {
            Mark::Number { value, .. } => Some(*value),
            _ => None,
        });
        self.next_number = numbers.max().map_or(1, |m| m.saturating_add(1));
    }

    /// Call when no drag is in progress: records one undo step if something changed.
    pub fn settle(&mut self) -> bool {
        if Arc::ptr_eq(&self.base, &self.committed.base) && self.marks == self.committed.marks {
            return false;
        }
        let now = self.state();
        self.undo.push(std::mem::replace(&mut self.committed, now));
        self.redo.clear();
        true
    }

    fn state(&self) -> State {
        State { base: self.base.clone(), marks: self.marks.clone() }
    }

    /// Keeps only what is inside `r`.
    pub fn crop(&mut self, r: Rect) -> bool {
        let Some(r) = whole_pixels(r, self.size()).filter(|r| r.size() != self.size()) else { return false };
        self.base = Arc::new(crop(&self.base, r));
        self.marks.retain(|m| m.bounds().intersects(r));
        for m in &mut self.marks {
            m.translate(-r.min.to_vec2());
        }
        self.selected = None;
        true
    }

    /// A copy of one part as it looks now, with blurs and marks burnt in.
    pub fn copy_part(&self, r: Rect) -> Option<RgbaImage> {
        let r = whole_pixels(r, self.size())?;
        Some(crop(&render::flatten(&self.base, &self.marks), r))
    }

    /// Takes a part out and leaves a see-through hole.
    pub fn cut_part(&mut self, r: Rect) -> Option<RgbaImage> {
        let r = whole_pixels(r, self.size())?;
        let part = self.copy_part(r)?;
        // Marks that reach into the part become fixed, so the hole goes through them too.
        let (inside, rest): (Vec<Mark>, Vec<Mark>) = self.marks.drain(..).partition(|m| m.bounds().intersects(r));
        let mut img = render::flatten(&self.base, &inside);
        for y in r.min.y as u32..r.max.y as u32 {
            for x in r.min.x as u32..r.max.x as u32 {
                img.put_pixel(x, y, image::Rgba([0; 4]));
            }
        }
        self.base = Arc::new(img);
        self.marks = rest;
        self.selected = None;
        Some(part)
    }

    /// Puts a picture in the middle, made smaller if it wouldn't fit.
    pub fn paste(&mut self, img: RgbaImage) -> Result<(), String> {
        let full = self.size();
        let size = vec2(img.width() as f32, img.height() as f32);
        let size = (size * (full.x / size.x).min(full.y / size.y).min(1.0)).round().max(vec2(1.0, 1.0));
        let min = ((full - size) * 0.5).round().to_pos2();
        self.add(Mark::Picture { min: a(min), max: a(min + size), piece: Piece::new(img)? });
        Ok(())
    }

    /// Removes text boxes nothing was written into.
    pub fn drop_empty_text(&mut self) {
        while let Some(i) = self.marks.iter().position(|m| matches!(m, Mark::Text { text, .. } if text.trim().is_empty())) {
            self.marks.remove(i);
            self.selected = match self.selected {
                Some(s) if s == i => None,
                Some(s) if s > i => Some(s - 1),
                s => s,
            };
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn undo(&mut self) -> bool {
        self.settle();
        let Some(prev) = self.undo.pop() else { return false };
        self.redo.push(self.state());
        self.jump(prev);
        true
    }

    pub fn redo(&mut self) -> bool {
        self.settle();
        let Some(next) = self.redo.pop() else { return false };
        self.undo.push(self.state());
        self.jump(next);
        true
    }

    fn jump(&mut self, to: State) {
        self.base = to.base.clone();
        self.marks = to.marks.clone();
        self.committed = to;
        self.selected = None;
        self.renumber();
    }

    pub fn add(&mut self, m: Mark) {
        if let Mark::Number { value, .. } = &m {
            self.next_number = value.saturating_add(1);
        }
        self.marks.push(m);
        self.selected = Some(self.marks.len() - 1);
    }

    pub fn delete_selected(&mut self) {
        if let Some(i) = self.selected.take() {
            if i < self.marks.len() && matches!(self.marks.remove(i), Mark::Number { .. }) {
                self.renumber();
            }
        }
    }

    /// The topmost mark under a point.
    pub fn mark_at(&self, q: Pos2, slack: f32) -> Option<usize> {
        let find = |ground: bool| {
            (0..self.marks.len()).rev().find(|i| self.marks[*i].is_ground() == ground && self.marks[*i].hit(q, slack))
        };
        find(false).or_else(|| find(true))
    }
}
