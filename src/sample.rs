//! The practice picture shown before the first capture. Everything on it is made up.

use crate::model::{ArrowStyle, BlurStyle, Mark};
use crate::render::{draw_text, draw_text_centered, fill};
use eframe::egui::pos2;
use image::{Rgba, RgbaImage};

pub fn rect(img: &mut RgbaImage, x: f32, y: f32, w: f32, h: f32, r: f32, c: [u8; 3]) {
    let mut pb = tiny_skia::PathBuilder::new();
    crate::render::rounded(&mut pb, x, y, w, h, r);
    fill(img, pb.finish(), c);
}

pub fn picture() -> RgbaImage {
    let (w, h) = (1240u32, 760u32);
    let mut i = RgbaImage::from_fn(w, h, |x, y| {
        let t = (x as f32 / w as f32 + y as f32 / h as f32) * 0.5;
        let mix = |a: f32, b: f32| (a + (b - a) * t) as u8;
        Rgba([mix(46.0, 108.0), mix(92.0, 156.0), mix(122.0, 150.0), 255])
    });
    let ink = [38, 43, 52];
    let soft = [122, 130, 143];
    rect(&mut i, 110.0, 70.0, 1020.0, 620.0, 14.0, [250, 250, 252]);
    rect(&mut i, 110.0, 70.0, 1020.0, 46.0, 14.0, [232, 234, 239]);
    rect(&mut i, 110.0, 96.0, 1020.0, 20.0, 0.0, [232, 234, 239]);
    for k in 0..3 {
        rect(&mut i, 130.0 + k as f32 * 22.0, 87.0, 13.0, 13.0, 7.0, [190, 195, 205]);
    }
    draw_text_centered(&mut i, "Kundenkonto", pos2(620.0, 93.0), 16.0, soft);

    rect(&mut i, 110.0, 116.0, 220.0, 574.0, 0.0, [242, 243, 247]);
    for (k, t) in ["Übersicht", "Rechnungen", "Adressen", "Einstellungen"].iter().enumerate() {
        let y = 166.0 + k as f32 * 46.0;
        if k == 1 {
            rect(&mut i, 124.0, y - 22.0, 192.0, 34.0, 8.0, [217, 230, 236]);
        }
        draw_text(&mut i, t, pos2(142.0, y), 16.0, if k == 1 { [30, 92, 118] } else { soft });
    }

    draw_text(&mut i, "Rechnung 2048", pos2(372.0, 178.0), 28.0, ink);
    for (k, (a, b)) in [("Name", "Erika Mustermann"), ("Konto", "DE00 1234 5678 9012"), ("Betrag", "149,00 Euro")].iter().enumerate() {
        let y = 238.0 + k as f32 * 46.0;
        draw_text(&mut i, a, pos2(372.0, y), 16.0, soft);
        draw_text(&mut i, b, pos2(492.0, y), 18.0, ink);
    }
    for k in 0..3 {
        let y = 392.0 + k as f32 * 52.0;
        rect(&mut i, 372.0, y, 716.0, 1.5, 0.0, [226, 229, 235]);
        rect(&mut i, 372.0, y + 20.0, [250.0, 190.0, 290.0][k], 12.0, 6.0, [214, 218, 226]);
        rect(&mut i, 1018.0, y + 20.0, 70.0, 12.0, 6.0, [214, 218, 226]);
    }
    rect(&mut i, 900.0, 602.0, 188.0, 50.0, 10.0, [30, 112, 140]);
    draw_text_centered(&mut i, "Bezahlen", pos2(994.0, 627.0), 18.0, [255; 3]);
    rect(&mut i, 726.0, 602.0, 156.0, 50.0, 10.0, [228, 232, 238]);
    draw_text_centered(&mut i, "Drucken", pos2(804.0, 627.0), 18.0, ink);
    i
}

pub fn marks() -> Vec<Mark> {
    let red = [229, 56, 59];
    vec![
        Mark::Blur { min: [484.0, 260.0], max: [706.0, 296.0], strength: 12.0, style: BlurStyle::Soft },
        Mark::Arrow { from: [800.0, 452.0], to: [962.0, 594.0], width: 10.0, color: red, style: ArrowStyle::Tapered },
        Mark::Number { at: [124.0, 206.0], value: 1, size: 42.0, color: red },
        Mark::Number { at: [740.0, 278.0], value: 2, size: 42.0, color: red },
        Mark::Number { at: [776.0, 432.0], value: 3, size: 42.0, color: red },
    ]
}
